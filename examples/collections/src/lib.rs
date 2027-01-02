use krkrz_plugin_base::param::TypeError;
use krkrz_plugin_base::{tp_stub::*, *};
use std::ops::{Bound, RangeBounds};
use std::ptr;
use std::str::FromStr;

mod array_files;
mod struct_files;

static mut GLOBAL_REF_COUNT_AT_INIT: tjs_int = 0;
static mut ARRAY_CLASS: Option<tTJSVariant> = None;
static mut DICT_CLASS: Option<tTJSVariant> = None;
static mut VEC_DEQUE_CLASS: Option<tTJSVariant> = None;
generate_origin_static_block!(b_tree_map, vec_deque);
generate_origin_static_block_on!("Array", assign, save_struct, assign_struct);

struct Ranges<T: FromStr = String>(Bound<T>, Bound<T>);

fn parse_range<T: FromStr>(s: &str) -> Result<Ranges<T>, String> {
    let s = s.trim();

    // Must match "..=" before ".." so "2..=3" isn't split by ".."
    let (start_str, end_str, inclusive) = if let Some((start, end)) = s.split_once("..=") {
        (start.trim(), end.trim(), true)
    } else if let Some((start, end)) = s.split_once("..") {
        (start.trim(), end.trim(), false)
    } else {
        return Err(format!(
            "Invalid range expression '{s}': expected '..' or '..='"
        ));
    };

    let start = if start_str.is_empty() {
        Bound::Unbounded
    } else {
        let val = start_str
            .parse::<T>()
            .map_err(|_| format!("Invalid range start value: '{start_str}'"))?;
        Bound::Included(val)
    };

    let end = if end_str.is_empty() {
        if inclusive {
            return Err("Inclusive range '..=' requires an end value".to_string());
        }
        Bound::Unbounded
    } else {
        let val = end_str
            .parse::<T>()
            .map_err(|_| format!("Invalid range end value: '{end_str}'"))?;
        if inclusive {
            Bound::Included(val)
        } else {
            Bound::Excluded(val)
        }
    };

    Ok(Ranges(start, end))
}

impl<T: FromStr> RangeBounds<T> for Ranges<T> {
    fn start_bound(&self) -> Bound<&T> {
        self.0.as_ref()
    }
    fn end_bound(&self) -> Bound<&T> {
        self.1.as_ref()
    }
    fn contains<U>(&self, item: &U) -> bool
    where
        T: PartialOrd<U>,
        U: ?Sized + PartialOrd<T>,
    {
        (self.0.as_ref(), self.1.as_ref()).contains(item)
    }
}

enum Error {
    String(String),
    Type(TypeError),
}

impl From<String> for Error {
    fn from(value: String) -> Self {
        Error::String(value)
    }
}

impl From<TypeError> for Error {
    fn from(value: TypeError) -> Self {
        Error::Type(value)
    }
}

impl From<&str> for Error {
    fn from(value: &str) -> Self {
        Error::String(value.to_string())
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::String(s) => f.write_str(s),
            Error::Type(e) => std::fmt::Display::fmt(e, f),
        }
    }
}

impl<'a> TjsParam<'a> for Ranges<String> {
    type Error = Error;
    fn to_param(param: &'a mut tTJSVariant) -> Result<Self, Self::Error> {
        Ok(parse_range(&parse_key(param))?)
    }
}

struct BTreeMap(std::collections::BTreeMap<String, tTJSVariant>);

fn parse_key(key: &mut tTJSVariant) -> String {
    if !key.is_string() {
        key.to_string();
    }
    ttstr::from(key.as_string_no_add_ref()).to_string()
}

#[Tjs2Class]
#[tjs(dispatch, no_prop_get_method)]
impl BTreeMap {
    fn new() -> Self {
        Self(Default::default())
    }

    fn append(&mut self, another: &mut tTJSVariant) {
        if !Self::is_instance_of2(another) {
            throw_exception_message("another is not BTreeMap.");
        }
        self.0.append(&mut Self::get_ref2(another).0)
    }

    fn clear(&mut self) {
        self.0.clear()
    }

    fn contains_key(&self, key: &mut tTJSVariant) -> bool {
        self.0.contains_key(&parse_key(key))
    }

    fn for_each(&self, callback: &mut tTJSVariant) {
        let mut callback = callback.as_object_closure2();
        let mut res = tTJSVariant::new();
        for (k, v) in self.0.iter() {
            let mut k = tTJSVariant::from(k);
            let mut v = v.clone();
            let mut args = [(&mut k) as *mut _, (&mut v) as *mut _];
            let r = unsafe {
                callback.func_call(
                    0,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    &mut res,
                    args.len() as i32,
                    args.as_mut_ptr(),
                    ptr::null_mut(),
                )
            };
            if TJS_FAILED(r) {
                throw_exception_message!("Failed to call callback method: {}", r);
            }
            if res.is_integer() && res.as_integer() == 0 {
                return;
            }
        }
    }

    fn get(&self, key: &mut tTJSVariant) -> Option<&tTJSVariant> {
        self.0.get(&parse_key(key))
    }

