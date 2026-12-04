//! AV1 packet decoder backed by libdav1d.

use std::ffi::{CStr, c_int};
use std::ptr;
use std::sync::OnceLock;
#[cfg(feature = "log")]
use std::time::Instant;

use dav1d_sys as dav1d;

pub struct DecodedVideoFrame {
    pub width: usize,
    pub height: usize,
    /// Bottom-up BGRA rows, ready for a DirectShow RGB32 sample.
    pub bgra: Vec<u8>,
}

pub struct Av1Decoder {
    context: *mut dav1d::Dav1dContext,
    #[cfg(feature = "log")]
    stats_started: Instant,
    #[cfg(feature = "log")]
    decoded_frames: u64,
    #[cfg(feature = "log")]
    conversion_elapsed: std::time::Duration,
}

static DAV1D_VERSION_LOGGED: OnceLock<()> = OnceLock::new();

fn log_dav1d_version_once() {
    DAV1D_VERSION_LOGGED.get_or_init(|| unsafe {
        let version = dav1d::dav1d_version();
        if !version.is_null() {
            let version = CStr::from_ptr(version).to_string_lossy();
            crate::videos_info!("[videos] dav1d version: {version}");
        }
    });
}

// Dav1dContext is moved only while protected by the DirectShow decoder mutex;
// calls into a context are serialized and it is never concurrently shared.
unsafe impl Send for Av1Decoder {}

impl Av1Decoder {
    pub fn new() -> Result<Self, String> {
        log_dav1d_version_once();
        let mut settings: dav1d::Dav1dSettings = unsafe { std::mem::zeroed() };
        unsafe { dav1d::dav1d_default_settings(&mut settings) };
        // A single-frame queue minimizes latency in the DirectShow graph.
        settings.max_frame_delay = 1;
        // Leave CPU headroom for Opus decoding and the render thread.
        settings.n_threads = std::thread::available_parallelism()
            .map(|count| (count.get() / 2).clamp(1, 4) as i32)
            .unwrap_or(2);
        let mut context = ptr::null_mut();
        let result = unsafe { dav1d::dav1d_open(&mut context, &settings) };
        if result < 0 || context.is_null() {
            return Err(format!("dav1d_open failed ({result})"));
        }
        Ok(Self {
            context,
            #[cfg(feature = "log")]
            stats_started: Instant::now(),
            #[cfg(feature = "log")]
            decoded_frames: 0,
            #[cfg(feature = "log")]
            conversion_elapsed: std::time::Duration::ZERO,
        })
    }

    pub fn decode_packet(&mut self, packet: &[u8]) -> Result<Vec<DecodedVideoFrame>, String> {
        if packet.is_empty() {
            return Ok(Vec::new());
        }
        #[cfg(feature = "log")]
        let started = Instant::now();
        #[cfg(feature = "log")]
        {
            self.conversion_elapsed = std::time::Duration::ZERO;
        }
        let mut data: dav1d::Dav1dData = unsafe { std::mem::zeroed() };
        let destination = unsafe { dav1d::dav1d_data_create(&mut data, packet.len()) };
        if destination.is_null() {
            return Err("dav1d_data_create failed".into());
        }
        unsafe { ptr::copy_nonoverlapping(packet.as_ptr(), destination, packet.len()) };

        let mut frames = Vec::new();
        loop {
            let sent = unsafe { dav1d::dav1d_send_data(self.context, &mut data) };
            if sent < 0 && sent != dav1d::DAV1D_ERR_AGAIN {
                unsafe { dav1d::dav1d_data_unref(&mut data) };
                return Err(format!("dav1d_send_data failed ({sent})"));
            }
            let produced = match self.drain_pictures(&mut frames) {
                Ok(produced) => produced,
                Err(error) => {
                    unsafe { dav1d::dav1d_data_unref(&mut data) };
                    return Err(error);
                }
            };
            if sent == 0 {
                break;
            }
            if !produced {
                unsafe { dav1d::dav1d_data_unref(&mut data) };
                return Err("dav1d requested output but produced no picture".into());
            }
        }
        // A packet can finish one or more pictures after its data is accepted.
        self.drain_pictures(&mut frames)?;
        #[cfg(feature = "log")]
        self.log_performance(frames.len(), started.elapsed());
        Ok(frames)
    }

    pub fn flush(&mut self) -> Result<Vec<DecodedVideoFrame>, String> {
        #[cfg(feature = "log")]
        let started = Instant::now();
        #[cfg(feature = "log")]
        {
            self.conversion_elapsed = std::time::Duration::ZERO;
        }
        let mut frames = Vec::new();
        self.drain_pictures(&mut frames)?;
        #[cfg(feature = "log")]
        self.log_performance(frames.len(), started.elapsed());
        Ok(frames)
    }

    fn drain_pictures(&mut self, frames: &mut Vec<DecodedVideoFrame>) -> Result<bool, String> {
        let mut produced = false;
        loop {
            let mut picture: dav1d::Dav1dPicture = unsafe { std::mem::zeroed() };
            let result = unsafe { dav1d::dav1d_get_picture(self.context, &mut picture) };
            if result == dav1d::DAV1D_ERR_AGAIN {
                break;
            }
            if result < 0 {
                return Err(format!("dav1d_get_picture failed ({result})"));
            }
            produced = true;
            #[cfg(feature = "log")]
            let convert_started = Instant::now();
            let converted = convert_picture(&picture);
            #[cfg(feature = "log")]
            {
                self.conversion_elapsed += convert_started.elapsed();
            }
            unsafe { dav1d::dav1d_picture_unref(&mut picture) };
            frames.push(converted?);
        }
        Ok(produced)
    }

