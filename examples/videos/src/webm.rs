//! Minimal WebM/Matroska demuxing for VP9, AV1, and Opus tracks.

use std::collections::{HashMap, VecDeque};

use crate::RandomAccessReader;

const EBML: u64 = 0x1A45DFA3;
const SEGMENT: u64 = 0x18538067;
const INFO: u64 = 0x1549A966;
const TRACKS: u64 = 0x1654AE6B;
const TRACK_ENTRY: u64 = 0xAE;
const CLUSTER: u64 = 0x1F43B675;
const SIMPLE_BLOCK: u64 = 0xA3;
const BLOCK_GROUP: u64 = 0xA0;
const BLOCK: u64 = 0xA1;

const READ_CACHE_SIZE: usize = 64 * 1024;
const MAX_METADATA_ELEMENT_SIZE: u64 = 16 * 1024 * 1024;
pub const MAX_PENDING_PACKETS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrackKind {
    Video,
    Audio,
    Other,
}

#[derive(Debug, Clone)]
pub struct Track {
    pub number: u64,
    pub kind: TrackKind,
    pub codec_id: String,
    pub codec_private: Vec<u8>,
    pub width: Option<u64>,
    pub height: Option<u64>,
    pub channels: Option<u64>,
    pub sample_rate: Option<f64>,
    pub default_duration_ns: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct Packet {
    pub track_number: u64,
    pub timestamp_ns: i64,
    pub keyframe: bool,
    pub invisible: bool,
    pub data: Vec<u8>,
}

#[derive(Debug)]
pub enum Error {
    InvalidVint,
    Truncated,
    InvalidElement,
    InvalidBlock,
    UnsupportedLacing,
    MissingSegment,
    Io,
}

fn map_io_error(err: std::io::Error) -> Error {
    if err.kind() == std::io::ErrorKind::UnexpectedEof {
        Error::Truncated
    } else {
        Error::Io
    }
}

struct CachedReader<'a, R: RandomAccessReader + ?Sized> {
    inner: &'a R,
    total_len: u64,
    buf: Vec<u8>,
    buf_offset: u64,
}

impl<'a, R: RandomAccessReader + ?Sized> CachedReader<'a, R> {
    fn new(inner: &'a R) -> Self {
        Self {
            inner,
            total_len: inner.len(),
            buf: Vec::new(),
            buf_offset: 0,
        }
    }

    fn read_exact(&mut self, offset: u64, out: &mut [u8]) -> Result<(), Error> {
        if out.is_empty() {
            return Ok(());
        }
        let end = offset
            .checked_add(out.len() as u64)
            .ok_or(Error::Truncated)?;
        if end > self.total_len {
            return Err(Error::Truncated);
        }
        if out.len() >= READ_CACHE_SIZE {
            return self.inner.read_at(offset, out).map_err(map_io_error);
        }
        let buf_end = self.buf_offset + self.buf.len() as u64;
        if offset >= self.buf_offset && end <= buf_end {
            let start = (offset - self.buf_offset) as usize;
            out.copy_from_slice(&self.buf[start..start + out.len()]);
            return Ok(());
        }
        let chunk_len = ((self.total_len - offset) as usize).min(READ_CACHE_SIZE);
        self.buf.resize(chunk_len, 0);
        self.inner
            .read_at(offset, &mut self.buf)
            .map_err(map_io_error)?;
        self.buf_offset = offset;
        out.copy_from_slice(&self.buf[..out.len()]);
        Ok(())
    }

    fn read_u8(&mut self, offset: u64) -> Result<u8, Error> {
        let mut b = [0u8; 1];
        self.read_exact(offset, &mut b)?;
        Ok(b[0])
    }

    fn read_vint(&mut self, offset: u64, keep_marker: bool) -> Result<(u64, usize), Error> {
        let first = self.read_u8(offset)?;
        if first == 0 {
            return Err(Error::InvalidVint);
        }
        let len = first.leading_zeros() as usize + 1;
        if len > 8 {
            return Err(Error::InvalidVint);
        }
        let mut raw = [0u8; 8];
        raw[0] = first;
        if len > 1 {
            self.read_exact(offset + 1, &mut raw[1..len])?;
        }
        let mut value = if keep_marker {
            first as u64
        } else {
            (first & ((0xffu16 >> len) as u8)) as u64
        };
        for &b in &raw[1..len] {
            value = (value << 8) | b as u64;
        }
        Ok((value, len))
    }

    fn read_element_header(
        &mut self,
        pos: u64,
        range_end: u64,
    ) -> Result<Option<(u64, u64, u64, bool)>, Error> {
        if pos >= range_end {
            return Ok(None);
        }
        let (id, id_len) = self.read_vint(pos, true)?;
        let size_pos = pos + id_len as u64;
        let (raw_size, size_len) = self.read_vint(size_pos, false)?;
        let body_start = size_pos + size_len as u64;
        if body_start > range_end {
            return Err(Error::Truncated);
        }
        let unknown_size = raw_size == (1u64 << (7 * size_len)) - 1;
        let size = if unknown_size {
            range_end - body_start
        } else {
            raw_size
        };
        let body_end = body_start.checked_add(size).ok_or(Error::InvalidElement)?;
        if body_end > range_end {
            return Err(Error::Truncated);
        }
        Ok(Some((id, body_start, body_end, unknown_size)))
    }

