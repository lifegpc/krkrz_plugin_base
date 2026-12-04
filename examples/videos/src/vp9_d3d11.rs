//! Media Foundation VP9 decoding, preferring a D3D11 hardware MFT.
//!
//! The Microsoft VPx decoder MFT is given a D3D11 device manager and asked
//! for NV12 output, then converts it to the RGB32 format DirectShow expects.
//! When no usable hardware MFT exists, this tries Microsoft's VP9 Decoder MFT,
//! including its software implementation, before falling back to RVP9.

use std::mem::ManuallyDrop;
use std::ptr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{E_FAIL, HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION,
    D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0,
    D3D11_VIDEO_PROCESSOR_OUTPUT_RATE_NORMAL, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_STREAM,
    D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D,
    D3D11_VPOV_DIMENSION_TEXTURE2D, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
    ID3D11Resource, ID3D11Texture2D, ID3D11VideoContext, ID3D11VideoDevice, ID3D11VideoProcessor,
    ID3D11VideoProcessorEnumerator,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::core::{GUID, IUnknown, Interface};

use crate::vp9::DecodedVideoFrame;

static MF_STARTED: OnceLock<bool> = OnceLock::new();
static NV12_LAYOUT_LOGGED: OnceLock<()> = OnceLock::new();

pub(crate) struct HardwareDecoder {
    transform: IMFTransform,
    device: Option<ID3D11Device>,
    context: Option<ID3D11DeviceContext>,
    width: u32,
    height: u32,
    input_stream: u32,
    output_stream: u32,
    output_sample_size: u32,
    output_provides_samples: bool,
    hardware: bool,
    gpu_converter: Option<D3d11Nv12Pipeline>,
    padded_dimensions_logged: AtomicBool,
}

impl HardwareDecoder {
    pub(crate) fn new(width: u32, height: u32) -> Result<Self, String> {
        if width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 {
            return Err("D3D11 VP9 needs nonzero even frame dimensions".into());
        }
        if !*MF_STARTED.get_or_init(|| unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL).is_ok() }) {
            return Err("Media Foundation startup failed".into());
        }

        let d3d = match create_d3d11_device_manager() {
            Ok(resources) => Some(resources),
            Err(error) => {
                crate::videos_info!(
                    "[videos] D3D11 device creation failed; trying Microsoft VP9 MFT: {error}"
                );
                None
            }
        };
        let (transform, hardware) = if d3d.is_some() {
            match create_hardware_transform() {
                Ok(transform) => (transform, true),
                Err(error) => {
                    crate::videos_info!("[videos] Hardware VP9 MFT unavailable: {error}");
                    (create_microsoft_vpx_transform()?, false)
                }
            }
        } else {
            crate::videos_info!("[videos] D3D11 device unavailable; trying Microsoft VP9 MFT");
            (create_microsoft_vpx_transform()?, false)
        };
        let attributes = unsafe { transform.GetAttributes() }
            .map_err(|error| format!("VPx decoder has no MFT attributes: {error}"))?;
        let d3d11_aware = unsafe { attributes.GetUINT32(&MF_SA_D3D11_AWARE) }.unwrap_or(0) != 0;
        let (device, context, manager, feature_level) = match d3d {
            Some((device, context, manager, level)) => {
                (Some(device), Some(context), Some(manager), Some(level))
            }
            None => (None, None, None, None),
        };
        let gpu_converter = match (device.as_ref(), context.as_ref()) {
            (Some(device), Some(context)) => {
                match D3d11Nv12Pipeline::new(device, context, width, height) {
                    Ok(pipeline) => {
                        crate::videos_info!(
                            "[videos] D3D11 NV12-to-BGRA Video Processor ready: {width}x{height}"
                        );
                        Some(pipeline)
                    }
                    Err(error) => {
                        crate::videos_info!(
                            "[videos] D3D11 NV12 color conversion unavailable; using CPU conversion: {error}"
                        );
                        None
                    }
                }
            }
            _ => None,
        };
        if d3d11_aware {
            if let Some(manager) = manager.as_ref() {
                unsafe {
                    transform
                        .ProcessMessage(
                            MFT_MESSAGE_SET_D3D_MANAGER,
                            Interface::as_raw(manager) as usize,
                        )
                        .map_err(|error| {
                            format!("MFT rejected the D3D11 device manager: {error}")
                        })?;
                }
            }
        }

        let input_type = make_video_type(width, height, MFVideoFormat_VP90)?;
        unsafe { transform.SetInputType(0, &input_type, 0) }
            .map_err(|error| format!("MFT rejected VP9 input type: {error}"))?;
        let output_type = make_video_type(width, height, MFVideoFormat_NV12)?;
        unsafe { transform.SetOutputType(0, &output_type, 0) }
            .map_err(|error| format!("MFT rejected NV12 output type: {error}"))?;
        unsafe {
            transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
                .map_err(|error| format!("MFT failed to begin streaming: {error}"))?;
            transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
                .map_err(|error| format!("MFT failed to start stream: {error}"))?;
        }

        let mut input_info = MFT_INPUT_STREAM_INFO::default();
        let _ = unsafe { transform.GetInputStreamInfo(0, &mut input_info) };
        let output_info = unsafe { transform.GetOutputStreamInfo(0) }
            .map_err(|error| format!("Cannot query MFT output requirements: {error}"))?;
        crate::videos_info!(
            "[videos] {} VP9 MFT initialized: {}x{}, feature-level={feature_level:?}, output flags=0x{:X}, size={}",
            if hardware {
                "Hardware"
            } else if d3d11_aware {
                "D3D11-aware"
            } else {
                "Software"
            },
            width,
            height,
            output_info.dwFlags,
            output_info.cbSize
        );
        Ok(Self {
            transform,
            device,
            context,
            width,
            height,
            input_stream: 0,
            output_stream: 0,
            output_sample_size: output_info
                .cbSize
                .max(width.saturating_mul(height).saturating_mul(3).div_ceil(2)),
            output_provides_samples: output_info.dwFlags
                & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32
                != 0,
            hardware,
            gpu_converter,
            padded_dimensions_logged: AtomicBool::new(false),
        })
    }

    pub(crate) fn is_hardware(&self) -> bool {
        self.hardware
    }

    pub(crate) fn decode_packet(
        &mut self,
        packet: &[u8],
        time: Option<(i64, i64)>,
    ) -> Result<Vec<DecodedVideoFrame>, String> {
        let packet_len = u32::try_from(packet.len())
            .map_err(|_| "VP9 packet exceeds Media Foundation's buffer limit")?;
        let sample = unsafe { MFCreateSample() }
            .map_err(|error| format!("Cannot create VP9 input sample: {error}"))?;
        let buffer = unsafe { MFCreateMemoryBuffer(packet_len) }
            .map_err(|error| format!("Cannot create VP9 input buffer: {error}"))?;
        let mut destination = ptr::null_mut();
        unsafe { buffer.Lock(&mut destination, None, None) }
            .map_err(|error| format!("Cannot lock VP9 input buffer: {error}"))?;
        if destination.is_null() {
            let _ = unsafe { buffer.Unlock() };
            return Err("MFT returned a null input buffer".into());
        }
        unsafe {
            ptr::copy_nonoverlapping(packet.as_ptr(), destination, packet.len());
            buffer
                .SetCurrentLength(packet.len() as u32)
                .map_err(|error| format!("Cannot set VP9 input length: {error}"))?;
            buffer
                .Unlock()
                .map_err(|error| format!("Cannot unlock VP9 input buffer: {error}"))?;
            sample
                .AddBuffer(&buffer)
                .map_err(|error| format!("Cannot attach VP9 input buffer: {error}"))?;
        }
        if let Some((start, stop)) = time {
            unsafe {
                sample
                    .SetSampleTime(start)
                    .map_err(|error| format!("Cannot set VP9 sample time: {error}"))?;
                sample
                    .SetSampleDuration(stop.saturating_sub(start))
                    .map_err(|error| format!("Cannot set VP9 sample duration: {error}"))?;
            }
        }
        unsafe {
            self.transform
                .ProcessInput(self.input_stream, &sample, 0)
                .map_err(|error| format!("VP9 MFT ProcessInput failed: {error}"))?;
        }

        let mut frames = Vec::new();
        loop {
            let mut output = MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: self.output_stream,
                pSample: ManuallyDrop::new(if self.output_provides_samples {
                    None
                } else {
                    let sample = unsafe { MFCreateSample() }
                        .map_err(|error| format!("Cannot create MFT output sample: {error}"))?;
                    let buffer = unsafe { MFCreateMemoryBuffer(self.output_sample_size) }
                        .map_err(|error| format!("Cannot create MFT output buffer: {error}"))?;
                    unsafe { sample.AddBuffer(&buffer) }
                        .map_err(|error| format!("Cannot attach MFT output buffer: {error}"))?;
                    Some(sample)
                }),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            };
            let mut status = 0;
            let result = unsafe {
                self.transform
                    .ProcessOutput(0, std::slice::from_mut(&mut output), &mut status)
            };
            if let Err(error) = result {
                unsafe {
                    drop(ManuallyDrop::take(&mut output.pEvents));
                    drop(ManuallyDrop::take(&mut output.pSample));
                }
                if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT {
                    break;
                }
                if error.code() == MF_E_TRANSFORM_STREAM_CHANGE {
                    self.renegotiate_output_type()?;
                    continue;
                }
                return Err(format!("VP9 MFT ProcessOutput failed: {error}"));
            }
            let events = unsafe { ManuallyDrop::take(&mut output.pEvents) };
            drop(events);
            let sample = unsafe { ManuallyDrop::take(&mut output.pSample) };
            let Some(sample) = sample else {
                break;
            };
            let bgra = self.copy_nv12_sample(&sample)?;
            frames.push(DecodedVideoFrame {
                width: self.width as usize,
                height: self.height as usize,
                bgra,
            });
        }
        Ok(frames)
    }

    fn renegotiate_output_type(&mut self) -> Result<(), String> {
        for index in 0..64 {
            let media_type = match unsafe {
                self.transform
                    .GetOutputAvailableType(self.output_stream, index)
            } {
                Ok(media_type) => media_type,
                Err(error) if error.code() == MF_E_NO_MORE_TYPES => break,
                Err(error) => {
                    return Err(format!("Cannot enumerate VP9 MFT output types: {error}"));
                }
            };
            let subtype = unsafe { media_type.GetGUID(&MF_MT_SUBTYPE) }
                .map_err(|error| format!("Cannot read VP9 MFT output subtype: {error}"))?;
            if subtype != MFVideoFormat_NV12 {
                continue;
            }
            unsafe {
                self.transform
                    .SetOutputType(self.output_stream, &media_type, 0)
            }
            .map_err(|error| format!("Cannot accept changed VP9 NV12 output type: {error}"))?;
            let stream_info = unsafe { self.transform.GetOutputStreamInfo(self.output_stream) }
                .map_err(|error| {
                    format!("Cannot query changed VP9 output requirements: {error}")
                })?;
            self.output_sample_size = stream_info.cbSize.max(
                self.width
                    .saturating_mul(self.height)
                    .saturating_mul(3)
                    .div_ceil(2),
            );
            self.output_provides_samples =
                stream_info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0;
            crate::videos_info!(
                "[videos] VP9 MFT output type renegotiated to NV12 (index {index}), flags=0x{:X}, size={}",
                stream_info.dwFlags,
                stream_info.cbSize
            );
            return Ok(());
        }
        Err("VP9 MFT requested a stream change but offered no NV12 output type".into())
    }

    fn copy_nv12_sample(&self, sample: &IMFSample) -> Result<Vec<u8>, String> {
        let expected = (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|pixels| pixels.checked_mul(3))
            .map(|bytes| bytes.div_ceil(2))
            .ok_or("NV12 frame size overflow")?;
        let buffer = unsafe { sample.ConvertToContiguousBuffer() }
            .map_err(|error| format!("Cannot get MFT NV12 output buffer: {error}"))?;
        if buffer.cast::<IMFDXGIBuffer>().is_ok() {
            NV12_LAYOUT_LOGGED.get_or_init(|| {
                crate::videos_log!(
                    "[videos] MFT NV12 output is a DXGI surface; keeping conversion on D3D11"
                );
            });
            return self.copy_dxgi_nv12_buffer(&buffer);
        }
        if let Ok(buffer_2d) = buffer.cast::<IMF2DBuffer>() {
            let mut scanline0 = ptr::null_mut();
            let mut pitch = 0i32;
            if unsafe { buffer_2d.Lock2D(&mut scanline0, &mut pitch) }.is_ok() {
                if !scanline0.is_null() && pitch > 0 && pitch as u32 >= self.width {
                    let contiguous_length = unsafe { buffer_2d.GetContiguousLength() }
                        .unwrap_or(self.output_sample_size)
                        as usize;
                    let tight_bytes_per_row = self.width as usize * 3 / 2;
                    let plane_height = if tight_bytes_per_row != 0
                        && contiguous_length % tight_bytes_per_row == 0
                    {
                        (contiguous_length / tight_bytes_per_row).max(self.height as usize)
                    } else {
                        self.height as usize
                    };
                    NV12_LAYOUT_LOGGED.get_or_init(|| {
                        crate::videos_log!(
                            "[videos] MFT NV12 2D buffer layout: {}x{}, pitch={}, plane-height={}, contiguous-length={}",
                            self.width,
                            self.height,
                            pitch,
                            plane_height,
                            contiguous_length
                        );
                    });
                    let result = unsafe {
                        nv12_to_bgra(
                            scanline0,
                            self.width,
                            self.height,
                            pitch as usize,
                            plane_height,
                        )
                    };
                    unsafe { buffer_2d.Unlock2D() }
                        .map_err(|error| format!("Cannot unlock 2D NV12 buffer: {error}"))?;
                    return result;
                }
                let _ = unsafe { buffer_2d.Unlock2D() };
            }
        }
        let mut raw = ptr::null_mut();
        let mut length = 0u32;
        let lock_result = unsafe { buffer.Lock(&mut raw, None, Some(&mut length)) };
        if lock_result.is_ok() {
            if raw.is_null() || (length as usize) < expected {
                let _ = unsafe { buffer.Unlock() };
                return Err(format!(
                    "MFT NV12 buffer is too small: {length} < {expected}"
                ));
            }
            let tight_bytes_per_row = self.width as usize * 3 / 2;
            let plane_height =
                if tight_bytes_per_row != 0 && length as usize % tight_bytes_per_row == 0 {
                    (length as usize / tight_bytes_per_row).max(self.height as usize)
                } else {
                    self.height as usize
                };
            NV12_LAYOUT_LOGGED.get_or_init(|| {
                crate::videos_log!(
                    "[videos] MFT linear NV12 buffer layout: {}x{}, pitch={}, plane-height={}, length={}",
                    self.width,
                    self.height,
                    self.width,
                    plane_height,
                    length
                );
            });
            let result = unsafe {
                nv12_to_bgra(
                    raw,
                    self.width,
                    self.height,
                    self.width as usize,
                    plane_height,
                )
            };
            unsafe { buffer.Unlock() }
                .map_err(|error| format!("Cannot unlock MFT NV12 output: {error}"))?;
            return result;
        }
        self.copy_dxgi_nv12_buffer(&buffer)
    }

    fn copy_dxgi_nv12_buffer(&self, buffer: &IMFMediaBuffer) -> Result<Vec<u8>, String> {
        let dxgi_buffer: IMFDXGIBuffer = buffer
            .cast()
            .map_err(|error| format!("MFT output is not a CPU buffer or DXGI surface: {error}"))?;
        let mut resource_raw = ptr::null_mut();
        unsafe {
            dxgi_buffer
                .GetResource(&ID3D11Texture2D::IID, &mut resource_raw)
                .map_err(|error| format!("Cannot get decoder output texture: {error}"))?;
        }
        if resource_raw.is_null() {
            return Err("MFT returned a null D3D11 texture".into());
        }
        let texture = unsafe { ID3D11Texture2D::from_raw(resource_raw) };
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut desc) };
        if desc.Width < self.width || desc.Height < self.height || desc.Format != DXGI_FORMAT_NV12 {
            return Err(format!(
                "MFT DXGI output cannot contain negotiated NV12 frame: texture={}x{}, frame={}x{}, format={:?}",
                desc.Width, desc.Height, self.width, self.height, desc.Format
            ));
        }
        if (desc.Width != self.width || desc.Height != self.height)
            && !self.padded_dimensions_logged.swap(true, Ordering::Relaxed)
        {
            crate::videos_info!(
                "[videos] MFT NV12 texture has padded dimensions {}x{}; visible frame is {}x{}",
                desc.Width,
                desc.Height,
                self.width,
                self.height
            );
        }
        if let Some(converter) = &self.gpu_converter {
            let subresource = unsafe { dxgi_buffer.GetSubresourceIndex() }
                .map_err(|error| format!("Cannot get decoder texture slice: {error}"))?;
            return converter.convert_texture(&texture, subresource);
        }
        let mut staging_desc = desc;
        staging_desc.MipLevels = 1;
        staging_desc.ArraySize = 1;
        staging_desc.Usage = D3D11_USAGE_STAGING;
        staging_desc.BindFlags = 0;
        staging_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        staging_desc.MiscFlags = 0;
        let mut staging = None;
        unsafe {
            self.device
                .as_ref()
                .ok_or("No D3D11 device is available for DXGI output")?
                .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                .map_err(|error| format!("Cannot create D3D11 readback texture: {error}"))?;
        }
        let staging = staging.ok_or("D3D11 did not create a readback texture")?;
        let subresource = unsafe { dxgi_buffer.GetSubresourceIndex() }
            .map_err(|error| format!("Cannot get decoder texture slice: {error}"))?;
        let source: ID3D11Resource = texture
            .cast()
            .map_err(|error| format!("Cannot cast decoder texture resource: {error}"))?;
        let destination: ID3D11Resource = staging
            .cast()
            .map_err(|error| format!("Cannot cast readback texture resource: {error}"))?;
        unsafe {
            self.context
                .as_ref()
                .ok_or("No D3D11 context is available for DXGI output")?
                .CopySubresourceRegion(&destination, 0, 0, 0, 0, &source, subresource, None);
        }
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            self.context
                .as_ref()
                .ok_or("No D3D11 context is available for DXGI output")?
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(|error| format!("Cannot map D3D11 readback texture: {error}"))?;
        }
        if mapped.pData.is_null() || (mapped.RowPitch as usize) < self.width as usize {
            unsafe { self.context.as_ref().unwrap().Unmap(&staging, 0) };
            return Err("D3D11 NV12 readback returned an invalid row pitch".into());
        }
        let mut nv12 = vec![0u8; self.width as usize * self.height as usize * 3 / 2];
        let src = mapped.pData.cast::<u8>();
        let pitch = mapped.RowPitch as usize;
        let width = self.width as usize;
        let height = self.height as usize;
        for y in 0..height + height / 2 {
            let source = if y < height {
                y * pitch
            } else {
                desc.Height as usize * pitch + (y - height) * pitch
            };
            nv12[y * width..(y + 1) * width]
                .copy_from_slice(unsafe { std::slice::from_raw_parts(src.add(source), width) });
        }
        unsafe { self.context.as_ref().unwrap().Unmap(&staging, 0) };
        unsafe { nv12_to_bgra(nv12.as_ptr(), self.width, self.height, width, height) }
    }
}

