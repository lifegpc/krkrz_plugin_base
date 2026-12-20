//! DirectShow COM surface built from the generated `windows` interfaces.

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use windows::Win32::Foundation::{
    E_FAIL, E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY, E_POINTER, RECT, S_FALSE, S_OK,
};
use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
use windows::Win32::Media::DirectShow::*;
use windows::Win32::Media::IReferenceClock;
use windows::Win32::Media::MediaFoundation::{
    AM_MEDIA_TYPE, FORMAT_VideoInfo, FORMAT_WaveFormatEx, MEDIASUBTYPE_PCM, MEDIASUBTYPE_RGB32,
    MEDIATYPE_Audio, MEDIATYPE_Stream, MEDIATYPE_Video, TIME_FORMAT_MEDIA_TIME,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemAlloc, CoTaskMemFree, IPersist_Impl,
};
use windows::core::{
    BOOL, ComObject, Error, GUID, HRESULT, IUnknown, IUnknownImpl, Interface, PCWSTR, PWSTR, Ref,
    implement,
};

#[derive(Debug, Clone, Copy)]
pub(crate) enum FilterKind {
    WebmSplitter,
    VideoDecoder,
    #[allow(dead_code)]
    OpusDecoder,
    #[allow(dead_code)]
    DisabledAudio,
}

#[derive(Clone, Copy)]
enum FormatKind {
    None,
    CompressedVideo { width: u32, height: u32 },
    Rgb32 { width: u32, height: u32 },
    Pcm16Stereo48k,
}

#[derive(Clone, Copy)]
struct MediaSpec {
    major: GUID,
    subtype: GUID,
    format: FormatKind,
}

use windows::Win32::Media::MediaFoundation::VIDEOINFOHEADER as VideoInfoHeader;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct WaveFormatEx {
    format_tag: u16,
    channels: u16,
    samples_per_sec: u32,
    avg_bytes_per_sec: u32,
    block_align: u16,
    bits_per_sample: u16,
    extra_size: u16,
}

#[derive(Clone)]
struct PinSpec {
    id: &'static str,
    name: &'static str,
    direction: PIN_DIRECTION,
    media: Vec<MediaSpec>,
}

struct PinState {
    spec: PinSpec,
    owner: Weak<FilterState>,
    peer: Mutex<Option<IPin>>,
    connection_type: Mutex<Option<MediaSpec>>,
    allocator: Mutex<Option<IMemAllocator>>,
    received: Mutex<Vec<u8>>,
    received_samples: AtomicUsize,
    delivered_samples: AtomicUsize,
}

struct FilterState {
    kind: FilterKind,
    name: &'static str,
    class_id: GUID,
    state: Mutex<FILTER_STATE>,
    graph: Mutex<Option<IFilterGraph>>,
    pins: Vec<Arc<PinState>>,
    pin_interfaces: Mutex<Vec<IPin>>,
    video_dimensions: Mutex<Option<(u32, u32)>>,
    video_subtype: Mutex<Option<GUID>>,
    pull_source: AtomicBool,
    demux_started: AtomicBool,
    stop_requested: AtomicBool,
    seek_position: Mutex<i64>,
    stop_position: Mutex<Option<i64>>,
    seek_lock: Mutex<()>,
    #[cfg(feature = "webm")]
    webm_source: Mutex<Option<Arc<dyn crate::RandomAccessReader + Send + Sync>>>,
    #[cfg(feature = "webm")]
    webm_index: Mutex<Option<Arc<crate::webm::WebmFile>>>,
    #[cfg(feature = "vp9")]
    vp9: Mutex<Option<crate::vp9::Vp9Decoder>>,
    #[cfg(feature = "av1")]
    av1: Mutex<Option<crate::av1::Av1Decoder>>,
    #[cfg(feature = "opus")]
    opus: Mutex<Option<crate::opus::OpusDecoder>>,
}

// DirectShow delivers samples from filter worker threads. All mutable pin and
// filter state is synchronized; the demux worker does not access `graph`.
unsafe impl Send for PinState {}
unsafe impl Sync for PinState {}
unsafe impl Send for FilterState {}
unsafe impl Sync for FilterState {}

fn fourcc(code: &[u8; 4]) -> GUID {
    GUID::from_u128(
        ((u32::from_le_bytes(*code) as u128) << 96)
            | (0x0010u128 << 64)
            | 0x8000_00aa_0038_9b71u128,
    )
}

fn media(major: GUID, subtype: GUID) -> MediaSpec {
    MediaSpec {
        major,
        subtype,
        format: FormatKind::None,
    }
}

fn output_media(major: GUID, subtype: GUID, format: FormatKind) -> MediaSpec {
    MediaSpec {
        major,
        subtype,
        format,
    }
}

fn video_compressed_media() -> Vec<MediaSpec> {
    let mut media_types = Vec::new();
    #[cfg(feature = "vp9")]
    media_types.push(output_media(
        MEDIATYPE_Video,
        fourcc(b"VP90"),
        FormatKind::CompressedVideo {
            width: 1,
            height: 1,
        },
    ));
    #[cfg(feature = "av1")]
    media_types.push(output_media(
        MEDIATYPE_Video,
        fourcc(b"AV01"),
        FormatKind::CompressedVideo {
            width: 1,
            height: 1,
        },
    ));
    media_types
}

fn resolved_media_types(pin: &PinState) -> Vec<MediaSpec> {
    let Some(owner) = pin.owner.upgrade() else {
        return pin.spec.media.clone();
    };
    let selected_subtype = *owner.video_subtype.lock().unwrap();
    let media_types = if matches!(owner.kind, FilterKind::WebmSplitter) && pin.spec.id == "Video" {
        pin.spec
            .media
            .iter()
            .copied()
            .filter(|item| selected_subtype.is_none_or(|subtype| item.subtype == subtype))
            .collect::<Vec<_>>()
    } else {
        pin.spec.media.clone()
    };
    let Some((width, height)) = *owner.video_dimensions.lock().unwrap() else {
        return media_types;
    };
    media_types
        .iter()
        .map(|spec| {
            let format = match (owner.kind, pin.spec.id, spec.format) {
                (FilterKind::WebmSplitter, "Video", FormatKind::CompressedVideo { .. }) => {
                    FormatKind::CompressedVideo { width, height }
                }
                (FilterKind::VideoDecoder, "Output", FormatKind::Rgb32 { .. }) => {
                    FormatKind::Rgb32 { width, height }
                }
                _ => spec.format,
            };
            MediaSpec { format, ..*spec }
        })
        .collect()
}

fn filter_state(kind: FilterKind) -> Arc<FilterState> {
    crate::videos_log!("[videos] building {:?} filter state", kind);
    let (name, class_id, mut specs) = match kind {
        FilterKind::WebmSplitter => (
            "Rust WebM Splitter",
            GUID::from_u128(0x6ed33d7a_2b16_4f9d_8f13_fbd3cf8c3201),
            vec![
                PinSpec {
                    id: "Input",
                    name: "WebM input",
                    direction: PINDIR_INPUT,
                    media: vec![media(MEDIATYPE_Stream, GUID::zeroed())],
                },
                PinSpec {
                    id: "Video",
                    name: "WebM video output",
                    direction: PINDIR_OUTPUT,
                    media: video_compressed_media(),
                },
                PinSpec {
                    id: "Audio",
                    name: "Opus output",
                    direction: PINDIR_OUTPUT,
                    media: vec![media(MEDIATYPE_Audio, fourcc(b"OPUS"))],
                },
            ],
        ),
        FilterKind::VideoDecoder => (
            "Rust VP9/AV1 Decoder",
            GUID::from_u128(0x6ed33d7a_2b16_4f9d_8f13_fbd3cf8c3202),
            vec![
                PinSpec {
                    id: "Input",
                    name: "VP9/AV1 input",
                    direction: PINDIR_INPUT,
                    media: video_compressed_media(),
                },
                PinSpec {
                    id: "Output",
                    name: "RGB32 output",
                    direction: PINDIR_OUTPUT,
                    media: vec![output_media(
                        MEDIATYPE_Video,
                        MEDIASUBTYPE_RGB32,
                        FormatKind::Rgb32 {
                            width: 1,
                            height: 1,
                        },
                    )],
                },
            ],
        ),
        FilterKind::OpusDecoder => (
            "Rust Opus Decoder",
            GUID::from_u128(0x6ed33d7a_2b16_4f9d_8f13_fbd3cf8c3203),
            vec![
                PinSpec {
                    id: "Input",
                    name: "Opus input",
                    direction: PINDIR_INPUT,
                    media: vec![media(MEDIATYPE_Audio, fourcc(b"OPUS"))],
                },
                PinSpec {
                    id: "Output",
                    name: "PCM output",
                    direction: PINDIR_OUTPUT,
                    media: vec![output_media(
                        MEDIATYPE_Audio,
                        MEDIASUBTYPE_PCM,
                        FormatKind::Pcm16Stereo48k,
                    )],
                },
            ],
        ),
        FilterKind::DisabledAudio => (
            "Disabled Opus Decoder",
            GUID::from_u128(0x6ed33d7a_2b16_4f9d_8f13_fbd3cf8c3204),
            Vec::new(),
        ),
    };
    if matches!(kind, FilterKind::WebmSplitter) {
        specs.retain(|pin| match pin.id {
            "Video" => cfg!(any(feature = "vp9", feature = "av1")),
            "Audio" => cfg!(feature = "opus"),
            _ => true,
        });
    }
    let state = Arc::new_cyclic(|owner| FilterState {
        kind,
        name,
        class_id,
        state: Mutex::new(State_Stopped),
        graph: Mutex::new(None),
        pins: specs
            .into_iter()
            .map(|spec| {
                Arc::new(PinState {
                    spec,
                    owner: owner.clone(),
                    peer: Mutex::new(None),
                    connection_type: Mutex::new(None),
                    allocator: Mutex::new(None),
                    received: Mutex::new(Vec::new()),
                    received_samples: AtomicUsize::new(0),
                    delivered_samples: AtomicUsize::new(0),
                })
            })
            .collect(),
        pin_interfaces: Mutex::new(Vec::new()),
        video_dimensions: Mutex::new(None),
        video_subtype: Mutex::new(None),
        pull_source: AtomicBool::new(false),
        demux_started: AtomicBool::new(false),
        stop_requested: AtomicBool::new(false),
        seek_position: Mutex::new(0),
        stop_position: Mutex::new(None),
        seek_lock: Mutex::new(()),
        #[cfg(feature = "webm")]
        webm_source: Mutex::new(None),
        #[cfg(feature = "webm")]
        webm_index: Mutex::new(None),
        #[cfg(feature = "vp9")]
        vp9: Mutex::new(None),
        #[cfg(feature = "av1")]
        av1: Mutex::new(None),
        #[cfg(feature = "opus")]
        opus: Mutex::new(None),
    });
    crate::videos_log!(
        "[videos] {:?} filter state ready ({} pins)",
        kind,
        state.pins.len()
    );
    state
}