    fn insert(&mut self, key: &mut tTJSVariant, value: &mut tTJSVariant) -> tTJSVariant {
        self.0
            .insert(parse_key(key), value.clone())
            .unwrap_or_default()
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn len(&self) -> u128 {
        self.0.len() as u128
    }

    fn range(&self, range: Ranges<String>) -> tTJSVariant {
        let my = Self(
            self.0
                .range(range)
                .map(|(a, b)| (a.clone(), b.clone()))
                .collect(),
        );
        let t = Self::create(my);
        let r = tTJSVariant::from(t);
        unsafe { (*t).release() };
        r
    }

    fn remove(&mut self, key: &mut tTJSVariant) -> tTJSVariant {
        self.0.remove(&parse_key(key)).unwrap_or_default()
    }

    fn to_dict(&self) -> tTJSVariant {
        let mut d = tTJSVariant::new();
        let s = ttstr::from(tjs_w!("return new Dictionary();"));
        unsafe { TVPExecuteScript(&s, &mut d) };
        let o = d.as_object_no_add_ref();
        for (k, v) in self.0.iter() {
            let t = ttstr::from(k);
            let re =
                unsafe { (*o).prop_set(TJS_MEMBERENSURE as u32, t.c_str(), ptr::null_mut(), v, o) };
            if TJS_FAILED(re) {
                throw_exception_message!("Failed to set member {} on dict: {}", k, re);
            }
        }
        d
    }

    #[tjs(object_dispatch)]
    fn prop_get(
        &self,
        _flag: tjs_uint32,
        membername: *const tjs_char,
        _hint: *mut tjs_uint32,
        result: *mut tTJSVariant,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        if membername.is_null() {
            return TJS_E_NOTIMPL;
        }
        if !result.is_null() {
            let result = unsafe { &mut *result };
            let s = ttstr::from(membername).to_string();
            match self.0.get(&s) {
                Some(s) => result.assign(s),
                None => result.assign(()),
            };
        }
        TJS_S_OK
    }

    #[tjs(object_dispatch)]
    fn prop_set(
        &mut self,
        _flag: tjs_uint32,
        membername: *const tjs_char,
        _hint: *mut tjs_uint32,
        param: *const tTJSVariant,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        if membername.is_null() {
            return TJS_E_NOTIMPL;
        }
        let s = ttstr::from(membername).to_string();
        if param.is_null() {
            self.0.insert(s, tTJSVariant::new());
        } else {
            self.0.insert(s, tTJSVariant::from(unsafe { &*param }));
        }
        TJS_S_OK
    }

    #[tjs(object_dispatch)]
    fn delete_member(
        &mut self,
        _flag: tjs_uint32,
        membername: *const tjs_char,
        _hint: *mut tjs_uint32,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        if membername.is_null() {
            return TJS_E_NOTIMPL;
        }
        let key = ttstr::from(membername).to_string();
        match self.0.remove(&key) {
            Some(_) => TJS_S_OK,
            None => TJS_E_MEMBERNOTFOUND,
        }
    }

    #[tjs(object_dispatch)]
    fn enum_members(
        &self,
        flag: tjs_uint32,
        callback: *mut tTJSVariantClosure,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        if callback.is_null() {
            return TJS_E_INVALIDPARAM;
        }
        // Disable this check because Array.assign use TJS_IGNOREPROP
        // if flag & (TJS_IGNOREPROP as u32) != 0 {
        //     return TJS_E_NOTIMPL;
        // }
        let novalue = flag & (TJS_ENUM_NO_VALUE as u32) != 0;
        let mut res = tTJSVariant::new();
        let callback_cb = |args: &mut [*mut tTJSVariant], res: &mut tTJSVariant| -> tjs_error {
            unsafe {
                (*callback).func_call(
                    0,
                    ptr::null(),
                    ptr::null_mut(),
                    res,
                    args.len() as i32,
                    args.as_mut_ptr(),
                    ptr::null_mut(),
                )
            }
        };
        for (k, v) in self.0.iter() {
            let k = k.as_str();
            let r = if novalue {
                let mut args = tjs2_get_args!(k, 0);
                callback_cb(args.as_mut_slice(), &mut res)
            } else {
                let mut args = tjs2_get_args!(k, 0, v);
                callback_cb(args.as_mut_slice(), &mut res)
            };
            if TJS_FAILED(r) {
                return r;
            }
            if res.is_integer() && res.as_integer() == 0 {
                break;
            }
        }
        TJS_S_OK
    }

    #[tjs(object_dispatch)]
    fn get_count(
        &self,
        result: *mut tjs_int,
        membername: *const tjs_char,
        _hint: *mut tjs_uint32,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        if !membername.is_null() {
            return TJS_E_NOTIMPL;
        }
        if result.is_null() {
            return TJS_E_INVALIDPARAM;
        }
        match tjs_int::try_from(self.0.len()) {
            Ok(len) => {
                unsafe { *result = len };
                TJS_S_OK
            }
            Err(_) => {
                throw_exception_message!(
                    "Collection size exceeds i32::MAX. Use len() call istead."
                );
            }
        }
    }
}

thread_local! {
    static SPLIT_HOOK_CALLBACK: std::cell::Cell<Option<*mut (dyn FnMut(usize, tTJSVariant) + 'static)>> =
        const { std::cell::Cell::new(None) };
}

unsafe extern "C-unwind" fn hook_prop_set_by_num(
    _this: *mut iTJSDispatch2,
    _flag: tjs_uint32,
    num: tjs_int,
    param: *const tTJSVariant,
    _objthis: *mut iTJSDispatch2,
) -> tjs_error {
    let Ok(index) = usize::try_from(num) else {
        return TJS_E_MEMBERNOTFOUND;
    };
    let Some(cb) = SPLIT_HOOK_CALLBACK.with(|c| c.get()) else {
        return TJS_E_FAIL;
    };
    let val = if param.is_null() {
        tTJSVariant::new()
    } else {
        tTJSVariant::from(unsafe { &*param })
    };
    unsafe { (*cb)(index, val) };
    TJS_S_OK
}

struct VtableGuard {
    array: *mut iTJSDispatch2,
    orig_vtable: *const iTJSDispatch2__bindgen_vtable,
    prev_callback: Option<*mut (dyn FnMut(usize, tTJSVariant) + 'static)>,
    _patched_vtable: Box<iTJSDispatch2__bindgen_vtable>,
}

impl Drop for VtableGuard {
    fn drop(&mut self) {
        SPLIT_HOOK_CALLBACK.with(|c| c.set(self.prev_callback));
        unsafe { (*self.array).vtable_ = self.orig_vtable };
    }
}

fn split_with_regexp(
    pattern: &mut tTJSVariant,
    string: &ttstr,
    purgeempty: bool,
    mut on_set_by_num: impl FnMut(usize, tTJSVariant),
) {
    let array_cls_ptr = unsafe {
        (*ptr::addr_of!(ARRAY_CLASS))
            .as_ref()
            .expect("Array class is not initialized")
            .as_object_no_add_ref()
    };
    let mut real_array: *mut iTJSDispatch2 = ptr::null_mut();
    let hr = unsafe {
        (*array_cls_ptr).create_new(
            0,
            ptr::null(),
            ptr::null_mut(),
            &mut real_array,
            0,
            ptr::null_mut(),
            array_cls_ptr,
        )
    };
    if TJS_FAILED(hr) || real_array.is_null() {
        throw_exception_message!("Failed to create Array instance: {hr}");
    }
    let real_array_var = tTJSVariant::from(real_array);
    unsafe { (*real_array).release() };
    let real_array = real_array_var.as_object_no_add_ref();

    let orig_vtable = unsafe { (*real_array).vtable_ };
    let mut patched_vtable = Box::new(unsafe { ptr::read(orig_vtable) });
    patched_vtable.iTJSDispatch2_PropSetByNum = hook_prop_set_by_num;
    let patched_ptr: *const iTJSDispatch2__bindgen_vtable = &*patched_vtable;

    let callback_ref: &mut dyn FnMut(usize, tTJSVariant) = &mut on_set_by_num;
    let callback_ptr: *mut (dyn FnMut(usize, tTJSVariant) + 'static) =
        unsafe { std::mem::transmute(callback_ref as *mut dyn FnMut(usize, tTJSVariant)) };
    let prev_callback = SPLIT_HOOK_CALLBACK.with(|c| c.replace(Some(callback_ptr)));
    unsafe { (*real_array).vtable_ = patched_ptr };
    let _guard = VtableGuard {
        array: real_array,
        orig_vtable,
        prev_callback,
        _patched_vtable: patched_vtable,
    };

    let mut string_var = tTJSVariant::from(string);
    let mut reserved = tTJSVariant::new();
    let mut purge_var = tTJSVariant::from(purgeempty as i32);
    let mut args = [
        pattern as *mut _,
        &mut string_var as *mut _,
        &mut reserved as *mut _,
        &mut purge_var as *mut _,
    ];
    let hr = unsafe {
        (*real_array).func_call(
            0,
            tjs_w!("split"),
            ptr::null_mut(),
            ptr::null_mut(),
            args.len() as i32,
            args.as_mut_ptr(),
            real_array,
        )
    };
    if TJS_FAILED(hr) {
        throw_exception_message!("Failed to call Array.split: {hr}");
    }
}

fn array_split<C>(
    ctx: &mut C,
    pattern: &mut tTJSVariant,
    string: &ttstr,
    purgeempty: bool,
    mut set_at: impl FnMut(&mut C, usize, tTJSVariant),
    mut push: impl FnMut(&mut C, tTJSVariant),
) {
    if pattern.is_object() {
        let obj = pattern.as_object_no_add_ref();
        if !obj.is_null() {
            let classid = unsafe { TJSFindNativeClassID(tjs_w!("RegExp")) };
            let mut ni: *mut iTJSNativeInstance = ptr::null_mut();
            let r = unsafe {
                (*obj).native_instance_support(TJS_NIS_GETINSTANCE as u32, classid, &mut ni)
            };
            if TJS_SUCCEEDED(r) {
                split_with_regexp(pattern, string, purgeempty, |index, value| {
                    set_at(ctx, index, value);
                });
                return;
            }
        }
    }

    let delim = ttstr::from(&*pattern);
    let s_len = string.length() as usize;
    let delim_len = delim.length() as usize;
    let s_slice = if s_len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(string.c_str(), s_len) }
    };
    let delim_slice = if delim_len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(delim.c_str(), delim_len) }
    };

