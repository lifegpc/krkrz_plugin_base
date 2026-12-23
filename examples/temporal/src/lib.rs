use std::str::FromStr;

use krkrz_plugin_base::param::TypeError;
use krkrz_plugin_base::{tp_stub::*, *};
use serde::{Deserialize, Deserializer};
use temporal_rs::TemporalError;

static mut GLOBAL_REF_COUNT_AT_INIT: tjs_int = 0;
generate_origin_static_block!(temporal);

#[cfg(all(feature = "locales", feature = "winlocales"))]
compile_error!("features \"locales\" and \"winlocales\" are mutually exclusive");
#[cfg(all(feature = "winlocales", not(windows)))]
compile_error!("feature \"winlocales\" requires a Windows target");

mod locales;
#[cfg(feature = "winlocales")]
mod winlocales;

struct Instant(temporal_rs::Instant);

enum Error {
    Temporal(TemporalError),
    Type(TypeError),
    Error(String),
    DerseError(de::DeserError),
}

impl From<TemporalError> for Error {
    fn from(value: TemporalError) -> Self {
        Self::Temporal(value)
    }
}

impl From<TypeError> for Error {
    fn from(value: TypeError) -> Self {
        Self::Type(value)
    }
}

impl From<String> for Error {
    fn from(value: String) -> Self {
        Self::Error(value)
    }
}

impl From<&str> for Error {
    fn from(value: &str) -> Self {
        Self::Error(value.to_owned())
    }
}

impl From<de::DeserError> for Error {
    fn from(value: de::DeserError) -> Self {
        Self::DerseError(value)
    }
}

