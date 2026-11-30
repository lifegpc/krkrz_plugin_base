//! `Window.TouchMouse` - touch/pen input helper attached to the engine's `Window` class.
//!
//! Re-implementation of the original `WindowTouchMouse` class (`0x10001B50`-`0x10004B70`)
//! and the TJS members the plugin registered on it:
//!
//! | member                                        | kind            | behaviour                       |
//! |-----------------------------------------------|-----------------|---------------------------------|
//! | `enabled`                                     | read/write prop | whether touch input is translated |
//! | `onTouchMouseMove(x, y, shift)`               | method          | re-emits `Window.onMouseMove`   |
//! | `onTouchMouseDown(x, y, button, shift)`       | method          | re-emits `Window.onMouseDown`   |
//! | `onTouchMouseUp(x, y, button, shift)`         | method          | re-emits `Window.onMouseUp`     |
//! | `onTouchMouseClick(x, y)`                     | method          | re-emits `Window.onClick`       |
//! | `onTouchMouseDblClick(x, y)`                  | method          | re-emits `Window.onDoubleClick` |
//!
//! An instance is constructed with the `Window` object it belongs to:
//!
//! ```tjs
//! var touch = new Window.TouchMouse(win);
//! touch.enabled = true;
//! touch.onTouchMouseDown(x, y, 0, shift);
//! ```
//!
//! Two paths exist in the original and both are reproduced here:
//!
//! * **input path** - the constructor registers a window message receiver on the
//!   `Window` object (`Window.registerMessageReceiver`). Mouse messages that Windows
//!   synthesized from touch/pen input (`GetMessageExtraInfo()` signature `0xFF5157xx`)
//!   are translated into `onTouchMouse*` events posted back to *this* object. The default
//!   handlers of those events are the methods above, so a real touch ends up as a regular
//!   `onMouse*` event on the `Window`.
//! * **script path** - calling one of the methods directly posts the matching
//!   `Window.onMouse*` event *and* notifies the engine's draw device through
//!   `Window.drawDevice.interface`, so layer hit-testing and focus behave as if the input
//!   had come from the OS.

use std::ffi::c_void;

use crate::tjs::{TjsBool, TjsObjectRef};
use krkrz_plugin_base::{tp_stub::*, *};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM as WinLPARAM, WPARAM as WinWPARAM};
use windows::Win32::System::DataExchange::{GlobalAddAtomA, GlobalDeleteAtom};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcA, GetMessageExtraInfo, GetPropA, SetPropA, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE,
};
use windows::core::PCSTR;

/// Private window property maintained by the Windows tablet/pen stack.
const TABLET_PEN_PROPERTY: &[u8] = b"MicrosoftTabletPenServiceProperty\0";

/// `TABLET_DISABLE_PRESSANDHOLD | TABLET_DISABLE_PENTAPFEEDBACK |
/// TABLET_DISABLE_PENBARRELFEEDBACK | TABLET_DISABLE_FLICKS`.
///
/// The constructor clears these bits from [`TABLET_PEN_PROPERTY`] and the destructor
/// restores them.
const TABLET_DISABLE_FLAGS: u32 = 0x0001_0019;

/// `TVP_WM_DETACH` (`WM_USER + 106`): sent right before the engine re-creates the window.
const TVP_WM_DETACH: u32 = 0x0400 + 106;
/// `TVP_WM_ATTACH` (`WM_USER + 107`): sent after the window was re-created; the new
/// `HWND` is carried in `LParam`.
const TVP_WM_ATTACH: u32 = 0x0400 + 107;

/// Mask of `GetMessageExtraInfo()` for messages synthesized from touch/pen input.
const TOUCH_EXTRA_INFO_MASK: u32 = 0xFFFF_FF00;
/// Signature of touch/pen synthesized mouse messages in `GetMessageExtraInfo()`.
const TOUCH_EXTRA_INFO: u32 = 0xFF51_5700;

