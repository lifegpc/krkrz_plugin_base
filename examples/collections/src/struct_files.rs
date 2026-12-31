use krkrz_plugin_base::{com::IStreamWrapper, tp_stub::*, *};
use std::ffi::c_int;
use std::io::{BufReader, BufWriter, Read, Write};
use std::ptr;

const HEADER: &[u8; 8] = b"KBAD100\0";

const TYPE_POSITIVE_FIX_NUM_MIN: u8 = 0x00;
const TYPE_POSITIVE_FIX_NUM_MAX: u8 = 0x7F;
const TYPE_NEGATIVE_FIX_NUM_MIN: u8 = 0xE0;
const TYPE_NEGATIVE_FIX_NUM_MAX: u8 = 0xFF;

const TYPE_NIL: u8 = 0xC0;
const TYPE_VOID: u8 = 0xC1;
const TYPE_TRUE: u8 = 0xC2;
const TYPE_FALSE: u8 = 0xC3;

const TYPE_STRING8: u8 = 0xC4;
const TYPE_STRING16: u8 = 0xC5;
const TYPE_STRING32: u8 = 0xC6;

const TYPE_FLOAT: u8 = 0xCA;
const TYPE_DOUBLE: u8 = 0xCB;

const TYPE_UINT8: u8 = 0xCC;
const TYPE_UINT16: u8 = 0xCD;
const TYPE_UINT32: u8 = 0xCE;
const TYPE_UINT64: u8 = 0xCF;
const TYPE_INT8: u8 = 0xD0;
const TYPE_INT16: u8 = 0xD1;
const TYPE_INT32: u8 = 0xD2;
const TYPE_INT64: u8 = 0xD3;

const TYPE_FIX_RAW_MIN: u8 = 0xD4;
const TYPE_FIX_RAW_MAX: u8 = 0xD9;
const TYPE_FIX_RAW_LEN: usize = (TYPE_FIX_RAW_MAX - TYPE_FIX_RAW_MIN) as usize;
const TYPE_RAW16: u8 = 0xDA;
const TYPE_RAW32: u8 = 0xDB;

const TYPE_ARRAY16: u8 = 0xDC;
const TYPE_ARRAY32: u8 = 0xDD;
const TYPE_MAP16: u8 = 0xDE;
const TYPE_MAP32: u8 = 0xDF;

const TYPE_FIX_STRING_MIN: u8 = 0xA0;
const TYPE_FIX_STRING_MAX: u8 = 0xBF;
const TYPE_FIX_STRING_LEN: usize = (TYPE_FIX_STRING_MAX - TYPE_FIX_STRING_MIN) as usize;
const TYPE_FIX_ARRAY_MIN: u8 = 0x90;
const TYPE_FIX_ARRAY_MAX: u8 = 0x9F;
const TYPE_FIX_ARRAY_LEN: usize = (TYPE_FIX_ARRAY_MAX - TYPE_FIX_ARRAY_MIN) as usize;
const TYPE_FIX_MAP_MIN: u8 = 0x80;
const TYPE_FIX_MAP_MAX: u8 = 0x8F;
const TYPE_FIX_MAP_LEN: usize = (TYPE_FIX_MAP_MAX - TYPE_FIX_MAP_MIN) as usize;

pub struct Parser {
    stream: BufReader<IStreamWrapper>,
    dict: *mut iTJSDispatch2,
    array: *mut iTJSDispatch2,
}