struct D3d11Nv12Pipeline {
    video_device: ID3D11VideoDevice,
    context: ID3D11DeviceContext,
    video_context: ID3D11VideoContext,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    output_texture: ID3D11Texture2D,
    staging_texture: ID3D11Texture2D,
    width: u32,
    height: u32,
}

impl D3d11Nv12Pipeline {
    fn new(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let video_device: ID3D11VideoDevice = device
            .cast()
            .map_err(|e| format!("D3D11 video device unavailable: {e}"))?;
        let video_context: ID3D11VideoContext = context
            .cast()
            .map_err(|e| format!("D3D11 video context unavailable: {e}"))?;
        let rate = DXGI_RATIONAL {
            Numerator: 30,
            Denominator: 1,
        };
        let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: width,
            InputHeight: height,
            OutputFrameRate: rate,
            OutputWidth: width,
            OutputHeight: height,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        let enumerator = unsafe { video_device.CreateVideoProcessorEnumerator(&content) }
            .map_err(|e| format!("Cannot create D3D11 video processor enumerator: {e}"))?;
        let processor = unsafe { video_device.CreateVideoProcessor(&enumerator, 0) }
            .map_err(|e| format!("Cannot create D3D11 video processor: {e}"))?;
        unsafe {
            video_context.VideoProcessorSetStreamFrameFormat(
                &processor,
                0,
                D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            );
            video_context.VideoProcessorSetStreamOutputRate(
                &processor,
                0,
                D3D11_VIDEO_PROCESSOR_OUTPUT_RATE_NORMAL,
                false,
                None,
            );
        }

        let output_desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let staging_desc = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..output_desc
        };
        let make_texture = |desc: &D3D11_TEXTURE2D_DESC| -> Result<ID3D11Texture2D, String> {
            let mut texture = None;
            unsafe { device.CreateTexture2D(desc, None, Some(&mut texture)) }
                .map_err(|e| format!("Cannot allocate D3D11 conversion texture: {e}"))?;
            texture.ok_or_else(|| "D3D11 did not return a conversion texture".to_string())
        };
        Ok(Self {
            video_device,
            context: context.clone(),
            video_context,
            enumerator,
            processor,
            output_texture: make_texture(&output_desc)?,
            staging_texture: make_texture(&staging_desc)?,
            width,
            height,
        })
    }

    fn convert_texture(
        &self,
        input: &ID3D11Texture2D,
        subresource: u32,
    ) -> Result<Vec<u8>, String> {
        let input_resource: ID3D11Resource = input
            .cast()
            .map_err(|e| format!("Cannot cast NV12 input texture: {e}"))?;
        let input_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV {
                    MipSlice: 0,
                    ArraySlice: subresource,
                },
            },
        };
        let mut input_view = None;
        unsafe {
            self.video_device.CreateVideoProcessorInputView(
                &input_resource,
                &self.enumerator,
                &input_desc,
                Some(&mut input_view),
            )
        }
        .map_err(|e| format!("Cannot create NV12 processor input view: {e}"))?;
        let input_view = input_view.ok_or("D3D11 did not return an input view")?;
        let output_resource: ID3D11Resource =
            self.output_texture.cast().map_err(|e| e.to_string())?;
        let output_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
            },
        };
        let mut output_view = None;
        unsafe {
            self.video_device.CreateVideoProcessorOutputView(
                &output_resource,
                &self.enumerator,
                &output_desc,
                Some(&mut output_view),
            )
        }
        .map_err(|e| format!("Cannot create BGRA processor output view: {e}"))?;
        let output_view = output_view.ok_or("D3D11 did not return an output view")?;
        let mut stream = D3D11_VIDEO_PROCESSOR_STREAM::default();
        stream.Enable = windows::core::BOOL(1);
        stream.pInputSurface = ManuallyDrop::new(Some(input_view));
        let source_rect = RECT {
            left: 0,
            top: 0,
            right: self.width as i32,
            bottom: self.height as i32,
        };
        unsafe {
            self.video_context.VideoProcessorSetStreamSourceRect(
                &self.processor,
                0,
                true,
                Some(&source_rect),
            );
        }
        let blit = unsafe {
            self.video_context.VideoProcessorBlt(
                &self.processor,
                &output_view,
                0,
                std::slice::from_ref(&stream),
            )
        };
        unsafe {
            drop(ManuallyDrop::take(&mut stream.pInputSurface));
        }
        blit.map_err(|e| format!("D3D11 NV12-to-BGRA VideoProcessorBlt failed: {e}"))?;
        let source: ID3D11Resource = self.output_texture.cast().map_err(|e| e.to_string())?;
        let target: ID3D11Resource = self.staging_texture.cast().map_err(|e| e.to_string())?;
        unsafe {
            self.context.CopyResource(&target, &source);
        }
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            self.context.Map(
                &self.staging_texture,
                0,
                D3D11_MAP_READ,
                0,
                Some(&mut mapped),
            )
        }
        .map_err(|e| format!("Cannot map BGRA staging texture: {e}"))?;
        let row_bytes = self.width as usize * 4;
        if mapped.pData.is_null() || (mapped.RowPitch as usize) < row_bytes {
            unsafe {
                self.context.Unmap(&self.staging_texture, 0);
            }
            return Err("Invalid BGRA staging row pitch".into());
        }
        let mut bgra = vec![0u8; row_bytes * self.height as usize];
        let src = mapped.pData.cast::<u8>();
        for y in 0..self.height as usize {
            let source = unsafe {
                std::slice::from_raw_parts(src.add(y * mapped.RowPitch as usize), row_bytes)
            };
            let dst_y = self.height as usize - 1 - y;
            bgra[dst_y * row_bytes..(dst_y + 1) * row_bytes].copy_from_slice(source);
        }
        unsafe {
            self.context.Unmap(&self.staging_texture, 0);
        }
        Ok(bgra)
    }
}

