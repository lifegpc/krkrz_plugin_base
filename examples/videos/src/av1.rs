//! AV1 packet decoder backed by libdav1d.

#[cfg(target_arch = "x86")]
use std::arch::x86::*;
#[cfg(target_arch = "x86_64")]
use std::arch::x86_64::*;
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
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    let use_avx2 = bpc == 8 && !monochrome && is_x86_feature_detected!("avx2");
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
        let output_row = &mut bgra[(height - 1 - y) * width * 4..(height - y) * width * 4];
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        if use_avx2 {
            let (urow, vrow) = chroma_row.unwrap();
            let converted =
                unsafe { convert_row_avx2(yrow, urow, vrow, output_row, width, subsample_x) };
            if converted == width {
                continue;
            }
            // The vector routine handles full eight-pixel blocks; process the tail below.
            convert_row_scalar(
                yrow,
                chroma_row,
                &mut output_row[converted * 4..],
                converted,
                width,
                subsample_x,
                bpc,
                monochrome,
            );
            continue;
        }
        convert_row_scalar(
            yrow,
            chroma_row,
            output_row,
            0,
            width,
            subsample_x,
            bpc,
            monochrome,
        );
    }
    Ok(DecodedVideoFrame {
        width,
        height,
        bgra,
    })
}

fn convert_row_scalar(
    yrow: &[u8],
    chroma_row: Option<(&[u8], &[u8])>,
    output: &mut [u8],
    start_x: usize,
    width: usize,
    subsample_x: usize,
    bpc: usize,
    monochrome: bool,
) {
    for x in start_x..width {
        let luma = read_sample(yrow, x, bpc);
        let (cb, cr) = if monochrome {
            (0, 0)
        } else {
            let (urow, vrow) = chroma_row.unwrap();
            let cx = x >> subsample_x;
            (read_sample(urow, cx, bpc), read_sample(vrow, cx, bpc))
        };
        yuv_to_bgra(
            &mut output[(x - start_x) * 4..(x - start_x + 1) * 4],
            luma,
            cb,
            cr,
            bpc,
        );
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
unsafe fn convert_row_avx2(
    yrow: &[u8],
    urow: &[u8],
    vrow: &[u8],
    output: &mut [u8],
    width: usize,
    subsample_x: usize,
) -> usize {
    let mut x = 0;
    while x + 8 <= width {
        let y_values = unsafe {
            _mm256_cvtepu8_epi32(_mm_loadl_epi64(yrow.as_ptr().add(x).cast::<__m128i>()))
        };
        let chroma_index = |lane: usize| (x + lane) >> subsample_x;
        let cb = _mm256_setr_epi32(
            urow[chroma_index(0)] as i32,
            urow[chroma_index(1)] as i32,
            urow[chroma_index(2)] as i32,
            urow[chroma_index(3)] as i32,
            urow[chroma_index(4)] as i32,
            urow[chroma_index(5)] as i32,
            urow[chroma_index(6)] as i32,
            urow[chroma_index(7)] as i32,
        );
        let cr = _mm256_setr_epi32(
            vrow[chroma_index(0)] as i32,
            vrow[chroma_index(1)] as i32,
            vrow[chroma_index(2)] as i32,
            vrow[chroma_index(3)] as i32,
            vrow[chroma_index(4)] as i32,
            vrow[chroma_index(5)] as i32,
            vrow[chroma_index(6)] as i32,
            vrow[chroma_index(7)] as i32,
        );
        let zero = _mm256_setzero_si256();
        let y = _mm256_max_epi32(_mm256_sub_epi32(y_values, _mm256_set1_epi32(16)), zero);
        let cb = _mm256_sub_epi32(cb, _mm256_set1_epi32(128));
        let cr = _mm256_sub_epi32(cr, _mm256_set1_epi32(128));
        let rounding = _mm256_set1_epi32(128);
        let r = _mm256_min_epi32(
            _mm256_max_epi32(
                _mm256_srai_epi32(
                    _mm256_add_epi32(
                        _mm256_add_epi32(
                            _mm256_mullo_epi32(y, _mm256_set1_epi32(298)),
                            _mm256_mullo_epi32(cr, _mm256_set1_epi32(409)),
                        ),
                        rounding,
                    ),
                    8,
                ),
                zero,
            ),
            _mm256_set1_epi32(255),
        );
        let g = _mm256_min_epi32(
            _mm256_max_epi32(
                _mm256_srai_epi32(
                    _mm256_add_epi32(
                        _mm256_sub_epi32(
                            _mm256_mullo_epi32(y, _mm256_set1_epi32(298)),
                            _mm256_add_epi32(
                                _mm256_mullo_epi32(cb, _mm256_set1_epi32(100)),
                                _mm256_mullo_epi32(cr, _mm256_set1_epi32(208)),
                            ),
                        ),
                        rounding,
                    ),
                    8,
                ),
                zero,
            ),
            _mm256_set1_epi32(255),
        );
        let b = _mm256_min_epi32(
            _mm256_max_epi32(
                _mm256_srai_epi32(
                    _mm256_add_epi32(
                        _mm256_add_epi32(
                            _mm256_mullo_epi32(y, _mm256_set1_epi32(298)),
                            _mm256_mullo_epi32(cb, _mm256_set1_epi32(516)),
                        ),
                        rounding,
                    ),
                    8,
                ),
                zero,
            ),
            _mm256_set1_epi32(255),
        );
        let mut red = [0i32; 8];
        let mut green = [0i32; 8];
        let mut blue = [0i32; 8];
        unsafe {
            _mm256_storeu_si256(red.as_mut_ptr().cast::<__m256i>(), r);
            _mm256_storeu_si256(green.as_mut_ptr().cast::<__m256i>(), g);
            _mm256_storeu_si256(blue.as_mut_ptr().cast::<__m256i>(), b);
        }
        for lane in 0..8 {
            let offset = (x + lane) * 4;
            output[offset..offset + 4].copy_from_slice(&[
                blue[lane] as u8,
                green[lane] as u8,
                red[lane] as u8,
                0xff,
            ]);
        }
        x += 8;
    }
    x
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