pub enum Error {
    Io(std::io::Error),
    Str(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<String> for Error {
    fn from(e: String) -> Self {
        Error::Str(e)
    }
}

impl From<&str> for Error {
    fn from(e: &str) -> Self {
        Error::Str(e.to_string())
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{}", e),
            Error::Str(e) => write!(f, "{}", e),
        }
    }
}

trait ReadExt: Read {
    fn read_u8(&mut self) -> Result<u8>;
    fn read_i8(&mut self) -> Result<i8>;
    fn read_u16(&mut self) -> Result<u16>;
    fn read_i16(&mut self) -> Result<i16>;
    fn read_u32(&mut self) -> Result<u32>;
    fn read_i32(&mut self) -> Result<i32>;
    fn read_u64(&mut self) -> Result<u64>;
    fn read_i64(&mut self) -> Result<i64>;
    fn read_f32(&mut self) -> Result<f32>;
    fn read_f64(&mut self) -> Result<f64>;
}

impl<T: Read> ReadExt for T {
    fn read_u8(&mut self) -> Result<u8> {
        let mut buf = [0u8; 1];
        self.read_exact(&mut buf)?;
        Ok(buf[0])
    }
    fn read_i8(&mut self) -> Result<i8> {
        Ok(self.read_u8()? as i8)
    }
    fn read_u16(&mut self) -> Result<u16> {
        let mut buf = [0u8; 2];
        self.read_exact(&mut buf)?;
        Ok(u16::from_le_bytes(buf))
    }
    fn read_i16(&mut self) -> Result<i16> {
        let mut buf = [0u8; 2];
        self.read_exact(&mut buf)?;
        Ok(i16::from_le_bytes(buf))
    }
    fn read_u32(&mut self) -> Result<u32> {
        let mut buf = [0u8; 4];
        self.read_exact(&mut buf)?;
        Ok(u32::from_le_bytes(buf))
    }
    fn read_i32(&mut self) -> Result<i32> {
        let mut buf = [0u8; 4];
        self.read_exact(&mut buf)?;
        Ok(i32::from_le_bytes(buf))
    }
    fn read_u64(&mut self) -> Result<u64> {
        let mut buf = [0u8; 8];
        self.read_exact(&mut buf)?;
        Ok(u64::from_le_bytes(buf))
    }
    fn read_i64(&mut self) -> Result<i64> {
        let mut buf = [0u8; 8];
        self.read_exact(&mut buf)?;
        Ok(i64::from_le_bytes(buf))
    }
    fn read_f32(&mut self) -> Result<f32> {
        let mut buf = [0u8; 4];
        self.read_exact(&mut buf)?;
        Ok(f32::from_le_bytes(buf))
    }
    fn read_f64(&mut self) -> Result<f64> {
        let mut buf = [0u8; 8];
        self.read_exact(&mut buf)?;
        Ok(f64::from_le_bytes(buf))
    }
}

impl Parser {
    pub fn new(
        name: &str,
        modestr: &str,
        dict: &mut tTJSVariant,
        array: &mut tTJSVariant,
    ) -> std::io::Result<Self> {
        let stream = BufReader::new(create_binary_stream_for_read(name, modestr)?);
        let dict = dict.as_object_no_add_ref();
        let array = array.as_object_no_add_ref();
        unsafe { (*dict).add_ref() };
        unsafe { (*array).add_ref() };
        Ok(Self {
            stream,
            dict,
            array,
        })
    }

    pub fn parse(mut self) -> Result<tTJSVariant> {
        let mut header = [0; 8];
        self.stream.read_exact(&mut header)?;
        if &header != HEADER {
            return Err("file is not a tjs binary.".into());
        }
        self.read()
    }