    fn read_vec(&mut self, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        let len = usize::try_from(len).map_err(|_| Error::InvalidElement)?;
        let mut out = vec![0u8; len];
        self.read_exact(offset, &mut out)?;
        Ok(out)
    }

    fn read_block_header(
        &mut self,
        pos: u64,
        body_end: u64,
        keyframe: Option<bool>,
    ) -> Result<(u64, i16, bool, bool), Error> {
        let (track, n) = self.read_vint(pos, false)?;
        let hdr_pos = pos + n as u64;
        if hdr_pos + 3 > body_end {
            return Err(Error::Truncated);
        }
        let mut buf = [0u8; 3];
        self.read_exact(hdr_pos, &mut buf)?;
        let relative = i16::from_be_bytes([buf[0], buf[1]]);
        let flags = buf[2];
        Ok((
            track,
            relative,
            keyframe.unwrap_or(flags & 0x80 != 0),
            flags & 0x08 != 0,
        ))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ClusterInfo {
    pub data_offset: u64,
    pub data_len: u64,
    pub timecode_ticks: i64,
    pub timestamp_ns: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeekPoint {
    pub cluster_idx: usize,
    pub block_offset: u64,
    pub frame_index: usize,
    pub timestamp_ns: i64,
}

#[derive(Debug, Default)]
pub struct WebmFile {
    pub tracks: Vec<Track>,
    pub timecode_scale_ns: u64,
    pub duration_ticks: Option<f64>,
    pub duration_ns: i64,
    pub clusters: Vec<ClusterInfo>,
}

#[derive(Clone, Copy)]
struct ElementRange {
    id: u64,
    start: usize,
    end: usize,
}

struct ElementIter<'a> {
    data: &'a [u8],
    pos: usize,
    done: bool,
}

impl<'a> ElementIter<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            done: false,
        }
    }
}

impl<'a> Iterator for ElementIter<'a> {
    type Item = Result<ElementRange, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done || self.pos >= self.data.len() {
            return None;
        }
        let (id, id_len) = match vint(self.data, self.pos, true) {
            Ok(v) => v,
            Err(e) => {
                self.done = true;
                return Some(Err(e));
            }
        };
        let size_pos = self.pos + id_len;
        let (raw_size, size_len) = match vint(self.data, size_pos, false) {
            Ok(v) => v,
            Err(e) => {
                self.done = true;
                return Some(Err(e));
            }
        };
        let body_start = size_pos + size_len;
        let unknown_size = raw_size == (1u64 << (7 * size_len)) - 1;
        let size = if unknown_size {
            self.data.len() - body_start
        } else {
            match usize::try_from(raw_size) {
                Ok(s) => s,
                Err(_) => {
                    self.done = true;
                    return Some(Err(Error::InvalidElement));
                }
            }
        };
        let body_end = match body_start.checked_add(size) {
            Some(end) if end <= self.data.len() => end,
            Some(_) => {
                self.done = true;
                return Some(Err(Error::Truncated));
            }
            None => {
                self.done = true;
                return Some(Err(Error::InvalidElement));
            }
        };
        self.pos = body_end;
        if unknown_size {
            self.done = true;
        }
        Some(Ok(ElementRange {
            id,
            start: body_start,
            end: body_end,
        }))
    }
}

impl WebmFile {
    /// Parses WebM metadata, track headers, and cluster byte-offset index directly
    /// from `reader` without buffering the whole file or packet payloads in memory.
    pub fn parse<R: RandomAccessReader + ?Sized>(reader: &R) -> Result<Self, Error> {
        let mut file = Self {
            timecode_scale_ns: 1_000_000,
            ..Self::default()
        };
        let mut cached = CachedReader::new(reader);
        let total_len = cached.total_len;
        let mut saw_segment = false;

        let mut top_pos = 0u64;
        while let Some((id, seg_start, seg_end, seg_unknown)) =
            cached.read_element_header(top_pos, total_len)?
        {
            if id == SEGMENT {
                saw_segment = true;
                let mut seg_pos = seg_start;
                while let Some((child_id, child_start, child_end, child_unknown)) =
                    cached.read_element_header(seg_pos, seg_end)?
                {
                    let child_len = child_end - child_start;
                    match child_id {
                        INFO => {
                            if child_len > MAX_METADATA_ELEMENT_SIZE {
                                return Err(Error::InvalidElement);
                            }
                            let body = cached.read_vec(child_start, child_len)?;
                            file.parse_info(&body)?;
                        }
                        TRACKS => {
                            if child_len > MAX_METADATA_ELEMENT_SIZE {
                                return Err(Error::InvalidElement);
                            }
                            let body = cached.read_vec(child_start, child_len)?;
                            file.parse_tracks(&body)?;
                        }
                        CLUSTER => {
                            let timecode_ticks =
                                parse_cluster_timecode(&mut cached, child_start, child_end)?;
                            file.clusters.push(ClusterInfo {
                                data_offset: child_start,
                                data_len: child_len,
                                timecode_ticks,
                                timestamp_ns: 0,
                            });
                        }
                        _ => {}
                    }
                    seg_pos = child_end;
                    if child_unknown {
                        break;
                    }
                }
            } else if id != EBML {
                // Skip other top-level elements.
            }
            top_pos = seg_end;
            if seg_unknown {
                break;
            }
        }
        if !saw_segment {
            return Err(Error::MissingSegment);
        }
        for cluster in &mut file.clusters {
            cluster.timestamp_ns = cluster
                .timecode_ticks
                .checked_mul(file.timecode_scale_ns as i64)
                .ok_or(Error::InvalidBlock)?;
        }
        file.duration_ns = file.compute_duration_ns(&mut cached)?;
        Ok(file)
    }