/// `flag` argument of `TVPPostEvent`; the `TJS_EVENTFLAG_*` values observed in the
/// original.
///
/// The window-message path posts with [`EVENT_FLAG_NONE`], or [`EVENT_FLAG_NOMULTIPLE`]
/// for `onMouseMove`; the script path additionally sets [`EVENT_FLAG_FROM_SCRIPT`].
const EVENT_FLAG_NONE: tjs_uint32 = 0;
const EVENT_FLAG_NOMULTIPLE: tjs_uint32 = 0x10;
const EVENT_FLAG_FROM_SCRIPT: tjs_uint32 = 0x02;

/// `wrmRegister` / `wrmUnregister` from `tTVPWMRRegMode`.
const WRM_REGISTER: bool = false;
const WRM_UNREGISTER: bool = true;

/// Mutable state of one `Window.TouchMouse` instance.
///
/// Kept in its own `Box` so that its address is stable from construction time: that
/// address is what gets handed to `Window.registerMessageReceiver` as the receiver's
/// `userdata`.
struct TouchMouseState {
    /// `this` object of the TJS instance; the `onTouchMouse*` events are posted here.
    obj_this: *mut iTJSDispatch2,
    /// Borrowed `Window` object, the first constructor argument.
    window: *mut iTJSDispatch2,
    hwnd: HWND,
    /// `GlobalAddAtomA(TABLET_PEN_PROPERTY)`; only kept so the destructor can release it.
    atom: u16,
    enabled: bool,
    /// A touch press is being tracked (the original's `this + 0x13`).
    pressed: bool,
    /// The current press already produced a double click (the original's `this + 0x14`).
    double_clicked: bool,
}

pub struct WindowTouchMouse {
    state: Box<TouchMouseState>,
}

impl Drop for WindowTouchMouse {
    fn drop(&mut self) {
        unsafe { self.state.destroy() }
    }
}

impl TouchMouseState {
    /// Calls `Window.registerMessageReceiver(mode, receiver, userdata)`.
    unsafe fn set_message_receiver(&mut self, unregister: bool) {
        unsafe {
            if self.window.is_null() {
                return;
            }
            let receiver: unsafe extern "system-unwind" fn(
                *mut c_void,
                *mut tTVPWindowMessage,
            ) -> bool = window_message_receiver;
            let mut args = [
                tTJSVariant::from(unregister),
                tTJSVariant::from(receiver as usize as tjs_int64),
                tTJSVariant::from(self as *mut TouchMouseState as usize as tjs_int64),
            ];
            let mut params = [
                &mut args[0] as *mut tTJSVariant,
                &mut args[1] as *mut tTJSVariant,
                &mut args[2] as *mut tTJSVariant,
            ];
            let mut result = tTJSVariant::new();
            let name = ttstr::from("registerMessageReceiver");
            (*self.window).func_call(
                0,
                name.c_str(),
                std::ptr::null_mut(),
                &mut result,
                3,
                params.as_mut_ptr(),
                self.window,
            );
            result.clear();
        }
    }