    fn read(&mut self) -> Result<tTJSVariant> {
        let typ = self.stream.read_u8()?;
        match typ {
            TYPE_NIL => Ok(tTJSVariant::from(ptr::null_mut() as *mut iTJSDispatch2)),
            TYPE_VOID => Ok(tTJSVariant::new()),
            TYPE_TRUE => Ok(tTJSVariant::from(1)),
            TYPE_FALSE => Ok(tTJSVariant::from(0)),
            TYPE_STRING8 => {
                let len = self.stream.read_u8()? as usize;
                let s = self.read_ttstr(len)?;
                Ok(tTJSVariant::from(&s))
            }
            TYPE_STRING16 => {
                let len = self.stream.read_u16()? as usize;
                let s = self.read_ttstr(len)?;
                Ok(tTJSVariant::from(&s))
            }
            TYPE_STRING32 => {
                let len = self.stream.read_u32()? as usize;
                let s = self.read_ttstr(len)?;
                Ok(tTJSVariant::from(&s))
            }
            TYPE_FLOAT => Ok(tTJSVariant::from(self.stream.read_f32()? as tjs_real)),
            TYPE_DOUBLE => Ok(tTJSVariant::from(self.stream.read_f64()? as tjs_real)),
            TYPE_UINT8 => Ok(tTJSVariant::from(self.stream.read_u8()? as tjs_int32)),
            TYPE_UINT16 => Ok(tTJSVariant::from(self.stream.read_u16()? as tjs_int32)),
            TYPE_UINT32 => Ok(tTJSVariant::from(self.stream.read_u32()? as tjs_int64)),
            TYPE_UINT64 => Ok(tTJSVariant::from(self.stream.read_u64()? as tjs_int64)),
            TYPE_INT8 => Ok(tTJSVariant::from(self.stream.read_i8()? as tjs_int32)),
            TYPE_INT16 => Ok(tTJSVariant::from(self.stream.read_i16()? as tjs_int32)),
            TYPE_INT32 => Ok(tTJSVariant::from(self.stream.read_i32()? as tjs_int32)),
            TYPE_INT64 => Ok(tTJSVariant::from(self.stream.read_i64()? as tjs_int64)),
            TYPE_RAW16 => {
                let len = self.stream.read_u16()? as usize;
                self.read_octet(len)
            }
            TYPE_RAW32 => {
                let len = self.stream.read_u32()? as usize;
                self.read_octet(len)
            }
            TYPE_ARRAY16 => {
                let count = self.stream.read_u16()? as usize;
                self.read_array(count)
            }
            TYPE_ARRAY32 => {
                let count = self.stream.read_u32()? as usize;
                self.read_array(count)
            }
            TYPE_MAP16 => {
                let count = self.stream.read_u16()? as usize;
                self.read_dict(count)
            }
            TYPE_MAP32 => {
                let count = self.stream.read_u32()? as usize;
                self.read_dict(count)
            }
            TYPE_POSITIVE_FIX_NUM_MIN..=TYPE_POSITIVE_FIX_NUM_MAX => {
                Ok(tTJSVariant::from(typ as tjs_int32))
            }
            TYPE_NEGATIVE_FIX_NUM_MIN..=TYPE_NEGATIVE_FIX_NUM_MAX => {
                // Match krkrz tTJSBinarySerializer::ReadBasicType:
                // `tjs_int value = type;` where `type` is unsigned (`tjs_uint8`).
                Ok(tTJSVariant::from(typ as tjs_int32))
            }
            TYPE_FIX_RAW_MIN..=TYPE_FIX_RAW_MAX => {
                let len = (typ - TYPE_FIX_RAW_MIN) as usize;
                self.read_octet(len)
            }
            TYPE_FIX_STRING_MIN..=TYPE_FIX_STRING_MAX => {
                let len = (typ - TYPE_FIX_STRING_MIN) as usize;
                let s = self.read_ttstr(len)?;
                Ok(tTJSVariant::from(&s))
            }
            TYPE_FIX_ARRAY_MIN..=TYPE_FIX_ARRAY_MAX => {
                let count = (typ - TYPE_FIX_ARRAY_MIN) as usize;
                self.read_array(count)
            }
            TYPE_FIX_MAP_MIN..=TYPE_FIX_MAP_MAX => {
                let count = (typ - TYPE_FIX_MAP_MIN) as usize;
                self.read_dict(count)
            }
            _ => Err(format!("Unknown type: {typ}").into()),
        }
    }

    fn read_ttstr(&mut self, len: usize) -> Result<ttstr> {
        if len == 0 {
            return Ok(ttstr::new());
        }
        let byte_len = len
            .checked_mul(std::mem::size_of::<tjs_char>())
            .ok_or("String length overflow")?;
        let mut bytes = vec![0u8; byte_len];
        self.stream.read_exact(&mut bytes)?;
        let chars: Vec<tjs_char> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let len_i32 = c_int::try_from(len).map_err(|_| "String length exceeds c_int::MAX")?;
        Ok(ttstr::from((chars.as_ptr(), len_i32)))
    }

    fn read_octet(&mut self, len: usize) -> Result<tTJSVariant> {
        let len_u32 = tjs_uint::try_from(len).map_err(|_| "Octet length exceeds u32::MAX")?;
        let mut bytes = vec![0u8; len];
        if len > 0 {
            self.stream.read_exact(&mut bytes)?;
        }
        Ok(tTJSVariant::from((bytes.as_ptr(), len_u32)))
    }

    fn create_instance(class_obj: *mut iTJSDispatch2, label: &str) -> Result<*mut iTJSDispatch2> {
        if class_obj.is_null() {
            return Err(format!("{label} class object is null").into());
        }
        let mut instance: *mut iTJSDispatch2 = ptr::null_mut();
        let hr = unsafe {
            (*class_obj).create_new(
                0,
                ptr::null(),
                ptr::null_mut(),
                &mut instance,
                0,
                ptr::null_mut(),
                class_obj,
            )
        };
        if TJS_FAILED(hr) || instance.is_null() {
            return Err(format!("Failed to create {label} instance: {hr}").into());
        }
        Ok(instance)
    }