    fn compute_duration_ns<R: RandomAccessReader + ?Sized>(
        &self,
        cached: &mut CachedReader<'_, R>,
    ) -> Result<i64, Error> {
        if let Some(ticks) = self.duration_ticks {
            let ns = (ticks * self.timecode_scale_ns as f64).round();
            if ns.is_finite() && ns >= 0.0 {
                return Ok(ns.min(i64::MAX as f64) as i64);
            }
        }
        let Some(last) = self.clusters.last() else {
            return Ok(0);
        };
        let default_durations: HashMap<u64, u64> = self
            .tracks
            .iter()
            .filter_map(|t| t.default_duration_ns.map(|d| (t.number, d)))
            .collect();
        let cluster_end = last.data_offset + last.data_len;
        let mut pos = last.data_offset;
        let mut max_end_ns = last.timestamp_ns;
        while let Some((id, body_start, body_end, unknown)) =
            cached.read_element_header(pos, cluster_end)?
        {
            let block_range = match id {
                SIMPLE_BLOCK => Some((body_start, body_end)),
                BLOCK_GROUP => find_block_in_group(cached, body_start, body_end)?
                    .map(|(bs, be, _)| (bs, be)),
                _ => None,
            };
            if let Some((bs, be)) = block_range {
                let (track, relative, _, _) = cached.read_block_header(bs, be, None)?;
                let ticks = last
                    .timecode_ticks
                    .checked_add(relative as i64)
                    .ok_or(Error::InvalidBlock)?;
                let ts = ticks
                    .checked_mul(self.timecode_scale_ns as i64)
                    .ok_or(Error::InvalidBlock)?;
                let dur = default_durations.get(&track).copied().unwrap_or(0) as i64;
                max_end_ns = max_end_ns.max(ts.saturating_add(dur));
            }
            pos = body_end;
            if unknown {
                break;
            }
        }
        Ok(max_end_ns.max(0))
    }

    /// Finds the seek point for the last video keyframe at or before `target_ns`.
    /// Falls back to the first keyframe (or first packet when `target_ns == 0`).
    pub fn find_video_seek_point<R: RandomAccessReader + ?Sized>(
        &self,
        reader: &R,
        track_number: u64,
        target_ns: i64,
    ) -> Result<Option<SeekPoint>, Error> {
        if self.clusters.is_empty() {
            return Ok(None);
        }
        let mut cached = CachedReader::new(reader);
        let pos = self
            .clusters
            .partition_point(|c| c.timestamp_ns <= target_ns);
        let max_cluster = pos.saturating_sub(1).min(self.clusters.len() - 1);

        for cluster_idx in (0..=max_cluster).rev() {
            let mut best: Option<SeekPoint> = None;
            self.scan_cluster_track_headers(&mut cached, cluster_idx, track_number, |entry| {
                if entry.keyframe && entry.timestamp_ns <= target_ns {
                    best = Some(SeekPoint {
                        cluster_idx,
                        block_offset: entry.block_offset,
                        frame_index: 0,
                        timestamp_ns: entry.timestamp_ns,
                    });
                }
                true
            })?;
            if best.is_some() {
                return Ok(best);
            }
        }

        // No keyframe at or before target_ns: fall back to first keyframe in file.
        for cluster_idx in 0..self.clusters.len() {
            let mut first_key: Option<SeekPoint> = None;
            self.scan_cluster_track_headers(&mut cached, cluster_idx, track_number, |entry| {
                if entry.keyframe {
                    first_key = Some(SeekPoint {
                        cluster_idx,
                        block_offset: entry.block_offset,
                        frame_index: 0,
                        timestamp_ns: entry.timestamp_ns,
                    });
                    return false;
                }
                true
            })?;
            if first_key.is_some() {
                return Ok(first_key);
            }
        }

        if target_ns == 0 {
            return self.find_first_track_packet(&mut cached, track_number);
        }
        Ok(None)
    }

    /// Finds the seek point for the first audio packet at or after `target_ns`.
    pub fn find_audio_seek_point<R: RandomAccessReader + ?Sized>(
        &self,
        reader: &R,
        track_number: u64,
        target_ns: i64,
    ) -> Result<Option<SeekPoint>, Error> {
        if self.clusters.is_empty() {
            return Ok(None);
        }
        let mut cached = CachedReader::new(reader);
        let start_cluster = self
            .clusters
            .partition_point(|c| c.timestamp_ns <= target_ns)
            .saturating_sub(1);

        for cluster_idx in start_cluster..self.clusters.len() {
            let mut found: Option<SeekPoint> = None;
            self.scan_cluster_track_headers(&mut cached, cluster_idx, track_number, |entry| {
                if entry.timestamp_ns >= target_ns || target_ns == 0 {
                    found = Some(SeekPoint {
                        cluster_idx,
                        block_offset: entry.block_offset,
                        frame_index: 0,
                        timestamp_ns: entry.timestamp_ns,
                    });
                    return false;
                }
                true
            })?;
            if found.is_some() {
                return Ok(found);
            }
        }
        Ok(None)
    }