    /// The window message receiver, a rewrite of `sub_10001F70`.
    ///
    /// Only mouse messages Windows synthesized from touch/pen input are translated; every
    /// other message is passed through untouched.
    unsafe fn on_window_message(&mut self, message: &mut tTVPWindowMessage) -> bool {
        unsafe {
            let message_id = message.Msg;
            // The engine notifies about window re-creation through TVP_WM_*.
            if message_id > TVP_WM_DETACH {
                if message_id == TVP_WM_ATTACH {
                    self.hwnd = HWND(message.LParam as usize as *mut c_void);
                }
                return false;
            }
            if message_id == TVP_WM_DETACH {
                self.hwnd = HWND(std::ptr::null_mut());
                return false;
            }

            // The original dispatches on `Msg - WM_LBUTTONDOWN <= 2`, i.e. the three
            // button messages, and handles WM_MOUSEMOVE separately.
            if message_id != WM_MOUSEMOVE {
                if message_id.wrapping_sub(WM_LBUTTONDOWN) > 2 || !is_touch_message() {
                    return false;
                }
                let x = loword(message.LParam as tjs_int64);
                let y = hiword(message.LParam as tjs_int64);
                let shift = shift_key_state(message.WParam as u32);
                // A press is only reported while enabled; a tracked release is always
                // delivered so that the button state cannot get stuck.
                if !self.enabled && !(message_id == WM_LBUTTONUP && self.pressed) {
                    return false;
                }
                match message_id {
                    WM_LBUTTONDOWN => {
                        self.pressed = true;
                        self.double_clicked = false;
                        post_event(
                            self.obj_this,
                            "onTouchMouseDown",
                            EVENT_FLAG_NONE,
                            &[x, y, 0, shift],
                        );
                    }
                    WM_LBUTTONUP => {
                        if !self.double_clicked {
                            post_event(
                                self.obj_this,
                                "onTouchMouseClick",
                                EVENT_FLAG_NONE,
                                &[x, y],
                            );
                        }
                        self.pressed = false;
                        self.double_clicked = false;
                        post_event(
                            self.obj_this,
                            "onTouchMouseUp",
                            EVENT_FLAG_NONE,
                            &[x, y, 0, shift],
                        );
                    }
                    WM_LBUTTONDBLCLK => {
                        self.pressed = true;
                        self.double_clicked = true;
                        post_event(
                            self.obj_this,
                            "onTouchMouseDblClick",
                            EVENT_FLAG_NONE,
                            &[x, y],
                        );
                        post_event(
                            self.obj_this,
                            "onTouchMouseDown",
                            EVENT_FLAG_NONE,
                            &[x, y, 0, shift],
                        );
                    }
                    _ => {}
                }
                self.def_window_proc(message);
                return true;
            }

            // WM_MOUSEMOVE
            if !is_touch_message() {
                return false;
            }
            let x = loword(message.LParam as tjs_int64);
            let y = hiword(message.LParam as tjs_int64);
            let shift = shift_key_state(message.WParam as u32);
            post_event(
                self.obj_this,
                "onTouchMouseMove",
                EVENT_FLAG_NOMULTIPLE,
                &[x, y, shift],
            );
            self.def_window_proc(message);
            true
        }
    }

    /// Hands the message back to `DefWindowProcA` and stores the result, as the original
    /// does before it reports the message as handled.
    unsafe fn def_window_proc(&self, message: &mut tTVPWindowMessage) {
        unsafe {
            let result = DefWindowProcA(
                self.hwnd,
                message.Msg,
                WinWPARAM(message.WParam as usize),
                WinLPARAM(message.LParam as isize),
            );
            message.Result = result.0 as _;
        }
    }

    /// Reverses everything the constructor did (`~WindowTouchMouse`, `sub_100033A0`).
    unsafe fn destroy(&mut self) {
        unsafe {
            let window = self.window;
            if !window.is_null()
                && TJS_SUCCEEDED((*window).is_valid(
                    0,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    window,
                ))
            {
                if !self.hwnd.0.is_null() {
                    let previous = GetPropA(self.hwnd, tablet_pen_property());
                    let restored = (previous.0 as usize as u32) | TABLET_DISABLE_FLAGS;
                    let _ = SetPropA(
                        self.hwnd,
                        tablet_pen_property(),
                        Some(HANDLE(restored as usize as *mut c_void)),
                    );
                }
                self.set_message_receiver(WRM_UNREGISTER);
                let name = ttstr::from("touchMouseEnabled");
                let _ = (*window).delete_member(
                    TJS_IGNOREPROP as tjs_uint32,
                    name.c_str(),
                    std::ptr::null_mut(),
                    window,
                );
            }
            GlobalDeleteAtom(self.atom);
            self.atom = 0;
            self.obj_this = std::ptr::null_mut();
            self.window = std::ptr::null_mut();
        }
    }