    fn read_array(&mut self, count: usize) -> Result<tTJSVariant> {
        let array = Self::create_instance(self.array, "array")?;
        for i in 0..count {
            let idx = match tjs_int::try_from(i) {
                Ok(idx) => idx,
                Err(_) => {
                    unsafe { (*array).release() };
                    return Err("Array index exceeds i32::MAX".into());
                }
            };
            let value = match self.read() {
                Ok(v) => v,
                Err(e) => {
                    unsafe { (*array).release() };
                    return Err(e);
                }
            };
            let hr =
                unsafe { (*array).prop_set_by_num(TJS_MEMBERENSURE as u32, idx, &value, array) };
            if TJS_FAILED(hr) {
                unsafe { (*array).release() };
                return Err(format!("Failed to set array element {idx}: {hr}").into());
            }
        }
        let ret = tTJSVariant::from((array, array));
        unsafe { (*array).release() };
        Ok(ret)
    }

    fn read_dict(&mut self, count: usize) -> Result<tTJSVariant> {
        let dict = Self::create_instance(self.dict, "dict")?;
        for _ in 0..count {
            let key = match self.read_dict_key() {
                Ok(k) => k,
                Err(e) => {
                    unsafe { (*dict).release() };
                    return Err(e);
                }
            };
            let value = match self.read() {
                Ok(v) => v,
                Err(e) => {
                    unsafe { (*dict).release() };
                    return Err(e);
                }
            };
            let hr = unsafe {
                (*dict).prop_set(
                    TJS_MEMBERENSURE as u32,
                    key.c_str(),
                    ptr::null_mut(),
                    &value,
                    dict,
                )
            };
            if TJS_FAILED(hr) {
                unsafe { (*dict).release() };
                return Err(format!("Failed to set dictionary member: {hr}").into());
            }
        }
        let ret = tTJSVariant::from((dict, dict));
        unsafe { (*dict).release() };
        Ok(ret)
    }

    fn read_dict_key(&mut self) -> Result<ttstr> {
        let typ = self.stream.read_u8()?;
        let len = match typ {
            TYPE_STRING8 => self.stream.read_u8()? as usize,
            TYPE_STRING16 => self.stream.read_u16()? as usize,
            TYPE_STRING32 => self.stream.read_u32()? as usize,
            TYPE_FIX_STRING_MIN..=TYPE_FIX_STRING_MAX => (typ - TYPE_FIX_STRING_MIN) as usize,
            _ => return Err(format!("Expected string key in dictionary, got type: {typ}").into()),
        };
        self.read_ttstr(len)
    }
}

impl Drop for Parser {
    fn drop(&mut self) {
        unsafe {
            (*self.dict).release();
            (*self.array).release();
        }
    }
}

struct CallbackRef<T>(*mut T);

impl<T: TJSDispatch> TJSDispatch for CallbackRef<T> {
    fn func_call(
        &mut self,
        flag: tjs_uint32,
        membername: *const tjs_char,
        hint: *mut tjs_uint32,
        result: *mut tTJSVariant,
        numparams: tjs_int,
        param: *mut *mut tTJSVariant,
        objthis: *mut iTJSDispatch2,
    ) -> tjs_error {
        unsafe { &mut *self.0 }.func_call(flag, membername, hint, result, numparams, param, objthis)
    }
}

struct DictCountCollector {
    count: usize,
}

impl TJSDispatch for DictCountCollector {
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
        if numparams < 2 {
            return TJS_E_BADPARAMCOUNT;
        }
        let flags = unsafe { (*(*param.add(1))).as_integer() } as u32;
        if flags & (TJS_HIDDENMEMBER as u32) == 0 {
            self.count += 1;
        }
        if !result.is_null() {
            unsafe { (*result).assign(1) };
        }
        TJS_S_OK
    }
}

struct DictWriteCallback<'a> {
    dumper: &'a mut BinaryDumper,
    stack: &'a mut Vec<*mut iTJSDispatch2>,
    error: Option<Error>,
}

impl TJSDispatch for DictWriteCallback<'_> {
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
        if flags & (TJS_HIDDENMEMBER as u32) != 0 {
            if !result.is_null() {
                unsafe { (*result).assign(1) };
            }
            return TJS_S_OK;
        }
        let key_var = unsafe { &*(*param) };
        let key_ptr = key_var.as_string_no_add_ref();
        let write_res = if key_ptr.is_null() {
            self.dumper.write_utf16(&[])
        } else {
            let key = ttstr::from(key_ptr);
            self.dumper.write_ttstr(&key)
        }
        .and_then(|()| {
            let value = unsafe { &*(*param.add(2)) };
            self.dumper.write_variant(value, self.stack)
        });
        if let Err(e) = write_res {
            self.error = Some(e);
            if !result.is_null() {
                unsafe { (*result).assign(0) };
            }
            return TJS_S_OK;
        }
        if !result.is_null() {
            unsafe { (*result).assign(1) };
        }
        TJS_S_OK
    }
}

