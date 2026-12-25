use anyhow::anyhow;
use krkrz_plugin_base::{tp_stub::*, types::*, *};

struct SimpleClass {}

impl SimpleClass {
    fn new() -> Self {
        Self {}
    }

    unsafe extern "C-unwind" fn new_ni() -> *mut iTJSNativeInstance {
        tTJSNativeInstance::new(Self::new())
    }
}

impl Drop for SimpleClass {
    fn drop(&mut self) {
        log!("[simple-class]Dropped")
    }
}

impl TJSNativeInstance for SimpleClass {
    fn construct(
        &mut self,
        numparams: tjs_int,
        _param: *mut *mut tTJSVariant,
        _tjs_obj: *mut iTJSDispatch2,
    ) -> tjs_error {
        log!("[simple-class]Construct: {numparams}");
        if numparams == 1 { TJS_E_FAIL } else { TJS_S_OK }
    }
    fn invalidate(&mut self) {
        log!("[simple-class]invalidate");
    }
}

unsafe extern "C-unwind" fn ncm_finalize(
    _result: *mut tTJSVariant,
    _numparams: tjs_int,
    _param: *mut *mut tTJSVariant,
    _tjs_obj: *mut iTJSDispatch2,
) -> tjs_error {
    log!("[simple-class]ncm_finalize");
    TJS_S_OK
}

static mut SIMPLE_CLASS_CID: tjs_int32 = -1;
static mut GLOBAL_REF_COUNT_AT_INIT: tjs_int = 0;
generate_origin_static_block!(
    simple_class,
    n_class,
    my_point,
    dispatch_point,
    dispatch_large
);

unsafe extern "C-unwind" fn ncm_construct(
    _result: *mut tTJSVariant,
    numparams: tjs_int,
    param: *mut *mut tTJSVariant,
    tjs_obj: *mut iTJSDispatch2,
) -> tjs_error {
    log!("[simple-class]ncm_construct");
    let mut _this: *mut iTJSNativeInstance = std::ptr::null_mut();
    let hr =
        unsafe { (*tjs_obj).native_instance_support(0x00000002, SIMPLE_CLASS_CID, &mut _this) };
    if TJS_FAILED(hr) {
        return TJS_E_NATIVECLASSCRASH;
    }
    if _this.is_null() {
        return TJS_E_NATIVECLASSCRASH;
    }
    unsafe { (*_this).construct(numparams, param, tjs_obj) }
}

unsafe extern "C-unwind" fn ncm_from(
    result: *mut tTJSVariant,
    _numparams: tjs_int,
    _param: *mut *mut tTJSVariant,
    _tjs_obj: *mut iTJSDispatch2,
) -> tjs_error {
    log!("[simple-class]ncm_from");
    let data = ttstr::from("return new SimpleClass();");
    unsafe {
        TVPExecuteScript(&data, result);
    }
    0
}

fn create_native_class() -> *mut iTJSDispatch2 {
    let classname: tTJSString = "SimpleClass".into();
    let classobj =
        unsafe { TJSCreateNativeClassForPlugin(&classname as *const _, Some(SimpleClass::new_ni)) }
            as *mut tTJSNativeClass;
    let name = classname.c_str();
    unsafe { SIMPLE_CLASS_CID = TJSRegisterNativeClass(name) };
    unsafe {
        TJSNativeClassSetClassID(classobj, SIMPLE_CLASS_CID);
    }
    let fnname: ttstr = "finalize".into();
    let fname = fnname.c_str();
    unsafe {
        TJSNativeClassRegisterNCM(
            classobj,
            fname,
            TJSCreateNativeClassMethod(Some(ncm_finalize)) as *mut _,
            name,
            tTJSNativeInstanceType_nitMethod,
            0,
        );
        TJSNativeClassRegisterNCM(
            classobj,
            name,
            TJSCreateNativeClassConstructor(Some(ncm_construct)) as *mut _,
            name,
            tTJSNativeInstanceType_nitClass,
            0,
        );
    }
    let fname = ttstr::from("from");
    let fname = fname.c_str();
    unsafe {
        TJSNativeClassRegisterNCM(
            classobj,
            fname,
            TJSCreateNativeClassConstructor(Some(ncm_from)) as *mut _,
            name,
            tTJSNativeInstanceType_nitClass,
            TJS_STATICMEMBER,
        );
    }
    classobj as *mut iTJSDispatch2
}

struct NClass {}

#[Tjs2Class]
impl NClass {
    fn new() -> Self {
        log!("NClass: created");
        Self {}
    }

    fn invalidate(&self) {
        log!("NClass: invalidate");
    }

    fn octet(&self, v: Octet) {
        log!("octet: {v}");
    }
}

impl Drop for NClass {
    fn drop(&mut self) {
        log!("NClass: Dropped");
    }
}

struct MyPoint {
    x: i64,
    y: i64,
}

#[Tjs2Class]
impl MyPoint {
    fn new(x: Option<i64>, y: Option<i64>) -> Self {
        Self {
            x: x.unwrap_or_default(),
            y: y.unwrap_or_default(),
        }
    }

    fn from(s: String) -> anyhow::Result<Self> {
        let mut s = s.split(',');
        let x = s.next().ok_or_else(|| anyhow!("x is missing"))?.parse()?;
        let y = s.next().ok_or_else(|| anyhow!("y is missing"))?.parse()?;
        Ok(Self { x, y })
    }