    let mut start = 0usize;
    for (i, ch) in s_slice.iter().enumerate() {
        if delim_slice.contains(ch) {
            if !purgeempty || i != start {
                let part = ttstr::from((s_slice[start..].as_ptr(), (i - start) as std::ffi::c_int));
                push(ctx, tTJSVariant::from(&part));
            }
            start = i + 1;
        }
    }
    if !purgeempty || s_slice.len() != start {
        let part = ttstr::from((
            s_slice[start..].as_ptr(),
            (s_slice.len() - start) as std::ffi::c_int,
        ));
        push(ctx, tTJSVariant::from(&part));
    }
}

fn array_sort(
    items: &mut [tTJSVariant],
    order: Option<&mut tTJSVariant>,
    do_stable_sort: Option<bool>,
) {
    use std::cmp::Ordering;

    let do_stable_sort = do_stable_sort.unwrap_or(false);
    let mut sort_with = |cmp: &mut dyn FnMut(&tTJSVariant, &tTJSVariant) -> bool| {
        let mut ord = |a: &tTJSVariant, b: &tTJSVariant| {
            if cmp(a, b) {
                Ordering::Less
            } else if cmp(b, a) {
                Ordering::Greater
            } else {
                Ordering::Equal
            }
        };
        if do_stable_sort {
            items.sort_by(|a, b| ord(a, b));
        } else {
            items.sort_unstable_by(|a, b| ord(a, b));
        }
    };

    enum SortMode {
        NormalAsc,
        NormalDesc,
        NumericAsc,
        NumericDesc,
        StringAsc,
        StringDesc,
        Func,
    }

    let mode = match order.as_deref() {
        Some(v) if !v.is_void() => {
            if v.is_object() {
                SortMode::Func
            } else {
                let s = ttstr::from(v);
                let first = if s.length() > 0 {
                    unsafe { *s.c_str() }
                } else {
                    0
                };
                match char::from_u32(first as u32) {
                    Some('+') => SortMode::NormalAsc,
                    Some('-') => SortMode::NormalDesc,
                    Some('0') => SortMode::NumericAsc,
                    Some('9') => SortMode::NumericDesc,
                    Some('a') => SortMode::StringAsc,
                    Some('z') => SortMode::StringDesc,
                    _ => SortMode::NormalAsc,
                }
            }
        }
        _ => SortMode::NormalAsc,
    };

    match mode {
        SortMode::NormalAsc => sort_with(&mut |a, b| (&a.less(b)).into()),
        SortMode::NormalDesc => sort_with(&mut |a, b| (&a.greater(b)).into()),
        SortMode::NumericAsc => sort_with(&mut |a, b| {
            if a.is_string() && b.is_string() {
                let mut l = a.clone();
                let mut r = b.clone();
                l.tonumber();
                r.tonumber();
                (&l.less(&r)).into()
            } else {
                (&a.less(b)).into()
            }
        }),
        SortMode::NumericDesc => sort_with(&mut |a, b| {
            if a.is_string() && b.is_string() {
                let mut l = a.clone();
                let mut r = b.clone();
                l.tonumber();
                r.tonumber();
                (&l.greater(&r)).into()
            } else {
                (&a.greater(b)).into()
            }
        }),
        SortMode::StringAsc => sort_with(&mut |a, b| {
            if a.is_string() && b.is_string() {
                (&a.less(b)).into()
            } else {
                ttstr::from(a) < ttstr::from(b)
            }
        }),
        SortMode::StringDesc => sort_with(&mut |a, b| {
            if a.is_string() && b.is_string() {
                (&a.greater(b)).into()
            } else {
                ttstr::from(a) > ttstr::from(b)
            }
        }),
        SortMode::Func => {
            let clo_var = order.unwrap();
            let mut clo = clo_var.as_object_closure2();
            sort_with(&mut |a, b| {
                let mut res = tTJSVariant::new();
                let mut args = [a as *const _ as *mut _, b as *const _ as *mut _];
                let hr = unsafe {
                    clo.func_call(
                        0,
                        ptr::null(),
                        ptr::null_mut(),
                        &mut res,
                        2,
                        args.as_mut_ptr(),
                        ptr::null_mut(),
                    )
                };
                if TJS_FAILED(hr) {
                    throw_exception_message!("Failed to call sort comparator: {hr}");
                }
                (&res).into()
            });
        }
    }
}