const CLSID_MEMORY_ALLOCATOR: GUID = GUID::from_u128(0x1e651cc0_b199_11d0_8212_00c04fc32c45);

fn input_allocator(state: &PinState) -> windows::core::Result<IMemAllocator> {
    if let Some(allocator) = state.allocator.lock().unwrap().clone() {
        return Ok(allocator);
    }
    let allocator: IMemAllocator = unsafe {
        CoCreateInstance(
            &CLSID_MEMORY_ALLOCATOR,
            None::<&IUnknown>,
            CLSCTX_INPROC_SERVER,
        )?
    };
    *state.allocator.lock().unwrap() = Some(allocator.clone());
    Ok(allocator)
}

fn connect_allocator(output: &PinState, receive: &IPin) -> windows::core::Result<()> {
    crate::videos_log!(
        "[videos] negotiating allocator for output pin {}",
        output.spec.id
    );
    let input = receive.cast::<IMemInputPin>()?;
    let allocator =
        unsafe { input.GetAllocator() }.or_else(|_| input_allocator_from_peer(&input))?;
    // krkrz's vomLayer renderer only accepts its own allocator with exactly
    // one buffer whose size matches the negotiated RGB32 dimensions.
    let media_spec = resolved_media_types(output)
        .into_iter()
        .next()
        .ok_or_else(|| Error::from_hresult(VFW_E_NO_ACCEPTABLE_TYPES))?;
    let (buffer_count, buffer_size) = match media_spec.format {
        FormatKind::Rgb32 { width, height } => (
            1,
            width
                .checked_mul(height)
                .and_then(|pixels| pixels.checked_mul(4))
                .and_then(|bytes| i32::try_from(bytes).ok())
                .ok_or_else(|| Error::from_hresult(E_INVALIDARG))?,
        ),
        FormatKind::CompressedVideo { .. } => (4, 16 * 1024 * 1024),
        FormatKind::Pcm16Stereo48k => (4, 192_000),
        FormatKind::None => (4, 16 * 1024 * 1024),
    };
    let request = ALLOCATOR_PROPERTIES {
        cBuffers: buffer_count,
        cbBuffer: buffer_size,
        cbAlign: 1,
        cbPrefix: 0,
    };
    unsafe {
        allocator.SetProperties(&request)?;
        allocator.Commit()?;
        input.NotifyAllocator(&allocator, false)?;
    }
    crate::videos_log!(
        "[videos] allocator ready for {}: buffers={}, bytes={}",
        output.spec.id,
        buffer_count,
        buffer_size
    );
    *output.allocator.lock().unwrap() = Some(allocator);
    Ok(())
}

fn input_allocator_from_peer(input: &IMemInputPin) -> windows::core::Result<IMemAllocator> {
    // DirectShow's standard in-proc memory allocator.
    unsafe {
        let allocator: IMemAllocator = CoCreateInstance(
            &CLSID_MEMORY_ALLOCATOR,
            None::<&IUnknown>,
            CLSCTX_INPROC_SERVER,
        )?;
        input.NotifyAllocator(&allocator, false)?;
        Ok(allocator)
    }
}

fn deliver_sample(
    output: &PinState,
    bytes: &[u8],
    time: Option<(i64, i64)>,
    sync_point: bool,
) -> windows::core::Result<()> {
    #[cfg(feature = "log")]
    let delivery_started = std::time::Instant::now();
    let peer = output
        .peer
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| Error::from_hresult(VFW_E_NOT_CONNECTED))?;
    let allocator = output
        .allocator
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| Error::from_hresult(VFW_E_NOT_CONNECTED))?;
    let mut sample = None;
    unsafe {
        allocator.GetBuffer(&mut sample, None, None, 0)?;
    }
    let sample = sample.ok_or_else(|| Error::from_hresult(E_FAIL))?;
    if bytes.len() > unsafe { sample.GetSize() } as usize {
        return Err(Error::from_hresult(VFW_E_BUFFER_OVERFLOW));
    }
    let destination = unsafe { sample.GetPointer()? };
    if !bytes.is_empty() {
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr(), destination, bytes.len());
        }
    }
    unsafe {
        sample.SetActualDataLength(bytes.len() as i32)?;
        sample.SetSyncPoint(sync_point)?;
        if let Some((start, stop)) = time {
            sample.SetTime(Some(&start), Some(&stop))?;
        }
        peer.cast::<IMemInputPin>()?.Receive(&sample)?;
    }
    let number = output.delivered_samples.fetch_add(1, Ordering::Relaxed) + 1;
    if number == 1 || number % 300 == 0 {
        crate::videos_log!(
            "[videos] delivered {} sample {} ({} bytes) in {} ms",
            output.spec.id,
            number,
            bytes.len(),
            {
                #[cfg(feature = "log")]
                {
                    delivery_started.elapsed().as_millis()
                }
                #[cfg(not(feature = "log"))]
                {
                    0
                }
            }
        );
    }
    Ok(())
}

fn send_eos(state: &FilterState) {
    for pin in &state.pins {
        if pin.spec.direction == PINDIR_OUTPUT {
            if let Some(peer) = pin.peer.lock().unwrap().clone() {
                unsafe {
                    let _ = peer.EndOfStream();
                }
            }
        }
    }
}

#[cfg(feature = "webm")]
struct AsyncReaderSource {
    reader: Mutex<IAsyncReader>,
    len: u64,
}

#[cfg(feature = "webm")]
unsafe impl Send for AsyncReaderSource {}
#[cfg(feature = "webm")]
unsafe impl Sync for AsyncReaderSource {}

#[cfg(feature = "webm")]
impl crate::RandomAccessReader for AsyncReaderSource {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        if buf.is_empty() {
            return Ok(());
        }
        let end = offset
            .checked_add(buf.len() as u64)
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::UnexpectedEof))?;
        if end > self.len {
            return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
        }
        let reader = self.reader.lock().unwrap();
        let mut pos = offset;
        for chunk in buf.chunks_mut(1024 * 1024) {
            let pos_i64 = i64::try_from(pos)
                .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
            unsafe {
                reader
                    .SyncRead(pos_i64, chunk)
                    .map_err(|err| std::io::Error::other(err.message()))?;
            }
            pos += chunk.len() as u64;
        }
        Ok(())
    }
}

#[cfg(feature = "webm")]
type SharedWebmSource = Arc<dyn crate::RandomAccessReader + Send + Sync>;

#[cfg(feature = "webm")]
fn ensure_webm_loaded(
    state: &FilterState,
) -> windows::core::Result<(SharedWebmSource, Arc<crate::webm::WebmFile>)> {
    if let (Some(source), Some(file)) = (
        state.webm_source.lock().unwrap().clone(),
        state.webm_index.lock().unwrap().clone(),
    ) {
        return Ok((source, file));
    }
    let input = state
        .pins
        .iter()
        .find(|pin| pin.spec.id == "Input")
        .ok_or_else(|| Error::from_hresult(E_FAIL))?;
    let raw = std::mem::take(&mut *input.received.lock().unwrap());
    if raw.is_empty() {
        return Err(Error::from_hresult(E_FAIL));
    }
    let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        crate::webm::WebmFile::parse(&raw)
    }));
    let file = match parsed {
        Ok(Ok(file)) => Arc::new(file),
        Ok(Err(_error)) => {
            crate::videos_error!("[videos] WebM parse error: {_error:?}");
            return Err(Error::from_hresult(E_FAIL));
        }
        Err(_) => {
            crate::videos_error!("[videos] panic while parsing WebM");
            return Err(Error::from_hresult(E_FAIL));
        }
    };
    let source: SharedWebmSource = Arc::new(raw);
    *state.webm_source.lock().unwrap() = Some(source.clone());
    *state.webm_index.lock().unwrap() = Some(file.clone());
    Ok((source, file))
}

fn process_webm(state: &FilterState) -> windows::core::Result<()> {
    #[cfg(feature = "webm")]
    {
        let (source, file) = ensure_webm_loaded(state)?;
        crate::videos_log!(
            "[videos] WebM demux starting with {} source bytes, {} clusters",
            source.len(),
            file.clusters.len()
        );
        crate::videos_info!(
            "[videos] WebM indexed: {} tracks, {} clusters, duration={:.3}s",
            file.tracks.len(),
            file.clusters.len(),
            file.duration_ns as f64 / 1_000_000_000.0
        );
        for _track in &file.tracks {
            crate::videos_info!(
                "[videos] track {}: {} {:?}x{:?} channels={:?}",
                _track.number,
                _track.codec_id,
                _track.width,
                _track.height,
                _track.channels
            );
        }
        let selected_video = file.tracks.iter().find(|track| {
            track.kind == crate::webm::TrackKind::Video && supported_video_codec(&track.codec_id)
        });
        let selected_audio = file
            .tracks
            .iter()
            .find(|track| track.codec_id == "A_OPUS");

        let seek_pos = *state.seek_position.lock().unwrap();
        let stop_pos = *state.stop_position.lock().unwrap();
        let target_ns = seek_pos.saturating_mul(100);

        let video_seek = selected_video
            .map(|track| file.find_video_seek_point(&*source, track.number, target_ns))
            .transpose()
            .map_err(|_| Error::from_hresult(E_FAIL))?
            .flatten();
        let audio_seek = selected_audio
            .map(|track| file.find_audio_seek_point(&*source, track.number, target_ns))
            .transpose()
            .map_err(|_| Error::from_hresult(E_FAIL))?
            .flatten();

        crate::videos_info!(
            "[videos] seeking WebM to {:.3}s (video keyframe at {:.3}s)",
            seek_pos as f64 / 10_000_000.0,
            video_seek
                .map(|sp| sp.timestamp_ns as f64 / 1_000_000_000.0)
                .unwrap_or(0.0)
        );

        let segment_stop = stop_pos.unwrap_or(i64::MAX);
        for pin in &state.pins {
            if pin.spec.direction == PINDIR_OUTPUT {
                if let Some(peer) = pin.peer.lock().unwrap().clone() {
                    unsafe {
                        let _ = peer.NewSegment(seek_pos, segment_stop, 1.0);
                    }
                }
            }
        }

        let (video_result, audio_result) = std::thread::scope(|scope| {
            let video = scope.spawn(|| {
                if let Some(track) = selected_video {
                    let reader = file.track_reader(&*source, track.number, video_seek);
                    process_track_stream(
                        state,
                        "Video",
                        reader,
                        track.default_duration_ns.unwrap_or(20_000_000),
                        seek_pos,
                        stop_pos,
                    )
                } else {
                    Ok(())
                }
            });
            let audio = scope.spawn(|| {
                if let Some(track) = selected_audio {
                    let reader = file.track_reader(&*source, track.number, audio_seek);
                    process_track_stream(
                        state,
                        "Audio",
                        reader,
                        track.default_duration_ns.unwrap_or(20_000_000),
                        seek_pos,
                        stop_pos,
                    )
                } else {
                    Ok(())
                }
            });
            (video.join(), audio.join())
        });
        video_result.map_err(|_| Error::from_hresult(E_FAIL))??;
        audio_result.map_err(|_| Error::from_hresult(E_FAIL))??;
        if !state.stop_requested.load(Ordering::Acquire) {
            send_eos(state);
        }
        Ok(())
    }
    #[cfg(not(feature = "webm"))]
    {
        let _ = state;
        Err(Error::from_hresult(E_NOTIMPL))
    }
}