    /// Mirrors the script path of the original (`sub_100040E0`): posts `event` to the
    /// `Window` object and returns the draw device the caller has to notify.
    unsafe fn forward(
        &self,
        event: &str,
        flag: tjs_uint32,
        args: &[tjs_int64],
    ) -> *mut iTVPDrawDevice {
        unsafe {
            if self.window.is_null() {
                return std::ptr::null_mut();
            }
            post_event(self.window, event, flag, args);
            resolve_draw_device(self.window)
        }
    }
}

#[Tjs2Class]
#[tjs(class_name = "TouchMouse")]
impl WindowTouchMouse {
    /// `new Window.TouchMouse(win)`
    ///
    /// Registers the message receiver, disables the tablet/pen flicks on the window, and
    /// mirrors the initial `enabled` value onto `Window.touchMouseEnabled`.
    fn new(#[tjs(this)] this: *mut iTJSDispatch2, window: Option<TjsObjectRef>) -> Self {
        unsafe {
            let window = window.map_or(std::ptr::null_mut(), |window| window.0);
            let mut state = Box::new(TouchMouseState {
                obj_this: this,
                window,
                hwnd: HWND(std::ptr::null_mut()),
                atom: 0,
                enabled: true,
                pressed: false,
                double_clicked: false,
            });
            if window.is_null() {
                return Self { state };
            }

            state.atom = GlobalAddAtomA(tablet_pen_property());
            state.set_message_receiver(WRM_REGISTER);

            // `HWND` of the window, and disable the tablet/pen feedback on it.
            let mut value = tTJSVariant::new();
            let name = ttstr::from("HWND");
            if TJS_SUCCEEDED((*window).prop_get(
                0,
                name.c_str(),
                std::ptr::null_mut(),
                &mut value,
                window,
            )) {
                state.hwnd = HWND(value.as_integer() as usize as *mut c_void);
                if !state.hwnd.0.is_null() {
                    let previous = GetPropA(state.hwnd, tablet_pen_property());
                    let updated = (previous.0 as usize as u32) & !TABLET_DISABLE_FLAGS;
                    let _ = SetPropA(
                        state.hwnd,
                        tablet_pen_property(),
                        Some(HANDLE(updated as usize as *mut c_void)),
                    );
                }
            }
            value.clear();

            // `Window.touchMouseEnabled` mirrors the freshly initialised `enabled`.
            let mut enabled = tTJSVariant::new();
            let name = ttstr::from("enabled");
            if TJS_SUCCEEDED((*this).prop_get(
                TJS_IGNOREPROP as tjs_uint32,
                name.c_str(),
                std::ptr::null_mut(),
                &mut enabled,
                this,
            )) {
                let name = ttstr::from("touchMouseEnabled");
                let _ = (*window).prop_set(
                    TJS_MEMBERENSURE as tjs_uint32,
                    name.c_str(),
                    std::ptr::null_mut(),
                    &enabled,
                    window,
                );
            }
            enabled.clear();

            Self { state }
        }
    }

    /// Whether touch input is translated into mouse events.
    fn get_enabled(&self) -> bool {
        self.state.enabled
    }

    fn set_enabled(&mut self, enabled: TjsBool) {
        self.state.enabled = enabled.0;
    }

    /// Re-emits a touch move as `Window.onMouseMove`.
    #[tjs(case = camel)]
    fn on_touch_mouse_move(&self, x: i64, y: i64, shift: i64) {
        unsafe {
            let draw_device = self.state.forward(
                "onMouseMove",
                EVENT_FLAG_NOMULTIPLE | EVENT_FLAG_FROM_SCRIPT,
                &[x, y, shift],
            );
            if !draw_device.is_null() {
                ((*(*draw_device).vtable_).iTVPDrawDevice_OnMouseMove)(
                    draw_device,
                    x as tjs_int,
                    y as tjs_int,
                    shift as tjs_uint32,
                );
            }
        }
    }