fn assign_array<C>(
    ctx: &mut C,
    target: &mut tTJSVariant,
    mut push: impl FnMut(&mut C, tTJSVariant),
) {
    if !target.is_object() {
        throw_exception_message("Target is not an object");
    }
    let mut clo = target.as_object_closure2();
    let dsp = clo.select_object_no_add_ref();
    if dsp.is_null() {
        throw_null_access();
    }

    let is_array =
        unsafe { (*dsp).is_instance_of(0, ptr::null(), ptr::null_mut(), tjs_w!("Array"), dsp) }
            == TJS_S_TRUE;
    if is_array {
        let mut count = tTJSVariant::new();
        let r = unsafe { (*dsp).prop_get(0, tjs_w!("count"), ptr::null_mut(), &mut count, dsp) };
        if TJS_SUCCEEDED(r) {
            let c = count.as_integer() as i32;
            let mut item = tTJSVariant::new();
            for i in 0..c {
                let r = unsafe { (*dsp).prop_get_by_num(0, i, &mut item, dsp) };
                if TJS_FAILED(r) {
                    throw_exception_message!("Failed to get item {i}: {r}");
                }
                push(ctx, item.clone());
            }
            return;
        }
    }

    struct EnumCallback {
        on_push: *mut (dyn FnMut(tTJSVariant) + 'static),
    }

    impl TJSDispatch for EnumCallback {
        fn func_call(
            &mut self,
            _flag: tjs_uint32,
            _membername: *const tjs_char,
            _hint: *mut tjs_uint32,
            result: *mut tTJSVariant,
            numparams: tjs_int,
            param: *mut *mut tTJSVariant,
            _objthis: *mut iTJSDispatch2,
        ) -> tjs_error {
            if numparams < 3 {
                return TJS_E_BADPARAMCOUNT;
            }
            let flags = unsafe { (*(*param.add(1))).as_integer() } as u32;
            if flags & (TJS_HIDDENMEMBER as u32) == 0 {
                let key = tTJSVariant::from(unsafe { &*(*param) });
                let val = tTJSVariant::from(unsafe { &*(*param.add(2)) });
                unsafe {
                    (*self.on_push)(key);
                    (*self.on_push)(val);
                }
            }
            if !result.is_null() {
                unsafe { (*result).assign(1) };
            }
            TJS_S_OK
        }
    }

    let mut on_push_closure = |v: tTJSVariant| push(ctx, v);
    let on_push_ref: &mut dyn FnMut(tTJSVariant) = &mut on_push_closure;
    let on_push_ptr: *mut (dyn FnMut(tTJSVariant) + 'static) =
        unsafe { std::mem::transmute(on_push_ref as *mut dyn FnMut(tTJSVariant)) };
    let cb = tTJSDispatch::new(EnumCallback {
        on_push: on_push_ptr,
    });
    let cb_var = tTJSVariant::from(cb);
    unsafe { (*cb).release() };
    let cb = cb_var.as_object_no_add_ref();
    let mut enum_closure = tTJSVariantClosure::new(cb, ptr::null_mut());
    let hr = unsafe { (*dsp).enum_members(TJS_IGNOREPROP as u32, &mut enum_closure, dsp) };
    if TJS_FAILED(hr) {
        throw_exception_message!("Failed to enumerate members: {hr}");
    }
}

fn arr_assign_struct(
    target: &mut tTJSVariant,
    dict_class: &mut tTJSVariant,
    array_class: &mut tTJSVariant,
    mut on_push: impl FnMut(tTJSVariant),
) {
    struct StackGuard(*mut Vec<*mut iTJSDispatch2>);
    impl Drop for StackGuard {
        fn drop(&mut self) {
            unsafe { (*self.0).pop() };
        }
    }

    fn create_instance(class_var: &mut tTJSVariant, label: &str) -> tTJSVariant {
        if !class_var.is_object() {
            throw_exception_message!("{label} class is not an object");
        }
        let cls = class_var.as_object_no_add_ref();
        if cls.is_null() {
            throw_exception_message!("{label} class object is null");
        }
        let mut instance: *mut iTJSDispatch2 = ptr::null_mut();
        let hr = unsafe {
            (*cls).create_new(
                0,
                ptr::null(),
                ptr::null_mut(),
                &mut instance,
                0,
                ptr::null_mut(),
                cls,
            )
        };
        if TJS_FAILED(hr) || instance.is_null() {
            throw_exception_message!("Failed to create {label} instance: {hr}");
        }
        let var = tTJSVariant::from(instance);
        unsafe { (*instance).release() };
        var
    }

    fn clone_array_elements(
        src: *mut iTJSDispatch2,
        stack: &mut Vec<*mut iTJSDispatch2>,
        dict_class: &mut tTJSVariant,
        array_class: &mut tTJSVariant,
        on_item: &mut dyn FnMut(usize, tTJSVariant),
    ) {
        let mut count = tTJSVariant::new();
        let r = unsafe { (*src).prop_get(0, tjs_w!("count"), ptr::null_mut(), &mut count, src) };
        if TJS_FAILED(r) {
            throw_exception_message!("Failed to get array count: {r}");
        }
        let c = count.as_integer();
        if c < 0 {
            throw_exception_message!("Array count is negative");
        }
        stack.push(src);
        let _guard = StackGuard(stack);
        let mut item = tTJSVariant::new();
        for i in 0..c as usize {
            let r = unsafe { (*src).prop_get_by_num(0, i as tjs_int, &mut item, src) };
            if TJS_FAILED(r) {
                throw_exception_message!("Failed to get item {i}: {r}");
            }
            let cloned = clone_value(&item, unsafe { &mut *_guard.0 }, dict_class, array_class);
            on_item(i, cloned);
        }
    }

    fn clone_dict_members(
        src: *mut iTJSDispatch2,
        dst: *mut iTJSDispatch2,
        stack: &mut Vec<*mut iTJSDispatch2>,
        dict_class: &mut tTJSVariant,
        array_class: &mut tTJSVariant,
    ) {
        struct EnumStructCallback {
            dst: *mut iTJSDispatch2,
            stack: *mut Vec<*mut iTJSDispatch2>,
            dict_class: *mut tTJSVariant,
            array_class: *mut tTJSVariant,
        }

        impl TJSDispatch for EnumStructCallback {
            fn func_call(
                &mut self,
                _flag: tjs_uint32,
                _membername: *const tjs_char,
                _hint: *mut tjs_uint32,
                result: *mut tTJSVariant,
                numparams: tjs_int,
                param: *mut *mut tTJSVariant,
                _objthis: *mut iTJSDispatch2,
            ) -> tjs_error {
                if numparams < 3 {
                    return TJS_E_BADPARAMCOUNT;
                }
                let flags = unsafe { (*(*param.add(1))).as_integer() } as u32;
                if flags & (TJS_HIDDENMEMBER as u32) == 0 {
                    let key = ttstr::from(unsafe { &*(*param) });
                    let val = unsafe { &*(*param.add(2)) };
                    let cloned = clone_value(
                        val,
                        unsafe { &mut *self.stack },
                        unsafe { &mut *self.dict_class },
                        unsafe { &mut *self.array_class },
                    );
                    let hr = unsafe {
                        (*self.dst).prop_set(
                            TJS_MEMBERENSURE as u32,
                            key.c_str(),
                            ptr::null_mut(),
                            &cloned,
                            self.dst,
                        )
                    };
                    if TJS_FAILED(hr) {
                        return hr;
                    }
                }
                if !result.is_null() {
                    unsafe { (*result).assign(1) };
                }
                TJS_S_OK
            }
        }

        stack.push(src);
        let _guard = StackGuard(stack);
        let cb = tTJSDispatch::new(EnumStructCallback {
            dst,
            stack: _guard.0,
            dict_class,
            array_class,
        });
        let cb_var = tTJSVariant::from(cb);
        unsafe { (*cb).release() };
        let cb = cb_var.as_object_no_add_ref();
        let mut enum_closure = tTJSVariantClosure::new(cb, ptr::null_mut());
        let hr = unsafe { (*src).enum_members(TJS_IGNOREPROP as u32, &mut enum_closure, src) };
        if TJS_FAILED(hr) {
            throw_exception_message!("Failed to enumerate dictionary members: {hr}");
        }
    }

    fn clone_value(
        value: &tTJSVariant,
        stack: &mut Vec<*mut iTJSDispatch2>,
        dict_class: &mut tTJSVariant,
        array_class: &mut tTJSVariant,
    ) -> tTJSVariant {
        if !value.is_object() {
            return value.clone();
        }
        let dsp = value.as_object_no_add_ref();
        if dsp.is_null() {
            return value.clone();
        }
        let is_dict = unsafe {
            (*dsp).is_instance_of(0, ptr::null(), ptr::null_mut(), tjs_w!("Dictionary"), dsp)
        } == TJS_S_TRUE;
        if is_dict {
            if stack.contains(&dsp) {
                return tTJSVariant::from(ptr::null_mut() as *mut iTJSDispatch2);
            }
            let new_dict_var = create_instance(dict_class, "dict");
            let new_dict = new_dict_var.as_object_no_add_ref();
            clone_dict_members(dsp, new_dict, stack, dict_class, array_class);
            return new_dict_var;
        }
        let is_array = unsafe {
            (*dsp).is_instance_of(0, ptr::null(), ptr::null_mut(), tjs_w!("Array"), dsp)
        } == TJS_S_TRUE;
        if is_array {
            if stack.contains(&dsp) {
                return tTJSVariant::from(ptr::null_mut() as *mut iTJSDispatch2);
            }
            let new_arr_var = create_instance(array_class, "array");
            let new_arr = new_arr_var.as_object_no_add_ref();
            clone_array_elements(dsp, stack, dict_class, array_class, &mut |idx, item| {
                let hr = unsafe {
                    (*new_arr).prop_set_by_num(
                        TJS_MEMBERENSURE as u32,
                        idx as tjs_int,
                        &item,
                        new_arr,
                    )
                };
                if TJS_FAILED(hr) {
                    throw_exception_message!("Failed to set array element {idx}: {hr}");
                }
            });
            return new_arr_var;
        }
        value.clone()
    }

    if !target.is_object() {
        throw_exception_message("Specify Dictionary or Array");
    }
    let mut clo = target.as_object_closure2();
    let dsp = clo.select_object_no_add_ref();
    if dsp.is_null() {
        throw_null_access();
    }
    let is_array = unsafe {
        (*dsp).is_instance_of(0, ptr::null(), ptr::null_mut(), tjs_w!("Array"), dsp)
    } == TJS_S_TRUE;
    if !is_array {
        throw_exception_message("target must be Array like.");
    }
    let mut stack = Vec::new();
    clone_array_elements(dsp, &mut stack, dict_class, array_class, &mut |_, item| {
        on_push(item);
    });
}

#[inline]
fn check_object_closure_add(owner: *mut iTJSDispatch2, val: &tTJSVariant) {
    if !owner.is_null() && val.is_object() {
        let clo = val.as_object_closure_no_add_ref();
        if clo.Object == owner {
            unsafe { (*owner).release() };
        }
        if clo.ObjThis == owner {
            unsafe { (*owner).release() };
        }
    }
}

#[inline]
fn check_object_closure_remove(owner: *mut iTJSDispatch2, val: &tTJSVariant) {
    if !owner.is_null() && val.is_object() {
        let clo = val.as_object_closure_no_add_ref();
        if clo.Object == owner {
            unsafe { (*owner).add_ref() };
        }
        if clo.ObjThis == owner {
            unsafe { (*owner).add_ref() };
        }
    }
}

struct WeakWrapper {
    target: *mut iTJSDispatch2,
}

impl TJSDispatch for WeakWrapper {
    fn func_call(
        &mut self,
        flag: tjs_uint32,
        membername: *const tjs_char,
        hint: *mut tjs_uint32,
        result: *mut tTJSVariant,
        numparams: tjs_int,
        param: *mut *mut tTJSVariant,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe {
            (*self.target).func_call(
                flag,
                membername,
                hint,
                result,
                numparams,
                param,
                self.target,
            )
        }
    }
    fn func_call_by_num(
        &mut self,
        flag: tjs_uint32,
        num: tjs_int,
        result: *mut tTJSVariant,
        numparams: tjs_int,
        param: *mut *mut tTJSVariant,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).func_call_by_num(flag, num, result, numparams, param, self.target) }
    }
    fn prop_get(
        &mut self,
        flag: tjs_uint32,
        membername: *const tjs_char,
        hint: *mut tjs_uint32,
        result: *mut tTJSVariant,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).prop_get(flag, membername, hint, result, self.target) }
    }
    fn prop_get_by_num(
        &mut self,
        flag: tjs_uint32,
        num: tjs_int,
        result: *mut tTJSVariant,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).prop_get_by_num(flag, num, result, self.target) }
    }
    fn prop_set(
        &mut self,
        flag: tjs_uint32,
        membername: *const tjs_char,
        hint: *mut tjs_uint32,
        param: *const tTJSVariant,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).prop_set(flag, membername, hint, param, self.target) }
    }
    fn prop_set_by_num(
        &mut self,
        flag: tjs_uint32,
        num: tjs_int,
        param: *const tTJSVariant,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).prop_set_by_num(flag, num, param, self.target) }
    }
    fn get_count(
        &mut self,
        result: *mut tjs_int,
        membername: *const tjs_char,
        hint: *mut tjs_uint32,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).get_count(result, membername, hint, self.target) }
    }
    fn get_count_by_num(
        &mut self,
        result: *mut tjs_int,
        num: tjs_int,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).get_count_by_num(result, num, self.target) }
    }
    fn prop_set_by_vs(
        &mut self,
        flag: tjs_uint32,
        membername: *mut tTJSVariantString,
        param: *const tTJSVariant,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).prop_set_by_vs(flag, membername, param, self.target) }
    }
    fn enum_members(
        &mut self,
        flag: tjs_uint32,
        callback: *mut tTJSVariantClosure,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).enum_members(flag, callback, self.target) }
    }
    fn delete_member(
        &mut self,
        flag: tjs_uint32,
        membername: *const tjs_char,
        hint: *mut tjs_uint32,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).delete_member(flag, membername, hint, self.target) }
    }
    fn delete_member_by_num(
        &mut self,
        flag: tjs_uint32,
        num: tjs_int,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).delete_member_by_num(flag, num, self.target) }
    }
    fn invalidate(
        &mut self,
        flag: tjs_uint32,
        membername: *const tjs_char,
        hint: *mut tjs_uint32,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).invalidate(flag, membername, hint, self.target) }
    }
    fn invalidate_by_num(
        &mut self,
        flag: tjs_uint32,
        num: tjs_int,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).invalidate_by_num(flag, num, self.target) }
    }
    fn is_valid(
        &mut self,
        flag: tjs_uint32,
        membername: *const tjs_char,
        hint: *mut tjs_uint32,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).is_valid(flag, membername, hint, self.target) }
    }
    fn is_valid_by_num(
        &mut self,
        flag: tjs_uint32,
        num: tjs_int,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).is_valid_by_num(flag, num, self.target) }
    }
    fn create_new(
        &mut self,
        flag: tjs_uint32,
        membername: *const tjs_char,
        hint: *mut tjs_uint32,
        result: *mut *mut iTJSDispatch2,
        numparams: tjs_int,
        param: *mut *mut tTJSVariant,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe {
            (*self.target).create_new(
                flag,
                membername,
                hint,
                result,
                numparams,
                param,
                self.target,
            )
        }
    }
    fn create_new_by_num(
        &mut self,
        flag: tjs_uint32,
        num: tjs_int,
        result: *mut *mut iTJSDispatch2,
        numparams: tjs_int,
        param: *mut *mut tTJSVariant,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe {
            (*self.target).create_new_by_num(flag, num, result, numparams, param, self.target)
        }
    }
    fn is_instance_of(
        &mut self,
        flag: tjs_uint32,
        membername: *const tjs_char,
        hint: *mut tjs_uint32,
        classname: *const tjs_char,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).is_instance_of(flag, membername, hint, classname, self.target) }
    }
    fn is_instance_of_by_num(
        &mut self,
        flag: tjs_uint32,
        num: tjs_int,
        classname: *const tjs_char,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).is_instance_of_by_num(flag, num, classname, self.target) }
    }
    fn operation(
        &mut self,
        flag: tjs_uint32,
        membername: *const tjs_char,
        hint: *mut tjs_uint32,
        result: *mut tTJSVariant,
        param: *const tTJSVariant,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).operation(flag, membername, hint, result, param, self.target) }
    }
    fn operation_by_num(
        &mut self,
        flag: tjs_uint32,
        num: tjs_int,
        result: *mut tTJSVariant,
        param: *const tTJSVariant,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { (*self.target).operation_by_num(flag, num, result, param, self.target) }
    }
    fn native_instance_support(
        &mut self,
        flag: tjs_uint32,
        classid: tjs_int32,
        pointer: *mut *mut iTJSNativeInstance,
    ) -> tjs_error {
        unsafe { (*self.target).native_instance_support(flag, classid, pointer) }
    }
    fn class_instance_info(
        &mut self,
        flag: tjs_uint32,
        num: tjs_uint,
        value: *mut tTJSVariant,
    ) -> tjs_error {
        unsafe { (*self.target).class_instance_info(flag, num, value) }
    }
}