fn make_video_type(width: u32, height: u32, subtype: GUID) -> Result<IMFMediaType, String> {
    let media_type = unsafe { MFCreateMediaType() }
        .map_err(|error| format!("Cannot create VP9 MFT media type: {error}"))?;
    let frame_size = ((width as u64) << 32) | height as u64;
    let frame_rate = (30u64 << 32) | 1;
    let aspect_ratio = (1u64 << 32) | 1;
    unsafe {
        media_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(|error| format!("Cannot set MFT major type: {error}"))?;
        media_type
            .SetGUID(&MF_MT_SUBTYPE, &subtype)
            .map_err(|error| format!("Cannot set MFT subtype: {error}"))?;
        media_type
            .SetUINT64(&MF_MT_FRAME_SIZE, frame_size)
            .map_err(|error| format!("Cannot set MFT frame size: {error}"))?;
        media_type
            .SetUINT64(&MF_MT_FRAME_RATE, frame_rate)
            .map_err(|error| format!("Cannot set MFT frame rate: {error}"))?;
        media_type
            .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, aspect_ratio)
            .map_err(|error| format!("Cannot set MFT pixel aspect ratio: {error}"))?;
        if subtype == MFVideoFormat_NV12 {
            media_type
                .SetUINT32(&MF_MT_DEFAULT_STRIDE, width)
                .map_err(|error| format!("Cannot set NV12 output stride: {error}"))?;
        }
        media_type
            .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
            .map_err(|error| format!("Cannot set MFT interlace mode: {error}"))?;
    }
    Ok(media_type)
}

