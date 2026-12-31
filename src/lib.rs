#![cfg_attr(any(docsrs, feature = "unstable"), feature(doc_cfg))]
pub mod args;
pub mod r#async;
#[cfg(feature = "com")]
pub mod com;
#[cfg(feature = "serde")]
pub mod de;
pub mod param;
#[cfg(feature = "serde")]
pub mod ser;
#[allow(non_snake_case, non_camel_case_types)]
pub mod tp_stub;
pub mod types;
#[cfg(feature = "serde")]
pub mod value;

use tp_stub::*;
#[cfg(feature = "com")]
use windows::Win32::System::Com;
#[cfg(feature = "com")]
use windows_core::Interface;

pub use args::{Tjs2Args, Tjs2ArgsArray, Tjs2ArgsVec};
pub use r#async::AsyncExecutor;
#[cfg(feature = "serde")]
pub use krkrz_plugin_base_macros::tjs2_serde_get_args;
pub use krkrz_plugin_base_macros::{
    Tjs2Class, generate_origin_static_block, generate_origin_static_block_on, register_var,
    register_var_on, tjs, tjs_w, tjs_ws, tjs2_function, tjs2_get_args, tjs2_get_object,
    unregister_var, unregister_var_on,
};
pub use param::TjsParam;
#[cfg(feature = "serde")]
pub use value::TJSVariant;

/// Converts a null-terminated `tjs_char` pointer to a `&[u16]` slice including the trailing NUL,
/// matching the format produced by [`tjs_ws!`].
///
/// # Safety
/// If `ptr` is non-null, it must point to a valid null-terminated UTF-16 string.
pub unsafe fn c_wstr_to_slice<'a>(ptr: *const tjs_char) -> &'a [u16] {
    if ptr.is_null() {
        return &[];
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        std::slice::from_raw_parts(ptr, len + 1)
    }
}

/// Implements `ClassInstanceInfo` for plain function objects.
///
/// Function objects only have one class, `Function`: `TJS_CII_GET` with
/// `num == 0` returns its name.
pub fn function_class_instance_info(
    flag: tjs_uint32,
    num: tjs_uint,
    value: *mut tTJSVariant,
) -> tjs_error {
    if flag == TJS_CII_GET as tjs_uint32 {
        if num == 0 {
            if let Some(value) = unsafe { value.as_mut() } {
                value.assign(tjs_w!("Function"));
                return TJS_S_OK;
            }
        }
        return TJS_E_FAIL;
    }
    TJS_E_FAIL
}
/// Implements `IsInstanceOf` for plain function objects.
///
/// With a null `membername`, the object is an instance of `Function`; any other class name yields `TJS_S_FALSE`.
pub fn function_is_instance_of(
    membername: *const tjs_char,
    classname: *const tjs_char,
) -> tjs_error {
    if membername.is_null() && !classname.is_null() {
        let is_func = unsafe { TJS_stricmp(classname, tjs_w!("Function")) == 0 };
        if is_func {
            return TJS_S_TRUE;
        }
    }
    TJS_S_FALSE
}
/// Implements `ClassInstanceInfo` for native property objects.
///
/// Property objects only have one class, `Property`: `TJS_CII_GET` with
/// `num == 0` returns its name.
pub fn property_class_instance_info(
    flag: tjs_uint32,
    num: tjs_uint,
    value: *mut tTJSVariant,
) -> tjs_error {
    if flag == TJS_CII_GET as tjs_uint32 {
        if num == 0 {
            if let Some(value) = unsafe { value.as_mut() } {
                value.assign(tjs_w!("Property"));
                return TJS_S_OK;
            }
        }
        return TJS_E_FAIL;
    }
    TJS_E_FAIL
}
/// Implements `IsInstanceOf` for native property objects.
///
/// With a null `membername`, the object is an instance of `Property`; any other class name yields `TJS_S_FALSE`.
pub fn property_is_instance_of(
    membername: *const tjs_char,
    classname: *const tjs_char,
) -> tjs_error {
    if membername.is_null() && !classname.is_null() {
        let is_prop = unsafe { TJS_stricmp(classname, tjs_w!("Property")) == 0 };
        if is_prop {
            return TJS_S_TRUE;
        }
    }
    TJS_S_FALSE
}
/// Log message to TVP
///
/// Line break is not needed at the end of message.
///
/// This function should only be called on the main (window) thread; calling it
/// from a background thread may cause the TJS `onLog` callback to fail.
pub fn log(msg: &str) {
    let s = msg.into();
    unsafe { TVPAddLog(&s) };
}