#[cfg(feature = "webm")]
fn process_track_stream<R: crate::RandomAccessReader + ?Sized>(
    state: &FilterState,
    output_id: &'static str,
    mut reader: crate::webm::WebmTrackReader<'_, R>,
    duration_ns: u64,
    segment_start_100ns: i64,
    stop_limit_100ns: Option<i64>,
) -> windows::core::Result<()> {
    let Some(output) = state.pins.iter().find(|pin| pin.spec.id == output_id) else {
        return Ok(());
    };
    if output.peer.lock().unwrap().is_none() {
        crate::videos_log!(
            "[videos] skipping {} packets: output pin is not connected",
            output_id
        );
        return Ok(());
    }
    let duration = (duration_ns as i64 / 100).max(1);
    let mut index = 0usize;
    while let Some(packet) = reader
        .next_packet()
        .map_err(|_| Error::from_hresult(E_FAIL))?
    {
        if state.stop_requested.load(Ordering::Acquire) {
            crate::videos_log!("[videos] {} track worker stopped", output_id);
            break;
        }
        let media_start = packet.timestamp_ns / 100;
        if let Some(stop_limit) = stop_limit_100ns {
            if media_start >= stop_limit {
                break;
            }
        }
        if index == 0 {
            crate::videos_log!(
                "[videos] first {} packet: {} bytes, keyframe={}",
                output_id,
                packet.data.len(),
                packet.keyframe
            );
        }
        index += 1;
        let start = media_start.saturating_sub(segment_start_100ns);
        let stop = start.saturating_add(duration);
        deliver_sample(output, &packet.data, Some((start, stop)), packet.keyframe)?;
    }
    Ok(())
}

fn start_webm_demux(state: Arc<FilterState>) {
    if state.demux_started.swap(true, Ordering::AcqRel) {
        return;
    }
    state.stop_requested.store(false, Ordering::Release);
    crate::videos_log!("[videos] starting WebM demux worker");
    std::thread::spawn(move || {
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| process_webm(&state)));
        match result {
            Ok(Ok(())) => crate::videos_log!("[videos] WebM demux worker finished"),
            Ok(Err(_error)) => crate::videos_error!("[videos] WebM demux worker failed: {_error}"),
            Err(_) => crate::videos_error!("[videos] panic in WebM demux worker"),
        }
        state.demux_started.store(false, Ordering::Release);
    });
}

#[cfg(feature = "opus")]
fn opus_frame_size(packet: &[u8]) -> Option<usize> {
    let toc = *packet.first()?;
    let config = (toc >> 3) as usize;
    let frame_samples: usize = if config >= 16 {
        [120, 240, 480, 960][config & 3]
    } else if config >= 12 {
        if config & 1 == 0 { 480 } else { 960 }
    } else {
        [480, 960, 1920, 2880][config & 3]
    };
    let count = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => usize::from(*packet.get(1)? & 0x3f),
    };
    let samples = frame_samples.checked_mul(count)?;
    (count != 0 && samples <= 5760).then_some(samples)
}

fn supported_video_codec(codec: &str) -> bool {
    (cfg!(feature = "vp9") && codec == "V_VP9") || (cfg!(feature = "av1") && codec == "V_AV1")
}

fn subtype_for_codec(codec: &str) -> Option<GUID> {
    match codec {
        "V_VP9" if cfg!(feature = "vp9") => Some(fourcc(b"VP90")),
        "V_AV1" if cfg!(feature = "av1") => Some(fourcc(b"AV01")),
        _ => None,
    }
}

fn process_codec_input(
    state: &FilterState,
    bytes: &[u8],
    input_time: Option<(i64, i64)>,
) -> windows::core::Result<()> {
    match state.kind {
        FilterKind::OpusDecoder => {
            #[cfg(feature = "opus")]
            {
                let frame_size =
                    opus_frame_size(bytes).ok_or_else(|| Error::from_hresult(E_FAIL))?;
                let mut decoder = state.opus.lock().unwrap();
                if decoder.is_none() {
                    *decoder = Some(
                        crate::opus::OpusDecoder::new(2)
                            .map_err(|_| Error::from_hresult(E_FAIL))?,
                    );
                }
                let decoded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    decoder.as_mut().unwrap().decode(bytes, frame_size)
                }));
                let pcm = match decoded {
                    Ok(Ok(pcm)) => pcm,
                    Ok(Err(_error)) => {
                        crate::videos_error!("[videos] Opus decode error: {_error}");
                        return Err(Error::from_hresult(E_FAIL));
                    }
                    Err(_) => {
                        crate::videos_error!("[videos] panic in Opus decoder");
                        return Err(Error::from_hresult(E_FAIL));
                    }
                };
                let mut pcm16 = Vec::with_capacity(pcm.len() * 2);
                for sample in pcm {
                    let value = (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
                    pcm16.extend_from_slice(&value.to_le_bytes());
                }
                let output = state
                    .pins
                    .iter()
                    .find(|pin| pin.spec.id == "Output")
                    .ok_or_else(|| Error::from_hresult(E_FAIL))?;
                deliver_sample(output, &pcm16, input_time, false)?;
            }
            #[cfg(not(feature = "opus"))]
            return Err(Error::from_hresult(E_NOTIMPL));
        }
        FilterKind::VideoDecoder => {
            let subtype = *state.video_subtype.lock().unwrap();
            let mut frames: Vec<(usize, usize, Vec<u8>)> = Vec::new();
            #[cfg(feature = "vp9")]
            if subtype == Some(fourcc(b"VP90")) {
                let mut decoder = state.vp9.lock().unwrap();
                if decoder.is_none() {
                    let (width, height) = state.video_dimensions.lock().unwrap().unwrap_or((0, 0));
                    *decoder = Some(crate::vp9::Vp9Decoder::new_for_dimensions(width, height));
                }
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    decoder
                        .as_mut()
                        .unwrap()
                        .decode_packet_timed(bytes, input_time)
                }));
                match result {
                    Ok(Ok(decoded)) => {
                        frames.extend(decoded.into_iter().map(|f| (f.width, f.height, f.bgra)))
                    }
                    Ok(Err(error)) => {
                        crate::videos_error!("[videos] VP9 decode error: {error}");
                        return Err(Error::from_hresult(E_FAIL));
                    }
                    Err(_) => {
                        crate::videos_error!("[videos] panic in VP9 decoder");
                        return Err(Error::from_hresult(E_FAIL));
                    }
                }
            }
            #[cfg(feature = "av1")]
            if subtype == Some(fourcc(b"AV01")) {
                let mut decoder = state.av1.lock().unwrap();
                if decoder.is_none() {
                    *decoder = Some(crate::av1::Av1Decoder::new().map_err(|error| {
                        crate::videos_error!("[videos] failed to initialize AV1 decoder: {error}");
                        Error::from_hresult(E_FAIL)
                    })?);
                }
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    decoder.as_mut().unwrap().decode_packet(bytes)
                }));
                match result {
                    Ok(Ok(decoded)) => {
                        frames.extend(decoded.into_iter().map(|f| (f.width, f.height, f.bgra)))
                    }
                    Ok(Err(error)) => {
                        crate::videos_error!("[videos] AV1 decode error: {error}");
                        return Err(Error::from_hresult(E_FAIL));
                    }
                    Err(_) => {
                        crate::videos_error!("[videos] panic in AV1 decoder");
                        return Err(Error::from_hresult(E_FAIL));
                    }
                }
            }
            if frames.is_empty()
                && subtype.is_none_or(|id| id != fourcc(b"VP90") && id != fourcc(b"AV01"))
            {
                crate::videos_error!("[videos] unsupported negotiated video subtype: {subtype:?}");
                return Err(Error::from_hresult(E_NOTIMPL));
            }
            let output = state
                .pins
                .iter()
                .find(|pin| pin.spec.id == "Output")
                .ok_or_else(|| Error::from_hresult(E_FAIL))?;
            for (width, height, bgra) in frames {
                let _dimensions = (width, height);
                crate::videos_log!(
                    "[videos] decoded video frame {}: {}x{}, {} bytes",
                    output.delivered_samples.load(Ordering::Relaxed) + 1,
                    width,
                    height,
                    bgra.len()
                );
                let should_present = input_time.map(|(start, _)| start >= 0).unwrap_or(true);
                if should_present {
                    deliver_sample(output, &bgra, input_time, true)?;
                }
            }
        }
        FilterKind::WebmSplitter => {}
        FilterKind::DisabledAudio => {}
    }
    Ok(())
}

#[cfg(feature = "av1")]
fn flush_av1_decoder(state: &FilterState) -> windows::core::Result<()> {
    if *state.video_subtype.lock().unwrap() != Some(fourcc(b"AV01")) {
        return Ok(());
    }
    let mut decoder = state.av1.lock().unwrap();
    let Some(decoder) = decoder.as_mut() else {
        return Ok(());
    };
    let frames = decoder.flush().map_err(|error| {
        crate::videos_error!("[videos] AV1 flush error: {error}");
        Error::from_hresult(E_FAIL)
    })?;
    let output = state
        .pins
        .iter()
        .find(|pin| pin.spec.id == "Output")
        .ok_or_else(|| Error::from_hresult(E_FAIL))?;
    for frame in frames {
        deliver_sample(output, &frame.bgra, None, true)?;
    }
    Ok(())
}

fn upstream_seeking(state: &FilterState) -> windows::core::Result<IMediaSeeking> {
    let input = state
        .pins
        .iter()
        .find(|pin| pin.spec.direction == PINDIR_INPUT)
        .ok_or_else(|| Error::from_hresult(E_NOTIMPL))?;
    let peer = input
        .peer
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| Error::from_hresult(VFW_E_NOT_CONNECTED))?;
    peer.cast::<IMediaSeeking>()
}