struct VecDeque(std::collections::VecDeque<tTJSVariant>, *mut iTJSDispatch2);

#[Tjs2Class]
#[tjs(dispatch)]
impl VecDeque {
    // Keep same interface as Array
    #[tjs(skip)]
    fn record_owner(&mut self, owner: *mut iTJSDispatch2) {
        if self.1.is_null() && !owner.is_null() {
            self.1 = owner;
        }
    }

    #[tjs(skip)]
    fn clear_with_owner(&mut self, owner: *mut iTJSDispatch2) {
        let owner = if !owner.is_null() { owner } else { self.1 };
        if !owner.is_null() {
            for v in self.0.iter() {
                check_object_closure_remove(owner, v);
            }
        }
        self.0.clear();
    }

    #[tjs(skip)]
    fn set_slot(&mut self, owner: *mut iTJSDispatch2, index: usize, param: *const tTJSVariant) {
        self.record_owner(owner);
        if let Some(slot) = self.0.get_mut(index) {
            check_object_closure_remove(owner, slot);
            if param.is_null() {
                slot.assign(());
            } else {
                slot.assign(unsafe { &*param });
            }
            check_object_closure_add(owner, slot);
        } else {
            for _ in 0..(index - self.0.len()) {
                self.0.push_back(tTJSVariant::new());
            }
            let p = if param.is_null() {
                tTJSVariant::new()
            } else {
                tTJSVariant::from(unsafe { &*param })
            };
            check_object_closure_add(owner, &p);
            self.0.push_back(p);
        }
    }

