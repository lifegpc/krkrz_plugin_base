//! Class registration, a rewrite of the original `RegisterPlugin(bool)` (`sub_10004CC0`).
//!
//! The original uses `SimpleBinder`'s `BindUtil`: it resolves a parent object from the
//! TJS global scope, creates a native class object for each `AddClass` call and then
//! attaches the members registered by the following `AddProperty`/`AddFunction` calls
//! to that class object.
//!
//! `krkrz_plugin_base`'s `#[Tjs2Class]` macro already builds the class object with all
//! of its members, so only the last step - storing the class object as a member of its
//! parent - has to be reproduced by hand.

use crate::modeless_owner_window::ModelessOwnerWindow;
use crate::window_touch_mouse::WindowTouchMouse;
use krkrz_plugin_base::{tp_stub::*, *};

/// `TJS_MEMBERENSURE | TJS_IGNOREPROP`; the flag mask the original passes to `PropSet`
/// when attaching a class object to its parent object (`sub_10003B30`, mask `0xA00`).
const MEMBER_FLAGS: tjs_uint32 = (TJS_MEMBERENSURE | TJS_IGNOREPROP) as tjs_uint32;

/// Registers (or removes) every TJS member this plugin contributes.
pub fn register(register: bool) -> bool {
    // `System.ModelessOwnerWindow`
    if !bind_class("System", "ModelessOwnerWindow", register, || {
        ModelessOwnerWindow::create_native_class().1
    }) {
        return false;
    }
    // `Window.TouchMouse`
    if !bind_class("Window", "TouchMouse", register, || {
        WindowTouchMouse::create_native_class().1
    }) {
        return false;
    }
    true
}

/// Stores `member` on `parent` as a native class object, or deletes it again.
///
/// Mirrors `SimpleBinder::BindUtil::AddClass`:
/// * on register: `parent.PropSet(TJS_MEMBERENSURE | TJS_IGNOREPROP, member, class)`
/// * on unregister: `parent.DeleteMember(0, member)` followed by clearing the target so
///   the subsequent `AddProperty`/`AddFunction` calls become no-ops.
fn bind_class(
    parent: &str,
    member: &str,
    register: bool,
    create: impl FnOnce() -> *mut iTJSDispatch2,
) -> bool {
    unsafe {
        let parent_obj = get_global_object(parent);
        if parent_obj.is_null() {
            return false;
        }
        let name = ttstr::from(member);
        let result = if register {
            let class = create();
            if class.is_null() {
                false
            } else {
                // `tTJSVariant::from` adds its own reference; the parent object keeps
                // that reference alive, so nothing has to be released here.
                let value = tTJSVariant::from(class);
                let hr = (*parent_obj).prop_set(
                    MEMBER_FLAGS,
                    name.c_str(),
                    std::ptr::null_mut(),
                    &value,
                    parent_obj,
                );
                TJS_SUCCEEDED(hr)
            }
        } else {
            let hr = (*parent_obj).delete_member(0, name.c_str(), std::ptr::null_mut(), parent_obj);
            TJS_SUCCEEDED(hr)
        };
        (*parent_obj).release();
        result
    }
}

/// Resolves a possibly dotted member path from the TJS global object.
///
/// Returns a **strong** reference (the caller must `release()` it), or null when any
/// component is missing.
///
/// The original resolves the path in `SimpleBinder::BindUtil::GetObject` (`sub_10001430`),
/// which splits on `.` and calls `PropGet` for each component.
unsafe fn get_global_object(path: &str) -> *mut iTJSDispatch2 {
    unsafe {
        let global = TVPGetScriptDispatch();
        if global.is_null() {
            return std::ptr::null_mut();
        }
        let mut current = global;
        for part in path.split('.').filter(|part| !part.is_empty()) {
            let mut value = tTJSVariant::new();
            let name = ttstr::from(part);
            let hr =
                (*current).prop_get(0, name.c_str(), std::ptr::null_mut(), &mut value, current);
            let next = if TJS_SUCCEEDED(hr) && value.is_object() {
                value.as_object()
            } else {
                std::ptr::null_mut()
            };
            value.clear();
            (*current).release();
            if next.is_null() {
                return std::ptr::null_mut();
            }
            current = next;
        }
        current
    }
}