fn seeking_get_capabilities(state: &FilterState) -> windows::core::Result<u32> {
    match state.kind {
        FilterKind::WebmSplitter => Ok(AM_SEEKING_CanSeekAbsolute.0 as u32
            | AM_SEEKING_CanSeekForwards.0 as u32
            | AM_SEEKING_CanSeekBackwards.0 as u32
            | AM_SEEKING_CanGetCurrentPos.0 as u32
            | AM_SEEKING_CanGetDuration.0 as u32
            | AM_SEEKING_CanGetStopPos.0 as u32),
        FilterKind::VideoDecoder | FilterKind::OpusDecoder => {
            let upstream = upstream_seeking(state)?;
            unsafe { upstream.GetCapabilities() }
        }
        FilterKind::DisabledAudio => Ok(0),
    }
}

fn seeking_check_capabilities(
    state: &FilterState,
    capabilities: *mut u32,
) -> windows::core::Result<()> {
    if capabilities.is_null() {
        return Err(Error::from_hresult(E_POINTER));
    }
    let supported = seeking_get_capabilities(state)?;
    let requested = unsafe { *capabilities };
    unsafe {
        *capabilities &= supported;
    }
    if requested & !supported == 0 {
        Ok(())
    } else {
        Err(Error::from_hresult(S_FALSE))
    }
}

fn seeking_get_duration(state: &FilterState) -> windows::core::Result<i64> {
    match state.kind {
        FilterKind::WebmSplitter => {
            #[cfg(feature = "webm")]
            {
                let (_, file) = ensure_webm_loaded(state)?;
                Ok(file.duration_ns / 100)
            }
            #[cfg(not(feature = "webm"))]
            {
                Err(Error::from_hresult(E_NOTIMPL))
            }
        }
        FilterKind::VideoDecoder | FilterKind::OpusDecoder => {
            let upstream = upstream_seeking(state)?;
            unsafe { upstream.GetDuration() }
        }
        FilterKind::DisabledAudio => Err(Error::from_hresult(E_NOTIMPL)),
    }
}

fn seeking_get_stop_position(state: &FilterState) -> windows::core::Result<i64> {
    match state.kind {
        FilterKind::WebmSplitter => {
            if let Some(stop) = *state.stop_position.lock().unwrap() {
                Ok(stop)
            } else {
                seeking_get_duration(state)
            }
        }
        FilterKind::VideoDecoder | FilterKind::OpusDecoder => {
            let upstream = upstream_seeking(state)?;
            unsafe { upstream.GetStopPosition() }
        }
        FilterKind::DisabledAudio => Err(Error::from_hresult(E_NOTIMPL)),
    }
}

fn seeking_get_current_position(state: &FilterState) -> windows::core::Result<i64> {
    match state.kind {
        FilterKind::WebmSplitter => Ok(*state.seek_position.lock().unwrap()),
        FilterKind::VideoDecoder | FilterKind::OpusDecoder => {
            let upstream = upstream_seeking(state)?;
            unsafe { upstream.GetCurrentPosition() }
        }
        FilterKind::DisabledAudio => Err(Error::from_hresult(E_NOTIMPL)),
    }
}