fn create_hardware_transform() -> Result<IMFTransform, String> {
    let input_type = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_VP90,
    };
    let output_type = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_NV12,
    };
    let flags = MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER;
    let mut activations = ptr::null_mut();
    let mut count = 0u32;
    unsafe {
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_DECODER,
            flags,
            Some(&input_type),
            Some(&output_type),
            &mut activations,
            &mut count,
        )
    }
    .map_err(|error| format!("Cannot enumerate hardware VP9 MFTs: {error}"))?;
    if activations.is_null() || count == 0 {
        return Err("No hardware VP9 decoder MFT supports NV12 output".into());
    }

    let activation_slice = unsafe { std::slice::from_raw_parts_mut(activations, count as usize) };
    let mut last_error = None;
    let mut transform = None;
    for activation in activation_slice.iter_mut() {
        let Some(activation) = activation.take() else {
            continue;
        };
        match unsafe { activation.ActivateObject::<IMFTransform>() } {
            Ok(candidate) => {
                transform = Some(candidate);
                break;
            }
            Err(error) => last_error = Some(error.to_string()),
        }
    }
    unsafe { CoTaskMemFree(Some(activations.cast())) };
    transform.ok_or_else(|| {
        format!(
            "No enumerated hardware VP9 MFT could be activated{}",
            last_error
                .map(|error| format!(": {error}"))
                .unwrap_or_default()
        )
    })
}