    fn find_first_track_packet<R: RandomAccessReader + ?Sized>(
        &self,
        cached: &mut CachedReader<'_, R>,
        track_number: u64,
    ) -> Result<Option<SeekPoint>, Error> {
        for cluster_idx in 0..self.clusters.len() {
            let mut first: Option<SeekPoint> = None;
            self.scan_cluster_track_headers(cached, cluster_idx, track_number, |entry| {
                first = Some(SeekPoint {
                    cluster_idx,
                    block_offset: entry.block_offset,
                    frame_index: 0,
                    timestamp_ns: entry.timestamp_ns,
                });
                false
            })?;
            if first.is_some() {
                return Ok(first);
            }
        }
        Ok(None)
    }

    fn scan_cluster_track_headers<R: RandomAccessReader + ?Sized, F>(
        &self,
        cached: &mut CachedReader<'_, R>,
        cluster_idx: usize,
        track_number: u64,
        mut visitor: F,
    ) -> Result<(), Error>
    where
        F: FnMut(HeaderEntry) -> bool,
    {
        let cluster = self.clusters[cluster_idx];
        let cluster_start = cluster.data_offset;
        let cluster_end = cluster.data_offset + cluster.data_len;
        let mut pos = cluster_start;
        while let Some((id, body_start, body_end, unknown)) =
            cached.read_element_header(pos, cluster_end)?
        {
            let header_offset = pos - cluster_start;
            match id {
                SIMPLE_BLOCK => {
                    let (track, relative, keyframe, _invisible) =
                        cached.read_block_header(body_start, body_end, None)?;
                    if track == track_number {
                        let timestamp_ns = cluster
                            .timecode_ticks
                            .checked_add(relative as i64)
                            .and_then(|t| t.checked_mul(self.timecode_scale_ns as i64))
                            .ok_or(Error::InvalidBlock)?;
                        if !visitor(HeaderEntry {
                            block_offset: header_offset,
                            timestamp_ns,
                            keyframe,
                        }) {
                            return Ok(());
                        }
                    }
                }
                BLOCK_GROUP => {
                    if let Some((bs, be, has_reference)) =
                        find_block_in_group(cached, body_start, body_end)?
                    {
                        let (track, relative, keyframe, _invisible) =
                            cached.read_block_header(bs, be, Some(!has_reference))?;
                        if track == track_number {
                            let timestamp_ns = cluster
                                .timecode_ticks
                                .checked_add(relative as i64)
                                .and_then(|t| t.checked_mul(self.timecode_scale_ns as i64))
                                .ok_or(Error::InvalidBlock)?;
                            if !visitor(HeaderEntry {
                                block_offset: header_offset,
                                timestamp_ns,
                                keyframe,
                            }) {
                                return Ok(());
                            }
                        }
                    }
                }
                _ => {}
            }
            pos = body_end;
            if unknown {
                break;
            }
        }
        Ok(())
    }