pub struct BinaryDumper {
    stream: BufWriter<IStreamWrapper>,
}

fn get_array_count(dsp: *mut iTJSDispatch2) -> Result<tjs_int> {
    let mut count_var = tTJSVariant::new();
    let hr = unsafe {
        (*dsp).prop_get(
            0,
            tjs_w!("count"),
            ptr::null_mut(),
            &mut count_var,
            dsp,
        )
    };
    if TJS_FAILED(hr) {
        return Err(format!("Failed to get array count: {hr}").into());
    }
    let count = count_var.as_integer();
    tjs_int::try_from(count)
        .ok()
        .filter(|&c| c >= 0)
        .ok_or_else(|| "Array count is out of range".into())
}

impl BinaryDumper {
    pub fn new(name: &str, modestr: &str) -> Result<Self> {
        let stream = BufWriter::new(create_binary_stream_for_write(name, modestr)?);
        Ok(Self { stream })
    }

    pub fn dump(mut self, obj: *mut iTJSDispatch2) -> Result<()> {
        self.stream.write_all(HEADER)?;
        let mut stack = Vec::new();
        self.write_object(obj, &mut stack)?;
        self.stream.flush()?;
        Ok(())
    }

    fn write_object(
        &mut self,
        dsp: *mut iTJSDispatch2,
        stack: &mut Vec<*mut iTJSDispatch2>,
    ) -> Result<()> {
        if dsp.is_null() || stack.contains(&dsp) {
            return self.write_nil();
        }
        let is_dict = unsafe {
            (*dsp).is_instance_of(0, ptr::null(), ptr::null_mut(), tjs_w!("Dictionary"), dsp)
        } == TJS_S_TRUE;
        if is_dict {
            stack.push(dsp);
            let res = self.write_dict(dsp, stack);
            stack.pop();
            return res;
        }
        let is_array = unsafe {
            (*dsp).is_instance_of(0, ptr::null(), ptr::null_mut(), tjs_w!("Array"), dsp)
        } == TJS_S_TRUE;
        if is_array {
            stack.push(dsp);
            let res = self.write_array(dsp, stack);
            stack.pop();
            return res;
        }
        self.write_nil()
    }

    fn write_array(
        &mut self,
        dsp: *mut iTJSDispatch2,
        stack: &mut Vec<*mut iTJSDispatch2>,
    ) -> Result<()> {
        let count = get_array_count(dsp)?;
        self.write_start_array(count as usize)?;
        for i in 0..count {
            let mut item = tTJSVariant::new();
            let hr = unsafe { (*dsp).prop_get_by_num(0, i, &mut item, dsp) };
            if TJS_FAILED(hr) {
                return Err(format!("Failed to get array element {i}: {hr}").into());
            }
            self.write_variant(&item, stack)?;
        }
        Ok(())
    }

    fn write_dict(
        &mut self,
        dsp: *mut iTJSDispatch2,
        stack: &mut Vec<*mut iTJSDispatch2>,
    ) -> Result<()> {
        let mut count_collector = DictCountCollector { count: 0 };
        let count_ptr = &mut count_collector as *mut DictCountCollector;
        let count_disp = tTJSDispatch::new(CallbackRef(count_ptr));
        let mut count_closure = tTJSVariantClosure::new(count_disp, ptr::null_mut());
        let hr = unsafe {
            (*dsp).enum_members(
                (TJS_IGNOREPROP | TJS_ENUM_NO_VALUE) as u32,
                &mut count_closure,
                dsp,
            )
        };
        unsafe { (*count_disp).release() };
        if TJS_FAILED(hr) {
            return Err(format!("Failed to count dictionary members: {hr}").into());
        }
        self.write_start_map(count_collector.count)?;

        let mut writer = DictWriteCallback {
            dumper: self,
            stack,
            error: None,
        };
        let writer_ptr = &mut writer as *mut DictWriteCallback<'_>;
        let writer_disp = tTJSDispatch::new(CallbackRef(writer_ptr));
        let mut writer_closure = tTJSVariantClosure::new(writer_disp, ptr::null_mut());
        let hr = unsafe { (*dsp).enum_members(TJS_IGNOREPROP as u32, &mut writer_closure, dsp) };
        unsafe { (*writer_disp).release() };
        if TJS_FAILED(hr) {
            return Err(format!("Failed to enumerate dictionary members: {hr}").into());
        }
        if let Some(err) = writer.error {
            return Err(err);
        }
        Ok(())
    }

