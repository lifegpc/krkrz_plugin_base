//! Streaming MP3 decoding and sample-position seeking.

use std::io::{BufReader, Read, Seek, SeekFrom};

use krkrz_plugin_base::com::IStreamWrapper;
use puremp3::{Frame, Mp3Decoder};
use windows::Win32::System::Com::IStream;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioFormat {
    pub sample_rate: u32,
    pub channels: u32,
}

/// Playback state used by the TSS COM decoder. Streams compressed bytes on
/// demand from the underlying TVP `IStream` and seeks by rewinding the stream
/// and replaying frames to preserve MP3 bit-reservoir state.
pub(crate) struct Mp3Playback<R: Read = BufReader<IStreamWrapper>> {
    decoder: Option<Mp3Decoder<R>>,
    frame: Option<Frame>,
    frame_offset: usize,
    data_offset: u64,
    format: AudioFormat,
    ended: bool,
}

impl Mp3Playback<BufReader<IStreamWrapper>> {
    pub(crate) fn new(stream: IStream) -> Result<Self, ()> {
        Self::from_reader(BufReader::new(IStreamWrapper(stream)))
    }
}

impl<R: Read + Seek> Mp3Playback<R> {
    fn from_reader(mut reader: R) -> Result<Self, ()> {
        let data_offset = skip_id3v2_tags(&mut reader).map_err(|_| ())?;
        let mut decoder = Mp3Decoder::new(reader);
        let frame = decoder.next_frame().map_err(|_| ())?;
        let format = AudioFormat {
            sample_rate: frame.header.sample_rate.hz(),
            channels: frame.header.channels.num_channels() as u32,
        };
        if format.sample_rate == 0 || !(1..=2).contains(&format.channels) {
            return Err(());
        }

        Ok(Self {
            decoder: Some(decoder),
            frame: Some(frame),
            frame_offset: 0,
            data_offset,
            format,
            ended: false,
        })
    }

    pub(crate) fn format(&self) -> AudioFormat {
        self.format
    }

    /// Fill `output` with interleaved PCM16 samples and return the number of
    /// sample frames written. A sample frame contains one value per channel.
    pub(crate) fn render(&mut self, output: &mut [i16]) -> Result<usize, ()> {
        if self.decoder.is_none() {
            return Err(());
        }
        let channels = self.format.channels as usize;
        if output.len() % channels != 0 {
            return Err(());
        }
        let requested = output.len() / channels;
        let mut written = 0;

        while written < requested {
            if self.ended {
                break;
            }

            if self.frame.is_none() {
                match self.next_frame() {
                    Some(frame) => {
                        self.frame = Some(frame);
                        self.frame_offset = 0;
                    }
                    None => {
                        self.ended = true;
                        break;
                    }
                }
            }

            let frame = self.frame.as_ref().ok_or(())?;
            if frame.header.sample_rate.hz() != self.format.sample_rate
                || frame.header.channels.num_channels() as u32 != self.format.channels
            {
                return Err(());
            }
            let available = frame.num_samples.saturating_sub(self.frame_offset);
            if available == 0 {
                self.frame = None;
                continue;
            }

            let count = available.min(requested - written);
            for index in 0..count {
                let source_index = self.frame_offset + index;
                let output_index = (written + index) * channels;
                output[output_index] = pcm16(frame.samples[0][source_index]);
                if channels == 2 {
                    output[output_index + 1] = pcm16(frame.samples[1][source_index]);
                }
            }

            self.frame_offset += count;
            written += count;
            if self.frame_offset == frame.num_samples {
                self.frame = None;
            }
        }

        Ok(written)
    }

    /// Reset from the start and decode/discard up to an interleaved sample
    /// frame. Replaying from the beginning preserves MP3 reservoir state.
    pub(crate) fn seek(&mut self, sample_position: u64) -> Result<(), ()> {
        let decoder = self.decoder.take().ok_or(())?;
        let mut reader = decoder.into_inner();
        reader.seek(SeekFrom::Start(self.data_offset)).map_err(|_| ())?;

        let mut decoder = Mp3Decoder::new(reader);
        let frame = decoder.next_frame().map_err(|_| ())?;
        if frame.header.sample_rate.hz() != self.format.sample_rate
            || frame.header.channels.num_channels() as u32 != self.format.channels
        {
            return Err(());
        }

        self.decoder = Some(decoder);
        self.frame = Some(frame);
        self.frame_offset = 0;
        self.ended = false;
        self.skip_to(sample_position)
    }

    fn skip_to(&mut self, target: u64) -> Result<(), ()> {
        let mut remaining = target;

        while remaining != 0 {
            if self.frame.is_none() {
                self.frame = self.next_frame();
                self.frame_offset = 0;
            }

            let Some(frame) = self.frame.as_ref() else {
                return Err(());
            };
            if frame.header.sample_rate.hz() != self.format.sample_rate
                || frame.header.channels.num_channels() as u32 != self.format.channels
            {
                return Err(());
            }

            let available = frame.num_samples.saturating_sub(self.frame_offset);
            if available == 0 {
                self.frame = None;
                continue;
            }
            let skip = available.min(remaining.min(usize::MAX as u64) as usize);
            self.frame_offset += skip;
            remaining -= skip as u64;
            if self.frame_offset == frame.num_samples {
                self.frame = None;
            }
        }

        Ok(())
    }

    fn next_frame(&mut self) -> Option<Frame> {
        let decoder = self.decoder.as_mut()?;
        match decoder.next_frame() {
            Ok(frame) => Some(frame),
            // puremp3 reports end-of-stream and malformed trailing data via
            // the same error type. Match its `frames()` iterator behavior and
            // treat either as the end of the decodable stream.
            Err(_) => None,
        }
    }
}

/// Advance `reader` past any leading ID3v2 tags and return the byte offset
/// where MPEG audio frames begin.
fn skip_id3v2_tags<R: Read + Seek>(reader: &mut R) -> std::io::Result<u64> {
    let mut offset = 0u64;
    let mut header = [0u8; 10];

    loop {
        reader.seek(SeekFrom::Start(offset))?;
        if reader.read(&mut header)? < header.len() {
            break;
        }
        if &header[0..3] != b"ID3"
            || header[3] == 0xff
            || header[4] == 0xff
            || header[6..10].iter().any(|&b| b & 0x80 != 0)
        {
            break;
        }
        let tag_size = ((header[6] as u64) << 21)
            | ((header[7] as u64) << 14)
            | ((header[8] as u64) << 7)
            | (header[9] as u64);
        let footer = if header[5] & 0x10 != 0 { 10 } else { 0 };
        offset = offset.saturating_add(10 + tag_size + footer);
    }

    reader.seek(SeekFrom::Start(offset))?;
    Ok(offset)
}

fn pcm16(sample: f32) -> i16 {
    if !sample.is_finite() {
        return 0;
    }
    if sample <= -1.0 {
        i16::MIN
    } else if sample >= 1.0 {
        i16::MAX
    } else {
        (sample * 32768.0) as i16
    }
}