    /// Creates a streaming packet reader for `track_number` starting at `seek_point`.
    /// Only one block's worth of packets is ever held in memory at a time.
    pub fn track_reader<'a, R: RandomAccessReader + ?Sized>(
        &'a self,
        reader: &'a R,
        track_number: u64,
        seek_point: Option<SeekPoint>,
    ) -> WebmTrackReader<'a, R> {
        match seek_point {
            Some(sp) => WebmTrackReader {
                reader: CachedReader::new(reader),
                file: self,
                track_number,
                cluster_idx: sp.cluster_idx,
                cluster_pos: sp.block_offset,
                skip_frames: sp.frame_index,
                max_pending_packets: MAX_PENDING_PACKETS,
                pending: VecDeque::with_capacity(MAX_PENDING_PACKETS.min(16)),
                partial_block: None,
            },
            None => WebmTrackReader {
                reader: CachedReader::new(reader),
                file: self,
                track_number,
                cluster_idx: self.clusters.len(),
                cluster_pos: 0,
                skip_frames: 0,
                max_pending_packets: MAX_PENDING_PACKETS,
                pending: VecDeque::new(),
                partial_block: None,
            },
        }
    }

    fn parse_info(&mut self, data: &[u8]) -> Result<(), Error> {
        for item in ElementIter::new(data) {
            let item = item?;
            let body = &data[item.start..item.end];
            match item.id {
                0x2AD7B1 => self.timecode_scale_ns = uint(body)?,
                0x4489 => self.duration_ticks = Some(float(body)?),
                _ => {}
            }
        }
        Ok(())
    }

    fn parse_tracks(&mut self, data: &[u8]) -> Result<(), Error> {
        for item in ElementIter::new(data) {
            let item = item?;
            if item.id != TRACK_ENTRY {
                continue;
            }
            let entry_data = &data[item.start..item.end];
            let mut track = Track {
                number: 0,
                kind: TrackKind::Other,
                codec_id: String::new(),
                codec_private: Vec::new(),
                width: None,
                height: None,
                channels: None,
                sample_rate: None,
                default_duration_ns: None,
            };
            for field in ElementIter::new(entry_data) {
                let field = field?;
                let body = &entry_data[field.start..field.end];
                match field.id {
                    0xD7 => track.number = uint(body)?,
                    0x83 => {
                        track.kind = match uint(body)? {
                            1 => TrackKind::Video,
                            2 => TrackKind::Audio,
                            _ => TrackKind::Other,
                        }
                    }
                    0x86 => track.codec_id = text(body)?,
                    0x63A2 => track.codec_private = body.to_vec(),
                    0x23E383 => track.default_duration_ns = Some(uint(body)?),
                    0xE0 => {
                        for v in ElementIter::new(body) {
                            let v = v?;
                            let vbody = &body[v.start..v.end];
                            match v.id {
                                0xB0 => track.width = Some(uint(vbody)?),
                                0xBA => track.height = Some(uint(vbody)?),
                                _ => {}
                            }
                        }
                    }
                    0xE1 => {
                        for v in ElementIter::new(body) {
                            let v = v?;
                            let vbody = &body[v.start..v.end];
                            match v.id {
                                0x9F => track.channels = Some(uint(vbody)?),
                                0xB5 => track.sample_rate = Some(float(vbody)?),
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            if track.number == 0 || track.codec_id.is_empty() {
                return Err(Error::InvalidElement);
            }
            self.tracks.push(track);
        }
        Ok(())
    }
}

struct HeaderEntry {
    block_offset: u64,
    timestamp_ns: i64,
    keyframe: bool,
}

struct PartialBlock {
    cluster_time: i64,
    block_data: Vec<u8>,
    keyframe: Option<bool>,
    next_frame: usize,
}

/// Streaming single-track packet reader that reads and decodes one block at a time,
/// capping buffered laced packets to `max_pending_packets`.
pub struct WebmTrackReader<'a, R: RandomAccessReader + ?Sized> {
    reader: CachedReader<'a, R>,
    file: &'a WebmFile,
    track_number: u64,
    cluster_idx: usize,
    cluster_pos: u64,
    skip_frames: usize,
    max_pending_packets: usize,
    pending: VecDeque<Packet>,
    partial_block: Option<PartialBlock>,
}

impl<'a, R: RandomAccessReader + ?Sized> WebmTrackReader<'a, R> {
    pub fn with_max_pending(mut self, max_pending: usize) -> Self {
        self.max_pending_packets = max_pending.max(1);
        self
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub fn next_packet(&mut self) -> Result<Option<Packet>, Error> {
        loop {
            if let Some(packet) = self.pending.pop_front() {
                return Ok(Some(packet));
            }
            if let Some(partial) = self.partial_block.take() {
                self.push_block_packets(
                    partial.cluster_time,
                    partial.block_data,
                    partial.keyframe,
                    partial.next_frame,
                )?;
                continue;
            }
            let Some(&cluster) = self.file.clusters.get(self.cluster_idx) else {
                return Ok(None);
            };
            if self.cluster_pos >= cluster.data_len {
                self.cluster_idx += 1;
                self.cluster_pos = 0;
                continue;
            }
            let abs_pos = cluster.data_offset + self.cluster_pos;
            let cluster_end = cluster.data_offset + cluster.data_len;
            let Some((id, body_start, body_end, unknown)) =
                self.reader.read_element_header(abs_pos, cluster_end)?
            else {
                self.cluster_idx += 1;
                self.cluster_pos = 0;
                continue;
            };
            self.cluster_pos = if unknown {
                cluster.data_len
            } else {
                body_end - cluster.data_offset
            };
            match id {
                SIMPLE_BLOCK => {
                    let (track, _, _, _) =
                        self.reader.read_block_header(body_start, body_end, None)?;
                    if track == self.track_number {
                        let block_data = self
                            .reader
                            .read_vec(body_start, body_end - body_start)?;
                        let skip = std::mem::take(&mut self.skip_frames);
                        self.push_block_packets(cluster.timecode_ticks, block_data, None, skip)?;
                    }
                }
                BLOCK_GROUP => {
                    if let Some((bs, be, has_reference)) =
                        find_block_in_group(&mut self.reader, body_start, body_end)?
                    {
                        let (track, _, _, _) =
                            self.reader
                                .read_block_header(bs, be, Some(!has_reference))?;
                        if track == self.track_number {
                            let block_data = self.reader.read_vec(bs, be - bs)?;
                            let skip = std::mem::take(&mut self.skip_frames);
                            self.push_block_packets(
                                cluster.timecode_ticks,
                                block_data,
                                Some(!has_reference),
                                skip,
                            )?;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn push_block_packets(
        &mut self,
        cluster_time: i64,
        block_data: Vec<u8>,
        keyframe: Option<bool>,
        start_frame: usize,
    ) -> Result<(), Error> {
        let frames = parse_block(&block_data, keyframe)?;
        let total_frames = frames.len();
        let mut pushed = 0usize;
        for (idx, (track, relative, key, invisible, data)) in
            frames.into_iter().enumerate().skip(start_frame)
        {
            if self.pending.len() >= self.max_pending_packets {
                self.partial_block = Some(PartialBlock {
                    cluster_time,
                    block_data,
                    keyframe,
                    next_frame: idx,
                });
                break;
            }
            let ticks = cluster_time
                .checked_add(relative as i64)
                .ok_or(Error::InvalidBlock)?;
            let timestamp_ns = ticks
                .checked_mul(self.file.timecode_scale_ns as i64)
                .ok_or(Error::InvalidBlock)?;
            self.pending.push_back(Packet {
                track_number: track,
                timestamp_ns,
                keyframe: key,
                invisible,
                data,
            });
            pushed += 1;
        }
        if pushed > 0 && self.pending.capacity() > self.max_pending_packets.saturating_mul(2) {
            self.pending.shrink_to(self.max_pending_packets);
        }
        let _ = total_frames;
        Ok(())
    }
}

fn find_block_in_group<R: RandomAccessReader + ?Sized>(
    cached: &mut CachedReader<'_, R>,
    group_start: u64,
    group_end: u64,
) -> Result<Option<(u64, u64, bool)>, Error> {
    let mut pos = group_start;
    let mut block = None;
    let mut has_reference = false;
    while let Some((id, start, end, unknown)) = cached.read_element_header(pos, group_end)? {
        match id {
            BLOCK => block = Some((start, end)),
            0xFB => has_reference = true,
            _ => {}
        }
        pos = end;
        if unknown {
            break;
        }
    }
    Ok(block.map(|(s, e)| (s, e, has_reference)))
}

fn parse_cluster_timecode<R: RandomAccessReader + ?Sized>(
    cached: &mut CachedReader<'_, R>,
    cluster_start: u64,
    cluster_end: u64,
) -> Result<i64, Error> {
    let mut pos = cluster_start;
    while let Some((id, start, end, unknown)) = cached.read_element_header(pos, cluster_end)? {
        if id == 0xE7 {
            let len = end - start;
            if len == 0 || len > 8 {
                return Err(Error::InvalidElement);
            }
            let buf = cached.read_vec(start, len)?;
            return i64::try_from(uint(&buf)?).map_err(|_| Error::InvalidElement);
        }
        pos = end;
        if unknown {
            break;
        }
    }
    Ok(0)
}

fn parse_block(
    data: &[u8],
    keyframe: Option<bool>,
) -> Result<Vec<(u64, i16, bool, bool, Vec<u8>)>, Error> {
    // The block track number is an EBML VINT value, not an element ID.
    let (track, n) = vint(data, 0, false)?;
    if data.len() < n + 3 {
        return Err(Error::Truncated);
    }
    let relative = i16::from_be_bytes([data[n], data[n + 1]]);
    let flags = data[n + 2];
    let lacing = (flags >> 1) & 3;
    let mut cursor = n + 3;
    let mut sizes = Vec::new();
    match lacing {
        0 => sizes.push(data.len() - cursor),
        1 | 2 | 3 => {
            let count = *data.get(cursor).ok_or(Error::Truncated)? as usize + 1;
            cursor += 1;
            if lacing == 2 {
                let each = (data.len() - cursor) / count;
                sizes.resize(count, each);
            } else if lacing == 1 {
                for _ in 0..count - 1 {
                    let mut size = 0usize;
                    loop {
                        let b = *data.get(cursor).ok_or(Error::Truncated)? as usize;
                        cursor += 1;
                        size = size.checked_add(b).ok_or(Error::InvalidBlock)?;
                        if b != 255 {
                            break;
                        }
                    }
                    sizes.push(size);
                }
                sizes.push(
                    data.len()
                        .checked_sub(cursor + sizes.iter().sum::<usize>())
                        .ok_or(Error::InvalidBlock)?,
                );
            } else {
                let (first, used) = vint(data, cursor, false)?;
                cursor += used;
                sizes.push(first as usize);
                for _ in 1..count - 1 {
                    let (encoded, used) = vint(data, cursor, false)?;
                    cursor += used;
                    let bias = (1i64 << (7 * used - 1)) - 1;
                    let previous = *sizes.last().ok_or(Error::InvalidBlock)? as i64;
                    sizes.push(
                        usize::try_from(previous + encoded as i64 - bias)
                            .map_err(|_| Error::InvalidBlock)?,
                    );
                }
                let used_sum: usize = sizes.iter().sum();
                sizes.push(
                    data.len()
                        .checked_sub(cursor + used_sum)
                        .ok_or(Error::InvalidBlock)?,
                );
            }
        }
        _ => return Err(Error::UnsupportedLacing),
    };
    let payload = &data[cursor..];
    if sizes.iter().sum::<usize>() != payload.len() {
        return Err(Error::InvalidBlock);
    }
    let mut offset: usize = 0;
    let mut out = Vec::with_capacity(sizes.len());
    for size in sizes {
        let end = offset.checked_add(size).ok_or(Error::InvalidBlock)?;
        out.push((
            track,
            relative,
            keyframe.unwrap_or(flags & 0x80 != 0),
            flags & 0x08 != 0,
            payload[offset..end].to_vec(),
        ));
        offset = end;
    }
    Ok(out)
}

fn vint(data: &[u8], pos: usize, keep_marker: bool) -> Result<(u64, usize), Error> {
    let first = *data.get(pos).ok_or(Error::Truncated)?;
    if first == 0 {
        return Err(Error::InvalidVint);
    }
    let len = first.leading_zeros() as usize + 1;
    if len > 8 {
        return Err(Error::InvalidVint);
    }
    let slice = data.get(pos..pos + len).ok_or(Error::Truncated)?;
    let mut value = if keep_marker {
        first as u64
    } else {
        (first & ((0xffu16 >> len) as u8)) as u64
    };
    for b in &slice[1..] {
        value = (value << 8) | *b as u64;
    }
    Ok((value, len))
}

fn uint(data: &[u8]) -> Result<u64, Error> {
    if data.is_empty() || data.len() > 8 {
        return Err(Error::InvalidElement);
    }
    Ok(data.iter().fold(0u64, |v, b| (v << 8) | *b as u64))
}

fn text(data: &[u8]) -> Result<String, Error> {
    String::from_utf8(data.to_vec()).map_err(|_| Error::InvalidElement)
}

fn float(data: &[u8]) -> Result<f64, Error> {
    match data.len() {
        4 => Ok(f32::from_bits(u32::from_be_bytes(data.try_into().unwrap())) as f64),
        8 => Ok(f64::from_bits(u64::from_be_bytes(data.try_into().unwrap()))),
        _ => Err(Error::InvalidElement),
    }
}

pub fn codec_tracks(tracks: &[Track]) -> HashMap<TrackKind, Vec<&Track>> {
    let mut result: HashMap<TrackKind, Vec<&Track>> = HashMap::new();
    for track in tracks {
        result.entry(track.kind).or_default().push(track);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn ebml_vint_size(len: usize) -> Vec<u8> {
        if len < 0x7F {
            vec![0x80 | (len as u8)]
        } else {
            let v = 0x4000u16 | (len as u16);
            v.to_be_bytes().to_vec()
        }
    }

    fn elem(id: &[u8], body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(id);
        out.extend_from_slice(&ebml_vint_size(body.len()));
        out.extend_from_slice(body);
        out
    }

    fn simple_block(track: u8, relative: i16, keyframe: bool, payload: &[u8]) -> Vec<u8> {
        let mut body = Vec::new();
        body.push(0x80 | track);
        body.extend_from_slice(&relative.to_be_bytes());
        body.push(if keyframe { 0x80 } else { 0x00 });
        body.extend_from_slice(payload);
        elem(&[0xA3], &body)
    }

    fn build_test_webm(include_duration: bool) -> Vec<u8> {
        let ebml = elem(&[0x1A, 0x45, 0xDF, 0xA3], &[0x42, 0x86, 0x81, 0x01]);

        let mut info_body = Vec::new();
        info_body.extend_from_slice(&elem(&[0x2A, 0xD7, 0xB1], &1_000_000u32.to_be_bytes()));
        if include_duration {
            info_body.extend_from_slice(&elem(&[0x44, 0x89], &3000.0f64.to_be_bytes()));
        }
        let info = elem(&[0x15, 0x49, 0xA9, 0x66], &info_body);

        let mut video_entry = Vec::new();
        video_entry.extend_from_slice(&elem(&[0xD7], &[1]));
        video_entry.extend_from_slice(&elem(&[0x83], &[1]));
        video_entry.extend_from_slice(&elem(&[0x86], b"V_VP9"));
        video_entry.extend_from_slice(&elem(&[0x23, 0xE3, 0x83], &33_333_333u64.to_be_bytes()));
        let video_dims = [
            elem(&[0xB0], &1280u16.to_be_bytes()),
            elem(&[0xBA], &720u16.to_be_bytes()),
        ]
        .concat();
        video_entry.extend_from_slice(&elem(&[0xE0], &video_dims));

        let mut audio_entry = Vec::new();
        audio_entry.extend_from_slice(&elem(&[0xD7], &[2]));
        audio_entry.extend_from_slice(&elem(&[0x83], &[2]));
        audio_entry.extend_from_slice(&elem(&[0x86], b"A_OPUS"));
        audio_entry.extend_from_slice(&elem(&[0x23, 0xE3, 0x83], &20_000_000u64.to_be_bytes()));

        let tracks_body = [elem(&[0xAE], &video_entry), elem(&[0xAE], &audio_entry)].concat();
        let tracks = elem(&[0x16, 0x54, 0xAE, 0x6B], &tracks_body);

        let c0_body = [
            elem(&[0xE7], &0u16.to_be_bytes()),
            simple_block(1, 0, true, b"v0-key"),
            simple_block(2, 0, true, b"a0"),
            simple_block(1, 500, false, b"v1-delta"),
            simple_block(2, 500, true, b"a1"),
        ]
        .concat();
        let c0 = elem(&[0x1F, 0x43, 0xB6, 0x75], &c0_body);

        let c1_body = [
            elem(&[0xE7], &1000u16.to_be_bytes()),
            simple_block(1, 0, false, b"v2-delta"),
            simple_block(2, 0, true, b"a2"),
            simple_block(1, 500, true, b"v3-key"),
            simple_block(2, 500, true, b"a3"),
        ]
        .concat();
        let c1 = elem(&[0x1F, 0x43, 0xB6, 0x75], &c1_body);

        let c2_body = [
            elem(&[0xE7], &2000u16.to_be_bytes()),
            simple_block(1, 0, false, b"v4-delta"),
            simple_block(2, 0, true, b"a4"),
        ]
        .concat();
        let c2 = elem(&[0x1F, 0x43, 0xB6, 0x75], &c2_body);

        let segment_body = [info, tracks, c0, c1, c2].concat();
        let segment = elem(&[0x18, 0x53, 0x80, 0x67], &segment_body);
        [ebml, segment].concat()
    }

    struct CountingReader<'a> {
        data: &'a [u8],
        read_calls: Cell<usize>,
    }

    impl<'a> RandomAccessReader for CountingReader<'a> {
        fn len(&self) -> u64 {
            self.data.len() as u64
        }

        fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
            self.read_calls.set(self.read_calls.get() + 1);
            self.data.read_at(offset, buf)
        }
    }

    #[test]
    fn parse_and_seek_streams_without_buffering_all_packets() {
        let bytes = build_test_webm(true);
        let reader = CountingReader {
            data: &bytes,
            read_calls: Cell::new(0),
        };
        let file = WebmFile::parse(&reader).unwrap();
        assert_eq!(file.tracks.len(), 2);
        assert_eq!(file.clusters.len(), 3);
        assert_eq!(file.duration_ns, 3_000_000_000);
        assert!(reader.read_calls.get() > 0);

        let v_seek = file
            .find_video_seek_point(&reader, 1, 1_200_000_000)
            .unwrap()
            .unwrap();
        assert_eq!(v_seek.timestamp_ns, 0);

        let v_seek = file
            .find_video_seek_point(&reader, 1, 1_800_000_000)
            .unwrap()
            .unwrap();
        assert_eq!(v_seek.cluster_idx, 1);
        assert_eq!(v_seek.timestamp_ns, 1_500_000_000);

        let mut v_reader = file.track_reader(&reader, 1, Some(v_seek));
        let mut got_video = Vec::new();
        while let Some(pkt) = v_reader.next_packet().unwrap() {
            got_video.push((pkt.timestamp_ns, pkt.keyframe, pkt.data));
        }
        assert_eq!(
            got_video,
            vec![
                (1_500_000_000, true, b"v3-key".to_vec()),
                (2_000_000_000, false, b"v4-delta".to_vec()),
            ]
        );

        let a_seek = file
            .find_audio_seek_point(&reader, 2, 1_200_000_000)
            .unwrap()
            .unwrap();
        assert_eq!(a_seek.timestamp_ns, 1_500_000_000);

        let mut a_reader = file.track_reader(&reader, 2, Some(a_seek));
        let mut got_audio = Vec::new();
        while let Some(pkt) = a_reader.next_packet().unwrap() {
            got_audio.push((pkt.timestamp_ns, pkt.data));
        }
        assert_eq!(
            got_audio,
            vec![
                (1_500_000_000, b"a3".to_vec()),
                (2_000_000_000, b"a4".to_vec()),
            ]
        );
    }

    #[test]
    fn fallback_duration_without_info_duration() {
        let bytes = build_test_webm(false);
        let file = WebmFile::parse(&bytes).unwrap();
        assert_eq!(file.duration_ns, 2_033_333_333);
    }

    #[test]
    fn caps_pending_packets_for_laced_block() {
        // Build a fixed-size laced SimpleBlock with 10 frames of 2 bytes each.
        let ebml = elem(&[0x1A, 0x45, 0xDF, 0xA3], &[0x42, 0x86, 0x81, 0x01]);
        let mut audio_entry = Vec::new();
        audio_entry.extend_from_slice(&elem(&[0xD7], &[1]));
        audio_entry.extend_from_slice(&elem(&[0x83], &[2]));
        audio_entry.extend_from_slice(&elem(&[0x86], b"A_OPUS"));
        let tracks = elem(&[0x16, 0x54, 0xAE, 0x6B], &elem(&[0xAE], &audio_entry));

        let mut laced_body = vec![0x81, 0x00, 0x00, 0x80 | 0x04, 9]; // track 1, rel 0, fixed lacing (2<<1), 10 frames
        for i in 0..10u8 {
            laced_body.push(b'a' + i);
            laced_body.push(b'0' + i);
        }
        let c0 = elem(
            &[0x1F, 0x43, 0xB6, 0x75],
            &[elem(&[0xE7], &[0]), elem(&[0xA3], &laced_body)].concat(),
        );
        let segment = elem(&[0x18, 0x53, 0x80, 0x67], &[tracks, c0].concat());
        let bytes = [ebml, segment].concat();

        let file = WebmFile::parse(&bytes).unwrap();
        let seek = file.find_audio_seek_point(&bytes, 1, 0).unwrap();
        let mut reader = file.track_reader(&bytes, 1, seek).with_max_pending(3);
        let mut out = Vec::new();
        while let Some(pkt) = reader.next_packet().unwrap() {
            assert!(reader.pending_len() <= 3);
            out.push(pkt.data);
        }
        assert_eq!(out.len(), 10);
        assert_eq!(out[0], b"a0");
        assert_eq!(out[9], b"j9");
    }
}