    #[cfg(feature = "log")]
    fn log_performance(&mut self, frame_count: usize, elapsed: std::time::Duration) {
        if frame_count == 0 {
            return;
        }
        let count = frame_count as f64;
        let conversion_ms = self.conversion_elapsed.as_secs_f64() * 1000.0 / count;
        let decode_ms = elapsed
            .saturating_sub(self.conversion_elapsed)
            .as_secs_f64()
            * 1000.0
            / count;
        for _ in 0..frame_count {
            self.decoded_frames += 1;
            let average_fps = self.decoded_frames as f64
                / self.stats_started.elapsed().as_secs_f64().max(f64::EPSILON);
            crate::videos_log!(
                "[videos] AV1 frame {}: decode={:.2} ms, RGB32={:.2} ms, average={:.2} fps",
                self.decoded_frames,
                decode_ms,
                conversion_ms,
                average_fps
            );
        }
    }
}

impl Drop for Av1Decoder {
    fn drop(&mut self) {
        if !self.context.is_null() {
            unsafe { dav1d::dav1d_close(&mut self.context) };
        }
    }
}

fn convert_picture(picture: &dav1d::Dav1dPicture) -> Result<DecodedVideoFrame, String> {
    let width = usize::try_from(picture.p.w).map_err(|_| "invalid AV1 picture width")?;
    let height = usize::try_from(picture.p.h).map_err(|_| "invalid AV1 picture height")?;
    let bpc = usize::try_from(picture.p.bpc).map_err(|_| "invalid AV1 bit depth")?;
    if width == 0 || height == 0 || width > 16_384 || height > 16_384 || ![8, 10, 12].contains(&bpc)
    {
        return Err(format!(
            "unsupported AV1 picture {width}x{height} at {bpc} bpc"
        ));
    }
    // dav1d's public pixel layout enum follows I400=0, I420=1, I422=2, I444=3.
    let (subsample_x, subsample_y, monochrome) = match picture.p.layout as c_int {
        0 => (0, 0, true),
        1 => (1, 1, false),
        2 => (1, 0, false),
        3 => (0, 0, false),
        value => return Err(format!("unsupported dav1d pixel layout {value}")),
    };
    let bytes_per_sample = if bpc > 8 { 2 } else { 1 };
    let chroma_width = width.div_ceil(1 << subsample_x);
    let chroma_height = height.div_ceil(1 << subsample_y);
    let y_stride = usize::try_from(picture.stride[0]).map_err(|_| "invalid AV1 luma stride")?;
    let uv_stride = usize::try_from(picture.stride[1]).map_err(|_| "invalid AV1 chroma stride")?;
    if picture.data[0].is_null()
        || (!monochrome && (picture.data[1].is_null() || picture.data[2].is_null()))
        || y_stride < width * bytes_per_sample
        || (!monochrome && uv_stride < chroma_width * bytes_per_sample)
    {
        return Err("invalid AV1 picture planes or strides".into());
    }
    let y_plane = picture.data[0].cast::<u8>();
    let u_plane = if monochrome {
        ptr::null()
    } else {
        picture.data[1].cast::<u8>()
    };
    let v_plane = if monochrome {
        ptr::null()
    } else {
        picture.data[2].cast::<u8>()
    };
    let mut bgra = vec![
        0;
        width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .ok_or("AV1 frame size overflow")?
    ];
    for y in 0..height {
        let yrow = unsafe {
            std::slice::from_raw_parts(y_plane.add(y * y_stride), width * bytes_per_sample)
        };
        let chroma_row = if monochrome {
            None
        } else {
            let cy = y >> subsample_y;
            if cy >= chroma_height {
                return Err("invalid AV1 chroma plane dimensions".into());
            }
            Some(unsafe {
                (
                    std::slice::from_raw_parts(
                        u_plane.add(cy * uv_stride),
                        chroma_width * bytes_per_sample,
                    ),
                    std::slice::from_raw_parts(
                        v_plane.add(cy * uv_stride),
                        chroma_width * bytes_per_sample,
                    ),
                )
            })
        };
        for x in 0..width {
            let luma = read_sample(yrow, x, bpc);
            let (cb, cr) = if monochrome {
                (0, 0)
            } else {
                let cx = x >> subsample_x;
                let (urow, vrow) = chroma_row.unwrap();
                (read_sample(urow, cx, bpc), read_sample(vrow, cx, bpc))
            };
            let offset = ((height - 1 - y) * width + x) * 4;
            yuv_to_bgra(&mut bgra[offset..offset + 4], luma, cb, cr, bpc);
        }
    }
    Ok(DecodedVideoFrame {
        width,
        height,
        bgra,
    })
}

fn read_sample(row: &[u8], index: usize, bpc: usize) -> i32 {
    if bpc == 8 {
        row[index] as i32
    } else {
        u16::from_ne_bytes([row[index * 2], row[index * 2 + 1]]) as i32 >> (bpc - 8)
    }
}

fn yuv_to_bgra(dst: &mut [u8], y: i32, cb: i32, cr: i32, bpc: usize) {
    let scale = 1 << (bpc - 8);
    let luma = (y - 16 * scale).max(0);
    let cb = cb - 128 * scale;
    let cr = cr - 128 * scale;
    let r = ((298 * luma + 409 * cr + 128 * scale) >> 8).clamp(0, 255 * scale) / scale;
    let g = ((298 * luma - 100 * cb - 208 * cr + 128 * scale) >> 8).clamp(0, 255 * scale) / scale;
    let b = ((298 * luma + 516 * cb + 128 * scale) >> 8).clamp(0, 255 * scale) / scale;
    dst.copy_from_slice(&[b as u8, g as u8, r as u8, 0xff]);
}