/// `print` like macro to log message to TVP
///
/// Line break is not needed at the end of message.
///
/// This macro should only be called on the main (window) thread; calling it
/// from a background thread may cause the TJS `onLog` callback to fail.
#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => {
        $crate::log(&format!($($arg)*));
    };
}

/// Throw exception message to TVP
///
/// This function never returns
pub fn throw_exception_message(msg: &str) -> ! {
    let mut data: Vec<_> = msg.encode_utf16().collect();
    data.push(0);
    unsafe {
        TVPThrowExceptionMessage(data.as_ptr());
        // TVPThrowExceptionMessage never returns
        std::hint::unreachable_unchecked()
    }
}

/// `print` like macro to throw exception message to TVP
///
/// This macro never returns
#[macro_export]
macro_rules! throw_exception_message {
    ($($arg:tt)*) => {
        $crate::throw_exception_message(&format!($($arg)*));
    };
}

/// Throw null access error to TVP
pub fn throw_null_access() -> ! {
    unsafe {
        TJSThrowNullAccess();
        // TJSThrowNullAccess never returns
        std::hint::unreachable_unchecked()
    }
}

#[cfg(feature = "com")]
/// Create a [`IStream`](Com::IStream) from name.
///
/// `flags` - TJS_BS_* flags
///
/// ```no_run
/// use krkrz_plugin_base::{com::*, tp_stub::*, *};
/// use std::io::Read;
/// if let Some(stream) = create_istream("test.txt", TJS_BS_READ) {
///     let mut stream = IStreamWrapper(stream);
///     let mut text = String::new();
///     stream.read_to_string(&mut text);
/// }
/// ```
pub fn create_istream(name: &str, flags: u32) -> Option<Com::IStream> {
    let name = ttstr::from(name);
    let stream = unsafe { TVPCreateIStream(&name, flags) };
    if stream.is_null() {
        None
    } else {
        Some(unsafe { Com::IStream::from_raw(stream as *mut _) })
    }
}

/// Reference-counted smart pointer to the underlying Rust instance of a [`Tjs2Class`](trait@Tjs2Class).
///
/// Automatically calls `add_ref()` on the backing [`iTJSDispatch2`] object upon creation
/// and `release()` when dropped.
pub struct TjsClassRef<T> {
    obj: *mut iTJSDispatch2,
    inner: *mut T,
}

impl<T> TjsClassRef<T> {
    /// Creates a new `TjsClassRef` and increments the reference count of `obj`.
    ///
    /// # Safety
    /// `obj` and `inner` must be valid non-null pointers, and `inner` must remain valid
    /// for as long as `obj` has a positive reference count.
    pub unsafe fn new(obj: *mut iTJSDispatch2, inner: *mut T) -> Self {
        unsafe {
            (*obj).add_ref();
        }
        Self { obj, inner }
    }
}

impl<T> std::ops::Deref for TjsClassRef<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        unsafe { &*self.inner }
    }
}

impl<T> std::ops::DerefMut for TjsClassRef<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        unsafe { &mut *self.inner }
    }
}

impl<T> AsRef<T> for TjsClassRef<T> {
    fn as_ref(&self) -> &T {
        self
    }
}

impl<T> AsMut<T> for TjsClassRef<T> {
    fn as_mut(&mut self) -> &mut T {
        self
    }
}

impl<T> Drop for TjsClassRef<T> {
    fn drop(&mut self) {
        unsafe {
            (*self.obj).release();
        }
    }
}

/// Trait implemented for Rust types annotated with [`#[Tjs2Class]`](macro@crate::Tjs2Class).
pub trait Tjs2Class: Sized {
    /// Registers the native class with TJS2 and returns `(class_id, class_dispatch_ptr)`.
    fn create_native_class() -> (i32, *mut iTJSDispatch2);