    #[tjs(return_this)]
    fn load(&mut self, #[tjs(this)] this: *mut iTJSDispatch2, name: String, modestr: Option<String>) {
        let modestr = modestr.unwrap_or_default();
        self.clear_with_owner(this);
        array_files::load(
            &name,
            &modestr,
            &mut self.0,
            |arr, size| arr.reserve(size as usize),
            |arr, d| arr.push_back(d),
        );
    }
    #[tjs(rename = "load")]
    fn load2(name: String, modestr: Option<String>) -> Self {
        let modestr = modestr.unwrap_or_default();
        let mut obj = Self::new();
        array_files::load(
            &name,
            &modestr,
            &mut obj.0,
            |arr, size| arr.reserve(size as usize),
            |arr, d| arr.push_back(d),
        );
        obj
    }
    #[tjs(case = camel)]
    fn load_struct(
        name: String,
        mode: Option<String>,
        dict_obj: Option<&mut tTJSVariant>,
    ) -> struct_files::Result<tTJSVariant> {
        let mode = mode.unwrap_or_default();
        let mut self_obj = unsafe {
            (*ptr::addr_of!(VEC_DEQUE_CLASS))
                .as_ref()
                .expect("VecDeque class is not initialized")
                .clone()
        };
        match dict_obj {
            Some(obj) if obj.is_object() => {
                let parser = struct_files::Parser::new(&name, &mode, obj, &mut self_obj)?;
                parser.parse()
            }
            _ => {
                let mut dict_obj = unsafe {
                    (*ptr::addr_of!(DICT_CLASS))
                        .as_ref()
                        .expect("Dictionary class is not initialized")
                        .clone()
                };
                let parser = struct_files::Parser::new(&name, &mode, &mut dict_obj, &mut self_obj)?;
                parser.parse()
            }
        }
    }
    #[tjs(rename = "loadStruct")]
    #[inline(always)]
    fn load_struct2(
        &mut self,
        #[tjs(this)] this: *mut iTJSDispatch2,
        name: String,
        mode: Option<String>,
        dict_obj: Option<&mut tTJSVariant>,
    ) -> struct_files::Result<tTJSVariant> {
        self.clear_with_owner(this);
        Self::load_struct(name, mode, dict_obj)
    }
    #[tjs(return_this)]
    fn save(&self, name: String, mode: Option<String>) {
        let mode = mode.unwrap_or_default();
        array_files::save(&name, &mode, self.0.iter())
    }
    #[tjs(case = camel, return_this)]
    fn save_struct(
        &self,
        #[tjs(this)] this: *mut iTJSDispatch2,
        name: String,
        modestr: Option<String>,
    ) {
        save_struct_to(this, &name, modestr);
    }
    #[tjs(return_this)]
    fn split(
        &mut self,
        #[tjs(this)] this: *mut iTJSDispatch2,
        pattern: &mut tTJSVariant,
        string: ttstr,
        _reserved: Option<&mut tTJSVariant>,
        purgeempty: Option<bool>,
    ) {
        self.clear_with_owner(this);
        array_split(
            &mut self.0,
            pattern,
            &string,
            purgeempty.unwrap_or_default(),
            |arr, index, value| {
                if let Some(slot) = arr.get_mut(index) {
                    *slot = value;
                } else {
                    for _ in 0..(index - arr.len()) {
                        arr.push_back(tTJSVariant::new());
                    }
                    arr.push_back(value);
                }
            },
            |arr, value| arr.push_back(value),
        );
    }
    #[tjs(rename = "split")]
    fn split2(
        pattern: &mut tTJSVariant,
        string: ttstr,
        _reserved: Option<&mut tTJSVariant>,
        purgeempty: Option<bool>,
    ) -> Self {
        let mut t = Self::new();
        array_split(
            &mut t.0,
            pattern,
            &string,
            purgeempty.unwrap_or_default(),
            |arr, index, value| {
                if let Some(slot) = arr.get_mut(index) {
                    *slot = value;
                } else {
                    for _ in 0..(index - arr.len()) {
                        arr.push_back(tTJSVariant::new());
                    }
                    arr.push_back(value);
                }
            },
            |arr, value| arr.push_back(value),
        );
        t
    }
    fn join(
        &self,
        delimiter: ttstr,
        _reserved: Option<&mut tTJSVariant>,
        purgeempty: Option<bool>,
    ) -> ttstr {
        let purgeempty = purgeempty.unwrap_or_default();
        let mut first = true;
        let mut out = ttstr::new();
        for i in self.0.iter() {
            if purgeempty && i.is_void() {
                continue;
            }
            if !first {
                out += &delimiter;
            } else {
                first = false;
            }
            let s: ttstr = i.into();
            out += &s;
        }
        out
    }
    fn sort(&mut self, order: Option<&mut tTJSVariant>, do_stable_sort: Option<bool>) {
        array_sort(self.0.make_contiguous(), order, do_stable_sort)
    }
    fn reverse(&mut self) {
        self.0.make_contiguous().reverse();
    }
    #[tjs(return_this)]
    fn assign(&mut self, #[tjs(this)] this: *mut iTJSDispatch2, target: &mut tTJSVariant) {
        self.record_owner(this);
        self.clear_with_owner(this);
        assign_array(&mut self.0, target, |arr, v| {
            check_object_closure_add(this, &v);
            arr.push_back(v);
        });
    }
    #[tjs(rename = "assign")]
    fn assign2(target: &mut tTJSVariant) -> Self {
        let mut t = Self::new();
        assign_array(&mut t.0, target, |arr, v| arr.push_back(v));
        t
    }
    #[tjs(case = camel)]
    fn assign_struct(
        &mut self,
        #[tjs(this)] this: *mut iTJSDispatch2,
        target: &mut tTJSVariant,
        dict_obj: Option<&mut tTJSVariant>,
    ) {
        self.record_owner(this);
        self.clear_with_owner(this);
        let mut array_cls = unsafe {
            (*ptr::addr_of!(VEC_DEQUE_CLASS))
                .as_ref()
                .expect("VecDeque class is not initialized")
                .clone()
        };
        match dict_obj {
            Some(obj) if obj.is_object() => {
                arr_assign_struct(target, obj, &mut array_cls, |v| {
                    check_object_closure_add(this, &v);
                    self.0.push_back(v);
                });
            }
            _ => {
                let mut dict_cls = unsafe {
                    (*ptr::addr_of!(DICT_CLASS))
                        .as_ref()
                        .expect("Dictionary class is not initialized")
                        .clone()
                };
                arr_assign_struct(target, &mut dict_cls, &mut array_cls, |v| {
                    check_object_closure_add(this, &v);
                    self.0.push_back(v);
                });
            }
        }
    }
    #[tjs(rename = "assignStruct")]
    fn assign_struct2(target: &mut tTJSVariant, dict_obj: Option<&mut tTJSVariant>) -> Self {
        let mut t = Self::new();
        let mut array_cls = unsafe {
            (*ptr::addr_of!(VEC_DEQUE_CLASS))
                .as_ref()
                .expect("VecDeque class is not initialized")
                .clone()
        };
        match dict_obj {
            Some(obj) if obj.is_object() => {
                arr_assign_struct(target, obj, &mut array_cls, |v| t.0.push_back(v));
            }
            _ => {
                let mut dict_cls = unsafe {
                    (*ptr::addr_of!(DICT_CLASS))
                        .as_ref()
                        .expect("Dictionary class is not initialized")
                        .clone()
                };
                arr_assign_struct(target, &mut dict_cls, &mut array_cls, |v| t.0.push_back(v));
            }
        }
        t
    }
    fn clear(&mut self, #[tjs(this)] this: *mut iTJSDispatch2) {
        self.clear_with_owner(this);
    }

    #[tjs(rename = "count")]
    fn get_count2(&self) -> i64 {
        match i64::try_from(self.0.len()) {
            Ok(i) => i,
            Err(e) => {
                throw_exception_message!("VecDeque count exceeds i64::MAX: {}", e);
            }
        }
    }

    fn new() -> Self {
        Self(Default::default(), ptr::null_mut())
    }

    fn with_capacity(capacity: u128) -> Self {
        Self(
            std::collections::VecDeque::with_capacity(capacity as usize),
            ptr::null_mut(),
        )
    }