    #[allow(non_upper_case_globals)]
    fn write_variant(
        &mut self,
        v: &tTJSVariant,
        stack: &mut Vec<*mut iTJSDispatch2>,
    ) -> Result<()> {
        match v.typ() {
            tTJSVariantType_tvtVoid => {
                self.stream.write_all(&[TYPE_VOID])?;
                Ok(())
            }
            tTJSVariantType_tvtObject => {
                let mut v_clone = v.clone();
                let mut clo = v_clone.as_object_closure2();
                let dsp = clo.select_object_no_add_ref();
                self.write_object(dsp, stack)
            }
            tTJSVariantType_tvtString => {
                let ptr = v.as_string_no_add_ref();
                if ptr.is_null() {
                    self.write_utf16(&[])
                } else {
                    let s = ttstr::from(ptr);
                    self.write_ttstr(&s)
                }
            }
            tTJSVariantType_tvtOctet => {
                let oct = v.as_octet_no_add_ref();
                if oct.is_null() {
                    self.write_bytes(&[])
                } else {
                    let oct = unsafe { &*oct };
                    let data = oct.get_data();
                    let len = oct.get_length() as usize;
                    if data.is_null() || len == 0 {
                        self.write_bytes(&[])
                    } else {
                        let slice = unsafe { std::slice::from_raw_parts(data, len) };
                        self.write_bytes(slice)
                    }
                }
            }
            tTJSVariantType_tvtInteger => self.write_integer(v.as_integer()),
            tTJSVariantType_tvtReal => self.write_double(v.as_real()),
            _ => Ok(()),
        }
    }

    fn write_nil(&mut self) -> Result<()> {
        self.stream.write_all(&[TYPE_NIL])?;
        Ok(())
    }