    /// Creates a new TJS instance of this class initialized with the given Rust value `obj`.
    ///
    /// The native class must already be registered in the TJS global scope (matching the
    /// class's `new` or `class_name` attribute). Returns an owned `*mut iTJSDispatch2`
    /// with reference count incremented.
    fn create(obj: Self) -> *mut iTJSDispatch2;

    /// Returns `true` if `obj` is a non-null `iTJSDispatch2` carrying a native instance
    /// of this class (checked via its registered `classid`).
    fn is_instance_of(obj: *mut iTJSDispatch2) -> bool;

    /// Returns `true` if `obj` is an object `tTJSVariant` carrying a native instance
    /// of this class, or `false` if `obj` is not an object or belongs to another class.
    fn is_instance_of2(obj: &tTJSVariant) -> bool;

    /// Borrows the underlying Rust instance from `obj`.
    ///
    /// The caller does not need to call `add_ref()` before calling this method; `get_ref`
    /// increments the reference count of `obj` internally and decrements it when the
    /// returned smart pointer is dropped.
    ///
    /// # Panics
    /// Panics if `obj` is null, the native class has not been registered, `obj` is not
    /// an instance of this class, or its native data is uninitialized / invalidated (`None`).
    fn get_ref(obj: *mut iTJSDispatch2)
    -> impl std::ops::Deref<Target = Self> + std::ops::DerefMut;

    /// Borrows the underlying Rust instance from a [`tTJSVariant`].
    ///
    /// The caller does not need to call `add_ref()` before calling this method; `get_ref2`
    /// increments the reference count of the underlying `iTJSDispatch2` internally and
    /// decrements it when the returned smart pointer is dropped.
    ///
    /// # Panics
    /// Panics if `obj` is not an object variant, the native class has not been registered,
    /// `obj` is not an instance of this class, or its native data is uninitialized /
    /// invalidated (`None`).
    fn get_ref2(obj: &mut tTJSVariant) -> impl std::ops::Deref<Target = Self> + std::ops::DerefMut;
}

pub fn create_text_stream_for_read(name: &str, modestr: &str) -> types::TJSTextReadStream {
    let name = ttstr::from(name);
    let modestr = ttstr::from(modestr);
    types::TJSTextReadStream(unsafe { TVPCreateTextStreamForRead(&name, &modestr) })
}

pub fn create_text_stream_for_write(name: &str, modestr: &str) -> types::TJSTextWriteStream {
    let name = ttstr::from(name);
    let modestr = ttstr::from(modestr);
    types::TJSTextWriteStream(unsafe { TVPCreateTextStreamForWrite(&name, &modestr) })
}

#[cfg(feature = "com")]
pub fn create_binary_stream_for_read(
    name: &str,
    modestr: &str,
) -> std::io::Result<com::IStreamWrapper> {
    use std::io::{Seek, SeekFrom};
    let mut stream = com::IStreamWrapper(match create_istream(name, TJS_BS_READ as u32) {
        Some(s) => s,
        None => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("Failed to open file: {name}"),
            ));
        }
    });
    if let Some(ofs) = modestr.find('o') {
        let digit_chars: Vec<_> = modestr.as_bytes()[ofs + 1..]
            .iter()
            .take_while(|&&ch| ch.is_ascii_digit())
            .map(|&ch| (ch - b'0') as u64)
            .collect();
        let mut offset = 0u64;
        for digit in digit_chars {
            offset = offset.saturating_mul(10).saturating_add(digit);
        }
        stream.seek(SeekFrom::Start(offset))?;
    }
    Ok(stream)
}