    fn append(&mut self, #[tjs(this)] this: *mut iTJSDispatch2, another: &mut tTJSVariant) {
        if !Self::is_instance_of2(another) {
            throw_exception_message("another is not VecDeque.");
        }
        self.record_owner(this);
        let another_obj = another.as_object_no_add_ref();
        let mut other = Self::get_ref2(another);
        while let Some(v) = other.0.pop_front() {
            check_object_closure_remove(another_obj, &v);
            check_object_closure_add(this, &v);
            self.0.push_back(v);
        }
    }

    fn get_back(&self) -> Option<&tTJSVariant> {
        self.0.back()
    }

    fn set_back(&mut self, #[tjs(this)] this: *mut iTJSDispatch2, v: &mut tTJSVariant) {
        self.record_owner(this);
        match self.0.back_mut() {
            Some(a) => {
                check_object_closure_remove(this, a);
                a.assign(&*v);
                check_object_closure_add(this, a);
            }
            None => {
                let val = v.clone();
                check_object_closure_add(this, &val);
                self.0.push_back(val);
            }
        }
    }

    fn capacity(&self) -> u128 {
        self.0.capacity() as u128
    }

    fn contains(&self, value: &mut tTJSVariant) -> bool {
        self.0.iter().any(|v| v.discern_compare(value))
    }

    fn find(&self, value: &mut tTJSVariant) -> i128 {
        self.0
            .iter()
            .position(|v| v.discern_compare(value))
            .map(|index| index as i128)
            .unwrap_or(-1)
    }

    fn get_front(&self) -> Option<&tTJSVariant> {
        self.0.front()
    }

    fn set_front(&mut self, #[tjs(this)] this: *mut iTJSDispatch2, v: &mut tTJSVariant) {
        self.record_owner(this);
        match self.0.front_mut() {
            Some(a) => {
                check_object_closure_remove(this, a);
                a.assign(&*v);
                check_object_closure_add(this, a);
            }
            None => {
                let val = v.clone();
                check_object_closure_add(this, &val);
                self.0.push_front(val);
            }
        }
    }

    fn get(&self, index: u128) -> Option<&tTJSVariant> {
        self.0.get(index as usize)
    }

    fn len(&self) -> u128 {
        self.0.len() as u128
    }

    fn pop_back(&mut self, #[tjs(this)] this: *mut iTJSDispatch2) -> tTJSVariant {
        match self.0.pop_back() {
            Some(v) => {
                check_object_closure_remove(this, &v);
                v
            }
            None => tTJSVariant::new(),
        }
    }

    fn pop_front(&mut self, #[tjs(this)] this: *mut iTJSDispatch2) -> tTJSVariant {
        match self.0.pop_front() {
            Some(v) => {
                check_object_closure_remove(this, &v);
                v
            }
            None => tTJSVariant::new(),
        }
    }

    fn push_back(&mut self, #[tjs(this)] this: *mut iTJSDispatch2, value: &mut tTJSVariant) {
        self.record_owner(this);
        let val = value.clone();
        check_object_closure_add(this, &val);
        self.0.push_back(val);
    }

    fn push_front(&mut self, #[tjs(this)] this: *mut iTJSDispatch2, value: &mut tTJSVariant) {
        self.record_owner(this);
        let val = value.clone();
        check_object_closure_add(this, &val);
        self.0.push_front(val);
    }

    fn set(&mut self, #[tjs(this)] this: *mut iTJSDispatch2, index: u128, value: &mut tTJSVariant) {
        self.set_slot(this, index as usize, value);
    }

    fn to_array(&self) -> tTJSVariant {
        let mut d = tTJSVariant::new();
        let s = ttstr::from(tjs_w!("return new Array();"));
        unsafe { TVPExecuteScript(&s, &mut d) };
        let o = d.as_object_no_add_ref();
        for i in self.0.iter() {
            let mut i = i.clone();
            let mut args = [&mut i as *mut _];
            let re = unsafe {
                (*o).func_call(
                    0,
                    tjs_w!("add"),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    args.len() as i32,
                    args.as_mut_ptr(),
                    o,
                )
            };
            if TJS_FAILED(re) {
                throw_exception_message!("Failed to add item to array: {re}");
            }
        }
        d
    }

    #[tjs(object_dispatch)]
    fn prop_get(
        &self,
        _flag: tjs_uint32,
        membername: *const tjs_char,
        _hint: *mut tjs_uint32,
        result: *mut tTJSVariant,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        if membername.is_null() {
            return TJS_E_NOTIMPL;
        }
        if !result.is_null() {
            let result = unsafe { &mut *result };
            let s = ttstr::from(membername).to_string();
            match s.parse::<usize>() {
                Ok(index) => {
                    match self.0.get(index) {
                        Some(r) => result.assign(r),
                        None => result.assign(()),
                    };
                    TJS_S_OK
                }
                Err(_) => TJS_E_MEMBERNOTFOUND,
            }
        } else {
            TJS_S_OK
        }
    }
    #[tjs(object_dispatch)]
    fn prop_get_by_num(
        &self,
        _flag: tjs_uint32,
        num: tjs_int,
        result: *mut tTJSVariant,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        if !result.is_null() {
            let result = unsafe { &mut *result };
            match usize::try_from(num) {
                Ok(index) => {
                    match self.0.get(index) {
                        Some(r) => result.assign(r),
                        None => result.assign(()),
                    };
                    TJS_S_OK
                }
                Err(_) => TJS_E_MEMBERNOTFOUND,
            }
        } else {
            TJS_S_OK
        }
    }
    #[tjs(object_dispatch)]
    fn prop_set(
        &mut self,
        _flag: tjs_uint32,
        membername: *const tjs_char,
        _hint: *mut tjs_uint32,
        param: *const tTJSVariant,
        objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        if membername.is_null() {
            return TJS_E_NOTIMPL;
        }
        let s = ttstr::from(membername).to_string();
        let index = match s.parse::<usize>() {
            Ok(i) => i,
            Err(_) => {
                return TJS_E_MEMBERNOTFOUND;
            }
        };
        self.set_slot(objthis, index, param);
        TJS_S_OK
    }
    #[tjs(object_dispatch)]
    fn prop_set_by_num(
        &mut self,
        _flag: tjs_uint32,
        num: tjs_int,
        param: *const tTJSVariant,
        objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        let index = match usize::try_from(num) {
            Ok(i) => i,
            Err(_) => {
                return TJS_E_MEMBERNOTFOUND;
            }
        };
        self.set_slot(objthis, index, param);
        TJS_S_OK
    }
    #[tjs(object_dispatch)]
    fn invalidate(
        &mut self,
        _flag: tjs_uint32,
        membername: *const tjs_char,
        _hint: *mut tjs_uint32,
        objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        if membername.is_null() {
            self.clear_with_owner(objthis);
        }
        TJS_S_OK
    }

    #[tjs(object_dispatch)]
    fn get_count(
        &self,
        result: *mut tjs_int,
        membername: *const tjs_char,
        _hint: *mut tjs_uint32,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        if !membername.is_null() {
            return TJS_E_NOTIMPL;
        }
        if result.is_null() {
            return TJS_E_INVALIDPARAM;
        }
        match tjs_int::try_from(self.0.len()) {
            Ok(len) => {
                unsafe { *result = len };
                TJS_S_OK
            }
            Err(_) => {
                throw_exception_message!(
                    "Collection size exceeds i32::MAX. Use len() call istead."
                );
            }
        }
    }

    #[tjs(object_dispatch = "is_instance_of")]
    fn object_is_instance_of(
        &self,
        _flag: tjs_uint32,
        membername: *const tjs_char,
        _hint: *mut tjs_uint32,
        classname: *const tjs_char,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        if membername.is_null() && !classname.is_null() {
            if unsafe { c_wstr_to_slice(classname) } == tjs_ws!("Array") {
                return TJS_S_TRUE;
            }
            return TJS_S_FALSE;
        }
        TJS_E_MEMBERNOTFOUND
    }

