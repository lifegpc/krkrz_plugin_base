//! `k2compat.dll` re-implemented for KiriKiri Z.
//!
//! The original DLL (md5 `c8bd2fb19da3952bad1c4cc7c2eec546`) is a small C++ plugin
//! built on `tp_stub.h` plus the `SimpleBinder` template library. It exposes two
//! native classes, see [`modeless_owner_window`] and [`window_touch_mouse`]:
//!
//! * `System.ModelessOwnerWindow` - a hidden owner window usable as the parent of
//!   a modeless dialog.
//! * `Window.TouchMouse` - a helper object that turns Windows touch/pen input into
//!   regular KiriKiri `onMouse*` input, and lets scripts inject synthetic input.
//!
//! The module documentation of both files records the recovered behaviour of the
//! original implementation in detail.

mod modeless_owner_window;
mod registration;
mod tjs;
mod window_touch_mouse;

use krkrz_plugin_base::tp_stub::*;

/// The original plugin returns `E_FAIL` (not `TJS_E_FAIL`) on failure.
const E_FAIL: i32 = 0x8000_4005u32 as i32;

/// Value of `TVPPluginGlobalRefCount` captured by `V2Link`.
static mut GLOBAL_REF_COUNT_AT_INIT: tjs_int = 0;

#[unsafe(export_name = "V2Link")]
unsafe extern "system-unwind" fn v2_link(exporter: *mut iTVPFunctionExporter) -> i32 {
    unsafe { TVPInitImportStub(exporter) };
    // The original bails out *without* uninitializing the import stub, keeping the
    // same behaviour here so that a failed link is retried identically.
    if !registration::register(true) {
        return E_FAIL;
    }
    unsafe { GLOBAL_REF_COUNT_AT_INIT = TVPPluginGlobalRefCount };
    0
}

#[unsafe(export_name = "V2Unlink")]
unsafe extern "system-unwind" fn v2_unlink() -> i32 {
    // Refuse to unlink while TJS still holds objects that came from this plugin.
    if unsafe { TVPPluginGlobalRefCount > GLOBAL_REF_COUNT_AT_INIT } {
        return E_FAIL;
    }
    if !registration::register(false) {
        return E_FAIL;
    }
    unsafe { TVPUninitImportStub() };
    0
}