#[cfg(feature = "com")]
pub fn create_binary_stream_for_write(
    name: &str,
    modestr: &str,
) -> std::io::Result<com::IStreamWrapper> {
    use std::io::{Seek, SeekFrom};
    let mut off = None;
    let flags = if let Some(ofs) = modestr.find('o') {
        let digit_chars: Vec<_> = modestr.as_bytes()[ofs + 1..]
            .iter()
            .take_while(|&&ch| ch.is_ascii_digit())
            .map(|&ch| (ch - b'0') as u64)
            .collect();
        let mut offset = 0u64;
        for digit in digit_chars {
            offset = offset.saturating_mul(10).saturating_add(digit);
        }
        off = Some(offset);
        TJS_BS_UPDATE
    } else {
        TJS_BS_WRITE
    };
    let mut stream = com::IStreamWrapper(match create_istream(name, flags as u32) {
        Some(s) => s,
        None => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("Failed to open file: {name}"),
            ));
        }
    });
    if let Some(offset) = off {
        stream.seek(SeekFrom::Start(offset))?;
    }
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    // These tests only type-check macro expansions. They are deliberately not
    // executed because creating a TJS variant requires an initialized engine.
    #[allow(dead_code)]
    fn get_args_macro_typechecks() {
        fn accept_impl(args: &mut impl Tjs2Args) {
            let _ = (
                args.len(),
                args.is_empty(),
                args.as_ptr(),
                args.as_mut_ptr(),
            );
        }

        let mut fixed = tjs2_get_args!(12, "text");
        let _ = (fixed.len(), fixed.as_mut_ptr());
        accept_impl(&mut fixed);

        let values = vec![34_i64, 56_i64];
        let mut dynamic = tjs2_get_args!(12, *values, "text");
        let _ = (dynamic.len(), dynamic.as_mut_ptr());
        accept_impl(&mut dynamic);

        let mut erased: Box<dyn Tjs2Args> = if true {
            Box::new(fixed)
        } else {
            Box::new(dynamic)
        };
        let _ = (erased.len(), erased.is_empty(), erased.as_mut_ptr());
    }

    #[cfg(feature = "serde")]
    #[allow(dead_code)]
    fn serde_get_args_macro_typechecks() -> Result<(), ser::SerError> {
        let mut fixed = tjs2_serde_get_args!(12, "text")?;
        let _ = (fixed.len(), fixed.as_mut_ptr());

        let values = vec![34_i64, 56_i64];
        let mut dynamic = tjs2_serde_get_args!(12, *values, "text")?;
        let _ = (dynamic.len(), dynamic.as_mut_ptr());
        Ok(())
    }

    #[allow(dead_code)]
    fn register_var_macro_typechecks(
        foo_bar: *mut iTJSDispatch2,
        assign: *mut iTJSDispatch2,
        new_method: *mut iTJSDispatch2,
    ) {
        generate_origin_static_block!(foo_bar);
        generate_origin_static_block_on!("Array", assign);
        generate_origin_static_block_on!("Temporal.Now", new_method);

        let _: *mut iTJSDispatch2 = unsafe { ORIGIN_FOO_BAR };
        let _: *mut iTJSDispatch2 = unsafe { ORIGIN_ARRAY_ASSIGN };
        let _: *mut iTJSDispatch2 = unsafe { ORIGIN_TEMPORAL_NOW_NEW_METHOD };

        register_var!(case = camel, ignoreprop = true, foo_bar);
        unregister_var!(case = camel, ignoreprop = true, foo_bar);
        register_var!(ignoreprop = false, foo_bar);
        unregister_var!(ignoreprop = false, foo_bar);

        register_var_on!("Array", case = camel, ignoreprop = true, assign);
        unregister_var_on!("Array", case = camel, ignoreprop = true, assign);

        register_var_on!("Temporal.Now", case = camel, new_method);
        unregister_var_on!("Temporal.Now", case = camel, new_method);
    }

    #[allow(dead_code)]
    fn tjs2_function_this_typechecks() {
        #[tjs2_function]
        fn array_assign(#[tjs(this)] _this: *mut iTJSDispatch2) {}

        #[tjs2_function]
        fn array_push_val(#[tjs(this)] _this: *mut iTJSDispatch2, _val: i64, _opt: Option<i64>) {}

        let _ = create_array_assign;
        let _ = create_array_push_val;
    }

    #[allow(dead_code)]
    fn tjs2_get_object_typechecks() {
        let _: tTJSVariant = tjs2_get_object!("Array");
        let _: tTJSVariant = tjs2_get_object!("Temporal.Now");
        let _: tTJSVariant = tjs2_get_object!("&Foo.bar");
    }

    #[test]
    fn c_wstr_to_slice_matches_tjs_ws() {
        let ptr = tjs_w!("hello");
        let slice = unsafe { c_wstr_to_slice(ptr) };
        assert_eq!(slice, tjs_ws!("hello"));
        assert!(unsafe { c_wstr_to_slice(std::ptr::null()) }.is_empty());
    }
}
