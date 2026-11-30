//! `System.ModelessOwnerWindow` - owner window for modeless dialogs.
//!
//! Re-implementation of the original `ModelessOwnerWindow` class (`0x10001430`-`0x10001B50`)
//! and the TJS members the plugin registered on it:
//!
//! | member       | kind            | behaviour (from the original)                                   |
//! |--------------|-----------------|-----------------------------------------------------------------|
//! | `HWND`       | read-only prop  | the raw window handle as an integer                             |
//! | `show(bool)` | method          | shows/hides the window without activating it                    |
//! | `stayOnTop`  | read/write prop | reads and writes `WS_EX_TOPMOST` in the window's extended style |
//!
//! The constructor registers the window class `K2CompatModelessDialogOwner` once per
//! process (checked with `GetClassInfoExW`) and creates a popup window owned by the
//! host executable's module.

use std::sync::OnceLock;

use crate::tjs::TjsBool;
use krkrz_plugin_base::*;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_NOCLOSE, CreateWindowExW, DefWindowProcA, DestroyWindow, GWL_EXSTYLE, GetClassInfoExW,
    GetWindowLongA, LoadIconA, RegisterClassExW, SW_HIDE, SW_MINIMIZE, SW_SHOWNA,
    SW_SHOWNOACTIVATE, SetWindowLongA, ShowWindow, WINDOW_STYLE, WNDCLASSEXW, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST,
};
use windows::core::{PCSTR, PCWSTR};

/// Name of the window class created by the original (`L"K2CompatModelessDialogOwner"`).
const WINDOW_CLASS_NAME: &str = "K2CompatModelessDialogOwner";

/// `MAKEINTRESOURCE(107)` - the icon resource the original passes to `LoadIconA`.
///
/// `k2compat.dll` has no `.rsrc` section, so the original loads no icon either and the
/// window class ends up with a `NULL` icon; kept for parity.
const ICON_RESOURCE_ID: u32 = 107;

/// `WS_POPUP | WS_VISIBLE | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX`.
const OWNER_WINDOW_STYLE: WINDOW_STYLE = WINDOW_STYLE(0x90CA_0000);

/// `CW_USEDEFAULT`.
const CW_USEDEFAULT: i32 = 0x8000_0000u32 as i32;

pub struct ModelessOwnerWindow {
    hwnd: HWND,
}

impl Drop for ModelessOwnerWindow {
    fn drop(&mut self) {
        unsafe {
            if !self.hwnd.0.is_null() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
        self.hwnd = HWND(std::ptr::null_mut());
    }
}

#[Tjs2Class]
#[tjs(class_name = "ModelessOwnerWindow")]
impl ModelessOwnerWindow {
    fn new() -> Self {
        Self {
            hwnd: unsafe { create_owner_window() },
        }
    }

    /// The owner window handle, as a TJS integer.
    #[tjs(rename = "HWND")]
    fn get_hwnd(&self) -> i64 {
        self.hwnd.0 as isize as i64
    }

    /// Shows or hides the owner window without activating it.
    ///
    /// The original calls `ShowWindow` twice in each direction; the sequence is
    /// reproduced verbatim because the intermediate state is observable.
    fn show(&self, visible: TjsBool) {
        let visible = visible.0;
        unsafe {
            if visible {
                let _ = ShowWindow(self.hwnd, SW_SHOWNA);
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            } else {
                let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    /// Whether `WS_EX_TOPMOST` is set in the window's extended style.
    #[tjs(case = camel)]
    fn get_stay_on_top(&self) -> bool {
        unsafe { GetWindowLongA(self.hwnd, GWL_EXSTYLE) & (WS_EX_TOPMOST.0 as i32) != 0 }
    }

    /// Sets or clears `WS_EX_TOPMOST` in the window's extended style.
    #[tjs(case = camel)]
    fn set_stay_on_top(&self, on_top: TjsBool) {
        let on_top = on_top.0;
        unsafe {
            let mut style = GetWindowLongA(self.hwnd, GWL_EXSTYLE) & !(WS_EX_TOPMOST.0 as i32);
            if on_top {
                style |= WS_EX_TOPMOST.0 as i32;
            }
            SetWindowLongA(self.hwnd, GWL_EXSTYLE, style);
        }
    }
}

/// `WNDCLASSEXW::lpfnWndProc` for the owner window class.
///
/// The windows crate exposes `DefWindowProcA` as a plain `unsafe fn`, which cannot be
/// stored in `WNDPROC` directly, so it is wrapped here.
unsafe extern "system" fn owner_window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcA(hwnd, msg, wparam, lparam) }
}

/// NUL terminated `WINDOW_CLASS_NAME`.
fn window_class_name() -> PCWSTR {
    static NAME: OnceLock<Vec<u16>> = OnceLock::new();
    PCWSTR(
        NAME.get_or_init(|| {
            WINDOW_CLASS_NAME
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect()
        })
        .as_ptr(),
    )
}

/// Registers the window class if needed and creates the owner window.
unsafe fn create_owner_window() -> HWND {
    unsafe {
        // The original uses `GetModuleHandleA(NULL)`, i.e. the host executable's module.
        let hinstance = HINSTANCE(
            GetModuleHandleW(PCWSTR::null())
                .map(|module| module.0)
                .unwrap_or(std::ptr::null_mut()),
        );

        let mut existing = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            ..Default::default()
        };
        if GetClassInfoExW(Some(hinstance), window_class_name(), &mut existing).is_err() {
            let icon = LoadIconA(
                Some(hinstance),
                PCSTR(ICON_RESOURCE_ID as usize as *const u8),
            )
            .unwrap_or_default();
            let wcx = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_NOCLOSE,
                lpfnWndProc: Some(owner_window_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: icon,
                hIconSm: icon,
                lpszClassName: window_class_name(),
                ..Default::default()
            };
            if RegisterClassExW(&wcx) == 0 {
                throw_exception_message!("{}", windows::core::Error::from_thread().message());
            }
        }

        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            window_class_name(),
            PCWSTR::null(),
            OWNER_WINDOW_STYLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            0,
            0,
            None,
            None,
            Some(hinstance),
            None,
        )
        .unwrap_or_default()
    }
}