    fn write_integer(&mut self, b: i64) -> Result<()> {
        // Match krkrz tTJSBinarySerializer::PutInteger.
        if b < 0 {
            if b >= i8::MIN as i64 {
                self.stream.write_all(&[TYPE_INT8, b as u8])?;
            } else if b >= i16::MIN as i64 {
                let v = (b as i16).to_le_bytes();
                self.stream.write_all(&[TYPE_INT16, v[0], v[1]])?;
            } else if b >= i32::MIN as i64 {
                let v = (b as i32).to_le_bytes();
                self.stream
                    .write_all(&[TYPE_INT32, v[0], v[1], v[2], v[3]])?;
            } else {
                let v = b.to_le_bytes();
                self.stream.write_all(&[
                    TYPE_INT64, v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7],
                ])?;
            }
        } else if b <= TYPE_POSITIVE_FIX_NUM_MAX as i64 {
            self.stream.write_all(&[b as u8])?;
        } else if b <= u8::MAX as i64 {
            self.stream.write_all(&[TYPE_UINT8, b as u8])?;
        } else if b <= u16::MAX as i64 {
            let v = (b as u16).to_le_bytes();
            self.stream.write_all(&[TYPE_UINT16, v[0], v[1]])?;
        } else if b <= u32::MAX as i64 {
            let v = (b as u32).to_le_bytes();
            self.stream
                .write_all(&[TYPE_UINT32, v[0], v[1], v[2], v[3]])?;
        } else {
            let v = (b as u64).to_le_bytes();
            self.stream.write_all(&[
                TYPE_UINT64, v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7],
            ])?;
        }
        Ok(())
    }

    fn write_double(&mut self, b: f64) -> Result<()> {
        let v = b.to_le_bytes();
        self.stream.write_all(&[
            TYPE_DOUBLE,
            v[0],
            v[1],
            v[2],
            v[3],
            v[4],
            v[5],
            v[6],
            v[7],
        ])?;
        Ok(())
    }

    fn write_ttstr(&mut self, s: &ttstr) -> Result<()> {
        let len = s.length() as usize;
        if len == 0 {
            self.write_utf16(&[])
        } else {
            let slice = unsafe { std::slice::from_raw_parts(s.c_str(), len) };
            self.write_utf16(slice)
        }
    }

    fn write_utf16(&mut self, chars: &[tjs_char]) -> Result<()> {
        let len = chars.len();
        if len <= TYPE_FIX_STRING_LEN {
            self.stream
                .write_all(&[TYPE_FIX_STRING_MIN + len as u8])?;
        } else if len <= u8::MAX as usize {
            self.stream.write_all(&[TYPE_STRING8, len as u8])?;
        } else if len <= u16::MAX as usize {
            let v = (len as u16).to_le_bytes();
            self.stream.write_all(&[TYPE_STRING16, v[0], v[1]])?;
        } else if len <= u32::MAX as usize {
            let v = (len as u32).to_le_bytes();
            self.stream
                .write_all(&[TYPE_STRING32, v[0], v[1], v[2], v[3]])?;
        } else {
            return Err("String length exceeds u32::MAX".into());
        }
        for &c in chars {
            self.stream.write_all(&c.to_le_bytes())?;
        }
        Ok(())
    }

    fn write_bytes(&mut self, data: &[u8]) -> Result<()> {
        let len = data.len();
        if len <= TYPE_FIX_RAW_LEN {
            self.stream.write_all(&[TYPE_FIX_RAW_MIN + len as u8])?;
        } else if len <= u16::MAX as usize {
            let v = (len as u16).to_le_bytes();
            self.stream.write_all(&[TYPE_RAW16, v[0], v[1]])?;
        } else if len <= u32::MAX as usize {
            let v = (len as u32).to_le_bytes();
            self.stream
                .write_all(&[TYPE_RAW32, v[0], v[1], v[2], v[3]])?;
        } else {
            return Err("Octet length exceeds u32::MAX".into());
        }
        if len > 0 {
            self.stream.write_all(data)?;
        }
        Ok(())
    }

    fn write_start_map(&mut self, count: usize) -> Result<()> {
        if count <= TYPE_FIX_MAP_LEN {
            self.stream.write_all(&[TYPE_FIX_MAP_MIN + count as u8])?;
        } else if count <= u16::MAX as usize {
            let v = (count as u16).to_le_bytes();
            self.stream.write_all(&[TYPE_MAP16, v[0], v[1]])?;
        } else if count <= u32::MAX as usize {
            let v = (count as u32).to_le_bytes();
            self.stream
                .write_all(&[TYPE_MAP32, v[0], v[1], v[2], v[3]])?;
        } else {
            return Err("Map size exceeds u32::MAX".into());
        }
        Ok(())
    }

    fn write_start_array(&mut self, count: usize) -> Result<()> {
        if count <= TYPE_FIX_ARRAY_LEN {
            self.stream
                .write_all(&[TYPE_FIX_ARRAY_MIN + count as u8])?;
        } else if count <= u16::MAX as usize {
            let v = (count as u16).to_le_bytes();
            self.stream.write_all(&[TYPE_ARRAY16, v[0], v[1]])?;
        } else if count <= u32::MAX as usize {
            let v = (count as u32).to_le_bytes();
            self.stream
                .write_all(&[TYPE_ARRAY32, v[0], v[1], v[2], v[3]])?;
        } else {
            return Err("Array size exceeds u32::MAX".into());
        }
        Ok(())
    }
}

const NEWLINE: &str = if cfg!(windows) { "\r\n" } else { "\n" };

struct DictTextWriteCallback<'a> {
    dumper: &'a mut TextDumper,
    stack: &'a mut Vec<*mut iTJSDispatch2>,
    indent: &'a mut String,
    first: bool,
    error: Option<Error>,
}

impl TJSDispatch for DictTextWriteCallback<'_> {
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
        if flags & (TJS_HIDDENMEMBER as u32) != 0 {
            if !result.is_null() {
                unsafe { (*result).assign(1) };
            }
            return TJS_S_OK;
        }
        if !self.first {
            self.dumper.stream.write(",");
            self.dumper.stream.write(NEWLINE);
        }
        self.first = false;

        self.dumper.stream.write(self.indent.as_str());
        self.dumper.stream.write("\"");
        let key_var = unsafe { &*(*param) };
        let key = ttstr::from(key_var);
        let mut escaped = ttstr::new();
        key.escape_c(&mut escaped);
        self.dumper.stream.write(&escaped);
        self.dumper.stream.write("\" => ");

        let value = unsafe { &*(*param.add(2)) };
        if let Err(e) = self.dumper.write_variant(value, self.stack, self.indent) {
            self.error = Some(e);
            if !result.is_null() {
                unsafe { (*result).assign(0) };
            }
            return TJS_S_OK;
        }
        if !result.is_null() {
            unsafe { (*result).assign(1) };
        }
        TJS_S_OK
    }
}

pub struct TextDumper {
    stream: types::TJSTextWriteStream,
}

impl TextDumper {
    pub fn new(name: &str, modestr: &str) -> Self {
        Self {
            stream: create_text_stream_for_write(name, modestr),
        }
    }