fn create_microsoft_vpx_transform() -> Result<IMFTransform, String> {
    unsafe { CoCreateInstance(&CLSID_MSVPxDecoder, None::<&IUnknown>, CLSCTX_INPROC_SERVER) }
        .map_err(|error| format!("Microsoft VP9 Decoder MFT unavailable: {error}"))
}

fn create_d3d11_device_manager() -> windows::core::Result<(
    ID3D11Device,
    ID3D11DeviceContext,
    IMFDXGIDeviceManager,
    D3D_FEATURE_LEVEL,
)> {
    let mut device = None;
    let mut context = None;
    let mut selected_level = D3D_FEATURE_LEVEL_11_0;
    let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_0];
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            Some(&mut selected_level),
            Some(&mut context),
        )?;
    }
    let device = device.ok_or_else(|| windows::core::Error::from(E_FAIL))?;
    let context = context.ok_or_else(|| windows::core::Error::from(E_FAIL))?;
    let mut reset_token = 0;
    let mut manager = None;
    unsafe { MFCreateDXGIDeviceManager(&mut reset_token, &mut manager)? };
    let manager = manager.ok_or_else(|| windows::core::Error::from(E_FAIL))?;
    unsafe { manager.ResetDevice(&device, reset_token)? };
    Ok((device, context, manager, selected_level))
}