impl<E: std::fmt::Display + std::fmt::Debug> From<tp_stub::GetItemError<E>> for Error {
    fn from(value: tp_stub::GetItemError<E>) -> Self {
        Self::Error(format!("{}", value))
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Temporal(t) => t.fmt(f),
            Self::Type(t) => t.fmt(f),
            Self::Error(t) => t.fmt(f),
            Self::DerseError(t) => t.fmt(f),
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum FractionalSecondDigits {
    #[serde(deserialize_with = "Self::deserialize_auto")]
    Auto,
    Digit(u8),
}

impl FractionalSecondDigits {
    fn to_precision(&self) -> Result<temporal_rs::parsers::Precision, Error> {
        match self {
            Self::Auto => Ok(temporal_rs::parsers::Precision::Auto),
            Self::Digit(d) => {
                if *d > 9 {
                    return Err("fractionalSecondDigits must be between 0 and 9".into());
                }
                Ok(temporal_rs::parsers::Precision::Digit(*d))
            }
        }
    }

    fn deserialize_auto<'de, D>(deserializer: D) -> Result<(), D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        if s == "auto" {
            Ok(())
        } else {
            Err(serde::de::Error::custom("expected \"auto\""))
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum RoundingMode {
    Ceil,
    Floor,
    Expand,
    Trunc,
    HalfCeil,
    HalfFloor,
    HalfExpand,
    HalfTrunc,
    HalfEven,
}

impl RoundingMode {
    fn to_rounding_mode(&self) -> temporal_rs::options::RoundingMode {
        match self {
            Self::Ceil => temporal_rs::options::RoundingMode::Ceil,
            Self::Floor => temporal_rs::options::RoundingMode::Floor,
            Self::Expand => temporal_rs::options::RoundingMode::Expand,
            Self::Trunc => temporal_rs::options::RoundingMode::Trunc,
            Self::HalfCeil => temporal_rs::options::RoundingMode::HalfCeil,
            Self::HalfFloor => temporal_rs::options::RoundingMode::HalfFloor,
            Self::HalfExpand => temporal_rs::options::RoundingMode::HalfExpand,
            Self::HalfTrunc => temporal_rs::options::RoundingMode::HalfTrunc,
            Self::HalfEven => temporal_rs::options::RoundingMode::HalfEven,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Unit {
    Auto,
    #[serde(alias = "nanoseconds")]
    Nanosecond,
    #[serde(alias = "microseconds")]
    Microsecond,
    #[serde(alias = "milliseconds")]
    Millisecond,
    #[serde(alias = "seconds")]
    Second,
    #[serde(alias = "minutes")]
    Minute,
    #[serde(alias = "hours")]
    Hour,
    #[serde(alias = "days")]
    Day,
    #[serde(alias = "weeks")]
    Week,
    #[serde(alias = "months")]
    Month,
    #[serde(alias = "years")]
    Year,
}

impl Unit {
    fn to_unit(&self) -> temporal_rs::options::Unit {
        match self {
            Self::Auto => temporal_rs::options::Unit::Auto,
            Self::Nanosecond => temporal_rs::options::Unit::Nanosecond,
            Self::Microsecond => temporal_rs::options::Unit::Microsecond,
            Self::Millisecond => temporal_rs::options::Unit::Millisecond,
            Self::Second => temporal_rs::options::Unit::Second,
            Self::Minute => temporal_rs::options::Unit::Minute,
            Self::Hour => temporal_rs::options::Unit::Hour,
            Self::Day => temporal_rs::options::Unit::Day,
            Self::Week => temporal_rs::options::Unit::Week,
            Self::Month => temporal_rs::options::Unit::Month,
            Self::Year => temporal_rs::options::Unit::Year,
        }
    }
}

fn try_from_int<T: TryFrom<i64>>(value: i64) -> Result<T, Error> {
    T::try_from(value).map_err(|_| Error::from(TemporalError::range()))
}

#[Tjs2Class]
#[tjs(new = "Temporal.Instant", class_name = "Temporal.Instant")]
impl Instant {
    fn new(nanoseconds: i128) -> Result<Self, TemporalError> {
        Ok(Self(temporal_rs::Instant::try_new(nanoseconds)?))
    }

    #[tjs(static_method)]
    fn compare(instant1: &mut tTJSVariant, instant2: &mut tTJSVariant) -> Result<i32, Error> {
        let i1 = if Self::is_instance_of2(instant1) {
            Self::get_ref2(instant1).get_epoch_nanoseconds()
        } else {
            Self::from(instant1)?.get_epoch_nanoseconds()
        };
        let i2 = if Self::is_instance_of2(instant2) {
            Self::get_ref2(instant2).get_epoch_nanoseconds()
        } else {
            Self::from(instant2)?.get_epoch_nanoseconds()
        };
        Ok(std::cmp::Ord::cmp(&i1, &i2) as i8 as i32)
    }

    #[allow(non_upper_case_globals)]
    fn from(info: &mut tTJSVariant) -> Result<Self, Error> {
        match info.typ() {
            tTJSVariantType_tvtString => {
                let s = String::to_param(info)?;
                Ok(Self(temporal_rs::Instant::from_str(&s)?))
            }
            tTJSVariantType_tvtObject => {
                let obj = info.as_object_no_add_ref();
                if obj.is_null() {
                    throw_null_access();
                }
                if unsafe {
                    (*obj).is_instance_of(
                        0,
                        std::ptr::null(),
                        std::ptr::null_mut(),
                        tjs_w!("Date"),
                        obj,
                    )
                } == TJS_S_TRUE
                {
                    // is Date
                    let mut var = tTJSVariant::new();
                    let hr = unsafe {
                        (*obj).func_call(
                            0,
                            tjs_w!("getTime"),
                            std::ptr::null_mut(),
                            &mut var,
                            0,
                            std::ptr::null_mut(),
                            obj,
                        )
                    };
                    if TJS_FAILED(hr) {
                        return Err("failed to get time from Date.".into());
                    }
                    let time = i64::to_param(&mut var)?;
                    return Ok(Self(temporal_rs::Instant::from_epoch_milliseconds(time)?));
                }
                let hr = unsafe {
                    (*obj).is_instance_of(
                        0,
                        std::ptr::null(),
                        std::ptr::null_mut(),
                        tjs_w!("Instant"),
                        obj,
                    )
                };
                if hr != TJS_S_TRUE {
                    return Err(TypeError("Instant or Date").into());
                }
                let mut nano = tTJSVariant::new();
                let hr = unsafe {
                    (*obj).prop_get(
                        0,
                        tjs_w!("epochNanoseconds"),
                        std::ptr::null_mut(),
                        &mut nano,
                        obj,
                    )
                };
                if TJS_FAILED(hr) {
                    return Err("failed to get nanoseconds from Instant.".into());
                }
                let nanoseconds = i128::to_param(&mut nano)?;
                Ok(Self(temporal_rs::Instant::try_new(nanoseconds)?))
            }
            _ => Err(TypeError("string or Instant or Date").into()),
        }
    }

    #[tjs(case = camel)]
    fn from_epoch_milliseconds(epoch_milliseconds: i64) -> Result<Self, TemporalError> {
        Ok(Self(temporal_rs::Instant::from_epoch_milliseconds(
            epoch_milliseconds,
        )?))
    }

    #[tjs(case = camel)]
    fn from_epoch_nanoseconds(epoch_nanoseconds: i128) -> Result<Self, TemporalError> {
        Ok(Self(temporal_rs::Instant::try_new(epoch_nanoseconds)?))
    }

    #[tjs(case = camel)]
    fn get_epoch_milliseconds(&self) -> i64 {
        self.0.epoch_milliseconds()
    }

    #[tjs(case = camel)]
    fn get_epoch_nanoseconds(&self) -> i128 {
        self.0.epoch_nanoseconds().0
    }

    fn add(&self, duration: &mut tTJSVariant) -> Result<tTJSVariant, Error> {
        let v = if Duration::is_instance_of2(duration) {
            let dur = Duration::get_ref2(duration);
            self.0.add(&dur.0)?
        } else {
            let dur = Duration::from(duration)?;
            self.0.add(&dur.0)?
        };
        let new_instant = Self(v);
        let n = Instant::create(new_instant);
        let re = tTJSVariant::from(n);
        unsafe { (*n).release() };
        Ok(re)
    }

    fn equals(&self, other: &mut tTJSVariant) -> Result<bool, Error> {
        let o = if Self::is_instance_of2(other) {
            Self::get_ref2(other).get_epoch_nanoseconds()
        } else {
            Self::from(other)?.get_epoch_nanoseconds()
        };
        Ok(self.get_epoch_nanoseconds() == o)
    }

    fn round(&self, options: &mut tTJSVariant) -> Result<tTJSVariant, Error> {
        let mut smallest_unit = Unit::Auto;
        let mut inc = 1;
        let mut rounding_mode = RoundingMode::HalfExpand;
        if options.is_string() {
            smallest_unit = de::from(options)?;
        } else {
            let a = options.as_object_no_add_ref();
            if a.is_null() {
                return Err("options is not a object.".into());
            }
            let c = unsafe { &mut (*a) };
            c.with_get_serde("smallestUnit", |s| {
                smallest_unit = s;
            })?
            .ok_or_else(|| Error::from("smallestUnit must specified."))?;
            let mut t = c.get("roundingIncrement")?;
            if let Some(t) = t.as_mut() {
                inc = t.as_integer();
            }
            c.with_get_serde("roundingMode", |s| {
                rounding_mode = s;
            })?;
        }
        let mut opt = temporal_rs::options::RoundingOptions::default();
        opt.largest_unit = None;
        opt.smallest_unit = Some(smallest_unit.to_unit());
        opt.rounding_mode = Some(rounding_mode.to_rounding_mode());
        opt.increment = Some(temporal_rs::options::RoundingIncrement::try_new(
            try_from_int(inc)?,
        )?);
        let re = Self(self.0.round(opt)?);
        let n = Instant::create(re);
        let re = tTJSVariant::from(n);
        unsafe { (*n).release() };
        Ok(re)
    }

    fn since(
        &self,
        other: &mut tTJSVariant,
        options: Option<&mut tTJSVariant>,
    ) -> Result<tTJSVariant, Error> {
        let o = if Self::is_instance_of2(other) {
            Self::get_ref2(other).0.clone()
        } else {
            Self::from(other)?.0
        };
        let opt = Self::_parse_diff_opt(options)?;
        let re = Duration(self.0.since(&o, opt)?);
        let n = Duration::create(re);
        let re = tTJSVariant::from(n);
        unsafe { (*n).release() };
        Ok(re)
    }

    fn subtract(&self, duration: &mut tTJSVariant) -> Result<tTJSVariant, Error> {
        let v = if Duration::is_instance_of2(duration) {
            let dur = Duration::get_ref2(duration);
            self.0.subtract(&dur.0)?
        } else {
            let dur = Duration::from(duration)?;
            self.0.subtract(&dur.0)?
        };
        let new_instant = Self(v);
        let n = Instant::create(new_instant);
        let re = tTJSVariant::from(n);
        unsafe { (*n).release() };
        Ok(re)
    }

    #[tjs(rename = "toJSON")]
    #[inline(always)]
    fn to_json(&self, options: Option<&mut tTJSVariant>) -> Result<String, Error> {
        self.to_string(options)
    }

    #[tjs(case = camel, serde)]
    fn to_locale_string(
        &self,
        locales: Option<locales::Locales>,
        options: Option<locales::ToLocaleStringOptions>,
    ) -> Result<String, Error> {
        locales::format_instant(&self.0, locales, options)
    }

    #[tjs(case = camel)]
    fn to_string(&self, options: Option<&mut tTJSVariant>) -> Result<String, Error> {
        let mut fractional_second_digits = FractionalSecondDigits::Auto;
        let mut rounding_mode = RoundingMode::Trunc;
        let mut smallest_unit: Option<Unit> = None;
        let mut time_zone = None;
        let config_obj = match options.as_ref() {
            Some(c) => {
                let a = c.as_object_no_add_ref();
                if a.is_null() {
                    return Err("options is not a object.".into());
                }
                Some(unsafe { &mut (*a) })
            }
            None => None,
        };
        if let Some(c) = config_obj {
            c.with_get_serde("fractionalSecondDigits", |s| {
                fractional_second_digits = s;
            })?;
            c.with_get_serde("roundingMode", |s| {
                rounding_mode = s;
            })?;
            c.with_get_serde("smallestUnit", |s| {
                smallest_unit = Some(s);
            })?;
            let mut tz = c.get("timeZone")?;
            if let Some(tz) = tz.as_mut() {
                if tz.is_string() {
                    time_zone = Some(temporal_rs::TimeZone::try_from_str(&String::to_param(tz)?)?);
                } else if ZonedDateTime::is_instance_of2(tz) {
                    let zdt = ZonedDateTime::get_ref2(tz);
                    time_zone = Some(zdt.0.time_zone().clone());
                } else {
                    return Err(TypeError("string or ZonedDateTime").into());
                }
            }
        }
        Ok(self.0.to_ixdtf_string(
            time_zone,
            temporal_rs::options::ToStringRoundingOptions {
                precision: fractional_second_digits.to_precision()?,
                rounding_mode: Some(rounding_mode.to_rounding_mode()),
                smallest_unit: smallest_unit.map(|u| u.to_unit()),
            },
        )?)
    }

    #[tjs(rename = "toZonedDateTimeISO")]
    fn to_zoned_date_time_iso(&self, time_zone: &mut tTJSVariant) -> Result<tTJSVariant, Error> {
        let tz;
        if time_zone.is_string() {
            tz = temporal_rs::TimeZone::try_from_str(&String::to_param(time_zone)?)?;
        } else if ZonedDateTime::is_instance_of2(time_zone) {
            let zdt = ZonedDateTime::get_ref2(time_zone);
            tz = zdt.0.time_zone().clone();
        } else {
            return Err(TypeError("string or ZonedDateTime").into());
        }
        let re = ZonedDateTime(self.0.to_zoned_date_time_iso(tz)?);
        let n = ZonedDateTime::create(re);
        let re = tTJSVariant::from(n);
        unsafe { (*n).release() };
        Ok(re)
    }

    fn until(
        &self,
        other: &mut tTJSVariant,
        options: Option<&mut tTJSVariant>,
    ) -> Result<tTJSVariant, Error> {
        let o = if Self::is_instance_of2(other) {
            Self::get_ref2(other).0.clone()
        } else {
            Self::from(other)?.0
        };
        let opt = Self::_parse_diff_opt(options)?;
        let re = Duration(self.0.until(&o, opt)?);
        let n = Duration::create(re);
        let re = tTJSVariant::from(n);
        unsafe { (*n).release() };
        Ok(re)
    }

    #[tjs(skip)]
    fn _parse_diff_opt(
        options: Option<&mut tTJSVariant>,
    ) -> Result<temporal_rs::options::DifferenceSettings, Error> {
        let mut smallest_unit = Unit::Nanosecond;
        let mut inc = 1;
        let mut rounding_mode = RoundingMode::HalfExpand;
        let mut largest_unit = Unit::Auto;
        if let Some(options) = options {
            let a = options.as_object_no_add_ref();
            if a.is_null() {
                return Err("options is not a object.".into());
            }
            let c = unsafe { &mut (*a) };
            c.with_get_serde("largestUnit", |s| {
                largest_unit = s;
            })?;
            let mut t = c.get("roundingIncrement")?;
            if let Some(t) = t.as_mut() {
                inc = t.as_integer();
            }
            c.with_get_serde("roundingMode", |s| {
                rounding_mode = s;
            })?;
            c.with_get_serde("smallestUnit", |s| {
                smallest_unit = s;
            })?;
        }
        let mut opt = temporal_rs::options::DifferenceSettings::default();
        opt.largest_unit = Some(largest_unit.to_unit());
        opt.smallest_unit = Some(smallest_unit.to_unit());
        opt.rounding_mode = Some(rounding_mode.to_rounding_mode());
        opt.increment = Some(temporal_rs::options::RoundingIncrement::try_new(
            try_from_int(inc)?,
        )?);
        Ok(opt)
    }
}

#[cfg(feature = "drop")]
impl Drop for Instant {
    fn drop(&mut self) {
        log!("Instant: dropped {:?}", self.0)
    }
}

struct Duration(temporal_rs::Duration);

#[derive(Default, Deserialize)]
struct DurationFromInfo {
    years: Option<i64>,
    months: Option<i64>,
    weeks: Option<i64>,
    days: Option<i64>,
    hours: Option<i64>,
    minutes: Option<i64>,
    seconds: Option<i64>,
    milliseconds: Option<i64>,
    microseconds: Option<i128>,
    nanoseconds: Option<i128>,
}

impl DurationFromInfo {
    fn is_empty(&self) -> bool {
        self.years.is_none()
            && self.months.is_none()
            && self.weeks.is_none()
            && self.days.is_none()
            && self.hours.is_none()
            && self.minutes.is_none()
            && self.seconds.is_none()
            && self.milliseconds.is_none()
            && self.microseconds.is_none()
            && self.nanoseconds.is_none()
    }

    fn into_duration(
        self,
        defaults: Option<&temporal_rs::Duration>,
    ) -> Result<temporal_rs::Duration, Error> {
        Ok(temporal_rs::Duration::new(
            self.years
                .unwrap_or_else(|| defaults.map_or(0, |d| d.years())),
            self.months
                .unwrap_or_else(|| defaults.map_or(0, |d| d.months())),
            self.weeks
                .unwrap_or_else(|| defaults.map_or(0, |d| d.weeks())),
            self.days
                .unwrap_or_else(|| defaults.map_or(0, |d| d.days())),
            self.hours
                .unwrap_or_else(|| defaults.map_or(0, |d| d.hours())),
            self.minutes
                .unwrap_or_else(|| defaults.map_or(0, |d| d.minutes())),
            self.seconds
                .unwrap_or_else(|| defaults.map_or(0, |d| d.seconds())),
            self.milliseconds
                .unwrap_or_else(|| defaults.map_or(0, |d| d.milliseconds())),
            self.microseconds
                .unwrap_or_else(|| defaults.map_or(0, |d| d.microseconds())),
            self.nanoseconds
                .unwrap_or_else(|| defaults.map_or(0, |d| d.nanoseconds())),
        )?)
    }
}

fn parse_duration_integer(value: &mut tTJSVariant) -> Result<i128, Error> {
    i128::to_param(value).map_err(Error::from)
}

fn parse_relative_to(value: &mut tTJSVariant) -> Result<temporal_rs::options::RelativeTo, Error> {
    use temporal_rs::options::RelativeTo;

    if PlainDate::is_instance_of2(value) {
        return Ok(RelativeTo::PlainDate(PlainDate::get_ref2(value).0.clone()));
    }
    if ZonedDateTime::is_instance_of2(value) {
        return Ok(RelativeTo::ZonedDateTime(
            ZonedDateTime::get_ref2(value).0.clone(),
        ));
    }
    if !value.is_string() {
        return Err(TypeError("string, PlainDate, or ZonedDateTime").into());
    }

    let text = String::to_param(value)?;
    let provider = &*temporal_rs::provider::COMPILED_TZ_PROVIDER;
    Ok(RelativeTo::try_from_str_with_provider(&text, provider)?)
}

fn parse_relative_to_option(
    object: &mut iTJSDispatch2,
) -> Result<Option<temporal_rs::options::RelativeTo>, Error> {
    let mut relative_to = object.get("relativeTo")?;
    match relative_to.as_mut() {
        Some(value) if !value.is_void() => Ok(Some(parse_relative_to(value)?)),
        _ => Ok(None),
    }
}

fn duration_variant(value: temporal_rs::Duration) -> tTJSVariant {
    let object = Duration::create(Duration(value));
    let result = tTJSVariant::from(object);
    unsafe { (*object).release() };
    result
}

#[Tjs2Class]
#[tjs(new = "Temporal.Duration", class_name = "Temporal.Duration")]
impl Duration {
    fn new(
        years: Option<i64>,
        months: Option<i64>,
        weeks: Option<i64>,
        days: Option<i64>,
        hours: Option<i64>,
        minutes: Option<i64>,
        seconds: Option<i64>,
        milliseconds: Option<i64>,
        microseconds: Option<i128>,
        nanoseconds: Option<i128>,
    ) -> Result<Self, Error> {
        Ok(Self(temporal_rs::Duration::new(
            years.unwrap_or(0),
            months.unwrap_or(0),
            weeks.unwrap_or(0),
            days.unwrap_or(0),
            hours.unwrap_or(0),
            minutes.unwrap_or(0),
            seconds.unwrap_or(0),
            milliseconds.unwrap_or(0),
            microseconds.unwrap_or(0),
            nanoseconds.unwrap_or(0),
        )?))
    }

    #[tjs(static_method)]
    fn compare(
        duration1: &mut tTJSVariant,
        duration2: &mut tTJSVariant,
        options: Option<&mut tTJSVariant>,
    ) -> Result<i32, Error> {
        let d1 = Self::from(duration1)?;
        let d2 = Self::from(duration2)?;
        let mut relative_to = None;
        if let Some(options) = options {
            let a = options.as_object_no_add_ref();
            if a.is_null() {
                return Err("options is not a object.".into());
            }
            let c = unsafe { &mut (*a) };
            relative_to = parse_relative_to_option(c)?;
        }
        Ok(d1.0.compare(&d2.0, relative_to)? as i8 as i32)
    }

    #[allow(non_upper_case_globals)]
    fn from(info: &mut tTJSVariant) -> Result<Self, Error> {
        match info.typ() {
            tTJSVariantType_tvtObject => {
                if Duration::is_instance_of2(info) {
                    let inf = Duration::get_ref2(info);
                    return Ok(Self(inf.0.clone()));
                }
                let fields = de::from::<DurationFromInfo>(info)?;
                if fields.is_empty() {
                    return Err(TypeError("Duration-like object with at least one field").into());
                }
                Ok(Self(fields.into_duration(None)?))
            }
            tTJSVariantType_tvtString => {
                let s = String::to_param(info)?;
                Ok(Self(temporal_rs::Duration::from_str(&s)?))
            }
            _ => Err(TypeError("string or Duration or Dict").into()),
        }
    }

    fn abs(&self) -> Result<tTJSVariant, Error> {
        Ok(duration_variant(self.0.abs()))
    }

    fn add(&self, other: &mut tTJSVariant) -> Result<tTJSVariant, Error> {
        let re = if Self::is_instance_of2(other) {
            let dur = Self::get_ref2(other);
            self.0.add(&dur.0)?
        } else {
            let dur = Self::from(other)?;
            self.0.add(&dur.0)?
        };
        Ok(duration_variant(re))
    }

    fn negated(&self) -> Result<tTJSVariant, Error> {
        Ok(duration_variant(self.0.negated()))
    }

    fn get_years(&self) -> i64 {
        self.0.years()
    }

    fn get_months(&self) -> i64 {
        self.0.months()
    }

    fn get_weeks(&self) -> i64 {
        self.0.weeks()
    }

    fn get_days(&self) -> i64 {
        self.0.days()
    }

    fn get_hours(&self) -> i64 {
        self.0.hours()
    }

    fn get_minutes(&self) -> i64 {
        self.0.minutes()
    }

    fn get_seconds(&self) -> i64 {
        self.0.seconds()
    }

    fn get_milliseconds(&self) -> i64 {
        self.0.milliseconds()
    }

    fn get_microseconds(&self) -> i128 {
        self.0.microseconds()
    }

    fn get_nanoseconds(&self) -> i128 {
        self.0.nanoseconds()
    }

    fn get_sign(&self) -> i32 {
        self.0.sign() as i8 as i32
    }

    fn get_blank(&self) -> bool {
        self.0.is_zero()
    }

    fn with(&self, info: &mut tTJSVariant) -> Result<tTJSVariant, Error> {
        let fields = de::from::<DurationFromInfo>(info)?;
        if fields.is_empty() {
            return Err(TypeError("Duration-like object with at least one field").into());
        }
        Ok(duration_variant(fields.into_duration(Some(&self.0))?))
    }

    fn subtract(&self, other: &mut tTJSVariant) -> Result<tTJSVariant, Error> {
        let re = if Self::is_instance_of2(other) {
            self.0.subtract(&Self::get_ref2(other).0)?
        } else {
            self.0.subtract(&Self::from(other)?.0)?
        };
        Ok(duration_variant(re))
    }

    fn round(&self, round_to: &mut tTJSVariant) -> Result<tTJSVariant, Error> {
        let mut largest_unit = None;
        let mut smallest_unit = None;
        let mut rounding_mode = None;
        let mut increment = None;
        let relative_to;

        if round_to.is_string() {
            smallest_unit = Some(de::from::<Unit>(round_to)?.to_unit());
            relative_to = None;
        } else {
            let object = round_to.as_object_no_add_ref();
            if object.is_null() {
                return Err(TypeError("string or object").into());
            }
            let object = unsafe { &mut (*object) };
            object.with_get_serde("largestUnit", |unit: Unit| {
                largest_unit = Some(unit.to_unit());
            })?;
            relative_to = parse_relative_to_option(object)?;
            let mut value = object.get("roundingIncrement")?;
            if let Some(value) = value.as_mut().filter(|value| !value.is_void()) {
                let number = parse_duration_integer(value)?;
                let number =
                    u32::try_from(number).map_err(|_| Error::from(TemporalError::range()))?;
                increment = Some(temporal_rs::options::RoundingIncrement::try_new(number)?);
            }
            object.with_get_serde("roundingMode", |mode: RoundingMode| {
                rounding_mode = Some(mode.to_rounding_mode());
            })?;
            object.with_get_serde("smallestUnit", |unit: Unit| {
                smallest_unit = Some(unit.to_unit());
            })?;
        }

        let mut round_options = temporal_rs::options::RoundingOptions::default();
        round_options.largest_unit = largest_unit;
        round_options.smallest_unit = smallest_unit;
        round_options.rounding_mode = rounding_mode;
        round_options.increment = increment;
        let result = self.0.round(round_options, relative_to)?;
        Ok(duration_variant(result))
    }

    fn total(&self, total_of: &mut tTJSVariant) -> Result<f64, Error> {
        let (unit, relative_to) = if total_of.is_string() {
            (de::from::<Unit>(total_of)?.to_unit(), None)
        } else {
            let object = total_of.as_object_no_add_ref();
            if object.is_null() {
                return Err(TypeError("string or object").into());
            }
            let object = unsafe { &mut (*object) };
            let mut unit = None;
            object
                .with_get_serde("unit", |value: Unit| {
                    unit = Some(value.to_unit());
                })?
                .ok_or_else(|| Error::from("unit must be specified."))?;
            (unit.unwrap(), parse_relative_to_option(object)?)
        };

        Ok(self.0.total(unit, relative_to)?.as_inner())
    }

    #[tjs(case = camel, serde)]
    fn to_locale_string(
        &self,
        locales: Option<locales::Locales>,
        options: Option<locales::DurationFormatOptions>,
    ) -> Result<String, Error> {
        locales::format_duration(&self.0, locales, options)
    }

    #[tjs(case = camel)]
    fn to_string(&self, options: Option<&mut tTJSVariant>) -> Result<String, Error> {
        let mut precision = FractionalSecondDigits::Auto;
        let mut rounding_mode = RoundingMode::Trunc;
        let mut smallest_unit = None;
        if let Some(options) = options {
            let object = options.as_object_no_add_ref();
            if object.is_null() {
                return Err(TypeError("object").into());
            }
            let object = unsafe { &mut (*object) };
            object.with_get_serde("fractionalSecondDigits", |value| precision = value)?;
            object.with_get_serde("roundingMode", |value| rounding_mode = value)?;
            object.with_get_serde("smallestUnit", |value: Unit| {
                smallest_unit = Some(value.to_unit());
            })?;
        }
        Ok(self
            .0
            .as_temporal_string(temporal_rs::options::ToStringRoundingOptions {
                precision: precision.to_precision()?,
                smallest_unit,
                rounding_mode: Some(rounding_mode.to_rounding_mode()),
            })?)
    }

    #[tjs(rename = "toJSON")]
    fn to_json(&self) -> Result<String, Error> {
        self.to_string(None)
    }
}

#[cfg(feature = "drop")]
impl Drop for Duration {
    fn drop(&mut self) {
        log!("Duration: dropped {:?}", self.0)
    }
}

struct Now {}

#[Tjs2Class]
#[tjs(class_name = "Temporal.Now")]
impl Now {
    #[tjs(static_method)]
    fn instant() -> Result<tTJSVariant, Error> {
        let now = temporal_rs::now::Now::new(temporal_rs::sys::LocalHostSystem).instant()?;
        let n = Instant::create(Instant(now));
        let re = tTJSVariant::from(n);
        unsafe { (*n).release() };
        Ok(re)
    }

    #[tjs(static_method, case = camel)]
    fn time_zone_id() -> Result<String, Error> {
        let now = temporal_rs::now::Now::new(temporal_rs::sys::LocalHostSystem);
        let tz = now.time_zone()?;
        Ok(tz.identifier()?)
    }

    #[tjs(static_method, rename = "plainDateISO")]
    fn plain_date_iso(time_zone: Option<&mut tTJSVariant>) -> Result<tTJSVariant, Error> {
        let time_zone = if let Some(tz) = time_zone {
            if tz.is_string() {
                Some(temporal_rs::TimeZone::try_from_str(&String::to_param(tz)?)?)
            } else if ZonedDateTime::is_instance_of2(tz) {
                Some(ZonedDateTime::get_ref2(tz).0.time_zone().clone())
            } else {
                return Err(TypeError("string or ZonedDateTime").into());
            }
        } else {
            None
        };
        let now = temporal_rs::now::Now::new(temporal_rs::sys::LocalHostSystem)
            .plain_date_iso(time_zone)?;
        let n = PlainDate::create(PlainDate(now));
        let re = tTJSVariant::from(n);
        unsafe { (*n).release() };
        Ok(re)
    }

    #[tjs(static_method, rename = "plainDateTimeISO")]
    fn plain_date_time_iso(time_zone: Option<&mut tTJSVariant>) -> Result<tTJSVariant, Error> {
        let time_zone = match time_zone {
            Some(tz) if !tz.is_void() => Some(parse_time_zone(tz)?),
            _ => None,
        };
        let now = temporal_rs::now::Now::new(temporal_rs::sys::LocalHostSystem)
            .plain_date_time_iso(time_zone)?;
        Ok(plain_date_time_variant(now))
    }

    #[tjs(static_method, rename = "plainTimeISO")]
    fn plain_time_iso(time_zone: Option<&mut tTJSVariant>) -> Result<tTJSVariant, Error> {
        let time_zone = match time_zone {
            Some(tz) if !tz.is_void() => Some(parse_time_zone(tz)?),
            _ => None,
        };
        let now = temporal_rs::now::Now::new(temporal_rs::sys::LocalHostSystem)
            .plain_time_iso(time_zone)?;
        Ok(plain_time_variant(now))
    }

    #[tjs(static_method, rename = "zonedDateTimeISO")]
    fn zoned_date_time_iso(time_zone: Option<&mut tTJSVariant>) -> Result<tTJSVariant, Error> {
        let time_zone = match time_zone {
            Some(tz) if !tz.is_void() => Some(parse_time_zone(tz)?),
            _ => None,
        };
        let now = temporal_rs::now::Now::new(temporal_rs::sys::LocalHostSystem)
            .zoned_date_time_iso(time_zone)?;
        Ok(zoned_date_time_variant(now))
    }
}

struct PlainDate(temporal_rs::PlainDate);

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
enum PlainDateOverflow {
    #[default]
    Constrain,
    Reject,
}

impl Into<temporal_rs::options::Overflow> for PlainDateOverflow {
    fn into(self) -> temporal_rs::options::Overflow {
        match self {
            Self::Constrain => temporal_rs::options::Overflow::Constrain,
            Self::Reject => temporal_rs::options::Overflow::Reject,
        }
    }
}

#[derive(Deserialize)]
struct PlainDateFromOptions {
    overflow: Option<PlainDateOverflow>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlainDateFromInfo {
    calendar: Option<String>,
    day: Option<u8>,
    era: Option<String>,
    era_year: Option<i32>,
    month: Option<u8>,
    month_code: Option<String>,
    year: Option<i32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlainDateWithInfo {
    day: Option<u8>,
    era: Option<String>,
    era_year: Option<i32>,
    month: Option<u8>,
    month_code: Option<String>,
    year: Option<i32>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
enum CalendarName {
    #[default]
    Auto,
    Always,
    Never,
    Critical,
}

impl From<CalendarName> for temporal_rs::options::DisplayCalendar {
    fn from(value: CalendarName) -> Self {
        match value {
            CalendarName::Auto => Self::Auto,
            CalendarName::Always => Self::Always,
            CalendarName::Never => Self::Never,
            CalendarName::Critical => Self::Critical,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct PlainDateToStringOptions {
    calendar_name: Option<CalendarName>,
}

fn plain_date_variant(value: temporal_rs::PlainDate) -> tTJSVariant {
    let object = PlainDate::create(PlainDate(value));
    let result = tTJSVariant::from(object);
    unsafe { (*object).release() };
    result
}

fn parse_calendar_fields(
    day: Option<u8>,
    era: Option<String>,
    era_year: Option<i32>,
    month: Option<u8>,
    month_code: Option<String>,
    year: Option<i32>,
) -> Result<temporal_rs::fields::CalendarFields, Error> {
    let month_code = match month_code {
        Some(m) => Some(temporal_rs::MonthCode::try_from_utf8(m.as_bytes())?),
        None => None,
    };
    let era = match era {
        Some(m) => Some(
            temporal_rs::TinyAsciiStr::try_from_str(&m).map_err(|e| Error::from(format!("{e}")))?,
        ),
        None => None,
    };
    Ok(temporal_rs::fields::CalendarFields {
        year,
        month,
        month_code,
        day,
        era,
        era_year,
    })
}

fn parse_time_zone(value: &mut tTJSVariant) -> Result<temporal_rs::TimeZone, Error> {
    if value.is_string() {
        Ok(temporal_rs::TimeZone::try_from_str(&String::to_param(
            value,
        )?)?)
    } else if ZonedDateTime::is_instance_of2(value) {
        Ok(ZonedDateTime::get_ref2(value).0.time_zone().clone())
    } else {
        Err(TypeError("string or ZonedDateTime").into())
    }
}

fn parse_plain_date_diff_opt(
    options: Option<&mut tTJSVariant>,
) -> Result<temporal_rs::options::DifferenceSettings, Error> {
    let mut opt = temporal_rs::options::DifferenceSettings::default();
    if let Some(options) = options {
        if !options.is_void() {
            let a = options.as_object_no_add_ref();
            if a.is_null() {
                return Err("options is not a object.".into());
            }
            let c = unsafe { &mut (*a) };
            c.with_get_serde("largestUnit", |s: Unit| {
                opt.largest_unit = Some(s.to_unit());
            })?;
            let mut t = c.get("roundingIncrement")?;
            if let Some(t) = t.as_mut().filter(|v| !v.is_void()) {
                let inc = u32::try_from(parse_duration_integer(t)?)
                    .map_err(|_| Error::from(TemporalError::range()))?;
                opt.increment = Some(temporal_rs::options::RoundingIncrement::try_new(inc)?);
            }
            c.with_get_serde("roundingMode", |s: RoundingMode| {
                opt.rounding_mode = Some(s.to_rounding_mode());
            })?;
            c.with_get_serde("smallestUnit", |s: Unit| {
                opt.smallest_unit = Some(s.to_unit());
            })?;
        }
    }
    Ok(opt)
}

#[Tjs2Class]
#[tjs(new = "Temporal.PlainDate", class_name = "Temporal.PlainDate")]
impl PlainDate {
    fn new(year: i64, month: i64, day: i64, calendar: Option<String>) -> Result<Self, Error> {
        let year = try_from_int(year)?;
        let month = try_from_int(month)?;
        let day = try_from_int(day)?;
        if let Some(c) = calendar {
            let c = temporal_rs::Calendar::try_from_utf8(c.as_bytes())?;
            Ok(Self(temporal_rs::PlainDate::new(year, month, day, c)?))
        } else {
            Ok(Self(temporal_rs::PlainDate::new_iso(year, month, day)?))
        }
    }

    #[tjs(static_method)]
    fn compare(date1: &mut tTJSVariant, date2: &mut tTJSVariant) -> Result<i32, Error> {
        let date1 = Self::from(date1, None)?;
        let date2 = Self::from(date2, None)?;
        Ok(date1.0.compare_iso(&date2.0) as i8 as i32)
    }

    #[allow(non_upper_case_globals)]
    fn from(
        info: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<Self, Error> {
        match info.typ() {
            tTJSVariantType_tvtObject => {
                if Self::is_instance_of2(info) {
                    return Ok(Self(Self::get_ref2(info).0.clone()));
                } else if PlainDateTime::is_instance_of2(info) {
                    return Ok(Self(PlainDateTime::get_ref2(info).0.to_plain_date()));
                } else if ZonedDateTime::is_instance_of2(info) {
                    return Ok(Self(ZonedDateTime::get_ref2(info).0.to_plain_date()));
                }
                let info = de::from::<PlainDateFromInfo>(info)?;
                let fields = parse_calendar_fields(
                    info.day,
                    info.era,
                    info.era_year,
                    info.month,
                    info.month_code,
                    info.year,
                )?;
                let calendar = if let Some(i) = info.calendar {
                    temporal_rs::Calendar::try_from_utf8(i.as_bytes())?
                } else {
                    temporal_rs::Calendar::ISO
                };
                let info = temporal_rs::partial::PartialDate {
                    calendar_fields: fields,
                    calendar,
                };
                let overflow = options.map(|s| s.overflow).flatten().map(|s| s.into());
                Ok(Self(temporal_rs::PlainDate::from_partial(info, overflow)?))
            }
            tTJSVariantType_tvtString => {
                let s = String::to_param(info)?;
                Ok(Self(temporal_rs::PlainDate::from_str(&s)?))
            }
            _ => Err(
                TypeError("string or PlainDate or PlainDateTime or ZonedDateTime or dict").into(),
            ),
        }
    }

    #[tjs(case = camel)]
    fn get_calendar_id(&self) -> String {
        self.0.calendar().identifier().to_owned()
    }

    fn get_era(&self) -> Option<String> {
        self.0.era().map(|e| e.to_string())
    }

    #[tjs(case = camel)]
    fn get_era_year(&self) -> Option<i32> {
        self.0.era_year()
    }

    fn get_year(&self) -> i32 {
        self.0.year()
    }

    fn get_month(&self) -> i32 {
        i32::from(self.0.month())
    }

    #[tjs(case = camel)]
    fn get_month_code(&self) -> String {
        self.0.month_code().as_str().to_owned()
    }

    fn get_day(&self) -> i32 {
        i32::from(self.0.day())
    }

    #[tjs(case = camel)]
    fn get_day_of_week(&self) -> i32 {
        i32::from(self.0.day_of_week())
    }

    #[tjs(case = camel)]
    fn get_day_of_year(&self) -> i32 {
        i32::from(self.0.day_of_year())
    }

    #[tjs(case = camel)]
    fn get_week_of_year(&self) -> Option<i32> {
        self.0.week_of_year().map(i32::from)
    }

    #[tjs(case = camel)]
    fn get_year_of_week(&self) -> Option<i32> {
        self.0.year_of_week()
    }

    #[tjs(case = camel)]
    fn get_days_in_week(&self) -> i32 {
        i32::from(self.0.days_in_week())
    }

    #[tjs(case = camel)]
    fn get_days_in_month(&self) -> i32 {
        i32::from(self.0.days_in_month())
    }

    #[tjs(case = camel)]
    fn get_days_in_year(&self) -> i32 {
        i32::from(self.0.days_in_year())
    }

    #[tjs(case = camel)]
    fn get_months_in_year(&self) -> i32 {
        i32::from(self.0.months_in_year())
    }

    #[tjs(case = camel)]
    fn get_in_leap_year(&self) -> bool {
        self.0.in_leap_year()
    }

    fn add(
        &self,
        duration: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<tTJSVariant, Error> {
        let overflow = options.and_then(|o| o.overflow).map(Into::into);
        let v = if Duration::is_instance_of2(duration) {
            self.0.add(&Duration::get_ref2(duration).0, overflow)?
        } else {
            let dur = Duration::from(duration)?;
            self.0.add(&dur.0, overflow)?
        };
        Ok(plain_date_variant(v))
    }

    fn subtract(
        &self,
        duration: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<tTJSVariant, Error> {
        let overflow = options.and_then(|o| o.overflow).map(Into::into);
        let v = if Duration::is_instance_of2(duration) {
            self.0.subtract(&Duration::get_ref2(duration).0, overflow)?
        } else {
            let dur = Duration::from(duration)?;
            self.0.subtract(&dur.0, overflow)?
        };
        Ok(plain_date_variant(v))
    }

    fn with(
        &self,
        info: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<tTJSVariant, Error> {
        if info.typ() != tTJSVariantType_tvtObject {
            return Err(TypeError("PlainDate-like object").into());
        }
        let obj = info.as_object_no_add_ref();
        if obj.is_null() {
            return Err(TypeError("PlainDate-like object").into());
        }
        let obj_ref = unsafe { &mut (*obj) };
        if obj_ref.get("calendar")?.is_some_and(|v| !v.is_void())
            || obj_ref.get("timeZone")?.is_some_and(|v| !v.is_void())
        {
            return Err(TypeError("PlainDate.with() does not accept calendar or timeZone").into());
        }
        let info = de::from::<PlainDateWithInfo>(info)?;
        let fields = parse_calendar_fields(
            info.day,
            info.era,
            info.era_year,
            info.month,
            info.month_code,
            info.year,
        )?;
        let overflow = options.and_then(|o| o.overflow).map(Into::into);
        Ok(plain_date_variant(self.0.with(fields, overflow)?))
    }

    #[tjs(case = camel)]
    fn with_calendar(&self, calendar: String) -> Result<tTJSVariant, Error> {
        let cal = temporal_rs::Calendar::try_from_utf8(calendar.as_bytes())?;
        Ok(plain_date_variant(self.0.with_calendar(cal)))
    }

    fn until(
        &self,
        other: &mut tTJSVariant,
        options: Option<&mut tTJSVariant>,
    ) -> Result<tTJSVariant, Error> {
        let other = Self::from(other, None)?;
        let opt = parse_plain_date_diff_opt(options)?;
        Ok(duration_variant(self.0.until(&other.0, opt)?))
    }

    fn since(
        &self,
        other: &mut tTJSVariant,
        options: Option<&mut tTJSVariant>,
    ) -> Result<tTJSVariant, Error> {
        let other = Self::from(other, None)?;
        let opt = parse_plain_date_diff_opt(options)?;
        Ok(duration_variant(self.0.since(&other.0, opt)?))
    }

    fn equals(&self, other: &mut tTJSVariant) -> Result<bool, Error> {
        let other = Self::from(other, None)?;
        Ok(self.0 == other.0)
    }

    #[tjs(case = camel)]
    fn to_plain_date_time(
        &self,
        plain_time: Option<&mut tTJSVariant>,
    ) -> Result<tTJSVariant, Error> {
        let time = match plain_time {
            Some(pt) => Some(PlainTime::from(pt, None)?.0),
            _ => None,
        };
        let dt = self.0.to_plain_date_time(time)?;
        let obj = PlainDateTime::create(PlainDateTime(dt));
        let re = tTJSVariant::from(obj);
        unsafe { (*obj).release() };
        Ok(re)
    }

    #[tjs(case = camel)]
    fn to_zoned_date_time(&self, item: &mut tTJSVariant) -> Result<tTJSVariant, Error> {
        let (time_zone, plain_time) = if item.is_string() || ZonedDateTime::is_instance_of2(item) {
            (parse_time_zone(item)?, None)
        } else if item.is_object() {
            let obj = item.as_object_no_add_ref();
            if obj.is_null() {
                return Err(TypeError("string or object with timeZone").into());
            }
            let obj_ref = unsafe { &mut (*obj) };
            let mut tz_var = obj_ref
                .get("timeZone")?
                .filter(|v| !v.is_void())
                .ok_or_else(|| Error::from(TypeError("timeZone must be specified")))?;
            let tz = parse_time_zone(&mut tz_var)?;
            let mut pt_var = obj_ref.get("plainTime")?;
            let pt = match pt_var.as_mut() {
                Some(v) if !v.is_void() => Some(PlainTime::from(v, None)?.0),
                _ => None,
            };
            (tz, pt)
        } else {
            return Err(TypeError("string or object with timeZone").into());
        };
        let zdt = self.0.to_zoned_date_time(time_zone, plain_time)?;
        let obj = ZonedDateTime::create(ZonedDateTime(zdt));
        let re = tTJSVariant::from(obj);
        unsafe { (*obj).release() };
        Ok(re)
    }

    #[tjs(case = camel)]
    fn to_plain_year_month(&self) -> Result<tTJSVariant, Error> {
        let ym = self.0.to_plain_year_month()?;
        let obj = PlainYearMonth::create(PlainYearMonth(ym));
        let re = tTJSVariant::from(obj);
        unsafe { (*obj).release() };
        Ok(re)
    }

    #[tjs(case = camel)]
    fn to_plain_month_day(&self) -> Result<tTJSVariant, Error> {
        let md = self.0.to_plain_month_day()?;
        let obj = PlainMonthDay::create(PlainMonthDay(md));
        let re = tTJSVariant::from(obj);
        unsafe { (*obj).release() };
        Ok(re)
    }

    #[tjs(case = camel, serde)]
    fn to_string(&self, options: Option<PlainDateToStringOptions>) -> String {
        let display_calendar = options
            .and_then(|o| o.calendar_name)
            .map(Into::into)
            .unwrap_or_default();
        self.0.to_ixdtf_string(display_calendar)
    }

    #[tjs(case = camel, serde)]
    fn to_locale_string(
        &self,
        locales: Option<locales::Locales>,
        options: Option<locales::ToLocaleStringOptions>,
    ) -> Result<String, Error> {
        locales::format_plain_date(&self.0, locales, options)
    }

    #[tjs(rename = "toJSON")]
    #[inline(always)]
    fn to_json(&self) -> String {
        self.0
            .to_ixdtf_string(temporal_rs::options::DisplayCalendar::Auto)
    }
}

#[cfg(feature = "drop")]
impl Drop for PlainDate {
    fn drop(&mut self) {
        log!("PlainDate: dropped {:?}", self.0)
    }
}

struct PlainTime(temporal_rs::PlainTime);

#[derive(Deserialize)]
struct PlainTimeFromInfo {
    hour: Option<u8>,
    minute: Option<u8>,
    second: Option<u8>,
    millisecond: Option<u16>,
    microsecond: Option<u16>,
    nanosecond: Option<u16>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct PlainTimeToStringOptions {
    fractional_second_digits: Option<FractionalSecondDigits>,
    rounding_mode: Option<RoundingMode>,
    smallest_unit: Option<Unit>,
}

fn plain_time_variant(value: temporal_rs::PlainTime) -> tTJSVariant {
    let object = PlainTime::create(PlainTime(value));
    let result = tTJSVariant::from(object);
    unsafe { (*object).release() };
    result
}

#[Tjs2Class]
#[tjs(new = "Temporal.PlainTime", class_name = "Temporal.PlainTime")]
impl PlainTime {
    fn new(
        hour: Option<i64>,
        minute: Option<i64>,
        second: Option<i64>,
        millisecond: Option<i64>,
        microsecond: Option<i64>,
        nanosecond: Option<i64>,
    ) -> Result<Self, Error> {
        let hour = u8::try_from(hour.unwrap_or(0)).map_err(|_| TemporalError::range())?;
        let minute = u8::try_from(minute.unwrap_or(0)).map_err(|_| TemporalError::range())?;
        let second = u8::try_from(second.unwrap_or(0)).map_err(|_| TemporalError::range())?;
        let millisecond =
            u16::try_from(millisecond.unwrap_or(0)).map_err(|_| TemporalError::range())?;
        let microsecond =
            u16::try_from(microsecond.unwrap_or(0)).map_err(|_| TemporalError::range())?;
        let nanosecond =
            u16::try_from(nanosecond.unwrap_or(0)).map_err(|_| TemporalError::range())?;
        Ok(Self(temporal_rs::PlainTime::try_new(
            hour,
            minute,
            second,
            millisecond,
            microsecond,
            nanosecond,
        )?))
    }

    #[tjs(static_method)]
    fn compare(time1: &mut tTJSVariant, time2: &mut tTJSVariant) -> Result<i32, Error> {
        let t1 = Self::from(time1, None)?;
        let t2 = Self::from(time2, None)?;
        Ok(std::cmp::Ord::cmp(&t1.0, &t2.0) as i8 as i32)
    }

    #[allow(non_upper_case_globals)]
    fn from(
        info: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<Self, Error> {
        match info.typ() {
            tTJSVariantType_tvtObject => {
                if Self::is_instance_of2(info) {
                    return Ok(Self(Self::get_ref2(info).0));
                } else if PlainDateTime::is_instance_of2(info) {
                    return Ok(Self(PlainDateTime::get_ref2(info).0.to_plain_time()));
                } else if ZonedDateTime::is_instance_of2(info) {
                    return Ok(Self(ZonedDateTime::get_ref2(info).0.to_plain_time()));
                }
                let info = de::from::<PlainTimeFromInfo>(info)?;
                let partial = temporal_rs::partial::PartialTime {
                    hour: info.hour,
                    minute: info.minute,
                    second: info.second,
                    millisecond: info.millisecond,
                    microsecond: info.microsecond,
                    nanosecond: info.nanosecond,
                };
                let overflow = options.and_then(|o| o.overflow).map(Into::into);
                Ok(Self(temporal_rs::PlainTime::from_partial(
                    partial, overflow,
                )?))
            }
            tTJSVariantType_tvtString => {
                let s = String::to_param(info)?;
                Ok(Self(temporal_rs::PlainTime::from_str(&s)?))
            }
            _ => Err(
                TypeError("string or PlainTime or PlainDateTime or ZonedDateTime or dict").into(),
            ),
        }
    }

    fn get_hour(&self) -> i32 {
        i32::from(self.0.hour())
    }

    fn get_minute(&self) -> i32 {
        i32::from(self.0.minute())
    }

    fn get_second(&self) -> i32 {
        i32::from(self.0.second())
    }

    fn get_millisecond(&self) -> i32 {
        i32::from(self.0.millisecond())
    }

    fn get_microsecond(&self) -> i32 {
        i32::from(self.0.microsecond())
    }

    fn get_nanosecond(&self) -> i32 {
        i32::from(self.0.nanosecond())
    }

    fn add(&self, duration: &mut tTJSVariant) -> Result<tTJSVariant, Error> {
        let v = if Duration::is_instance_of2(duration) {
            self.0.add(&Duration::get_ref2(duration).0)?
        } else {
            let dur = Duration::from(duration)?;
            self.0.add(&dur.0)?
        };
        Ok(plain_time_variant(v))
    }

    fn subtract(&self, duration: &mut tTJSVariant) -> Result<tTJSVariant, Error> {
        let v = if Duration::is_instance_of2(duration) {
            self.0.subtract(&Duration::get_ref2(duration).0)?
        } else {
            let dur = Duration::from(duration)?;
            self.0.subtract(&dur.0)?
        };
        Ok(plain_time_variant(v))
    }

    fn with(
        &self,
        info: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<tTJSVariant, Error> {
        if info.typ() != tTJSVariantType_tvtObject {
            return Err(TypeError("PlainTime-like object").into());
        }
        let obj = info.as_object_no_add_ref();
        if obj.is_null() {
            return Err(TypeError("PlainTime-like object").into());
        }
        let obj_ref = unsafe { &mut (*obj) };
        if obj_ref.get("calendar")?.is_some_and(|v| !v.is_void())
            || obj_ref.get("timeZone")?.is_some_and(|v| !v.is_void())
        {
            return Err(TypeError("PlainTime.with() does not accept calendar or timeZone").into());
        }
        let info = de::from::<PlainTimeFromInfo>(info)?;
        let partial = temporal_rs::partial::PartialTime {
            hour: info.hour,
            minute: info.minute,
            second: info.second,
            millisecond: info.millisecond,
            microsecond: info.microsecond,
            nanosecond: info.nanosecond,
        };
        let overflow = options.and_then(|o| o.overflow).map(Into::into);
        Ok(plain_time_variant(self.0.with(partial, overflow)?))
    }

    fn round(&self, round_to: &mut tTJSVariant) -> Result<tTJSVariant, Error> {
        let mut opt = temporal_rs::options::RoundingOptions::default();
        if round_to.is_string() {
            opt.smallest_unit = Some(de::from::<Unit>(round_to)?.to_unit());
        } else {
            let obj = round_to.as_object_no_add_ref();
            if obj.is_null() {
                return Err(TypeError("string or object").into());
            }
            let obj_ref = unsafe { &mut (*obj) };
            obj_ref
                .with_get_serde("smallestUnit", |s: Unit| {
                    opt.smallest_unit = Some(s.to_unit());
                })?
                .ok_or_else(|| Error::from("smallestUnit must specified."))?;
            let mut t = obj_ref.get("roundingIncrement")?;
            if let Some(t) = t.as_mut().filter(|v| !v.is_void()) {
                let inc = u32::try_from(parse_duration_integer(t)?)
                    .map_err(|_| Error::from(TemporalError::range()))?;
                opt.increment = Some(temporal_rs::options::RoundingIncrement::try_new(inc)?);
            }
            obj_ref.with_get_serde("roundingMode", |s: RoundingMode| {
                opt.rounding_mode = Some(s.to_rounding_mode());
            })?;
        }
        Ok(plain_time_variant(self.0.round(opt)?))
    }

    fn until(
        &self,
        other: &mut tTJSVariant,
        options: Option<&mut tTJSVariant>,
    ) -> Result<tTJSVariant, Error> {
        let other = Self::from(other, None)?;
        let opt = parse_plain_date_diff_opt(options)?;
        Ok(duration_variant(self.0.until(&other.0, opt)?))
    }

    fn since(
        &self,
        other: &mut tTJSVariant,
        options: Option<&mut tTJSVariant>,
    ) -> Result<tTJSVariant, Error> {
        let other = Self::from(other, None)?;
        let opt = parse_plain_date_diff_opt(options)?;
        Ok(duration_variant(self.0.since(&other.0, opt)?))
    }

    fn equals(&self, other: &mut tTJSVariant) -> Result<bool, Error> {
        let other = Self::from(other, None)?;
        Ok(self.0 == other.0)
    }

    #[tjs(case = camel, serde)]
    fn to_string(&self, options: Option<PlainTimeToStringOptions>) -> Result<String, Error> {
        let options = options.unwrap_or_default();
        let precision = options
            .fractional_second_digits
            .map(|p| p.to_precision())
            .transpose()?
            .unwrap_or(temporal_rs::parsers::Precision::Auto);
        let rounding_mode = options.rounding_mode.map(|m| m.to_rounding_mode());
        let smallest_unit = options.smallest_unit.map(|u| u.to_unit());
        Ok(self
            .0
            .to_ixdtf_string(temporal_rs::options::ToStringRoundingOptions {
                precision,
                smallest_unit,
                rounding_mode,
            })?)
    }

    #[tjs(case = camel, serde)]
    fn to_locale_string(
        &self,
        locales: Option<locales::Locales>,
        options: Option<locales::ToLocaleStringOptions>,
    ) -> Result<String, Error> {
        locales::format_plain_time(&self.0, locales, options)
    }

    #[tjs(rename = "toJSON")]
    fn to_json(&self) -> Result<String, Error> {
        Ok(self
            .0
            .to_ixdtf_string(temporal_rs::options::ToStringRoundingOptions::default())?)
    }
}

#[cfg(feature = "drop")]
impl Drop for PlainTime {
    fn drop(&mut self) {
        log!("PlainTime: dropped {:?}", self.0)
    }
}

struct PlainYearMonth(temporal_rs::PlainYearMonth);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlainYearMonthFromInfo {
    calendar: Option<String>,
    era: Option<String>,
    era_year: Option<i32>,
    month: Option<u8>,
    month_code: Option<String>,
    year: Option<i32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlainYearMonthWithInfo {
    era: Option<String>,
    era_year: Option<i32>,
    month: Option<u8>,
    month_code: Option<String>,
    year: Option<i32>,
}

#[derive(Deserialize)]
struct PlainYearMonthToPlainDateInfo {
    day: u8,
}

fn plain_year_month_variant(value: temporal_rs::PlainYearMonth) -> tTJSVariant {
    let object = PlainYearMonth::create(PlainYearMonth(value));
    let result = tTJSVariant::from(object);
    unsafe { (*object).release() };
    result
}

fn parse_year_month_fields(
    era: Option<String>,
    era_year: Option<i32>,
    month: Option<u8>,
    month_code: Option<String>,
    year: Option<i32>,
) -> Result<temporal_rs::fields::YearMonthCalendarFields, Error> {
    let month_code = match month_code {
        Some(m) => Some(temporal_rs::MonthCode::try_from_utf8(m.as_bytes())?),
        None => None,
    };
    let era = match era {
        Some(m) => Some(
            temporal_rs::TinyAsciiStr::try_from_str(&m).map_err(|e| Error::from(format!("{e}")))?,
        ),
        None => None,
    };
    let mut fields = temporal_rs::fields::YearMonthCalendarFields::new();
    fields.year = year;
    fields.month = month;
    fields.month_code = month_code;
    fields.era = era;
    fields.era_year = era_year;
    Ok(fields)
}

#[Tjs2Class]
#[tjs(
    new = "Temporal.PlainYearMonth",
    class_name = "Temporal.PlainYearMonth"
)]
impl PlainYearMonth {
    fn new(
        year: i64,
        month: i64,
        calendar: Option<String>,
        reference_day: Option<i64>,
    ) -> Result<Self, Error> {
        let year = i32::try_from(year).map_err(|_| TemporalError::range())?;
        let month = u8::try_from(month).map_err(|_| TemporalError::range())?;
        let reference_day = reference_day
            .map(u8::try_from)
            .transpose()
            .map_err(|_| TemporalError::range())?;
        let calendar = match calendar {
            Some(c) => temporal_rs::Calendar::try_from_utf8(c.as_bytes())?,
            None => temporal_rs::Calendar::ISO,
        };
        Ok(Self(temporal_rs::PlainYearMonth::try_new(
            year,
            month,
            reference_day,
            calendar,
        )?))
    }

    #[tjs(static_method)]
    fn compare(ym1: &mut tTJSVariant, ym2: &mut tTJSVariant) -> Result<i32, Error> {
        let ym1 = Self::from(ym1, None)?;
        let ym2 = Self::from(ym2, None)?;
        Ok(ym1.0.compare_iso(&ym2.0) as i8 as i32)
    }

    #[allow(non_upper_case_globals)]
    fn from(
        info: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<Self, Error> {
        match info.typ() {
            tTJSVariantType_tvtObject => {
                if Self::is_instance_of2(info) {
                    return Ok(Self(Self::get_ref2(info).0.clone()));
                }
                let info = de::from::<PlainYearMonthFromInfo>(info)?;
                let fields = parse_year_month_fields(
                    info.era,
                    info.era_year,
                    info.month,
                    info.month_code,
                    info.year,
                )?;
                let calendar = if let Some(c) = info.calendar {
                    temporal_rs::Calendar::try_from_utf8(c.as_bytes())?
                } else {
                    temporal_rs::Calendar::ISO
                };
                let partial = temporal_rs::partial::PartialYearMonth {
                    calendar_fields: fields,
                    calendar,
                };
                let overflow = options.and_then(|o| o.overflow).map(Into::into);
                Ok(Self(temporal_rs::PlainYearMonth::from_partial(
                    partial, overflow,
                )?))
            }
            tTJSVariantType_tvtString => {
                let s = String::to_param(info)?;
                Ok(Self(temporal_rs::PlainYearMonth::from_str(&s)?))
            }
            _ => Err(TypeError("string or PlainYearMonth or dict").into()),
        }
    }

    #[tjs(case = camel)]
    fn get_calendar_id(&self) -> String {
        self.0.calendar_id().to_owned()
    }

    fn get_era(&self) -> Option<String> {
        self.0.era().map(|e| e.to_string())
    }

    #[tjs(case = camel)]
    fn get_era_year(&self) -> Option<i32> {
        self.0.era_year()
    }

    fn get_year(&self) -> i32 {
        self.0.year()
    }

    fn get_month(&self) -> i32 {
        i32::from(self.0.month())
    }

    #[tjs(case = camel)]
    fn get_month_code(&self) -> String {
        self.0.month_code().as_str().to_owned()
    }

    #[tjs(case = camel)]
    fn get_days_in_month(&self) -> i32 {
        i32::from(self.0.days_in_month())
    }

    #[tjs(case = camel)]
    fn get_days_in_year(&self) -> i32 {
        i32::from(self.0.days_in_year())
    }

    #[tjs(case = camel)]
    fn get_months_in_year(&self) -> i32 {
        i32::from(self.0.months_in_year())
    }

    #[tjs(case = camel)]
    fn get_in_leap_year(&self) -> bool {
        self.0.in_leap_year()
    }

    fn add(
        &self,
        duration: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<tTJSVariant, Error> {
        let overflow = options
            .and_then(|o| o.overflow)
            .map(Into::into)
            .unwrap_or_default();
        let v = if Duration::is_instance_of2(duration) {
            self.0.add(&Duration::get_ref2(duration).0, overflow)?
        } else {
            let dur = Duration::from(duration)?;
            self.0.add(&dur.0, overflow)?
        };
        Ok(plain_year_month_variant(v))
    }

    fn subtract(
        &self,
        duration: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<tTJSVariant, Error> {
        let overflow = options
            .and_then(|o| o.overflow)
            .map(Into::into)
            .unwrap_or_default();
        let v = if Duration::is_instance_of2(duration) {
            self.0.subtract(&Duration::get_ref2(duration).0, overflow)?
        } else {
            let dur = Duration::from(duration)?;
            self.0.subtract(&dur.0, overflow)?
        };
        Ok(plain_year_month_variant(v))
    }

    fn with(
        &self,
        info: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<tTJSVariant, Error> {
        if info.typ() != tTJSVariantType_tvtObject {
            return Err(TypeError("PlainYearMonth-like object").into());
        }
        let obj = info.as_object_no_add_ref();
        if obj.is_null() {
            return Err(TypeError("PlainYearMonth-like object").into());
        }
        let obj_ref = unsafe { &mut (*obj) };
        if obj_ref.get("calendar")?.is_some_and(|v| !v.is_void())
            || obj_ref.get("timeZone")?.is_some_and(|v| !v.is_void())
        {
            return Err(
                TypeError("PlainYearMonth.with() does not accept calendar or timeZone").into(),
            );
        }
        let info = de::from::<PlainYearMonthWithInfo>(info)?;
        let fields = parse_year_month_fields(
            info.era,
            info.era_year,
            info.month,
            info.month_code,
            info.year,
        )?;
        let overflow = options.and_then(|o| o.overflow).map(Into::into);
        Ok(plain_year_month_variant(self.0.with(fields, overflow)?))
    }

    fn until(
        &self,
        other: &mut tTJSVariant,
        options: Option<&mut tTJSVariant>,
    ) -> Result<tTJSVariant, Error> {
        let other = Self::from(other, None)?;
        let opt = parse_plain_date_diff_opt(options)?;
        Ok(duration_variant(self.0.until(&other.0, opt)?))
    }

    fn since(
        &self,
        other: &mut tTJSVariant,
        options: Option<&mut tTJSVariant>,
    ) -> Result<tTJSVariant, Error> {
        let other = Self::from(other, None)?;
        let opt = parse_plain_date_diff_opt(options)?;
        Ok(duration_variant(self.0.since(&other.0, opt)?))
    }

    fn equals(&self, other: &mut tTJSVariant) -> Result<bool, Error> {
        let other = Self::from(other, None)?;
        Ok(self.0 == other.0)
    }

    #[tjs(case = camel)]
    fn to_plain_date(
        &self,
        #[tjs(serde)] day: PlainYearMonthToPlainDateInfo,
    ) -> Result<tTJSVariant, Error> {
        let fields = temporal_rs::fields::CalendarFields::new().with_day(day.day);
        Ok(plain_date_variant(self.0.to_plain_date(Some(fields))?))
    }

    #[tjs(case = camel, serde)]
    fn to_string(&self, options: Option<PlainDateToStringOptions>) -> String {
        let display_calendar = options
            .and_then(|o| o.calendar_name)
            .map(Into::into)
            .unwrap_or_default();
        self.0.to_ixdtf_string(display_calendar)
    }

    #[tjs(case = camel, serde)]
    fn to_locale_string(
        &self,
        locales: Option<locales::Locales>,
        options: Option<locales::ToLocaleStringOptions>,
    ) -> Result<String, Error> {
        locales::format_plain_year_month(&self.0, locales, options)
    }

    #[tjs(rename = "toJSON")]
    #[inline(always)]
    fn to_json(&self) -> String {
        self.0
            .to_ixdtf_string(temporal_rs::options::DisplayCalendar::Auto)
    }
}

#[cfg(feature = "drop")]
impl Drop for PlainYearMonth {
    fn drop(&mut self) {
        log!("PlainYearMonth: dropped {:?}", self.0)
    }
}

struct PlainMonthDay(temporal_rs::PlainMonthDay);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlainMonthDayToPlainDateInfo {
    year: Option<i32>,
    era: Option<String>,
    era_year: Option<i32>,
}

fn plain_month_day_variant(value: temporal_rs::PlainMonthDay) -> tTJSVariant {
    let object = PlainMonthDay::create(PlainMonthDay(value));
    let result = tTJSVariant::from(object);
    unsafe { (*object).release() };
    result
}

#[Tjs2Class]
#[tjs(new = "Temporal.PlainMonthDay", class_name = "Temporal.PlainMonthDay")]
impl PlainMonthDay {
    fn new(
        month: i64,
        day: i64,
        calendar: Option<String>,
        reference_year: Option<i64>,
    ) -> Result<Self, Error> {
        let month = u8::try_from(month).map_err(|_| TemporalError::range())?;
        let day = u8::try_from(day).map_err(|_| TemporalError::range())?;
        let reference_year = reference_year
            .map(i32::try_from)
            .transpose()
            .map_err(|_| TemporalError::range())?;
        let calendar = match calendar {
            Some(c) => temporal_rs::Calendar::try_from_utf8(c.as_bytes())?,
            None => temporal_rs::Calendar::ISO,
        };
        Ok(Self(temporal_rs::PlainMonthDay::new_with_overflow(
            month,
            day,
            calendar,
            temporal_rs::options::Overflow::Reject,
            reference_year,
        )?))
    }

    #[allow(non_upper_case_globals)]
    fn from(
        info: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<Self, Error> {
        match info.typ() {
            tTJSVariantType_tvtObject => {
                if Self::is_instance_of2(info) {
                    return Ok(Self(Self::get_ref2(info).0.clone()));
                }
                let info = de::from::<PlainDateFromInfo>(info)?;
                let fields = parse_calendar_fields(
                    info.day,
                    info.era,
                    info.era_year,
                    info.month,
                    info.month_code,
                    info.year,
                )?;
                let calendar = if let Some(c) = info.calendar {
                    temporal_rs::Calendar::try_from_utf8(c.as_bytes())?
                } else {
                    temporal_rs::Calendar::ISO
                };
                let partial = temporal_rs::partial::PartialDate {
                    calendar_fields: fields,
                    calendar,
                };
                let overflow = options.and_then(|s| s.overflow).map(Into::into);
                Ok(Self(temporal_rs::PlainMonthDay::from_partial(
                    partial, overflow,
                )?))
            }
            tTJSVariantType_tvtString => {
                let s = String::to_param(info)?;
                Ok(Self(temporal_rs::PlainMonthDay::from_str(&s)?))
            }
            _ => Err(TypeError("string or PlainMonthDay or dict").into()),
        }
    }

    #[tjs(case = camel)]
    fn get_calendar_id(&self) -> String {
        self.0.calendar_id().to_owned()
    }

    #[tjs(case = camel)]
    fn get_month_code(&self) -> String {
        self.0.month_code().as_str().to_owned()
    }

    fn get_day(&self) -> i32 {
        i32::from(self.0.day())
    }

    fn with(
        &self,
        info: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<tTJSVariant, Error> {
        if info.typ() != tTJSVariantType_tvtObject {
            return Err(TypeError("PlainMonthDay-like object").into());
        }
        let obj = info.as_object_no_add_ref();
        if obj.is_null() {
            return Err(TypeError("PlainMonthDay-like object").into());
        }
        let obj_ref = unsafe { &mut (*obj) };
        if obj_ref.get("calendar")?.is_some_and(|v| !v.is_void())
            || obj_ref.get("timeZone")?.is_some_and(|v| !v.is_void())
        {
            return Err(
                TypeError("PlainMonthDay.with() does not accept calendar or timeZone").into(),
            );
        }
        let info = de::from::<PlainDateWithInfo>(info)?;
        let fields = parse_calendar_fields(
            info.day,
            info.era,
            info.era_year,
            info.month,
            info.month_code,
            info.year,
        )?;
        let overflow = options.and_then(|o| o.overflow).map(Into::into);
        Ok(plain_month_day_variant(self.0.with(fields, overflow)?))
    }

    fn equals(&self, other: &mut tTJSVariant) -> Result<bool, Error> {
        let other = Self::from(other, None)?;
        Ok(self.0 == other.0)
    }

    #[tjs(case = camel)]
    fn to_plain_date(
        &self,
        #[tjs(serde)] year: PlainMonthDayToPlainDateInfo,
    ) -> Result<tTJSVariant, Error> {
        let fields = parse_calendar_fields(None, year.era, year.era_year, None, None, year.year)?;
        Ok(plain_date_variant(self.0.to_plain_date(Some(fields))?))
    }

    #[tjs(case = camel, serde)]
    fn to_string(&self, options: Option<PlainDateToStringOptions>) -> String {
        let display_calendar = options
            .and_then(|o| o.calendar_name)
            .map(Into::into)
            .unwrap_or_default();
        self.0.to_ixdtf_string(display_calendar)
    }

    #[tjs(case = camel, serde)]
    fn to_locale_string(
        &self,
        locales: Option<locales::Locales>,
        options: Option<locales::ToLocaleStringOptions>,
    ) -> Result<String, Error> {
        locales::format_plain_month_day(&self.0, locales, options)
    }

    #[tjs(rename = "toJSON")]
    #[inline(always)]
    fn to_json(&self) -> String {
        self.0
            .to_ixdtf_string(temporal_rs::options::DisplayCalendar::Auto)
    }
}

#[cfg(feature = "drop")]
impl Drop for PlainMonthDay {
    fn drop(&mut self) {
        log!("PlainMonthDay: dropped {:?}", self.0)
    }
}

struct PlainDateTime(temporal_rs::PlainDateTime);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlainDateTimeFromInfo {
    calendar: Option<String>,
    day: Option<u8>,
    era: Option<String>,
    era_year: Option<i32>,
    month: Option<u8>,
    month_code: Option<String>,
    year: Option<i32>,
    hour: Option<u8>,
    minute: Option<u8>,
    second: Option<u8>,
    millisecond: Option<u16>,
    microsecond: Option<u16>,
    nanosecond: Option<u16>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlainDateTimeWithInfo {
    day: Option<u8>,
    era: Option<String>,
    era_year: Option<i32>,
    month: Option<u8>,
    month_code: Option<String>,
    year: Option<i32>,
    hour: Option<u8>,
    minute: Option<u8>,
    second: Option<u8>,
    millisecond: Option<u16>,
    microsecond: Option<u16>,
    nanosecond: Option<u16>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
enum Disambiguation {
    #[default]
    Compatible,
    Earlier,
    Later,
    Reject,
}

impl From<Disambiguation> for temporal_rs::options::Disambiguation {
    fn from(value: Disambiguation) -> Self {
        match value {
            Disambiguation::Compatible => Self::Compatible,
            Disambiguation::Earlier => Self::Earlier,
            Disambiguation::Later => Self::Later,
            Disambiguation::Reject => Self::Reject,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ToZonedDateTimeOptions {
    disambiguation: Option<Disambiguation>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct PlainDateTimeToStringOptions {
    fractional_second_digits: Option<FractionalSecondDigits>,
    rounding_mode: Option<RoundingMode>,
    smallest_unit: Option<Unit>,
    calendar_name: Option<CalendarName>,
}

fn plain_date_time_variant(value: temporal_rs::PlainDateTime) -> tTJSVariant {
    let object = PlainDateTime::create(PlainDateTime(value));
    let result = tTJSVariant::from(object);
    unsafe { (*object).release() };
    result
}

#[Tjs2Class]
#[tjs(new = "Temporal.PlainDateTime", class_name = "Temporal.PlainDateTime")]
impl PlainDateTime {
    fn new(
        year: i64,
        month: i64,
        day: i64,
        hour: Option<i64>,
        minute: Option<i64>,
        second: Option<i64>,
        millisecond: Option<i64>,
        microsecond: Option<i64>,
        nanosecond: Option<i64>,
        calendar: Option<String>,
    ) -> Result<Self, Error> {
        let year = try_from_int(year)?;
        let month = try_from_int(month)?;
        let day = try_from_int(day)?;
        let hour = try_from_int(hour.unwrap_or(0))?;
        let minute = try_from_int(minute.unwrap_or(0))?;
        let second = try_from_int(second.unwrap_or(0))?;
        let millisecond = try_from_int(millisecond.unwrap_or(0))?;
        let microsecond = try_from_int(microsecond.unwrap_or(0))?;
        let nanosecond = try_from_int(nanosecond.unwrap_or(0))?;
        if let Some(c) = calendar {
            let c = temporal_rs::Calendar::try_from_utf8(c.as_bytes())?;
            Ok(Self(temporal_rs::PlainDateTime::new(
                year,
                month,
                day,
                hour,
                minute,
                second,
                millisecond,
                microsecond,
                nanosecond,
                c,
            )?))
        } else {
            Ok(Self(temporal_rs::PlainDateTime::new_iso(
                year,
                month,
                day,
                hour,
                minute,
                second,
                millisecond,
                microsecond,
                nanosecond,
            )?))
        }
    }

    #[tjs(static_method)]
    fn compare(date_time1: &mut tTJSVariant, date_time2: &mut tTJSVariant) -> Result<i32, Error> {
        let dt1 = Self::from(date_time1, None)?;
        let dt2 = Self::from(date_time2, None)?;
        Ok(dt1.0.compare_iso(&dt2.0) as i8 as i32)
    }

    #[allow(non_upper_case_globals)]
    fn from(
        info: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<Self, Error> {
        match info.typ() {
            tTJSVariantType_tvtObject => {
                if Self::is_instance_of2(info) {
                    return Ok(Self(Self::get_ref2(info).0.clone()));
                } else if PlainDate::is_instance_of2(info) {
                    return Ok(Self(PlainDate::get_ref2(info).0.to_plain_date_time(None)?));
                } else if ZonedDateTime::is_instance_of2(info) {
                    return Ok(Self(ZonedDateTime::get_ref2(info).0.to_plain_date_time()));
                }
                let info = de::from::<PlainDateTimeFromInfo>(info)?;
                let calendar_fields = parse_calendar_fields(
                    info.day,
                    info.era,
                    info.era_year,
                    info.month,
                    info.month_code,
                    info.year,
                )?;
                let time = temporal_rs::partial::PartialTime {
                    hour: info.hour,
                    minute: info.minute,
                    second: info.second,
                    millisecond: info.millisecond,
                    microsecond: info.microsecond,
                    nanosecond: info.nanosecond,
                };
                let calendar = if let Some(c) = info.calendar {
                    temporal_rs::Calendar::try_from_utf8(c.as_bytes())?
                } else {
                    temporal_rs::Calendar::ISO
                };
                let partial = temporal_rs::partial::PartialDateTime {
                    fields: temporal_rs::fields::DateTimeFields {
                        calendar_fields,
                        time,
                    },
                    calendar,
                };
                let overflow = options.and_then(|s| s.overflow).map(Into::into);
                Ok(Self(temporal_rs::PlainDateTime::from_partial(
                    partial, overflow,
                )?))
            }
            tTJSVariantType_tvtString => {
                let s = String::to_param(info)?;
                Ok(Self(temporal_rs::PlainDateTime::from_str(&s)?))
            }
            _ => Err(
                TypeError("string or PlainDateTime or PlainDate or ZonedDateTime or dict").into(),
            ),
        }
    }

    #[tjs(case = camel)]
    fn get_calendar_id(&self) -> String {
        self.0.calendar().identifier().to_owned()
    }

    fn get_era(&self) -> Option<String> {
        self.0.era().map(|e| e.to_string())
    }

    #[tjs(case = camel)]
    fn get_era_year(&self) -> Option<i32> {
        self.0.era_year()
    }

    fn get_year(&self) -> i32 {
        self.0.year()
    }

    fn get_month(&self) -> i32 {
        i32::from(self.0.month())
    }

    #[tjs(case = camel)]
    fn get_month_code(&self) -> String {
        self.0.month_code().as_str().to_owned()
    }

    fn get_day(&self) -> i32 {
        i32::from(self.0.day())
    }

    fn get_hour(&self) -> i32 {
        i32::from(self.0.hour())
    }

    fn get_minute(&self) -> i32 {
        i32::from(self.0.minute())
    }

    fn get_second(&self) -> i32 {
        i32::from(self.0.second())
    }

    fn get_millisecond(&self) -> i32 {
        i32::from(self.0.millisecond())
    }

    fn get_microsecond(&self) -> i32 {
        i32::from(self.0.microsecond())
    }

    fn get_nanosecond(&self) -> i32 {
        i32::from(self.0.nanosecond())
    }

    #[tjs(case = camel)]
    fn get_day_of_week(&self) -> i32 {
        i32::from(self.0.day_of_week())
    }

    #[tjs(case = camel)]
    fn get_day_of_year(&self) -> i32 {
        i32::from(self.0.day_of_year())
    }

    #[tjs(case = camel)]
    fn get_week_of_year(&self) -> Option<i32> {
        self.0.week_of_year().map(i32::from)
    }

    #[tjs(case = camel)]
    fn get_year_of_week(&self) -> Option<i32> {
        self.0.year_of_week()
    }

    #[tjs(case = camel)]
    fn get_days_in_week(&self) -> i32 {
        i32::from(self.0.days_in_week())
    }

    #[tjs(case = camel)]
    fn get_days_in_month(&self) -> i32 {
        i32::from(self.0.days_in_month())
    }

    #[tjs(case = camel)]
    fn get_days_in_year(&self) -> i32 {
        i32::from(self.0.days_in_year())
    }

    #[tjs(case = camel)]
    fn get_months_in_year(&self) -> i32 {
        i32::from(self.0.months_in_year())
    }

    #[tjs(case = camel)]
    fn get_in_leap_year(&self) -> bool {
        self.0.in_leap_year()
    }

    fn add(
        &self,
        duration: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<tTJSVariant, Error> {
        let overflow = options.and_then(|o| o.overflow).map(Into::into);
        let v = if Duration::is_instance_of2(duration) {
            self.0.add(&Duration::get_ref2(duration).0, overflow)?
        } else {
            let dur = Duration::from(duration)?;
            self.0.add(&dur.0, overflow)?
        };
        Ok(plain_date_time_variant(v))
    }

    fn subtract(
        &self,
        duration: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<tTJSVariant, Error> {
        let overflow = options.and_then(|o| o.overflow).map(Into::into);
        let v = if Duration::is_instance_of2(duration) {
            self.0.subtract(&Duration::get_ref2(duration).0, overflow)?
        } else {
            let dur = Duration::from(duration)?;
            self.0.subtract(&dur.0, overflow)?
        };
        Ok(plain_date_time_variant(v))
    }

    fn with(
        &self,
        info: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<tTJSVariant, Error> {
        if info.typ() != tTJSVariantType_tvtObject {
            return Err(TypeError("PlainDateTime-like object").into());
        }
        let obj = info.as_object_no_add_ref();
        if obj.is_null() {
            return Err(TypeError("PlainDateTime-like object").into());
        }
        let obj_ref = unsafe { &mut (*obj) };
        if obj_ref.get("calendar")?.is_some_and(|v| !v.is_void())
            || obj_ref.get("timeZone")?.is_some_and(|v| !v.is_void())
        {
            return Err(
                TypeError("PlainDateTime.with() does not accept calendar or timeZone").into(),
            );
        }
        let info = de::from::<PlainDateTimeWithInfo>(info)?;
        let calendar_fields = parse_calendar_fields(
            info.day,
            info.era,
            info.era_year,
            info.month,
            info.month_code,
            info.year,
        )?;
        let time = temporal_rs::partial::PartialTime {
            hour: info.hour,
            minute: info.minute,
            second: info.second,
            millisecond: info.millisecond,
            microsecond: info.microsecond,
            nanosecond: info.nanosecond,
        };
        let fields = temporal_rs::fields::DateTimeFields {
            calendar_fields,
            time,
        };
        let overflow = options.and_then(|o| o.overflow).map(Into::into);
        Ok(plain_date_time_variant(self.0.with(fields, overflow)?))
    }

    #[tjs(case = camel)]
    fn with_calendar(&self, calendar: String) -> Result<tTJSVariant, Error> {
        let cal = temporal_rs::Calendar::try_from_utf8(calendar.as_bytes())?;
        Ok(plain_date_time_variant(self.0.with_calendar(cal)))
    }

    #[tjs(case = camel)]
    fn with_plain_time(&self, plain_time: Option<&mut tTJSVariant>) -> Result<tTJSVariant, Error> {
        let time = match plain_time {
            Some(pt) if !pt.is_void() => Some(PlainTime::from(pt, None)?.0),
            _ => None,
        };
        Ok(plain_date_time_variant(self.0.with_time(time)?))
    }

    fn round(&self, round_to: &mut tTJSVariant) -> Result<tTJSVariant, Error> {
        let mut opt = temporal_rs::options::RoundingOptions::default();
        if round_to.is_string() {
            opt.smallest_unit = Some(de::from::<Unit>(round_to)?.to_unit());
        } else {
            let obj = round_to.as_object_no_add_ref();
            if obj.is_null() {
                return Err(TypeError("string or object").into());
            }
            let obj_ref = unsafe { &mut (*obj) };
            obj_ref
                .with_get_serde("smallestUnit", |s: Unit| {
                    opt.smallest_unit = Some(s.to_unit());
                })?
                .ok_or_else(|| Error::from("smallestUnit must specified."))?;
            let mut t = obj_ref.get("roundingIncrement")?;
            if let Some(t) = t.as_mut().filter(|v| !v.is_void()) {
                let inc = u32::try_from(parse_duration_integer(t)?)
                    .map_err(|_| Error::from(TemporalError::range()))?;
                opt.increment = Some(temporal_rs::options::RoundingIncrement::try_new(inc)?);
            }
            obj_ref.with_get_serde("roundingMode", |s: RoundingMode| {
                opt.rounding_mode = Some(s.to_rounding_mode());
            })?;
        }
        Ok(plain_date_time_variant(self.0.round(opt)?))
    }

    fn until(
        &self,
        other: &mut tTJSVariant,
        options: Option<&mut tTJSVariant>,
    ) -> Result<tTJSVariant, Error> {
        let other = Self::from(other, None)?;
        let opt = parse_plain_date_diff_opt(options)?;
        Ok(duration_variant(self.0.until(&other.0, opt)?))
    }

    fn since(
        &self,
        other: &mut tTJSVariant,
        options: Option<&mut tTJSVariant>,
    ) -> Result<tTJSVariant, Error> {
        let other = Self::from(other, None)?;
        let opt = parse_plain_date_diff_opt(options)?;
        Ok(duration_variant(self.0.since(&other.0, opt)?))
    }

    fn equals(&self, other: &mut tTJSVariant) -> Result<bool, Error> {
        let other = Self::from(other, None)?;
        Ok(self.0 == other.0)
    }

    #[tjs(case = camel)]
    fn to_zoned_date_time(
        &self,
        time_zone: &mut tTJSVariant,
        #[tjs(serde)] options: Option<ToZonedDateTimeOptions>,
    ) -> Result<tTJSVariant, Error> {
        let tz = parse_time_zone(time_zone)?;
        let disambiguation = options
            .and_then(|o| o.disambiguation)
            .map(Into::into)
            .unwrap_or_default();
        let zdt = self.0.to_zoned_date_time(tz, disambiguation)?;
        let obj = ZonedDateTime::create(ZonedDateTime(zdt));
        let re = tTJSVariant::from(obj);
        unsafe { (*obj).release() };
        Ok(re)
    }

    #[tjs(case = camel)]
    fn to_plain_date(&self) -> tTJSVariant {
        plain_date_variant(self.0.to_plain_date())
    }

    #[tjs(case = camel)]
    fn to_plain_time(&self) -> tTJSVariant {
        let obj = PlainTime::create(PlainTime(self.0.to_plain_time()));
        let re = tTJSVariant::from(obj);
        unsafe { (*obj).release() };
        re
    }

    #[tjs(case = camel, serde)]
    fn to_string(&self, options: Option<PlainDateTimeToStringOptions>) -> Result<String, Error> {
        let options = options.unwrap_or_default();
        let precision = options
            .fractional_second_digits
            .map(|p| p.to_precision())
            .transpose()?
            .unwrap_or(temporal_rs::parsers::Precision::Auto);
        let rounding_mode = options.rounding_mode.map(|m| m.to_rounding_mode());
        let smallest_unit = options.smallest_unit.map(|u| u.to_unit());
        let display_calendar = options.calendar_name.map(Into::into).unwrap_or_default();
        Ok(self.0.to_ixdtf_string(
            temporal_rs::options::ToStringRoundingOptions {
                precision,
                smallest_unit,
                rounding_mode,
            },
            display_calendar,
        )?)
    }

    #[tjs(case = camel, serde)]
    fn to_locale_string(
        &self,
        locales: Option<locales::Locales>,
        options: Option<locales::ToLocaleStringOptions>,
    ) -> Result<String, Error> {
        locales::format_plain_date_time(&self.0, locales, options)
    }

    #[tjs(rename = "toJSON")]
    fn to_json(&self) -> Result<String, Error> {
        Ok(self.0.to_ixdtf_string(
            temporal_rs::options::ToStringRoundingOptions::default(),
            temporal_rs::options::DisplayCalendar::Auto,
        )?)
    }
}

#[cfg(feature = "drop")]
impl Drop for PlainDateTime {
    fn drop(&mut self) {
        log!("PlainDateTime: dropped {:?}", self.0)
    }
}

struct ZonedDateTime(temporal_rs::ZonedDateTime);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum OffsetDisambiguation {
    Use,
    Prefer,
    Ignore,
    Reject,
}

impl From<OffsetDisambiguation> for temporal_rs::options::OffsetDisambiguation {
    fn from(value: OffsetDisambiguation) -> Self {
        match value {
            OffsetDisambiguation::Use => Self::Use,
            OffsetDisambiguation::Prefer => Self::Prefer,
            OffsetDisambiguation::Ignore => Self::Ignore,
            OffsetDisambiguation::Reject => Self::Reject,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ZonedDateTimeOptions {
    overflow: Option<PlainDateOverflow>,
    disambiguation: Option<Disambiguation>,
    offset: Option<OffsetDisambiguation>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ZonedDateTimeFromInfo {
    calendar: Option<String>,
    time_zone: String,
    offset: Option<String>,
    day: Option<u8>,
    era: Option<String>,
    era_year: Option<i32>,
    month: Option<u8>,
    month_code: Option<String>,
    year: Option<i32>,
    hour: Option<u8>,
    minute: Option<u8>,
    second: Option<u8>,
    millisecond: Option<u16>,
    microsecond: Option<u16>,
    nanosecond: Option<u16>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ZonedDateTimeWithInfo {
    offset: Option<String>,
    day: Option<u8>,
    era: Option<String>,
    era_year: Option<i32>,
    month: Option<u8>,
    month_code: Option<String>,
    year: Option<i32>,
    hour: Option<u8>,
    minute: Option<u8>,
    second: Option<u8>,
    millisecond: Option<u16>,
    microsecond: Option<u16>,
    nanosecond: Option<u16>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum TransitionDirection {
    Next,
    Previous,
}

impl From<TransitionDirection> for temporal_rs::provider::TransitionDirection {
    fn from(value: TransitionDirection) -> Self {
        match value {
            TransitionDirection::Next => Self::Next,
            TransitionDirection::Previous => Self::Previous,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
enum DisplayOffset {
    #[default]
    Auto,
    Never,
}

impl From<DisplayOffset> for temporal_rs::options::DisplayOffset {
    fn from(value: DisplayOffset) -> Self {
        match value {
            DisplayOffset::Auto => Self::Auto,
            DisplayOffset::Never => Self::Never,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
enum DisplayTimeZone {
    #[default]
    Auto,
    Never,
    Critical,
}

impl From<DisplayTimeZone> for temporal_rs::options::DisplayTimeZone {
    fn from(value: DisplayTimeZone) -> Self {
        match value {
            DisplayTimeZone::Auto => Self::Auto,
            DisplayTimeZone::Never => Self::Never,
            DisplayTimeZone::Critical => Self::Critical,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ZonedDateTimeToStringOptions {
    fractional_second_digits: Option<FractionalSecondDigits>,
    rounding_mode: Option<RoundingMode>,
    smallest_unit: Option<Unit>,
    time_zone_name: Option<DisplayTimeZone>,
    offset: Option<DisplayOffset>,
    calendar_name: Option<CalendarName>,
}

fn zoned_date_time_variant(value: temporal_rs::ZonedDateTime) -> tTJSVariant {
    let object = ZonedDateTime::create(ZonedDateTime(value));
    let result = tTJSVariant::from(object);
    unsafe { (*object).release() };
    result
}

#[Tjs2Class]
#[tjs(new = "Temporal.ZonedDateTime", class_name = "Temporal.ZonedDateTime")]
impl ZonedDateTime {
    fn new(
        epoch_nanoseconds: i128,
        time_zone: String,
        calendar: Option<String>,
    ) -> Result<Self, Error> {
        let calendar = match calendar {
            Some(s) => temporal_rs::Calendar::try_from_utf8(s.as_bytes())?,
            None => temporal_rs::Calendar::ISO,
        };
        let time_zone = temporal_rs::TimeZone::try_from_str(&time_zone)?;
        Ok(Self(temporal_rs::ZonedDateTime::try_new(
            epoch_nanoseconds,
            time_zone,
            calendar,
        )?))
    }

    #[tjs(static_method)]
    fn compare(zdt1: &mut tTJSVariant, zdt2: &mut tTJSVariant) -> Result<i32, Error> {
        let z1 = Self::from(zdt1, None)?;
        let z2 = Self::from(zdt2, None)?;
        Ok(z1.0.compare_instant(&z2.0) as i8 as i32)
    }

    #[allow(non_upper_case_globals)]
    fn from(
        info: &mut tTJSVariant,
        #[tjs(serde)] options: Option<ZonedDateTimeOptions>,
    ) -> Result<Self, Error> {
        let options = options.unwrap_or_default();
        let overflow = options.overflow.map(Into::into);
        let disambiguation = options.disambiguation.map(Into::into);
        let offset_option = options.offset.map(Into::into);
        match info.typ() {
            tTJSVariantType_tvtObject => {
                if Self::is_instance_of2(info) {
                    return Ok(Self(Self::get_ref2(info).0.clone()));
                }
                let info = de::from::<ZonedDateTimeFromInfo>(info)?;
                let calendar_fields = parse_calendar_fields(
                    info.day,
                    info.era,
                    info.era_year,
                    info.month,
                    info.month_code,
                    info.year,
                )?;
                let time = temporal_rs::partial::PartialTime {
                    hour: info.hour,
                    minute: info.minute,
                    second: info.second,
                    millisecond: info.millisecond,
                    microsecond: info.microsecond,
                    nanosecond: info.nanosecond,
                };
                let offset = info
                    .offset
                    .map(|s| temporal_rs::UtcOffset::from_str(&s))
                    .transpose()?;
                let calendar = if let Some(c) = info.calendar {
                    temporal_rs::Calendar::try_from_utf8(c.as_bytes())?
                } else {
                    temporal_rs::Calendar::ISO
                };
                let timezone = Some(temporal_rs::TimeZone::try_from_str(&info.time_zone)?);
                let partial = temporal_rs::partial::PartialZonedDateTime {
                    fields: temporal_rs::fields::ZonedDateTimeFields {
                        calendar_fields,
                        time,
                        offset,
                    },
                    timezone,
                    calendar,
                };
                Ok(Self(temporal_rs::ZonedDateTime::from_partial(
                    partial,
                    overflow,
                    disambiguation,
                    offset_option,
                )?))
            }
            tTJSVariantType_tvtString => {
                let s = String::to_param(info)?;
                Ok(Self(temporal_rs::ZonedDateTime::from_utf8(
                    s.as_bytes(),
                    disambiguation.unwrap_or_default(),
                    offset_option.unwrap_or(temporal_rs::options::OffsetDisambiguation::Reject),
                )?))
            }
            _ => Err(TypeError("string or ZonedDateTime or dict").into()),
        }
    }

    #[tjs(case = camel)]
    fn get_calendar_id(&self) -> String {
        self.0.calendar().identifier().to_owned()
    }

    #[tjs(case = camel)]
    fn get_time_zone_id(&self) -> Result<String, Error> {
        Ok(self.0.time_zone().identifier()?)
    }

    fn get_era(&self) -> Option<String> {
        self.0.era().map(|e| e.to_string())
    }

    #[tjs(case = camel)]
    fn get_era_year(&self) -> Option<i32> {
        self.0.era_year()
    }

    fn get_year(&self) -> i32 {
        self.0.year()
    }

    fn get_month(&self) -> i32 {
        i32::from(self.0.month())
    }

    #[tjs(case = camel)]
    fn get_month_code(&self) -> String {
        self.0.month_code().as_str().to_owned()
    }

    fn get_day(&self) -> i32 {
        i32::from(self.0.day())
    }

    fn get_hour(&self) -> i32 {
        i32::from(self.0.hour())
    }

    fn get_minute(&self) -> i32 {
        i32::from(self.0.minute())
    }

    fn get_second(&self) -> i32 {
        i32::from(self.0.second())
    }

    fn get_millisecond(&self) -> i32 {
        i32::from(self.0.millisecond())
    }

    fn get_microsecond(&self) -> i32 {
        i32::from(self.0.microsecond())
    }

    fn get_nanosecond(&self) -> i32 {
        i32::from(self.0.nanosecond())
    }

    #[tjs(case = camel)]
    fn get_epoch_milliseconds(&self) -> i64 {
        self.0.epoch_milliseconds()
    }

    #[tjs(case = camel)]
    fn get_epoch_nanoseconds(&self) -> i128 {
        self.0.epoch_nanoseconds().0
    }

    #[tjs(case = camel)]
    fn get_day_of_week(&self) -> i32 {
        i32::from(self.0.day_of_week())
    }

    #[tjs(case = camel)]
    fn get_day_of_year(&self) -> i32 {
        i32::from(self.0.day_of_year())
    }

    #[tjs(case = camel)]
    fn get_week_of_year(&self) -> Option<i32> {
        self.0.week_of_year().map(i32::from)
    }

    #[tjs(case = camel)]
    fn get_year_of_week(&self) -> Option<i32> {
        self.0.year_of_week()
    }

    #[tjs(case = camel)]
    fn get_hours_in_day(&self) -> Result<f64, Error> {
        Ok(self.0.hours_in_day()?)
    }

    #[tjs(case = camel)]
    fn get_days_in_week(&self) -> i32 {
        i32::from(self.0.days_in_week())
    }

    #[tjs(case = camel)]
    fn get_days_in_month(&self) -> i32 {
        i32::from(self.0.days_in_month())
    }

    #[tjs(case = camel)]
    fn get_days_in_year(&self) -> i32 {
        i32::from(self.0.days_in_year())
    }

    #[tjs(case = camel)]
    fn get_months_in_year(&self) -> i32 {
        i32::from(self.0.months_in_year())
    }

    #[tjs(case = camel)]
    fn get_in_leap_year(&self) -> bool {
        self.0.in_leap_year()
    }

    #[tjs(case = camel)]
    fn get_offset_nanoseconds(&self) -> i64 {
        self.0.offset_nanoseconds()
    }

    fn get_offset(&self) -> String {
        self.0.offset()
    }

    fn add(
        &self,
        duration: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<tTJSVariant, Error> {
        let overflow = options.and_then(|o| o.overflow).map(Into::into);
        let v = if Duration::is_instance_of2(duration) {
            self.0.add(&Duration::get_ref2(duration).0, overflow)?
        } else {
            let dur = Duration::from(duration)?;
            self.0.add(&dur.0, overflow)?
        };
        Ok(zoned_date_time_variant(v))
    }

    fn subtract(
        &self,
        duration: &mut tTJSVariant,
        #[tjs(serde)] options: Option<PlainDateFromOptions>,
    ) -> Result<tTJSVariant, Error> {
        let overflow = options.and_then(|o| o.overflow).map(Into::into);
        let v = if Duration::is_instance_of2(duration) {
            self.0.subtract(&Duration::get_ref2(duration).0, overflow)?
        } else {
            let dur = Duration::from(duration)?;
            self.0.subtract(&dur.0, overflow)?
        };
        Ok(zoned_date_time_variant(v))
    }

    fn with(
        &self,
        info: &mut tTJSVariant,
        #[tjs(serde)] options: Option<ZonedDateTimeOptions>,
    ) -> Result<tTJSVariant, Error> {
        if info.typ() != tTJSVariantType_tvtObject {
            return Err(TypeError("ZonedDateTime-like object").into());
        }
        let obj = info.as_object_no_add_ref();
        if obj.is_null() {
            return Err(TypeError("ZonedDateTime-like object").into());
        }
        let obj_ref = unsafe { &mut (*obj) };
        if obj_ref.get("calendar")?.is_some_and(|v| !v.is_void())
            || obj_ref.get("timeZone")?.is_some_and(|v| !v.is_void())
        {
            return Err(
                TypeError("ZonedDateTime.with() does not accept calendar or timeZone").into(),
            );
        }
        let info = de::from::<ZonedDateTimeWithInfo>(info)?;
        let calendar_fields = parse_calendar_fields(
            info.day,
            info.era,
            info.era_year,
            info.month,
            info.month_code,
            info.year,
        )?;
        let time = temporal_rs::partial::PartialTime {
            hour: info.hour,
            minute: info.minute,
            second: info.second,
            millisecond: info.millisecond,
            microsecond: info.microsecond,
            nanosecond: info.nanosecond,
        };
        let offset = info
            .offset
            .map(|s| temporal_rs::UtcOffset::from_str(&s))
            .transpose()?;
        let fields = temporal_rs::fields::ZonedDateTimeFields {
            calendar_fields,
            time,
            offset,
        };
        let options = options.unwrap_or_default();
        let overflow = options.overflow.map(Into::into);
        let disambiguation = options.disambiguation.map(Into::into);
        let offset_option = options
            .offset
            .map(Into::into)
            .or(Some(temporal_rs::options::OffsetDisambiguation::Prefer));
        Ok(zoned_date_time_variant(self.0.with(
            fields,
            disambiguation,
            offset_option,
            overflow,
        )?))
    }

    #[tjs(case = camel)]
    fn with_calendar(&self, calendar: String) -> Result<tTJSVariant, Error> {
        let cal = temporal_rs::Calendar::try_from_utf8(calendar.as_bytes())?;
        Ok(zoned_date_time_variant(self.0.with_calendar(cal)))
    }

    #[tjs(case = camel)]
    fn with_time_zone(&self, time_zone: &mut tTJSVariant) -> Result<tTJSVariant, Error> {
        let tz = parse_time_zone(time_zone)?;
        Ok(zoned_date_time_variant(self.0.with_timezone(tz)?))
    }

    #[tjs(case = camel)]
    fn with_plain_time(&self, plain_time: Option<&mut tTJSVariant>) -> Result<tTJSVariant, Error> {
        let time = match plain_time {
            Some(pt) if !pt.is_void() => Some(PlainTime::from(pt, None)?.0),
            _ => None,
        };
        Ok(zoned_date_time_variant(self.0.with_plain_time(time)?))
    }

    fn round(&self, round_to: &mut tTJSVariant) -> Result<tTJSVariant, Error> {
        let mut opt = temporal_rs::options::RoundingOptions::default();
        if round_to.is_string() {
            opt.smallest_unit = Some(de::from::<Unit>(round_to)?.to_unit());
        } else {
            let obj = round_to.as_object_no_add_ref();
            if obj.is_null() {
                return Err(TypeError("string or object").into());
            }
            let obj_ref = unsafe { &mut (*obj) };
            obj_ref
                .with_get_serde("smallestUnit", |s: Unit| {
                    opt.smallest_unit = Some(s.to_unit());
                })?
                .ok_or_else(|| Error::from("smallestUnit must specified."))?;
            let mut t = obj_ref.get("roundingIncrement")?;
            if let Some(t) = t.as_mut().filter(|v| !v.is_void()) {
                let inc = u32::try_from(parse_duration_integer(t)?)
                    .map_err(|_| Error::from(TemporalError::range()))?;
                opt.increment = Some(temporal_rs::options::RoundingIncrement::try_new(inc)?);
            }
            obj_ref.with_get_serde("roundingMode", |s: RoundingMode| {
                opt.rounding_mode = Some(s.to_rounding_mode());
            })?;
        }
        Ok(zoned_date_time_variant(self.0.round(opt)?))
    }

    fn until(
        &self,
        other: &mut tTJSVariant,
        options: Option<&mut tTJSVariant>,
    ) -> Result<tTJSVariant, Error> {
        let other = Self::from(other, None)?;
        let opt = parse_plain_date_diff_opt(options)?;
        Ok(duration_variant(self.0.until(&other.0, opt)?))
    }

    fn since(
        &self,
        other: &mut tTJSVariant,
        options: Option<&mut tTJSVariant>,
    ) -> Result<tTJSVariant, Error> {
        let other = Self::from(other, None)?;
        let opt = parse_plain_date_diff_opt(options)?;
        Ok(duration_variant(self.0.since(&other.0, opt)?))
    }

    fn equals(&self, other: &mut tTJSVariant) -> Result<bool, Error> {
        let other = Self::from(other, None)?;
        Ok(self.0.equals(&other.0)?)
    }

    #[tjs(case = camel)]
    fn start_of_day(&self) -> Result<tTJSVariant, Error> {
        Ok(zoned_date_time_variant(self.0.start_of_day()?))
    }

    #[tjs(case = camel)]
    fn get_time_zone_transition(
        &self,
        direction_param: &mut tTJSVariant,
    ) -> Result<tTJSVariant, Error> {
        let dir: TransitionDirection = if direction_param.is_string() {
            de::from(direction_param)?
        } else {
            let obj = direction_param.as_object_no_add_ref();
            if obj.is_null() {
                return Err(TypeError("string or object with direction").into());
            }
            let obj_ref = unsafe { &mut (*obj) };
            let mut dir = None;
            obj_ref
                .with_get_serde("direction", |d: TransitionDirection| {
                    dir = Some(d);
                })?
                .ok_or_else(|| Error::from("direction must be specified."))?;
            dir.unwrap()
        };
        Ok(match self.0.get_time_zone_transition(dir.into())? {
            Some(zdt) => zoned_date_time_variant(zdt),
            None => tTJSVariant::new(),
        })
    }

    #[tjs(case = camel)]
    fn to_instant(&self) -> tTJSVariant {
        let obj = Instant::create(Instant(self.0.to_instant()));
        let re = tTJSVariant::from(obj);
        unsafe { (*obj).release() };
        re
    }

    #[tjs(case = camel)]
    fn to_plain_date(&self) -> tTJSVariant {
        plain_date_variant(self.0.to_plain_date())
    }

    #[tjs(case = camel)]
    fn to_plain_time(&self) -> tTJSVariant {
        plain_time_variant(self.0.to_plain_time())
    }

    #[tjs(case = camel)]
    fn to_plain_date_time(&self) -> tTJSVariant {
        plain_date_time_variant(self.0.to_plain_date_time())
    }

    #[tjs(case = camel, serde)]
    fn to_string(&self, options: Option<ZonedDateTimeToStringOptions>) -> Result<String, Error> {
        let options = options.unwrap_or_default();
        let precision = options
            .fractional_second_digits
            .map(|p| p.to_precision())
            .transpose()?
            .unwrap_or(temporal_rs::parsers::Precision::Auto);
        let rounding_mode = options.rounding_mode.map(|m| m.to_rounding_mode());
        let smallest_unit = options.smallest_unit.map(|u| u.to_unit());
        let display_offset = options.offset.map(Into::into).unwrap_or_default();
        let display_tz = options.time_zone_name.map(Into::into).unwrap_or_default();
        let display_cal = options.calendar_name.map(Into::into).unwrap_or_default();
        Ok(self.0.to_ixdtf_string(
            display_offset,
            display_tz,
            display_cal,
            temporal_rs::options::ToStringRoundingOptions {
                precision,
                smallest_unit,
                rounding_mode,
            },
        )?)
    }

    #[tjs(case = camel, serde)]
    fn to_locale_string(
        &self,
        locales: Option<locales::Locales>,
        options: Option<locales::ToLocaleStringOptions>,
    ) -> Result<String, Error> {
        locales::format_zoned_date_time(&self.0, locales, options)
    }

    #[tjs(rename = "toJSON")]
    fn to_json(&self) -> Result<String, Error> {
        Ok(self.0.to_ixdtf_string(
            temporal_rs::options::DisplayOffset::Auto,
            temporal_rs::options::DisplayTimeZone::Auto,
            temporal_rs::options::DisplayCalendar::Auto,
            temporal_rs::options::ToStringRoundingOptions::default(),
        )?)
    }
}

#[cfg(feature = "drop")]
impl Drop for ZonedDateTime {
    fn drop(&mut self) {
        log!("ZonedDateTime: dropped {:?}", self.0)
    }
}

struct Temporal {}

#[Tjs2Class]
impl Temporal {
    #[tjs(static_member, case = pascal)]
    fn instant() -> tTJSVariant {
        let class = Instant::create_native_class().1;
        let re = tTJSVariant::from(class);
        unsafe { (*class).release() };
        re
    }

    #[tjs(static_member, case = pascal)]
    fn duration() -> tTJSVariant {
        let class = Duration::create_native_class().1;
        let re = tTJSVariant::from(class);
        unsafe { (*class).release() };
        re
    }

    #[tjs(static_member, case = pascal)]
    fn now() -> tTJSVariant {
        let class = Now::create_native_class().1;
        let re = tTJSVariant::from(class);
        unsafe { (*class).release() };
        re
    }

    #[tjs(static_member, case = pascal)]
    fn plain_date() -> tTJSVariant {
        let class = PlainDate::create_native_class().1;
        let re = tTJSVariant::from(class);
        unsafe { (*class).release() };
        re
    }

    #[tjs(static_member, case = pascal)]
    fn plain_time() -> tTJSVariant {
        let class = PlainTime::create_native_class().1;
        let re = tTJSVariant::from(class);
        unsafe { (*class).release() };
        re
    }

    #[tjs(static_member, case = pascal)]
    fn plain_year_month() -> tTJSVariant {
        let class = PlainYearMonth::create_native_class().1;
        let re = tTJSVariant::from(class);
        unsafe { (*class).release() };
        re
    }

    #[tjs(static_member, case = pascal)]
    fn plain_month_day() -> tTJSVariant {
        let class = PlainMonthDay::create_native_class().1;
        let re = tTJSVariant::from(class);
        unsafe { (*class).release() };
        re
    }

    #[tjs(static_member, case = pascal)]
    fn plain_date_time() -> tTJSVariant {
        let class = PlainDateTime::create_native_class().1;
        let re = tTJSVariant::from(class);
        unsafe { (*class).release() };
        re
    }

    #[tjs(static_member, case = pascal)]
    fn zoned_date_time() -> tTJSVariant {
        let class = ZonedDateTime::create_native_class().1;
        let re = tTJSVariant::from(class);
        unsafe { (*class).release() };
        re
    }
}

#[unsafe(export_name = "V2Link")]
unsafe extern "system-unwind" fn v2_link(exporter: *mut iTVPFunctionExporter) -> i32 {
    unsafe { TVPInitImportStub(exporter) };
    let temporal = Temporal::create_native_class().1;
    register_var!(temporal);
    unsafe { GLOBAL_REF_COUNT_AT_INIT = TVPPluginGlobalRefCount };
    0
}

#[unsafe(export_name = "V2Unlink")]
unsafe extern "system-unwind" fn v2_unlink() -> i32 {
    if unsafe { TVPPluginGlobalRefCount > GLOBAL_REF_COUNT_AT_INIT } {
        log!("[temporal]Can not unlink plugin");
        return TJS_E_FAIL;
    }
    unregister_var!(temporal);
    log!("[temporal]unlinked plugin");
    unsafe { TVPUninitImportStub() };
    0
}
