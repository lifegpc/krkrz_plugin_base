//! WebM/VP9/Opus DirectShow plugin for krkrz.

#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
static MAIN_THREAD_ID: std::sync::OnceLock<std::thread::ThreadId> = std::sync::OnceLock::new();
#[cfg(windows)]
static LOG_EXECUTOR: std::sync::Mutex<Option<krkrz_plugin_base::AsyncExecutor>> =
    std::sync::Mutex::new(None);

pub(crate) fn log_message(args: std::fmt::Arguments<'_>) {
    #[cfg(windows)]
    {
        if MAIN_THREAD_ID.get() == Some(&std::thread::current().id()) {
            krkrz_plugin_base::log!("{}", args);
        } else if let Some(exec) = LOG_EXECUTOR.lock().unwrap().clone() {
            let msg = args.to_string();
            exec.spawn(move || {
                krkrz_plugin_base::log(&msg);
            });
        }
    }
    #[cfg(not(windows))]
    {
        krkrz_plugin_base::log!("{}", args);
    }
}

#[macro_export]
macro_rules! videos_log {
    ($($arg:tt)*) => {{
        #[cfg(feature = "log")]
        {
            $crate::log_message(format_args!($($arg)*));
        }
    }};
}

/// Always-on video status information. `log` remains reserved for verbose traces.
#[macro_export]
macro_rules! videos_info {
    ($($arg:tt)*) => {{
        $crate::log_message(format_args!($($arg)*));
    }};
}

/// Always-on video failure diagnostics.
#[macro_export]
macro_rules! videos_error {
    ($($arg:tt)*) => {{
        $crate::log_message(format_args!($($arg)*));
    }};
}

use krkrz_plugin_base::tp_stub;

/// Random-access byte source for streaming container demuxers.
pub trait RandomAccessReader {
    fn len(&self) -> u64;
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<()>;

    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl RandomAccessReader for [u8] {
    fn len(&self) -> u64 {
        self.len() as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        let start = usize::try_from(offset)
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::UnexpectedEof))?;
        let end = start
            .checked_add(buf.len())
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::UnexpectedEof))?;
        let slice = self
            .get(start..end)
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::UnexpectedEof))?;
        buf.copy_from_slice(slice);
        Ok(())
    }
}

impl RandomAccessReader for Vec<u8> {
    fn len(&self) -> u64 {
        self.as_slice().len() as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        self.as_slice().read_at(offset, buf)
    }
}

impl<T: RandomAccessReader + ?Sized> RandomAccessReader for &T {
    fn len(&self) -> u64 {
        (*self).len()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        (*self).read_at(offset, buf)
    }
}

impl<T: RandomAccessReader + ?Sized> RandomAccessReader for std::sync::Arc<T> {
    fn len(&self) -> u64 {
        (**self).len()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        (**self).read_at(offset, buf)
    }
}

#[cfg(feature = "webm")]
pub mod webm;

#[cfg(feature = "vp9")]
pub mod vp9;

#[cfg(feature = "av1")]
pub mod av1;

#[cfg(all(windows, feature = "vp9-d3d11"))]
mod vp9_d3d11;

#[cfg(feature = "opus")]
pub mod opus;

#[cfg(windows)]
mod directshow;

/// Features compiled into this plugin build.
pub mod features {
    pub const WEBM: bool = cfg!(feature = "webm");
    pub const VP9: bool = cfg!(feature = "vp9");
    pub const AV1: bool = cfg!(feature = "av1");
    pub const VP9_D3D11: bool = cfg!(feature = "vp9-d3d11");
    pub const OPUS: bool = cfg!(feature = "opus");
}

#[cfg(windows)]
static mut REF_COUNT_AT_LINK: tp_stub::tjs_int = 0;

#[cfg(all(windows, feature = "webm", any(feature = "vp9", feature = "av1")))]
static mut WEBM_FORMAT_GUID: windows::core::GUID =
    windows::core::GUID::from_u128(0x6ed33d7a_2b16_4f9d_8f13_fbd3cf8c32ff);

#[cfg(windows)]
#[unsafe(export_name = "V2Link")]
unsafe extern "system-unwind" fn v2_link(exporter: *mut tp_stub::iTVPFunctionExporter) -> i32 {
    let _ = MAIN_THREAD_ID.set(std::thread::current().id());
    unsafe {
        tp_stub::TVPInitImportStub(exporter);
    }
    if let Ok(exec) = krkrz_plugin_base::AsyncExecutor::try_new() {
        *LOG_EXECUTOR.lock().unwrap() = Some(exec);
    }
    crate::videos_log!("[videos] V2Link begin");

    // The graph requires video; audio may be omitted by the Opus feature.
    #[cfg(all(feature = "webm", any(feature = "vp9", feature = "av1")))]
    unsafe {
        let extension = tp_stub::ttstr::from(".webm");
        crate::videos_info!("[videos] registering .webm DirectShow filters");
        tp_stub::TVPRegisterDSVideoCodec(
            &extension,
            (&raw mut WEBM_FORMAT_GUID).cast(),
            Some(directshow::splitter_factory),
            Some(directshow::video_factory),
            Some(directshow::opus_factory),
            std::ptr::null_mut(),
        );
    }
    unsafe {
        REF_COUNT_AT_LINK = tp_stub::TVPPluginGlobalRefCount;
    }
    crate::videos_log!("[videos] V2Link complete");
    0
}

#[cfg(windows)]
#[unsafe(export_name = "V2Unlink")]
unsafe extern "system-unwind" fn v2_unlink() -> i32 {
    crate::videos_log!("[videos] V2Unlink begin");
    if unsafe { tp_stub::TVPPluginGlobalRefCount > REF_COUNT_AT_LINK } {
        crate::videos_error!("[videos] Cannot unlink while plugin references are active");
        return tp_stub::TJS_E_FAIL;
    }

    #[cfg(all(feature = "webm", any(feature = "vp9", feature = "av1")))]
    unsafe {
        let extension = tp_stub::ttstr::from(".webm");
        tp_stub::TVPUnregisterDSVideoCodec(
            &extension,
            (&raw mut WEBM_FORMAT_GUID).cast(),
            Some(directshow::splitter_factory),
            Some(directshow::video_factory),
            Some(directshow::opus_factory),
            std::ptr::null_mut(),
        );
    }
    *LOG_EXECUTOR.lock().unwrap() = None;
    unsafe {
        tp_stub::TVPUninitImportStub();
    }
    0
}