    #[tjs(object_dispatch)]
    fn class_instance_info(
        &self,
        flag: tjs_uint32,
        num: tjs_uint,
        value: *mut tTJSVariant,
    ) -> tjs_error {
        if flag == TJS_CII_GET as tjs_uint32 && num == 1 {
            if let Some(value) = unsafe { value.as_mut() } {
                value.assign(tjs_w!("Array"));
                return TJS_S_OK;
            }
        }
        TJS_E_FAIL
    }

    fn weak(&self, #[tjs(this)] this: *mut iTJSDispatch2) -> tTJSVariant {
        if this.is_null() {
            return tTJSVariant::new();
        }
        let w = tTJSDispatch::new(WeakWrapper { target: this });
        let var = tTJSVariant::from(w);
        unsafe { (*w).release() };
        var
    }

    #[tjs(class_dispatch = "is_instance_of")]
    fn class_is_instance_of(
        _flag: tjs_uint32,
        membername: *const tjs_char,
        _hint: *mut tjs_uint32,
        classname: *const tjs_char,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        if membername.is_null() && !classname.is_null() {
            if unsafe { c_wstr_to_slice(classname) } == tjs_ws!("Array") {
                return TJS_S_TRUE;
            }
            return TJS_S_FALSE;
        }
        TJS_E_MEMBERNOTFOUND
    }
}

impl Drop for VecDeque {
    fn drop(&mut self) {
        #[cfg(feature = "drop")]
        log!("VecDeque dropped {}.", self.0.len());
        if !self.1.is_null() {
            let owner = self.1;
            unsafe { (*owner).add_ref() };
            self.clear_with_owner(owner);
            unsafe { (*owner).release() };
        }
    }
}

#[tjs2_function]
fn array_assign(#[tjs(this)] this: *mut iTJSDispatch2, target: &mut tTJSVariant) {
    if target.is_object() {
        let obj = target.as_object_no_add_ref();
        if !obj.is_null() {
            let array_id = unsafe { TJSFindNativeClassID(tjs_w!("Array")) };
            let mut ni: *mut iTJSNativeInstance = ptr::null_mut();
            let r = unsafe {
                (*obj).native_instance_support(TJS_NIS_GETINSTANCE as u32, array_id, &mut ni)
            };
            if TJS_FAILED(r) {
                // Add support class which inherited from Array
                let r = unsafe {
                    (*obj).is_instance_of(0, ptr::null(), ptr::null_mut(), tjs_w!("Array"), obj)
                };
                if r == TJS_S_TRUE {
                    let mut count = tTJSVariant::new();
                    let r = unsafe {
                        (*obj).prop_get(0, tjs_w!("count"), ptr::null_mut(), &mut count, obj)
                    };
                    if TJS_SUCCEEDED(r) {
                        let c = count.as_integer() as i32;
                        let r = unsafe {
                            (*this).func_call(
                                0,
                                tjs_w!("clear"),
                                ptr::null_mut(),
                                ptr::null_mut(),
                                0,
                                ptr::null_mut(),
                                this,
                            )
                        };
                        if TJS_FAILED(r) {
                            throw_exception_message!("Failed to clear array: {r}");
                        }
                        let mut item = tTJSVariant::new();
                        for i in 0..c {
                            let r = unsafe { (*obj).prop_get_by_num(0, i, &mut item, obj) };
                            if TJS_FAILED(r) {
                                throw_exception_message!("Failed to get item {i}: {r}");
                            }
                            let mut args = [&mut item as *mut _];
                            let r = unsafe {
                                (*this).func_call(
                                    0,
                                    tjs_w!("add"),
                                    ptr::null_mut(),
                                    ptr::null_mut(),
                                    args.len() as i32,
                                    args.as_mut_ptr(),
                                    this,
                                )
                            };
                            if TJS_FAILED(r) {
                                throw_exception_message!("Failed to add item {i}: {r}");
                            }
                        }
                        return;
                    }
                }
            }
        }
    }
    let mut args = [target as *mut _];
    let r = unsafe {
        (*ORIGIN_ARRAY_ASSIGN).func_call(
            0,
            ptr::null(),
            ptr::null_mut(),
            ptr::null_mut(),
            args.len() as i32,
            args.as_mut_ptr(),
            this,
        )
    };
    if TJS_FAILED(r) {
        throw_exception_message!("Failed to call original Array.assign: {r}");
    }
}

fn save_struct_to(this: *mut iTJSDispatch2, name: &str, modestr: Option<String>) {
    let modestr = modestr.unwrap_or_default();
    let res = if modestr.contains('b') {
        struct_files::BinaryDumper::new(name, &modestr).and_then(|d| d.dump(this))
    } else {
        struct_files::TextDumper::new(name, &modestr).dump(this)
    };
    if let Err(e) = res {
        throw_exception_message!("Failed to save struct to {name}: {e}");
    }
}

#[tjs2_function]
#[tjs(return_this)]
fn array_save_struct(#[tjs(this)] this: *mut iTJSDispatch2, name: String, modestr: Option<String>) {
    save_struct_to(this, &name, modestr);
}

#[tjs2_function]
fn array_assign_struct(#[tjs(this)] this: *mut iTJSDispatch2, target: &mut tTJSVariant) {
    let r = unsafe {
        (*this).func_call(
            0,
            tjs_w!("clear"),
            ptr::null_mut(),
            ptr::null_mut(),
            0,
            ptr::null_mut(),
            this,
        )
    };
    if TJS_FAILED(r) {
        throw_exception_message!("Failed to clear array: {r}");
    }
    let mut dict_cls = unsafe {
        (*ptr::addr_of!(DICT_CLASS))
            .as_ref()
            .expect("Dictionary class is not initialized")
            .clone()
    };
    let mut array_cls = unsafe {
        (*ptr::addr_of!(ARRAY_CLASS))
            .as_ref()
            .expect("Array class is not initialized")
            .clone()
    };
    let mut idx: tjs_int = 0;
    arr_assign_struct(target, &mut dict_cls, &mut array_cls, |item| {
        let hr = unsafe { (*this).prop_set_by_num(TJS_MEMBERENSURE as u32, idx, &item, this) };
        if TJS_FAILED(hr) {
            throw_exception_message!("Failed to set array element {idx}: {hr}");
        }
        idx += 1;
    });
}

#[unsafe(export_name = "V2Link")]
unsafe extern "system-unwind" fn v2_link(exporter: *mut iTVPFunctionExporter) -> i32 {
    unsafe { TVPInitImportStub(exporter) };
    unsafe {
        ARRAY_CLASS = Some(tjs2_get_object!("Array"));
        DICT_CLASS = Some(tjs2_get_object!("Dictionary"));
    }
    let b_tree_map = BTreeMap::create_native_class().1;
    let vec_deque = VecDeque::create_native_class().1;
    unsafe { VEC_DEQUE_CLASS = Some(tTJSVariant::from(vec_deque)) };
    let assign = create_array_assign();
    let save_struct = create_array_save_struct();
    let assign_struct = create_array_assign_struct();
    register_var!(b_tree_map, vec_deque);
    register_var_on!("Array", case = camel, assign, save_struct, assign_struct);
    unsafe { GLOBAL_REF_COUNT_AT_INIT = TVPPluginGlobalRefCount };
    0
}

#[unsafe(export_name = "V2Unlink")]
unsafe extern "system-unwind" fn v2_unlink() -> i32 {
    if unsafe { TVPPluginGlobalRefCount > GLOBAL_REF_COUNT_AT_INIT } {
        log!("[collections]Can not unlink plugin");
        return TJS_E_FAIL;
    }
    unregister_var!(b_tree_map, vec_deque);
    unregister_var_on!("Array", case = camel, assign, save_struct, assign_struct);
    unsafe {
        ARRAY_CLASS = None;
        DICT_CLASS = None;
        VEC_DEQUE_CLASS = None;
    }
    unsafe { TVPUninitImportStub() };
    0
}