unsafe fn nv12_to_bgra(
    data: *const u8,
    width: u32,
    height: u32,
    stride: usize,
    plane_height: usize,
) -> Result<Vec<u8>, String> {
    if data.is_null()
        || width == 0
        || height == 0
        || width % 2 != 0
        || height % 2 != 0
        || stride < width as usize
        || plane_height < height as usize
    {
        return Err("Invalid NV12 frame dimensions or stride".into());
    }
    let width = width as usize;
    let height = height as usize;
    let y_plane = unsafe { std::slice::from_raw_parts(data, stride * plane_height) };
    let uv_plane = unsafe {
        std::slice::from_raw_parts(data.add(stride * plane_height), stride * (height / 2))
    };
    let mut bgra = vec![0u8; width * height * 4];
    for cy in 0..height / 2 {
        let y_top = cy * 2;
        let y_bottom = y_top + 1;
        let uv_row = cy * stride;
        for cx in 0..width / 2 {
            let x_left = cx * 2;
            let uv = uv_row + cx * 2;
            let cb = uv_plane[uv] as i32 - 128;
            let cr = uv_plane[uv + 1] as i32 - 128;
            let blue_chroma = 516 * cb;
            let green_chroma = -100 * cb - 208 * cr;
            let red_chroma = 409 * cr;
            for dx in 0..2 {
                let x = x_left + dx;
                let top = ((height - 1 - y_top) * width + x) * 4;
                let bottom = ((height - 1 - y_bottom) * width + x) * 4;
                write_nv12_pixel(
                    &mut bgra[top..top + 4],
                    y_plane[y_top * stride + x],
                    blue_chroma,
                    green_chroma,
                    red_chroma,
                );
                write_nv12_pixel(
                    &mut bgra[bottom..bottom + 4],
                    y_plane[y_bottom * stride + x],
                    blue_chroma,
                    green_chroma,
                    red_chroma,
                );
            }
        }
    }
    Ok(bgra)
}

#[inline(always)]
fn write_nv12_pixel(dst: &mut [u8], luma: u8, blue: i32, green: i32, red: i32) {
    let y = 298 * (luma as i32 - 16).max(0) + 128;
    dst[0] = ((y + blue) >> 8).clamp(0, 255) as u8;
    dst[1] = ((y + green) >> 8).clamp(0, 255) as u8;
    dst[2] = ((y + red) >> 8).clamp(0, 255) as u8;
    dst[3] = 0xff;
}