    fn get_x(&self) -> i64 {
        self.x
    }
    fn get_y(&self) -> i64 {
        self.y
    }
    fn set_x(&mut self, x: i64) {
        self.x = x;
    }
    fn set_y(&mut self, y: i64) {
        self.y = y;
    }
    #[tjs(case = camel)]
    fn to_string(&self) -> String {
        format!("{},{}", self.x, self.y)
    }
    fn xy(x: i64, y: i64) -> String {
        format!("{x},{y}")
    }
}

impl Drop for MyPoint {
    fn drop(&mut self) {
        log!("MyPoint: Dropped x={} y={}", self.x, self.y);
    }
}

struct DispatchPoint {
    x: i64,
    y: i64,
}

#[Tjs2Class]
#[tjs(dispatch)]
impl DispatchPoint {
    fn new(x: Option<i64>, y: Option<i64>) -> Self {
        Self {
            x: x.unwrap_or_default(),
            y: y.unwrap_or_default(),
        }
    }

    #[tjs(case = camel)]
    fn from_pair(x: i64, y: i64) -> Self {
        Self { x, y }
    }

    fn get_x(&self) -> i64 {
        self.x
    }
    fn set_x(&mut self, x: i64) {
        self.x = x;
    }
    fn get_y(&self) -> i64 {
        self.y
    }
    fn set_y(&mut self, y: i64) {
        self.y = y;
    }

    fn sum(&self) -> i64 {
        self.x + self.y
    }

    #[tjs(static_method)]
    fn dims() -> i64 {
        2
    }

    #[tjs(class_dispatch = "prop_get")]
    fn class_prop_get(
        _flag: tjs_uint32,
        membername: *const tjs_char,
        _hint: *mut tjs_uint32,
        result: *mut tTJSVariant,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        if membername.is_null() {
            return TJS_E_NOTIMPL;
        }
        if unsafe { c_wstr_to_slice(membername) } == tjs_ws!("dynamicTag") {
            if !result.is_null() {
                unsafe { (*result).assign("from_class_dispatch") };
            }
            return TJS_S_OK;
        }
        TJS_E_MEMBERNOTFOUND
    }

    #[tjs(object_dispatch)]
    fn prop_get(
        &mut self,
        _flag: tjs_uint32,
        membername: *const tjs_char,
        _hint: *mut tjs_uint32,
        result: *mut tTJSVariant,
        _objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        if membername.is_null() {
            return TJS_E_NOTIMPL;
        }
        if unsafe { c_wstr_to_slice(membername) } == tjs_ws!("dynamicValue") {
            if !result.is_null() {
                unsafe { (*result).assign(self.x + self.y) };
            }
            return TJS_S_OK;
        }
        TJS_E_MEMBERNOTFOUND
    }
}

impl Drop for DispatchPoint {
    fn drop(&mut self) {
        log!("DispatchPoint: Dropped x={} y={}", self.x, self.y);
    }
}

struct DispatchLarge {
    v: i64,
}

#[Tjs2Class]
#[tjs(dispatch)]
impl DispatchLarge {
    fn new(v: Option<i64>) -> Self {
        Self {
            v: v.unwrap_or_default(),
        }
    }
    fn get_p1(&self) -> i64 {
        self.v + 1
    }
    fn set_p1(&mut self, v: i64) {
        self.v = v;
    }
    fn get_p2(&self) -> i64 {
        self.v + 2
    }
    fn get_p3(&self) -> i64 {
        self.v + 3
    }
    fn get_p4(&self) -> i64 {
        self.v + 4
    }
    fn get_p5(&self) -> i64 {
        self.v + 5
    }
    fn get_p6(&self) -> i64 {
        self.v + 6
    }
    fn get_p7(&self) -> i64 {
        self.v + 7
    }
    fn get_p8(&self) -> i64 {
        self.v + 8
    }
    fn m1(&self) -> i64 {
        1
    }
    fn m2(&self) -> i64 {
        2
    }
    fn m3(&self) -> i64 {
        3
    }
    fn m4(&self) -> i64 {
        4
    }
    fn m5(&self) -> i64 {
        5
    }
    fn m6(&self) -> i64 {
        6
    }
    fn m7(&self) -> i64 {
        7
    }
    fn m8(&self) -> i64 {
        8
    }
}

#[unsafe(export_name = "V2Link")]
unsafe extern "system-unwind" fn v2_link(exporter: *mut iTVPFunctionExporter) -> i32 {
    unsafe { TVPInitImportStub(exporter) };
    let simple_class = create_native_class();
    let n_class = NClass::create_native_class().1;
    let my_point = MyPoint::create_native_class().1;
    let dispatch_point = DispatchPoint::create_native_class().1;
    let dispatch_large = DispatchLarge::create_native_class().1;
    register_var!(
        simple_class,
        n_class,
        my_point,
        dispatch_point,
        dispatch_large
    );
    unsafe { GLOBAL_REF_COUNT_AT_INIT = TVPPluginGlobalRefCount };
    0
}

#[unsafe(export_name = "V2Unlink")]
unsafe extern "system-unwind" fn v2_unlink() -> i32 {
    if unsafe { TVPPluginGlobalRefCount > GLOBAL_REF_COUNT_AT_INIT } {
        log!("[simple-class]Can not unlink plugin");
        return TJS_E_FAIL;
    }
    unregister_var!(
        simple_class,
        n_class,
        my_point,
        dispatch_point,
        dispatch_large
    );
    log!("[simple-class]unlinked plugin");
    unsafe { TVPUninitImportStub() };
    0
}
