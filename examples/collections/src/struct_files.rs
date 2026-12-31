use krkrz_plugin_base::{com::IStreamWrapper, tp_stub::*, *};
use std::ffi::c_int;
use std::io::{BufReader, Read};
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
const TYPE_RAW16: u8 = 0xDA;
const TYPE_RAW32: u8 = 0xDB;

const TYPE_ARRAY16: u8 = 0xDC;
const TYPE_ARRAY32: u8 = 0xDD;
const TYPE_MAP16: u8 = 0xDE;
const TYPE_MAP32: u8 = 0xDF;

const TYPE_FIX_STRING_MIN: u8 = 0xA0;
const TYPE_FIX_STRING_MAX: u8 = 0xBF;
const TYPE_FIX_ARRAY_MIN: u8 = 0x90;
const TYPE_FIX_ARRAY_MAX: u8 = 0x9F;
const TYPE_FIX_MAP_MIN: u8 = 0x80;
const TYPE_FIX_MAP_MAX: u8 = 0x8F;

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