    /// Re-emits a touch down as `Window.onMouseDown`.
    #[tjs(case = camel)]
    fn on_touch_mouse_down(&self, x: i64, y: i64, button: i64, shift: i64) {
        unsafe {
            let draw_device = self.state.forward(
                "onMouseDown",
                EVENT_FLAG_FROM_SCRIPT,
                &[x, y, button, shift],
            );
            if !draw_device.is_null() {
                ((*(*draw_device).vtable_).iTVPDrawDevice_OnMouseDown)(
                    draw_device,
                    x as tjs_int,
                    y as tjs_int,
                    button as tjs_int,
                    shift as tjs_uint32,
                );
            }
        }
    }

    /// Re-emits a touch up as `Window.onMouseUp`.
    #[tjs(case = camel)]
    fn on_touch_mouse_up(&self, x: i64, y: i64, button: i64, shift: i64) {
        unsafe {
            let draw_device =
                self.state
                    .forward("onMouseUp", EVENT_FLAG_FROM_SCRIPT, &[x, y, button, shift]);
            if !draw_device.is_null() {
                ((*(*draw_device).vtable_).iTVPDrawDevice_OnMouseUp)(
                    draw_device,
                    x as tjs_int,
                    y as tjs_int,
                    button as tjs_int,
                    shift as tjs_uint32,
                );
            }
        }
    }

    /// Re-emits a touch tap as `Window.onClick`.
    #[tjs(case = camel)]
    fn on_touch_mouse_click(&self, x: i64, y: i64) {
        unsafe {
            let draw_device = self
                .state
                .forward("onClick", EVENT_FLAG_FROM_SCRIPT, &[x, y]);
            if !draw_device.is_null() {
                ((*(*draw_device).vtable_).iTVPDrawDevice_OnClick)(
                    draw_device,
                    x as tjs_int,
                    y as tjs_int,
                );
            }
        }
    }

    /// Re-emits a touch double tap as `Window.onDoubleClick`.
    #[tjs(case = camel)]
    fn on_touch_mouse_dbl_click(&self, x: i64, y: i64) {
        unsafe {
            let draw_device = self
                .state
                .forward("onDoubleClick", EVENT_FLAG_FROM_SCRIPT, &[x, y]);
            if !draw_device.is_null() {
                ((*(*draw_device).vtable_).iTVPDrawDevice_OnDoubleClick)(
                    draw_device,
                    x as tjs_int,
                    y as tjs_int,
                );
            }
        }
    }
}

/// The `tTVPWindowMessageReceiver` registered on `Window`.
///
/// `userdata` is the address of the [`TouchMouseState`] box, which stays valid until the
/// instance is invalidated; the receiver is unregistered before that happens.
unsafe extern "system-unwind" fn window_message_receiver(
    userdata: *mut c_void,
    message: *mut tTVPWindowMessage,
) -> bool {
    if userdata.is_null() || message.is_null() {
        return false;
    }
    unsafe { (*(userdata as *mut TouchMouseState)).on_window_message(&mut *message) }
}

/// `TVPPostEvent(target, target, event, 0, flag, args.len(), args)`.
unsafe fn post_event(
    target: *mut iTJSDispatch2,
    event: &str,
    flag: tjs_uint32,
    args: &[tjs_int64],
) {
    unsafe {
        if target.is_null() {
            return;
        }
        let name = ttstr::from(event);
        // `TVPPostEvent` expects a contiguous array of variants, not an array of pointers.
        let mut values: Vec<tTJSVariant> = args.iter().map(|arg| tTJSVariant::from(*arg)).collect();
        TVPPostEvent(
            target,
            target,
            &name as *const ttstr as *mut ttstr,
            0,
            flag,
            values.len() as tjs_uint,
            values.as_mut_ptr(),
        );
    }
}