fn seeking_set_positions(
    state: &Arc<FilterState>,
    pin_id: Option<&'static str>,
    current: *mut i64,
    current_flags: u32,
    stop: *mut i64,
    stop_flags: u32,
) -> windows::core::Result<()> {
    match state.kind {
        FilterKind::VideoDecoder | FilterKind::OpusDecoder => {
            let upstream = upstream_seeking(state)?;
            return unsafe {
                upstream.SetPositions(
                    Some(current).filter(|p| !p.is_null()),
                    current_flags,
                    Some(stop).filter(|p| !p.is_null()),
                    stop_flags,
                )
            };
        }
        FilterKind::DisabledAudio => return Err(Error::from_hresult(E_NOTIMPL)),
        FilterKind::WebmSplitter => {}
    }

    let _seek_guard = state.seek_lock.lock().unwrap();
    let cur_mode = current_flags & AM_SEEKING_PositioningBitsMask.0 as u32;
    let stop_mode = stop_flags & AM_SEEKING_PositioningBitsMask.0 as u32;
    let duration = seeking_get_duration(state).unwrap_or(0);

    // When both Video and Audio output pins are connected, FilterGraph calls
    // SetPositions on each renderer. Let the primary (Video) pin drive the
    // splitter flush/restart so Audio's call does not re-flush Video mid-preroll.
    let video_connected = state
        .pins
        .iter()
        .any(|p| p.spec.id == "Video" && p.peer.lock().unwrap().is_some());
    let skip_restart = pin_id == Some("Audio") && video_connected;

    let new_current = match cur_mode {
        0 => None,
        1 => {
            if current.is_null() {
                return Err(Error::from_hresult(E_POINTER));
            }
            let pos = unsafe { *current };
            if pos < 0 {
                return Err(Error::from_hresult(E_INVALIDARG));
            }
            Some(if duration > 0 { pos.min(duration) } else { pos })
        }
        2 => {
            if current.is_null() {
                return Err(Error::from_hresult(E_POINTER));
            }
            let delta = unsafe { *current };
            let cur = *state.seek_position.lock().unwrap();
            let pos = cur.saturating_add(delta).max(0);
            Some(if duration > 0 { pos.min(duration) } else { pos })
        }
        _ => return Err(Error::from_hresult(E_INVALIDARG)),
    };

    let effective_current = new_current.unwrap_or_else(|| *state.seek_position.lock().unwrap());

    let new_stop = match stop_mode {
        0 => None,
        1 => {
            if stop.is_null() {
                return Err(Error::from_hresult(E_POINTER));
            }
            let pos = unsafe { *stop };
            if pos < 0 {
                return Err(Error::from_hresult(E_INVALIDARG));
            }
            Some(Some(pos))
        }
        2 => {
            if stop.is_null() {
                return Err(Error::from_hresult(E_POINTER));
            }
            let delta = unsafe { *stop };
            let base = state.stop_position.lock().unwrap().unwrap_or(duration);
            Some(Some(base.saturating_add(delta).max(0)))
        }
        3 => {
            if stop.is_null() {
                return Err(Error::from_hresult(E_POINTER));
            }
            let delta = unsafe { *stop };
            Some(Some(effective_current.saturating_add(delta).max(0)))
        }
        _ => return Err(Error::from_hresult(E_INVALIDARG)),
    };

    if !skip_restart {
        if let Some(s) = new_stop {
            *state.stop_position.lock().unwrap() = s;
        }
    }

    crate::videos_log!(
        "[videos] SetPositions pin={:?} cur_mode={} stop_mode={} target={:.3}s skip_restart={}",
        pin_id,
        cur_mode,
        stop_mode,
        effective_current as f64 / 10_000_000.0,
        skip_restart
    );

    if let Some(position) = new_current {
        if !skip_restart {
            *state.seek_position.lock().unwrap() = position;
            let filter_state = *state.state.lock().unwrap();
            let was_running = state.demux_started.load(Ordering::Acquire);
            if was_running {
                state.stop_requested.store(true, Ordering::Release);
                for pin in &state.pins {
                    if pin.spec.direction == PINDIR_OUTPUT {
                        if let Some(peer) = pin.peer.lock().unwrap().clone() {
                            unsafe {
                                let _ = peer.BeginFlush();
                            }
                        }
                    }
                }
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while state.demux_started.load(Ordering::Acquire)
                    && std::time::Instant::now() < deadline
                {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                if state.demux_started.load(Ordering::Acquire) {
                    return Err(Error::from_hresult(E_FAIL));
                }
                for pin in &state.pins {
                    if pin.spec.direction == PINDIR_OUTPUT {
                        if let Some(peer) = pin.peer.lock().unwrap().clone() {
                            unsafe {
                                let _ = peer.EndFlush();
                            }
                        }
                    }
                }
                if filter_state != State_Stopped {
                    start_webm_demux(state.clone());
                }
            } else if filter_state != State_Stopped {
                for pin in &state.pins {
                    if pin.spec.direction == PINDIR_OUTPUT {
                        if let Some(peer) = pin.peer.lock().unwrap().clone() {
                            unsafe {
                                let _ = peer.BeginFlush();
                                let _ = peer.EndFlush();
                            }
                        }
                    }
                }
                start_webm_demux(state.clone());
            }
        }
    }

    if current_flags & AM_SEEKING_ReturnTime.0 as u32 != 0 && !current.is_null() {
        unsafe {
            *current = effective_current;
        }
    }
    if stop_flags & AM_SEEKING_ReturnTime.0 as u32 != 0 && !stop.is_null() {
        unsafe {
            *stop = state.stop_position.lock().unwrap().unwrap_or(duration);
        }
    }
    Ok(())
}

#[implement(IBaseFilter, IMediaFilter, IMediaSeeking)]
struct FilterCom {
    state: Arc<FilterState>,
}

impl IMediaSeeking_Impl for FilterCom_Impl {
    fn GetCapabilities(&self) -> windows::core::Result<u32> {
        seeking_get_capabilities(&self.state)
    }
    fn CheckCapabilities(&self, capabilities: *mut u32) -> windows::core::Result<()> {
        seeking_check_capabilities(&self.state, capabilities)
    }
    fn IsFormatSupported(&self, format: *const GUID) -> windows::core::Result<()> {
        if !format.is_null() && unsafe { *format == TIME_FORMAT_MEDIA_TIME } {
            Ok(())
        } else {
            Err(Error::from_hresult(E_NOTIMPL))
        }
    }
    fn QueryPreferredFormat(&self) -> windows::core::Result<GUID> {
        Ok(TIME_FORMAT_MEDIA_TIME)
    }
    fn GetTimeFormat(&self) -> windows::core::Result<GUID> {
        Ok(TIME_FORMAT_MEDIA_TIME)
    }
    fn IsUsingTimeFormat(&self, format: *const GUID) -> windows::core::Result<()> {
        self.IsFormatSupported(format)
    }
    fn SetTimeFormat(&self, format: *const GUID) -> windows::core::Result<()> {
        self.IsFormatSupported(format)
    }
    fn GetDuration(&self) -> windows::core::Result<i64> {
        seeking_get_duration(&self.state)
    }
    fn GetStopPosition(&self) -> windows::core::Result<i64> {
        seeking_get_stop_position(&self.state)
    }
    fn GetCurrentPosition(&self) -> windows::core::Result<i64> {
        seeking_get_current_position(&self.state)
    }
    fn ConvertTimeFormat(
        &self,
        target: *mut i64,
        target_format: *const GUID,
        source: i64,
        source_format: *const GUID,
    ) -> windows::core::Result<()> {
        if target.is_null() {
            return Err(Error::from_hresult(E_POINTER));
        }
        for format in [target_format, source_format] {
            if !format.is_null() && unsafe { *format != TIME_FORMAT_MEDIA_TIME } {
                return Err(Error::from_hresult(E_NOTIMPL));
            }
        }
        unsafe {
            *target = source;
        }
        Ok(())
    }
    fn SetPositions(
        &self,
        current: *mut i64,
        current_flags: u32,
        stop: *mut i64,
        stop_flags: u32,
    ) -> windows::core::Result<()> {
        seeking_set_positions(&self.state, None, current, current_flags, stop, stop_flags)
    }
    fn GetPositions(&self, current: *mut i64, stop: *mut i64) -> windows::core::Result<()> {
        if !current.is_null() {
            unsafe {
                *current = seeking_get_current_position(&self.state)?;
            }
        }
        if !stop.is_null() {
            unsafe {
                *stop = seeking_get_stop_position(&self.state).unwrap_or(0);
            }
        }
        if current.is_null() && stop.is_null() {
            Err(Error::from_hresult(E_POINTER))
        } else {
            Ok(())
        }
    }
    fn GetAvailable(&self, earliest: *mut i64, latest: *mut i64) -> windows::core::Result<()> {
        if earliest.is_null() || latest.is_null() {
            return Err(Error::from_hresult(E_POINTER));
        }
        unsafe {
            *earliest = 0;
            *latest = seeking_get_duration(&self.state)?;
        }
        Ok(())
    }
    fn SetRate(&self, rate: f64) -> windows::core::Result<()> {
        if rate == 1.0 {
            Ok(())
        } else {
            Err(Error::from_hresult(E_NOTIMPL))
        }
    }
    fn GetRate(&self) -> windows::core::Result<f64> {
        Ok(1.0)
    }
    fn GetPreroll(&self) -> windows::core::Result<i64> {
        Ok(0)
    }
}

impl IPersist_Impl for FilterCom_Impl {
    fn GetClassID(&self) -> windows::core::Result<GUID> {
        crate::videos_log!("[videos] {} GetClassID", self.state.name);
        Ok(self.state.class_id)
    }
}

impl IMediaFilter_Impl for FilterCom_Impl {
    fn Stop(&self) -> windows::core::Result<()> {
        crate::videos_log!("[videos] {:?} Stop", self.state.kind);
        self.state.stop_requested.store(true, Ordering::Release);
        *self.state.state.lock().unwrap() = State_Stopped;
        Ok(())
    }
    fn Pause(&self) -> windows::core::Result<()> {
        crate::videos_log!("[videos] {:?} Pause", self.state.kind);
        *self.state.state.lock().unwrap() = State_Paused;
        // DirectShow waits for a preroll sample while transitioning the graph
        // from Stopped to Paused. A pull source must therefore start producing
        // before Run, otherwise IMediaControl::Run remains pending forever.
        if matches!(self.state.kind, FilterKind::WebmSplitter)
            && self.state.pull_source.load(Ordering::Acquire)
        {
            crate::videos_log!("[videos] starting pull-source WebM demux from Pause");
            start_webm_demux(self.state.clone());
        }
        Ok(())
    }
    fn Run(&self, _tstart: i64) -> windows::core::Result<()> {
        crate::videos_log!("[videos] {:?} Run at {_tstart}", self.state.kind);
        *self.state.state.lock().unwrap() = State_Running;
        if matches!(self.state.kind, FilterKind::WebmSplitter)
            && self.state.pull_source.load(Ordering::Acquire)
        {
            crate::videos_log!("[videos] starting pull-source WebM demux from Run");
            start_webm_demux(self.state.clone());
        }
        Ok(())
    }
    fn GetState(&self, _timeout: u32) -> windows::core::Result<FILTER_STATE> {
        Ok(*self.state.state.lock().unwrap())
    }
    fn SetSyncSource(&self, _clock: Ref<IReferenceClock>) -> windows::core::Result<()> {
        Ok(())
    }
    fn GetSyncSource(&self) -> windows::core::Result<IReferenceClock> {
        Err(Error::from_hresult(VFW_E_NOT_CONNECTED))
    }
}

impl IBaseFilter_Impl for FilterCom_Impl {
    fn EnumPins(&self) -> windows::core::Result<IEnumPins> {
        crate::videos_log!("[videos] {} EnumPins", self.state.name);
        let pins = stable_pin_interfaces(self);
        let enumerator = ComObject::new(PinEnumerator {
            pins,
            index: Mutex::new(0),
        });
        Ok(enumerator.into_interface())
    }

    fn FindPin(&self, id: &PCWSTR) -> windows::core::Result<IPin> {
        let id = unsafe { id.to_string() }.map_err(|_| Error::from_hresult(E_INVALIDARG))?;
        let Some(index) = self.state.pins.iter().position(|pin| pin.spec.id == id) else {
            return Err(Error::from_hresult(VFW_E_NOT_FOUND));
        };
        crate::videos_log!("[videos] {} FindPin({})", self.state.name, id);
        stable_pin_interfaces(self)
            .get(index)
            .cloned()
            .ok_or_else(|| Error::from_hresult(E_FAIL))
    }

    fn QueryFilterInfo(&self, info: *mut FILTER_INFO) -> windows::core::Result<()> {
        crate::videos_log!("[videos] {} QueryFilterInfo", self.state.name);
        if info.is_null() {
            return Err(Error::from_hresult(E_POINTER));
        }
        unsafe {
            let target = &mut *info;
            target.achName = [0; 128];
            for (dst, src) in target
                .achName
                .iter_mut()
                .zip(self.state.name.encode_utf16())
            {
                *dst = src;
            }
            target.pGraph = ManuallyDrop::new(self.state.graph.lock().unwrap().clone());
        }
        Ok(())
    }

    fn JoinFilterGraph(
        &self,
        graph: Ref<IFilterGraph>,
        _name: &PCWSTR,
    ) -> windows::core::Result<()> {
        crate::videos_log!("[videos] {} JoinFilterGraph", self.state.name);
        *self.state.graph.lock().unwrap() = graph.as_ref().cloned();
        Ok(())
    }

    fn QueryVendorInfo(&self) -> windows::core::Result<PWSTR> {
        Err(Error::from_hresult(E_NOTIMPL))
    }
}

fn stable_pin_interfaces(filter: &FilterCom_Impl) -> Vec<IPin> {
    let mut pins = filter.state.pin_interfaces.lock().unwrap();
    if pins.is_empty() {
        // Pin objects keep only this non-owning pointer to their parent. Their
        // weak FilterState relationship makes it valid while calls are active
        // and avoids a Filter -> Pin -> Filter COM reference cycle.
        let owner = filter.to_object().to_interface::<IBaseFilter>();
        let owner_ptr = owner.as_raw();
        drop(owner);
        for state in &filter.state.pins {
            let pin: IPin = ComObject::new(PinCom {
                owner: owner_ptr,
                state: state.clone(),
            })
            .into_interface();
            unsafe { install_connected_to_thunk(&pin) };
            pins.push(pin);
        }
    }
    pins.clone()
}

static PIN_VTABLE_WITH_CONNECTED_TO: OnceLock<usize> = OnceLock::new();

unsafe fn install_connected_to_thunk(pin: &IPin) {
    let interface = pin.as_raw();
    let original = unsafe { *(interface.cast::<*const IPin_Vtbl>()) };
    let replacement = *PIN_VTABLE_WITH_CONNECTED_TO.get_or_init(|| unsafe {
        let mut vtable = original.read();
        vtable.ConnectedTo = pin_connected_to;
        Box::into_raw(Box::new(vtable)) as usize
    }) as *const IPin_Vtbl;
    unsafe { interface.cast::<*const IPin_Vtbl>().write(replacement) };
}

unsafe extern "system" fn pin_connected_to(this: *mut c_void, output: *mut *mut c_void) -> HRESULT {
    crate::videos_log!("[videos] native ConnectedTo thunk this={this:p}");
    if output.is_null() {
        return E_POINTER;
    }
    unsafe { output.write(ptr::null_mut()) };

    let borrowed = ManuallyDrop::new(unsafe { IPin::from_raw(this) });
    let object = match ComObject::<PinCom>::cast_from(&*borrowed) {
        Ok(object) => object,
        Err(error) => return error.code(),
    };
    let peer = object.state.peer.lock().unwrap().clone();
    match peer {
        Some(peer) => {
            unsafe { output.write(peer.into_raw()) };
            crate::videos_log!("[videos] native ConnectedTo returned connected peer");
            S_OK
        }
        None => {
            crate::videos_log!(
                "[videos] native ConnectedTo wrote null; returning VFW_E_NOT_CONNECTED"
            );
            VFW_E_NOT_CONNECTED
        }
    }
}

#[implement(IEnumPins)]
struct PinEnumerator {
    pins: Vec<IPin>,
    index: Mutex<usize>,
}

impl IEnumPins_Impl for PinEnumerator_Impl {
    fn Next(&self, count: u32, out: *mut Option<IPin>, fetched: *mut u32) -> HRESULT {
        crate::videos_log!(
            "[videos] IEnumPins::Next count={count}, out={out:p}, fetched={fetched:p}"
        );
        if out.is_null() || (count != 1 && fetched.is_null()) {
            crate::videos_log!("[videos] IEnumPins::Next invalid output pointers");
            return E_POINTER;
        }
        // Clear the full caller-provided output range. COM clients should use
        // `fetched`, but leaving unused slots uninitialized can crash clients
        // that inspect or release the whole requested array.
        for slot in 0..count as usize {
            unsafe {
                out.add(slot).write(None);
            }
        }
        let mut index = self.index.lock().unwrap();
        let mut copied = 0u32;
        while copied < count && *index < self.pins.len() {
            crate::videos_log!("[videos] IEnumPins::Next returning pin at slot {}", copied);
            unsafe {
                out.add(copied as usize)
                    .write(Some(self.pins[*index].clone()));
            }
            crate::videos_log!("[videos] IEnumPins::Next pin written");
            *index += 1;
            copied += 1;
        }
        if !fetched.is_null() {
            unsafe {
                fetched.write(copied);
            }
        }
        let result = if copied == count { S_OK } else { S_FALSE };
        crate::videos_log!(
            "[videos] IEnumPins::Next returning {:?}, fetched={copied}",
            result
        );
        result
    }
    fn Skip(&self, count: u32) -> windows::core::Result<()> {
        let mut index = self.index.lock().unwrap();
        *index = (*index + count as usize).min(self.pins.len());
        if *index == self.pins.len() {
            Err(Error::from_hresult(S_FALSE))
        } else {
            Ok(())
        }
    }
    fn Reset(&self) -> windows::core::Result<()> {
        *self.index.lock().unwrap() = 0;
        Ok(())
    }
    fn Clone(&self) -> windows::core::Result<IEnumPins> {
        let enumerator = ComObject::new(PinEnumerator {
            pins: self.pins.clone(),
            index: Mutex::new(*self.index.lock().unwrap()),
        });
        Ok(enumerator.into_interface())
    }
}

#[implement(IPin, IMemInputPin, IMediaSeeking)]
struct PinCom {
    owner: *mut c_void,
    state: Arc<PinState>,
}

impl IPin_Impl for PinCom_Impl {
    fn Connect(
        &self,
        receive: Ref<IPin>,
        media_type: *const AM_MEDIA_TYPE,
    ) -> windows::core::Result<()> {
        crate::videos_log!("[videos] Connect output pin {}", self.state.spec.id);
        if self.state.spec.direction != PINDIR_OUTPUT {
            return Err(Error::from_hresult(VFW_E_INVALID_DIRECTION));
        }
        let receive = receive.ok()?.clone();
        if media_type.is_null() {
            let available_types = resolved_media_types(&self.state);
            let spec = available_types
                .first()
                .ok_or_else(|| Error::from_hresult(VFW_E_NO_ACCEPTABLE_TYPES))?;
            let mut mt = make_media_type(*spec)?;
            let result =
                unsafe { receive.ReceiveConnection(&self.to_object().to_interface::<IPin>(), &mt) };
            free_media_type_format(&mut mt);
            result?;
            *self.state.connection_type.lock().unwrap() = Some(*spec);
        } else {
            unsafe {
                receive
                    .ReceiveConnection(&self.to_object().to_interface::<IPin>(), &*media_type)?;
            }
            *self.state.connection_type.lock().unwrap() = Some(MediaSpec {
                major: unsafe { (*media_type).majortype },
                subtype: unsafe { (*media_type).subtype },
                format: media_format_from_type(unsafe { &*media_type }).unwrap_or(FormatKind::None),
            });
        }
        connect_allocator(&self.state, &receive)?;
        *self.state.peer.lock().unwrap() = Some(receive);
        Ok(())
    }

    fn ReceiveConnection(
        &self,
        connector: Ref<IPin>,
        media_type: *const AM_MEDIA_TYPE,
    ) -> windows::core::Result<()> {
        crate::videos_log!("[videos] ReceiveConnection on pin {}", self.state.spec.id);
        if self.state.spec.direction != PINDIR_INPUT {
            return Err(Error::from_hresult(VFW_E_INVALID_DIRECTION));
        }
        if media_type.is_null() {
            return Err(Error::from_hresult(E_POINTER));
        }
        let mt = unsafe { &*media_type };
        crate::videos_log!(
            "[videos] ReceiveConnection media type {}: mt={:p}, major={:?}, subtype={:?}, format={:?}, cbFormat={}, pbFormat={:p}",
            self.state.spec.id,
            media_type,
            mt.majortype,
            mt.subtype,
            mt.formattype,
            mt.cbFormat,
            mt.pbFormat
        );
        if self.QueryAccept(media_type) != S_OK {
            return Err(Error::from_hresult(VFW_E_TYPE_NOT_ACCEPTED));
        }
        let connector = connector.ok()?.clone();
        if matches!(
            self.state.owner.upgrade().map(|owner| owner.kind),
            Some(FilterKind::WebmSplitter)
        ) && self.state.spec.id == "Input"
        {
            // krkrz's CIStreamReader is an asynchronous pull source. Querying
            // IAsyncReader is required for its output pin to finish connecting.
            let reader: IAsyncReader = connector.cast()?;
            #[cfg(feature = "webm")]
            {
                if let Some(owner) = self.state.owner.upgrade() {
                    owner.pull_source.store(true, Ordering::Release);
                }
                let (mut total, mut available) = (0i64, 0i64);
                unsafe {
                    reader.Length(&mut total, &mut available)?;
                }
                if total <= 0 {
                    crate::videos_log!("[videos] invalid async source length: {total}");
                    return Err(Error::from_hresult(E_INVALIDARG));
                }
                let source: SharedWebmSource = Arc::new(AsyncReaderSource {
                    reader: Mutex::new(reader),
                    len: total as u64,
                });
                crate::videos_log!("[videos] indexing {total} bytes directly through IAsyncReader");
                let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    crate::webm::WebmFile::parse(&*source)
                }));
                let file = match parsed {
                    Ok(Ok(file)) => file,
                    Ok(Err(_error)) => {
                        crate::videos_error!("[videos] WebM header parse error: {_error:?}");
                        return Err(Error::from_hresult(E_FAIL));
                    }
                    Err(_) => {
                        crate::videos_error!("[videos] panic while reading WebM header");
                        return Err(Error::from_hresult(E_FAIL));
                    }
                };
                if let Some(track) = file
                    .tracks
                    .iter()
                    .find(|track| supported_video_codec(&track.codec_id))
                {
                    let (Some(width), Some(height)) = (track.width, track.height) else {
                        crate::videos_error!("[videos] video track has no pixel dimensions");
                        return Err(Error::from_hresult(E_INVALIDARG));
                    };
                    let (width, height) = (
                        u32::try_from(width).map_err(|_| Error::from_hresult(E_INVALIDARG))?,
                        u32::try_from(height).map_err(|_| Error::from_hresult(E_INVALIDARG))?,
                    );
                    if width == 0 || height == 0 || width > 16_384 || height > 16_384 {
                        return Err(Error::from_hresult(E_INVALIDARG));
                    }
                    let owner = self
                        .state
                        .owner
                        .upgrade()
                        .ok_or_else(|| Error::from_hresult(E_FAIL))?;
                    *owner.video_dimensions.lock().unwrap() = Some((width, height));
                    let subtype = subtype_for_codec(&track.codec_id)
                        .ok_or_else(|| Error::from_hresult(E_NOTIMPL))?;
                    *owner.video_subtype.lock().unwrap() = Some(subtype);
                    crate::videos_info!(
                        "[videos] WebM {} dimensions: {width}x{height}",
                        track.codec_id
                    );
                }
                let owner = self
                    .state
                    .owner
                    .upgrade()
                    .ok_or_else(|| Error::from_hresult(E_FAIL))?;
                *owner.webm_source.lock().unwrap() = Some(source);
                *owner.webm_index.lock().unwrap() = Some(Arc::new(file));
                let _ = available;
            }
            #[cfg(not(feature = "webm"))]
            {
                let _ = reader;
                return Err(Error::from_hresult(E_NOTIMPL));
            }
        }
        *self.state.peer.lock().unwrap() = Some(connector);
        *self.state.connection_type.lock().unwrap() = Some(MediaSpec {
            major: mt.majortype,
            subtype: mt.subtype,
            format: media_format_from_type(mt).unwrap_or(FormatKind::None),
        });
        if self.state.spec.id == "Input"
            && matches!(
                self.state.owner.upgrade().map(|owner| owner.kind),
                Some(FilterKind::VideoDecoder)
            )
        {
            if let Some(FormatKind::CompressedVideo { width, height }) = media_format_from_type(mt)
            {
                let owner = self
                    .state
                    .owner
                    .upgrade()
                    .ok_or_else(|| Error::from_hresult(E_FAIL))?;
                *owner.video_dimensions.lock().unwrap() = Some((width, height));
                *owner.video_subtype.lock().unwrap() = Some(mt.subtype);
                crate::videos_info!(
                    "[videos] video decoder negotiated {:?} at {width}x{height}",
                    mt.subtype
                );
            } else {
                crate::videos_error!("[videos] VP9 media type format block was not recognized");
            }
        }
        Ok(())
    }

    fn Disconnect(&self) -> windows::core::Result<()> {
        *self.state.peer.lock().unwrap() = None;
        *self.state.connection_type.lock().unwrap() = None;
        Ok(())
    }
    fn ConnectedTo(&self) -> windows::core::Result<IPin> {
        crate::videos_log!("[videos] ConnectedTo {}", self.state.spec.id);
        let peer = self.state.peer.lock().unwrap().clone();
        crate::videos_log!(
            "[videos] ConnectedTo {} lock acquired; connected={}",
            self.state.spec.id,
            peer.is_some()
        );
        match peer {
            Some(peer) => Ok(peer),
            None => {
                crate::videos_log!(
                    "[videos] ConnectedTo {} returning VFW_E_NOT_CONNECTED",
                    self.state.spec.id
                );
                Err(Error::from_hresult(VFW_E_NOT_CONNECTED))
            }
        }
    }
    fn ConnectionMediaType(&self, out: *mut AM_MEDIA_TYPE) -> windows::core::Result<()> {
        if out.is_null() {
            return Err(Error::from_hresult(E_POINTER));
        }
        let spec = self
            .state
            .connection_type
            .lock()
            .unwrap()
            .ok_or_else(|| Error::from_hresult(VFW_E_NOT_CONNECTED))?;
        unsafe {
            out.write(make_media_type(spec)?);
        }
        Ok(())
    }
    fn QueryPinInfo(&self, info: *mut PIN_INFO) -> windows::core::Result<()> {
        crate::videos_log!("[videos] QueryPinInfo {}", self.state.spec.id);
        if info.is_null() {
            return Err(Error::from_hresult(E_POINTER));
        }
        if self.state.owner.upgrade().is_none() {
            return Err(Error::from_hresult(E_FAIL));
        }
        let mut value = PIN_INFO::default();
        let borrowed_owner = ManuallyDrop::new(unsafe { IBaseFilter::from_raw(self.owner) });
        value.pFilter = ManuallyDrop::new(Some((*borrowed_owner).clone()));
        value.dir = self.state.spec.direction;
        for (dst, src) in value
            .achName
            .iter_mut()
            .zip(self.state.spec.name.encode_utf16())
        {
            *dst = src;
        }
        unsafe {
            info.write(value);
        }
        Ok(())
    }
    fn QueryDirection(&self) -> windows::core::Result<PIN_DIRECTION> {
        crate::videos_log!("[videos] QueryDirection {}", self.state.spec.id);
        Ok(self.state.spec.direction)
    }
    fn QueryId(&self) -> windows::core::Result<PWSTR> {
        let wide: Vec<u16> = self.state.spec.id.encode_utf16().chain(Some(0)).collect();
        let size = wide.len() * std::mem::size_of::<u16>();
        let ptr = unsafe { CoTaskMemAlloc(size).cast::<u16>() };
        if ptr.is_null() {
            return Err(Error::from_hresult(E_OUTOFMEMORY));
        }
        unsafe {
            ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        }
        Ok(PWSTR(ptr))
    }
    fn QueryAccept(&self, mt: *const AM_MEDIA_TYPE) -> HRESULT {
        crate::videos_log!("[videos] QueryAccept {}", self.state.spec.id);
        if mt.is_null() {
            return E_POINTER;
        }
        let mt = unsafe { &*mt };
        if self.state.spec.media.iter().any(|candidate| {
            candidate.major == mt.majortype
                && (candidate.subtype == GUID::zeroed() || candidate.subtype == mt.subtype)
        }) {
            S_OK
        } else {
            crate::videos_log!(
                "[videos] rejected media type on pin {}: {:?}/{:?}",
                self.state.spec.id,
                mt.majortype,
                mt.subtype
            );
            VFW_E_TYPE_NOT_ACCEPTED
        }
    }
    fn EnumMediaTypes(&self) -> windows::core::Result<IEnumMediaTypes> {
        crate::videos_log!("[videos] EnumMediaTypes {}", self.state.spec.id);
        let enum_types = ComObject::new(MediaTypeEnumerator {
            types: resolved_media_types(&self.state),
            index: Mutex::new(0),
        });
        Ok(enum_types.into_interface())
    }
    fn QueryInternalConnections(
        &self,
        _pins: windows::core::OutRef<IPin>,
        _count: *mut u32,
    ) -> windows::core::Result<()> {
        Err(Error::from_hresult(E_NOTIMPL))
    }
    fn EndOfStream(&self) -> windows::core::Result<()> {
        crate::videos_log!("[videos] EndOfStream on pin {}", self.state.spec.id);
        let Some(owner) = self.state.owner.upgrade() else {
            return Ok(());
        };
        match owner.kind {
            FilterKind::WebmSplitter if self.state.spec.direction == PINDIR_INPUT => {
                start_webm_demux(owner)
            }
            FilterKind::VideoDecoder | FilterKind::OpusDecoder
                if self.state.spec.direction == PINDIR_INPUT =>
            {
                #[cfg(feature = "av1")]
                if matches!(owner.kind, FilterKind::VideoDecoder) {
                    flush_av1_decoder(&owner)?;
                }
                send_eos(&owner)
            }
            _ => {}
        }
        Ok(())
    }
    fn BeginFlush(&self) -> windows::core::Result<()> {
        if let Some(owner) = self.state.owner.upgrade() {
            if !(matches!(owner.kind, FilterKind::WebmSplitter) && self.state.spec.id == "Input") {
                self.state.received.lock().unwrap().clear();
            }
            if self.state.spec.id == "Input" {
                #[cfg(feature = "vp9")]
                if matches!(owner.kind, FilterKind::VideoDecoder) {
                    *owner.vp9.lock().unwrap() = None;
                }
                #[cfg(feature = "av1")]
                if matches!(owner.kind, FilterKind::VideoDecoder) {
                    *owner.av1.lock().unwrap() = None;
                }
                #[cfg(feature = "opus")]
                if matches!(owner.kind, FilterKind::OpusDecoder) {
                    *owner.opus.lock().unwrap() = None;
                }
                for pin in &owner.pins {
                    if pin.spec.direction == PINDIR_OUTPUT {
                        if let Some(peer) = pin.peer.lock().unwrap().clone() {
                            unsafe {
                                let _ = peer.BeginFlush();
                            }
                        }
                    }
                }
            }
        } else {
            self.state.received.lock().unwrap().clear();
        }
        Ok(())
    }
    fn EndFlush(&self) -> windows::core::Result<()> {
        if self.state.spec.direction == PINDIR_INPUT {
            if let Some(owner) = self.state.owner.upgrade() {
                for pin in &owner.pins {
                    if pin.spec.direction == PINDIR_OUTPUT {
                        if let Some(peer) = pin.peer.lock().unwrap().clone() {
                            unsafe {
                                let _ = peer.EndFlush();
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
    fn NewSegment(&self, start: i64, stop: i64, rate: f64) -> windows::core::Result<()> {
        if self.state.spec.direction == PINDIR_INPUT {
            if let Some(owner) = self.state.owner.upgrade() {
                *owner.seek_position.lock().unwrap() = start;
                for pin in &owner.pins {
                    if pin.spec.direction == PINDIR_OUTPUT {
                        if let Some(peer) = pin.peer.lock().unwrap().clone() {
                            unsafe {
                                let _ = peer.NewSegment(start, stop, rate);
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl IMediaSeeking_Impl for PinCom_Impl {
    fn GetCapabilities(&self) -> windows::core::Result<u32> {
        if self.state.spec.direction != PINDIR_OUTPUT {
            return Ok(0);
        }
        let owner = self
            .state
            .owner
            .upgrade()
            .ok_or_else(|| Error::from_hresult(E_FAIL))?;
        seeking_get_capabilities(&owner)
    }
    fn CheckCapabilities(&self, capabilities: *mut u32) -> windows::core::Result<()> {
        if self.state.spec.direction != PINDIR_OUTPUT {
            return Err(Error::from_hresult(E_NOTIMPL));
        }
        let owner = self
            .state
            .owner
            .upgrade()
            .ok_or_else(|| Error::from_hresult(E_FAIL))?;
        seeking_check_capabilities(&owner, capabilities)
    }
    fn IsFormatSupported(&self, format: *const GUID) -> windows::core::Result<()> {
        if !format.is_null() && unsafe { *format == TIME_FORMAT_MEDIA_TIME } {
            Ok(())
        } else {
            Err(Error::from_hresult(E_NOTIMPL))
        }
    }
    fn QueryPreferredFormat(&self) -> windows::core::Result<GUID> {
        Ok(TIME_FORMAT_MEDIA_TIME)
    }
    fn GetTimeFormat(&self) -> windows::core::Result<GUID> {
        Ok(TIME_FORMAT_MEDIA_TIME)
    }
    fn IsUsingTimeFormat(&self, format: *const GUID) -> windows::core::Result<()> {
        self.IsFormatSupported(format)
    }
    fn SetTimeFormat(&self, format: *const GUID) -> windows::core::Result<()> {
        self.IsFormatSupported(format)
    }
    fn GetDuration(&self) -> windows::core::Result<i64> {
        if self.state.spec.direction != PINDIR_OUTPUT {
            return Err(Error::from_hresult(E_NOTIMPL));
        }
        let owner = self
            .state
            .owner
            .upgrade()
            .ok_or_else(|| Error::from_hresult(E_FAIL))?;
        seeking_get_duration(&owner)
    }
    fn GetStopPosition(&self) -> windows::core::Result<i64> {
        if self.state.spec.direction != PINDIR_OUTPUT {
            return Err(Error::from_hresult(E_NOTIMPL));
        }
        let owner = self
            .state
            .owner
            .upgrade()
            .ok_or_else(|| Error::from_hresult(E_FAIL))?;
        seeking_get_stop_position(&owner)
    }
    fn GetCurrentPosition(&self) -> windows::core::Result<i64> {
        if self.state.spec.direction != PINDIR_OUTPUT {
            return Err(Error::from_hresult(E_NOTIMPL));
        }
        let owner = self
            .state
            .owner
            .upgrade()
            .ok_or_else(|| Error::from_hresult(E_FAIL))?;
        seeking_get_current_position(&owner)
    }
    fn ConvertTimeFormat(
        &self,
        target: *mut i64,
        target_format: *const GUID,
        source: i64,
        source_format: *const GUID,
    ) -> windows::core::Result<()> {
        if target.is_null() {
            return Err(Error::from_hresult(E_POINTER));
        }
        for format in [target_format, source_format] {
            if !format.is_null() && unsafe { *format != TIME_FORMAT_MEDIA_TIME } {
                return Err(Error::from_hresult(E_NOTIMPL));
            }
        }
        unsafe {
            *target = source;
        }
        Ok(())
    }
    fn SetPositions(
        &self,
        current: *mut i64,
        current_flags: u32,
        stop: *mut i64,
        stop_flags: u32,
    ) -> windows::core::Result<()> {
        if self.state.spec.direction != PINDIR_OUTPUT {
            return Err(Error::from_hresult(E_NOTIMPL));
        }
        let owner = self
            .state
            .owner
            .upgrade()
            .ok_or_else(|| Error::from_hresult(E_FAIL))?;
        seeking_set_positions(
            &owner,
            Some(self.state.spec.id),
            current,
            current_flags,
            stop,
            stop_flags,
        )
    }
    fn GetPositions(&self, current: *mut i64, stop: *mut i64) -> windows::core::Result<()> {
        if self.state.spec.direction != PINDIR_OUTPUT {
            return Err(Error::from_hresult(E_NOTIMPL));
        }
        let owner = self
            .state
            .owner
            .upgrade()
            .ok_or_else(|| Error::from_hresult(E_FAIL))?;
        if !current.is_null() {
            unsafe {
                *current = seeking_get_current_position(&owner)?;
            }
        }
        if !stop.is_null() {
            unsafe {
                *stop = seeking_get_stop_position(&owner).unwrap_or(0);
            }
        }
        if current.is_null() && stop.is_null() {
            Err(Error::from_hresult(E_POINTER))
        } else {
            Ok(())
        }
    }
    fn GetAvailable(&self, earliest: *mut i64, latest: *mut i64) -> windows::core::Result<()> {
        if self.state.spec.direction != PINDIR_OUTPUT {
            return Err(Error::from_hresult(E_NOTIMPL));
        }
        if earliest.is_null() || latest.is_null() {
            return Err(Error::from_hresult(E_POINTER));
        }
        let owner = self
            .state
            .owner
            .upgrade()
            .ok_or_else(|| Error::from_hresult(E_FAIL))?;
        unsafe {
            *earliest = 0;
            *latest = seeking_get_duration(&owner)?;
        }
        Ok(())
    }
    fn SetRate(&self, rate: f64) -> windows::core::Result<()> {
        if rate == 1.0 {
            Ok(())
        } else {
            Err(Error::from_hresult(E_NOTIMPL))
        }
    }
    fn GetRate(&self) -> windows::core::Result<f64> {
        Ok(1.0)
    }
    fn GetPreroll(&self) -> windows::core::Result<i64> {
        Ok(0)
    }
}

impl IMemInputPin_Impl for PinCom_Impl {
    fn GetAllocator(&self) -> windows::core::Result<IMemAllocator> {
        input_allocator(&self.state)
    }
    fn NotifyAllocator(
        &self,
        allocator: Ref<IMemAllocator>,
        _read_only: BOOL,
    ) -> windows::core::Result<()> {
        *self.state.allocator.lock().unwrap() = allocator.as_ref().cloned();
        Ok(())
    }
    fn GetAllocatorRequirements(&self) -> windows::core::Result<ALLOCATOR_PROPERTIES> {
        Ok(ALLOCATOR_PROPERTIES::default())
    }
    fn Receive(&self, sample: Ref<IMediaSample>) -> windows::core::Result<()> {
        if self.state.spec.direction != PINDIR_INPUT {
            return Err(Error::from_hresult(VFW_E_INVALID_DIRECTION));
        }
        let sample = sample.ok()?;
        let data = unsafe { sample.GetPointer()? };
        let len = unsafe { sample.GetActualDataLength() };
        let number = self.state.received_samples.fetch_add(1, Ordering::Relaxed) + 1;
        if number == 1 || number % 300 == 0 {
            crate::videos_log!(
                "[videos] received {} sample {} ({} bytes)",
                self.state.spec.id,
                number,
                len
            );
        }
        if len < 0 || (len != 0 && data.is_null()) {
            return Err(Error::from_hresult(E_FAIL));
        }
        if len != 0 {
            let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), len as usize) };
            let owner = self
                .state
                .owner
                .upgrade()
                .ok_or_else(|| Error::from_hresult(E_FAIL))?;
            match owner.kind {
                FilterKind::WebmSplitter => {
                    self.state.received.lock().unwrap().extend_from_slice(bytes)
                }
                FilterKind::VideoDecoder | FilterKind::OpusDecoder => {
                    let mut start = 0i64;
                    let mut stop = 0i64;
                    let time = unsafe { sample.GetTime(&mut start, &mut stop) }
                        .ok()
                        .map(|_| (start, stop));
                    process_codec_input(&owner, bytes, time)?;
                }
                FilterKind::DisabledAudio => return Err(Error::from_hresult(E_NOTIMPL)),
            }
        }
        Ok(())
    }
    fn ReceiveMultiple(
        &self,
        samples: *const Option<IMediaSample>,
        count: i32,
    ) -> windows::core::Result<i32> {
        if samples.is_null() || count < 0 {
            return Err(Error::from_hresult(E_INVALIDARG));
        }
        for i in 0..count as usize {
            let sample = unsafe { (*samples.add(i)).as_ref() }
                .ok_or_else(|| Error::from_hresult(E_POINTER))?;
            self.Receive(Ref::from(sample))?;
        }
        Ok(count)
    }
    fn ReceiveCanBlock(&self) -> windows::core::Result<()> {
        Ok(())
    }
}

#[implement(IEnumMediaTypes)]
struct MediaTypeEnumerator {
    types: Vec<MediaSpec>,
    index: Mutex<usize>,
}

impl IEnumMediaTypes_Impl for MediaTypeEnumerator_Impl {
    fn Next(&self, count: u32, output: *mut *mut AM_MEDIA_TYPE, fetched: *mut u32) -> HRESULT {
        if output.is_null() || (count != 1 && fetched.is_null()) {
            return E_POINTER;
        }
        let mut index = self.index.lock().unwrap();
        let mut copied = 0;
        while copied < count && *index < self.types.len() {
            let media_type = match make_media_type(self.types[*index]) {
                Ok(media_type) => media_type,
                Err(error) => return error.code(),
            };
            if self.types[*index].major == MEDIATYPE_Video {
                let _dimensions = media_format_from_type(&media_type);
                crate::videos_log!(
                    "[videos] IEnumMediaTypes::Next video format index={}, mt={:p}, cbFormat={}, pbFormat={:p}, dimensions={:?}",
                    *index,
                    &media_type,
                    media_type.cbFormat,
                    media_type.pbFormat,
                    _dimensions.map(|format| match format {
                        FormatKind::CompressedVideo { width, height }
                        | FormatKind::Rgb32 { width, height } => (width, height),
                        _ => (0, 0),
                    })
                );
            }
            let ptr = unsafe {
                CoTaskMemAlloc(std::mem::size_of::<AM_MEDIA_TYPE>()).cast::<AM_MEDIA_TYPE>()
            };
            if ptr.is_null() {
                let mut media_type = media_type;
                free_media_type_format(&mut media_type);
                return E_OUTOFMEMORY;
            }
            unsafe {
                ptr.write(media_type);
                output.add(copied as usize).write(ptr);
            }
            *index += 1;
            copied += 1;
        }
        if !fetched.is_null() {
            unsafe {
                fetched.write(copied);
            }
        }
        if copied == count { S_OK } else { S_FALSE }
    }
    fn Skip(&self, count: u32) -> windows::core::Result<()> {
        let mut index = self.index.lock().unwrap();
        *index = (*index + count as usize).min(self.types.len());
        if *index == self.types.len() {
            Err(Error::from_hresult(S_FALSE))
        } else {
            Ok(())
        }
    }
    fn Reset(&self) -> windows::core::Result<()> {
        *self.index.lock().unwrap() = 0;
        Ok(())
    }
    fn Clone(&self) -> windows::core::Result<IEnumMediaTypes> {
        let value = ComObject::new(MediaTypeEnumerator {
            types: self.types.clone(),
            index: Mutex::new(*self.index.lock().unwrap()),
        });
        Ok(value.into_interface())
    }
}

fn make_media_type(spec: MediaSpec) -> windows::core::Result<AM_MEDIA_TYPE> {
    let (formattype, format, sample_size, fixed, temporal) = match spec.format {
        FormatKind::None => (GUID::zeroed(), None, 0, false, true),
        FormatKind::CompressedVideo { width, height } | FormatKind::Rgb32 { width, height } => {
            let rgb32 = matches!(spec.format, FormatKind::Rgb32 { .. });
            let image_size = width
                .checked_mul(height)
                .and_then(|pixels| pixels.checked_mul(if rgb32 { 4 } else { 1 }))
                .ok_or_else(|| Error::from_hresult(E_INVALIDARG))?;
            let mut info = VideoInfoHeader::default();
            info.rcSource = RECT {
                left: 0,
                top: 0,
                right: width as i32,
                bottom: height as i32,
            };
            info.rcTarget = info.rcSource;
            info.AvgTimePerFrame = 333_333;
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: height as i32,
                biPlanes: 1,
                biBitCount: if rgb32 { 32 } else { 0 },
                biCompression: if rgb32 { 0 } else { spec.subtype.data1 },
                biSizeImage: image_size,
                ..BITMAPINFOHEADER::default()
            };
            let format = unsafe {
                std::slice::from_raw_parts(
                    (&info as *const VideoInfoHeader).cast::<u8>(),
                    std::mem::size_of::<VideoInfoHeader>(),
                )
                .to_vec()
            };
            (
                FORMAT_VideoInfo,
                Some(format),
                if rgb32 { image_size } else { 0 },
                rgb32,
                !rgb32,
            )
        }
        FormatKind::Pcm16Stereo48k => {
            let wave = WaveFormatEx {
                format_tag: 1,
                channels: 2,
                samples_per_sec: 48_000,
                avg_bytes_per_sec: 192_000,
                block_align: 4,
                bits_per_sample: 16,
                extra_size: 0,
            };
            let format = unsafe {
                std::slice::from_raw_parts(
                    (&wave as *const WaveFormatEx).cast::<u8>(),
                    std::mem::size_of::<WaveFormatEx>(),
                )
                .to_vec()
            };
            (FORMAT_WaveFormatEx, Some(format), 4, true, false)
        }
    };
    let (format_data, format_size) = if let Some(bytes) = format {
        let size = bytes.len();
        let destination = unsafe { CoTaskMemAlloc(size).cast::<u8>() };
        if destination.is_null() {
            return Err(Error::from_hresult(E_OUTOFMEMORY));
        }
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr(), destination, size);
        }
        (destination, size as u32)
    } else {
        (ptr::null_mut(), 0)
    };
    Ok(AM_MEDIA_TYPE {
        majortype: spec.major,
        subtype: spec.subtype,
        bFixedSizeSamples: BOOL(i32::from(fixed)),
        bTemporalCompression: BOOL(i32::from(temporal)),
        lSampleSize: sample_size as u32,
        formattype,
        pUnk: ManuallyDrop::new(None::<IUnknown>),
        cbFormat: format_size,
        pbFormat: format_data,
    })
}

fn media_format_from_type(mt: &AM_MEDIA_TYPE) -> Option<FormatKind> {
    if mt.formattype != FORMAT_VideoInfo
        || mt.pbFormat.is_null()
        || (mt.cbFormat as usize) < std::mem::size_of::<VideoInfoHeader>()
    {
        return None;
    }
    let info = unsafe { &*mt.pbFormat.cast::<VideoInfoHeader>() };
    let width = info.bmiHeader.biWidth.unsigned_abs();
    let height = info.bmiHeader.biHeight.unsigned_abs();
    if width == 0 || height == 0 || width > 16_384 || height > 16_384 {
        return None;
    }
    if mt.subtype == MEDIASUBTYPE_RGB32 {
        Some(FormatKind::Rgb32 { width, height })
    } else if mt.subtype == fourcc(b"VP90") || mt.subtype == fourcc(b"AV01") {
        Some(FormatKind::CompressedVideo { width, height })
    } else {
        None
    }
}

fn free_media_type_format(media_type: &mut AM_MEDIA_TYPE) {
    if !media_type.pbFormat.is_null() {
        unsafe {
            CoTaskMemFree(Some(media_type.pbFormat.cast()));
        }
        media_type.pbFormat = ptr::null_mut();
        media_type.cbFormat = 0;
    }
}

pub(crate) fn create_filter(kind: FilterKind) -> *mut c_void {
    crate::videos_log!("[videos] creating {:?} DirectShow filter", kind);
    let state = filter_state(kind);
    crate::videos_log!("[videos] constructing {:?} COM object", kind);
    let object = ComObject::new(FilterCom { state });
    crate::videos_log!("[videos] {:?} COM object constructed", kind);
    let interface = object.into_interface::<IBaseFilter>();
    crate::videos_log!("[videos] {:?} IBaseFilter interface created", kind);
    let raw = interface.into_raw();
    crate::videos_log!("[videos] {:?} factory returning {:p}", kind, raw);
    raw
}

pub(crate) unsafe extern "C-unwind" fn splitter_factory(_format_data: *mut c_void) -> *mut c_void {
    create_filter(FilterKind::WebmSplitter)
}
pub(crate) unsafe extern "C-unwind" fn video_factory(_format_data: *mut c_void) -> *mut c_void {
    create_filter(FilterKind::VideoDecoder)
}
pub(crate) unsafe extern "C-unwind" fn opus_factory(_format_data: *mut c_void) -> *mut c_void {
    #[cfg(feature = "opus")]
    return create_filter(FilterKind::OpusDecoder);
    #[cfg(not(feature = "opus"))]
    return create_filter(FilterKind::DisabledAudio);
}