    pub fn dump(mut self, obj: *mut iTJSDispatch2) -> Result<()> {
        let mut stack = Vec::new();
        let mut indent = String::new();
        self.write_object(obj, &mut stack, &mut indent)
    }

    fn write_object(
        &mut self,
        dsp: *mut iTJSDispatch2,
        stack: &mut Vec<*mut iTJSDispatch2>,
        indent: &mut String,
    ) -> Result<()> {
        if dsp.is_null() {
            self.stream.write("null");
            return Ok(());
        }
        if stack.contains(&dsp) {
            self.stream.write("null /* object recursion detected */");
            return Ok(());
        }
        let is_dict = unsafe {
            (*dsp).is_instance_of(0, ptr::null(), ptr::null_mut(), tjs_w!("Dictionary"), dsp)
        } == TJS_S_TRUE;
        if is_dict {
            stack.push(dsp);
            let res = self.write_dict(dsp, stack, indent);
            stack.pop();
            return res;
        }
        let is_array = unsafe {
            (*dsp).is_instance_of(0, ptr::null(), ptr::null_mut(), tjs_w!("Array"), dsp)
        } == TJS_S_TRUE;
        if is_array {
            stack.push(dsp);
            let res = self.write_array(dsp, stack, indent);
            stack.pop();
            return res;
        }
        self.stream.write("null /* (object) \"");
        let val = tTJSVariant::from((dsp, dsp));
        let s = ttstr::from(&val);
        let mut escaped = ttstr::new();
        s.escape_c(&mut escaped);
        self.stream.write(&escaped);
        self.stream.write("\" */");
        Ok(())
    }

    fn write_array(
        &mut self,
        dsp: *mut iTJSDispatch2,
        stack: &mut Vec<*mut iTJSDispatch2>,
        indent: &mut String,
    ) -> Result<()> {
        let count = get_array_count(dsp)?;
        self.stream.write("(const) [");
        self.stream.write(NEWLINE);
        indent.push(' ');
        for i in 0..count {
            self.stream.write(indent.as_str());
            let mut item = tTJSVariant::new();
            let hr = unsafe { (*dsp).prop_get_by_num(0, i, &mut item, dsp) };
            if TJS_FAILED(hr) {
                indent.pop();
                return Err(format!("Failed to get array element {i}: {hr}").into());
            }
            if let Err(e) = self.write_variant(&item, stack, indent) {
                indent.pop();
                return Err(e);
            }
            if i + 1 != count {
                self.stream.write(",");
            }
            self.stream.write(NEWLINE);
        }
        indent.pop();
        self.stream.write(indent.as_str());
        self.stream.write("]");
        Ok(())
    }

    fn write_dict(
        &mut self,
        dsp: *mut iTJSDispatch2,
        stack: &mut Vec<*mut iTJSDispatch2>,
        indent: &mut String,
    ) -> Result<()> {
        self.stream.write("(const) %[");
        self.stream.write(NEWLINE);
        indent.push(' ');

        let mut writer = DictTextWriteCallback {
            dumper: self,
            stack,
            indent,
            first: true,
            error: None,
        };
        let writer_ptr = &mut writer as *mut DictTextWriteCallback<'_>;
        let writer_disp = tTJSDispatch::new(CallbackRef(writer_ptr));
        let mut writer_closure = tTJSVariantClosure::new(writer_disp, ptr::null_mut());
        let hr = unsafe { (*dsp).enum_members(TJS_IGNOREPROP as u32, &mut writer_closure, dsp) };
        unsafe { (*writer_disp).release() };
        let first = writer.first;
        let err = writer.error;

        indent.pop();
        if TJS_FAILED(hr) {
            return Err(format!("Failed to enumerate dictionary members: {hr}").into());
        }
        if let Some(err) = err {
            return Err(err);
        }
        if !first {
            self.stream.write(NEWLINE);
        }
        self.stream.write(indent.as_str());
        self.stream.write("]");
        Ok(())
    }

    fn write_variant(
        &mut self,
        v: &tTJSVariant,
        stack: &mut Vec<*mut iTJSDispatch2>,
        indent: &mut String,
    ) -> Result<()> {
        if v.is_object() {
            let mut v_clone = v.clone();
            let mut clo = v_clone.as_object_closure2();
            self.write_object(clo.select_object_no_add_ref(), stack, indent)
        } else {
            let expr = v.to_expression_string();
            self.stream.write(&expr);
            Ok(())
        }
    }
}