/// Reads `Window.drawDevice.interface` and reinterprets it as the engine's
/// `iTVPDrawDevice`.
///
/// The original does exactly this (`sub_100040E0`): the TJS object exposed by `drawDevice`
/// reports the address of its C++ interface through the `interface` property, which lets a
/// plugin reach engine internals that `tp_stub.h` does not expose. Returns null when any
/// step fails, which makes the caller skip the draw-device notification.
unsafe fn resolve_draw_device(window: *mut iTJSDispatch2) -> *mut iTVPDrawDevice {
    unsafe {
        let mut value = tTJSVariant::new();
        let name = ttstr::from("drawDevice");
        let hr = (*window).prop_get(0, name.c_str(), std::ptr::null_mut(), &mut value, window);
        if TJS_FAILED(hr) || !value.is_object() {
            value.clear();
            return std::ptr::null_mut();
        }
        let draw_device = value.as_object_no_add_ref();
        let mut interface = tTJSVariant::new();
        let name = ttstr::from("interface");
        let hr = (*draw_device).prop_get(
            0,
            name.c_str(),
            std::ptr::null_mut(),
            &mut interface,
            draw_device,
        );
        let result = if TJS_SUCCEEDED(hr) {
            interface.as_integer() as usize as *mut iTVPDrawDevice
        } else {
            std::ptr::null_mut()
        };
        interface.clear();
        value.clear();
        result
    }
}

/// NUL terminated [`TABLET_PEN_PROPERTY`].
fn tablet_pen_property() -> PCSTR {
    PCSTR(TABLET_PEN_PROPERTY.as_ptr())
}

/// Whether the current mouse message was synthesized from touch/pen input.
fn is_touch_message() -> bool {
    unsafe { (GetMessageExtraInfo().0 as u32 & TOUCH_EXTRA_INFO_MASK) == TOUCH_EXTRA_INFO }
}

/// Signed `LOWORD` of a mouse message `LParam`, i.e. the x coordinate.
fn loword(lparam: tjs_int64) -> tjs_int64 {
    tjs_int64::from(lparam as u32 as u16 as i16)
}

/// Signed `HIWORD` of a mouse message `LParam`, i.e. the y coordinate.
fn hiword(lparam: tjs_int64) -> tjs_int64 {
    tjs_int64::from((lparam as u32 >> 16) as u16 as i16)
}

/// Builds the `TVP_SS_*` shifted-key mask for a mouse message (`sub_10001CC0`).
///
/// `MK_SHIFT`/`MK_CONTROL` come from the message's `WPARAM`; the remaining modifier and
/// button states from `TVPGetAsyncKeyState`.
fn shift_key_state(wparam: u32) -> tjs_int64 {
    /// `MK_SHIFT`
    const MK_SHIFT: u32 = 0x0004;
    /// `MK_CONTROL`
    const MK_CONTROL: u32 = 0x0008;

    const SS_SHIFT: tjs_int64 = 0x01;
    const SS_ALT: tjs_int64 = 0x02;
    const SS_CTRL: tjs_int64 = 0x04;
    const SS_LBTN: tjs_int64 = 0x08;
    const SS_RBTN: tjs_int64 = 0x10;
    const SS_MBTN: tjs_int64 = 0x20;

    // Virtual key codes.
    const VK_LBUTTON: tjs_uint = 0x01;
    const VK_RBUTTON: tjs_uint = 0x02;
    const VK_MBUTTON: tjs_uint = 0x04;
    const VK_MENU: tjs_uint = 0x12;

    let mut shift = 0;
    if wparam & MK_SHIFT != 0 {
        shift = SS_SHIFT;
    }
    if wparam & MK_CONTROL != 0 {
        shift |= SS_CTRL;
    }
    unsafe {
        if TVPGetAsyncKeyState(VK_MENU, true) {
            shift |= SS_ALT;
        }
        if TVPGetAsyncKeyState(VK_LBUTTON, true) {
            shift |= SS_LBTN;
        }
        if TVPGetAsyncKeyState(VK_RBUTTON, true) {
            shift |= SS_RBTN;
        }
        if TVPGetAsyncKeyState(VK_MBUTTON, true) {
            shift |= SS_MBTN;
        }
    }
    shift
}
