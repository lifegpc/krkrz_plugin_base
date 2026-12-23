//! `toLocaleString` / duration formatting implemented with the Windows NLS API
//! (`GetDateFormatEx`, `GetTimeFormatEx`, `GetDurationFormatEx`), without ICU.
//!
//! Limitations compared with the ICU based `locales` feature:
//! - `calendar`, `numberingSystem`, `dayPeriod`, `timeZoneName` and
//!   `fractionalSecondDigits` (date/time) are not supported and return an error.
//! - Duration formatting is numeric only (`d:hh:mm:ss.fffffff`), years and
//!   months are not supported, weeks are folded into days.
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::Globalization::{
    GetDateFormatEx, GetDurationFormatEx, GetLocaleInfoEx, GetTimeFormatEx, LOCALE_SSHORTDATE,
    LOCALE_STIMEFORMAT,
};

use crate::Error;
use crate::locales::{
    DateTimeStyle, DurationFormatOptions, HourCycle, Locales, MonthFormat, Numeric2Digit,
    TextWidth, ToLocaleStringOptions,
};

const DATE_SHORTDATE: u32 = 0x1;
const DATE_LONGDATE: u32 = 0x2;
const DATE_YEARMONTH: u32 = 0x8;
const TIME_NOSECONDS: u32 = 0x2;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn last_error(what: &str) -> Error {
    Error::Error(format!(
        "{what} failed: {}",
        std::io::Error::last_os_error()
    ))
}

fn resolve_locale(locales: Option<Locales>) -> Option<Vec<u16>> {
    match locales {
        Some(Locales::Single(tag)) => Some(wide(&tag)),
        Some(Locales::Multiple(tags)) => tags.first().map(|t| wide(t)),
        None => None,
    }
}

fn loc_ptr(locale: &Option<Vec<u16>>) -> *const u16 {
    locale.as_ref().map_or(null(), |v| v.as_ptr())
}

fn buf_to_string(buf: &[u16], len: i32) -> String {
    let len = (len.max(1) - 1) as usize;
    String::from_utf16_lossy(&buf[..len.min(buf.len())])
}

fn locale_info(locale: &Option<Vec<u16>>, lctype: u32) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetLocaleInfoEx(loc_ptr(locale), lctype, buf.as_mut_ptr(), buf.len() as i32) };
    if n <= 0 {
        String::new()
    } else {
        buf_to_string(&buf, n)
    }
}

enum Part {
    /// Locale default format selected by flags.
    Flags(u32),
    /// Custom Windows format picture.
    Pattern(String),
}

fn fmt_date(locale: &Option<Vec<u16>>, st: &SYSTEMTIME, part: &Part) -> Result<String, Error> {
    let (flags, pat) = match part {
        Part::Flags(f) => (*f, None),
        Part::Pattern(p) => (0, Some(wide(p))),
    };
    let mut buf = [0u16; 512];
    let n = unsafe {
        GetDateFormatEx(
            loc_ptr(locale),
            flags,
            st,
            pat.as_ref().map_or(null(), |p| p.as_ptr()),
            buf.as_mut_ptr(),
            buf.len() as i32,
            null(),
        )
    };
    if n <= 0 {
        return Err(last_error("GetDateFormatEx"));
    }
    Ok(buf_to_string(&buf, n))
}

fn fmt_time(locale: &Option<Vec<u16>>, st: &SYSTEMTIME, part: &Part) -> Result<String, Error> {
    let (flags, pat) = match part {
        Part::Flags(f) => (*f, None),
        Part::Pattern(p) => (0, Some(wide(p))),
    };
    let mut buf = [0u16; 512];
    let n = unsafe {
        GetTimeFormatEx(
            loc_ptr(locale),
            flags,
            st,
            pat.as_ref().map_or(null(), |p| p.as_ptr()),
            buf.as_mut_ptr(),
            buf.len() as i32,
        )
    };
    if n <= 0 {
        return Err(last_error("GetTimeFormatEx"));
    }
    Ok(buf_to_string(&buf, n))
}

fn check_supported(options: &ToLocaleStringOptions) -> Result<(), Error> {
    options.validate()?;
    if options.calendar.is_some() {
        return Err("calendar option is not supported by winlocales".into());
    }
    if options.numbering_system.is_some() {
        return Err("numberingSystem option is not supported by winlocales".into());
    }
    if options.day_period.is_some() {
        return Err("dayPeriod option is not supported by winlocales".into());
    }
    if options.time_zone_name.is_some() {
        return Err("timeZoneName option is not supported by winlocales".into());
    }
    if options.fractional_second_digits.is_some() {
        return Err("fractionalSecondDigits option is not supported by winlocales".into());
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Date,
    Time,
    DateTime,
    YearMonth,
    MonthDay,
}

fn make_systemtime(
    year: i32,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
    millisecond: u16,
) -> Result<SYSTEMTIME, Error> {
    if !(1601..=30827).contains(&year) {
        return Err("year is out of range for Windows date formatting (1601-30827)".into());
    }
    Ok(SYSTEMTIME {
        wYear: year as u16,
        wMonth: month as u16,
        wDayOfWeek: 0,
        wDay: day as u16,
        wHour: hour as u16,
        wMinute: minute as u16,
        wSecond: second as u16,
        wMilliseconds: millisecond,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DateField {
    Year,
    Month,
    Day,
}

/// Field order and separator of the locale short date pattern.
fn short_date_layout(locale: &Option<Vec<u16>>) -> (Vec<DateField>, String) {
    let pattern = locale_info(locale, LOCALE_SSHORTDATE);
    let mut order = Vec::new();
    let mut sep = String::new();
    let mut in_quote = false;
    let mut seen_field = false;
    let mut cur_lit = String::new();
    for c in pattern.chars() {
        if c == '\'' {
            in_quote = !in_quote;
            continue;
        }
        let field = if in_quote {
            None
        } else {
            match c {
                'y' => Some(DateField::Year),
                'M' => Some(DateField::Month),
                'd' => Some(DateField::Day),
                _ => None,
            }
        };
        match field {
            Some(f) => {
                if order.last() != Some(&f) {
                    if seen_field && sep.is_empty() {
                        sep = cur_lit.clone();
                    }
                    cur_lit.clear();
                    order.push(f);
                    seen_field = true;
                }
            }
            None => {
                if seen_field {
                    cur_lit.push(c);
                }
            }
        }
    }
    if sep.is_empty() {
        sep = "/".into();
    }
    for f in [DateField::Year, DateField::Month, DateField::Day] {
        if !order.contains(&f) {
            order.push(f);
        }
    }
    (order, sep)
}

fn quote_lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn build_date_pattern(
    locale: &Option<Vec<u16>>,
    o: &ToLocaleStringOptions,
    allow_year: bool,
    allow_day: bool,
) -> Option<String> {
    let year = if allow_year { o.year } else { None };
    let day = if allow_day { o.day } else { None };
    if o.weekday.is_none()
        && o.era.is_none()
        && year.is_none()
        && o.month.is_none()
        && day.is_none()
    {
        return None;
    }
    let (order, numeric_sep) = short_date_layout(locale);
    let textual_month = matches!(
        o.month,
        Some(MonthFormat::Long | MonthFormat::Short | MonthFormat::Narrow)
    );
    let sep = if textual_month {
        " ".to_string()
    } else {
        numeric_sep
    };

    let mut fields: Vec<String> = Vec::new();
    for f in order {
        match f {
            DateField::Year => {
                if let Some(y) = year {
                    fields.push(
                        match y {
                            Numeric2Digit::Numeric => "yyyy",
                            Numeric2Digit::TwoDigit => "yy",
                        }
                        .into(),
                    );
                }
            }
            DateField::Month => {
                if let Some(m) = o.month {
                    fields.push(
                        match m {
                            MonthFormat::Numeric => "M",
                            MonthFormat::TwoDigit => "MM",
                            MonthFormat::Long => "MMMM",
                            MonthFormat::Short | MonthFormat::Narrow => "MMM",
                        }
                        .into(),
                    );
                }
            }
            DateField::Day => {
                if let Some(d) = day {
                    fields.push(
                        match d {
                            Numeric2Digit::Numeric => "d",
                            Numeric2Digit::TwoDigit => "dd",
                        }
                        .into(),
                    );
                }
            }
        }
    }
    let mut out = String::new();
    if let Some(w) = o.weekday {
        out.push_str(match w {
            TextWidth::Long => "dddd",
            _ => "ddd",
        });
        if !fields.is_empty() || o.era.is_some() {
            out.push_str(", ");
        }
    }
    let joined = fields
        .iter()
        .map(|f| f.clone())
        .collect::<Vec<_>>()
        .join(&quote_lit(&sep));
    out.push_str(&joined);
    if o.era.is_some() {
        if !fields.is_empty() {
            out.push(' ');
        }
        out.push_str("gg");
    }
    Some(out)
}

fn uses_12h(locale: &Option<Vec<u16>>, o: &ToLocaleStringOptions) -> bool {
    if let Some(hc) = o.hour_cycle {
        return matches!(hc, HourCycle::H11 | HourCycle::H12);
    }
    if let Some(h12) = o.hour12 {
        return h12;
    }
    !locale_info(locale, LOCALE_STIMEFORMAT).contains('H')
}

fn build_time_pattern(
    locale: &Option<Vec<u16>>,
    o: &ToLocaleStringOptions,
    hour: Option<Numeric2Digit>,
    minute: Option<Numeric2Digit>,
    second: Option<Numeric2Digit>,
) -> Option<String> {
    if hour.is_none() && minute.is_none() && second.is_none() {
        return None;
    }
    let h12 = uses_12h(locale, o);
    let mut parts: Vec<&str> = Vec::new();
    if let Some(h) = hour {
        parts.push(match (h12, h) {
            (true, Numeric2Digit::Numeric) => "h",
            (true, Numeric2Digit::TwoDigit) => "hh",
            (false, Numeric2Digit::Numeric) => "H",
            (false, Numeric2Digit::TwoDigit) => "HH",
        });
    }
    if let Some(m) = minute {
        parts.push(if hour.is_some() || m == Numeric2Digit::TwoDigit {
            "mm"
        } else {
            "m"
        });
    }
    if let Some(s) = second {
        parts.push(if minute.is_some() || s == Numeric2Digit::TwoDigit {
            "ss"
        } else {
            "s"
        });
    }
    let mut out = parts.join(":");
    if hour.is_some() && h12 {
        out.push_str(" tt");
    }
    Some(out)
}

impl PartialEq for Numeric2Digit {
    fn eq(&self, other: &Self) -> bool {
        matches!(
            (self, other),
            (Numeric2Digit::Numeric, Numeric2Digit::Numeric)
                | (Numeric2Digit::TwoDigit, Numeric2Digit::TwoDigit)
        )
    }
}

fn format_generic(
    locales: Option<Locales>,
    options: &ToLocaleStringOptions,
    st: &SYSTEMTIME,
    kind: Kind,
) -> Result<String, Error> {
    check_supported(options)?;
    let locale = resolve_locale(locales);
    let has_date = matches!(kind, Kind::Date | Kind::DateTime);
    let has_time = matches!(kind, Kind::Time | Kind::DateTime);

    match kind {
        Kind::YearMonth => {
            let part = match build_date_pattern(&locale, options, true, false) {
                Some(p) if options.month.is_some() || options.year.is_some() => Part::Pattern(p),
                _ => Part::Flags(DATE_YEARMONTH),
            };
            return fmt_date(&locale, st, &part);
        }
        Kind::MonthDay => {
            let mut o = ToLocaleStringOptions::default();
            o.month = options.month.or(match options.date_style {
                Some(DateTimeStyle::Full | DateTimeStyle::Long) => Some(MonthFormat::Long),
                _ => Some(MonthFormat::Numeric),
            });
            o.day = options.day.or(Some(Numeric2Digit::Numeric));
            o.weekday = options.weekday;
            let p = build_date_pattern(&locale, &o, false, true).unwrap();
            return fmt_date(&locale, st, &Part::Pattern(p));
        }
        _ => {}
    }

    let mut date_part: Option<Part> = None;
    let mut time_part: Option<Part> = None;

    if options.has_components() {
        if has_date {
            date_part = build_date_pattern(&locale, options, true, true).map(Part::Pattern);
        }
        if has_time {
            time_part = build_time_pattern(
                &locale,
                options,
                options.hour,
                options.minute,
                options.second,
            )
            .map(Part::Pattern);
        }
    } else if options.has_style() {
        if has_date {
            date_part = options.date_style.map(|s| {
                Part::Flags(match s {
                    DateTimeStyle::Full | DateTimeStyle::Long => DATE_LONGDATE,
                    _ => DATE_SHORTDATE,
                })
            });
        }
        if has_time {
            if let Some(ts) = options.time_style {
                let with_seconds = !matches!(ts, DateTimeStyle::Short);
                time_part = Some(
                    if options.hour12.is_some() || options.hour_cycle.is_some() {
                        let two = if uses_12h(&locale, options) {
                            Numeric2Digit::Numeric
                        } else {
                            Numeric2Digit::TwoDigit
                        };
                        Part::Pattern(
                            build_time_pattern(
                                &locale,
                                options,
                                Some(two),
                                Some(Numeric2Digit::TwoDigit),
                                with_seconds.then_some(Numeric2Digit::TwoDigit),
                            )
                            .unwrap(),
                        )
                    } else {
                        Part::Flags(if with_seconds { 0 } else { TIME_NOSECONDS })
                    },
                );
            }
        }
    }

    if date_part.is_none() && time_part.is_none() {
        // Defaults
        if has_date {
            date_part = Some(Part::Flags(DATE_SHORTDATE));
        }
        if has_time {
            time_part = Some(
                if options.hour12.is_some() || options.hour_cycle.is_some() {
                    let two = if uses_12h(&locale, options) {
                        Numeric2Digit::Numeric
                    } else {
                        Numeric2Digit::TwoDigit
                    };
                    Part::Pattern(
                        build_time_pattern(
                            &locale,
                            options,
                            Some(two),
                            Some(Numeric2Digit::TwoDigit),
                            Some(Numeric2Digit::TwoDigit),
                        )
                        .unwrap(),
                    )
                } else {
                    Part::Flags(0)
                },
            );
        }
    }

    let mut out = Vec::new();
    if let Some(p) = &date_part {
        out.push(fmt_date(&locale, st, p)?);
    }
    if let Some(p) = &time_part {
        out.push(fmt_time(&locale, st, p)?);
    }
    Ok(out.join(" "))
}

fn zdt_systemtime(zdt: &temporal_rs::ZonedDateTime) -> Result<SYSTEMTIME, Error> {
    let iso = zdt
        .to_plain_date()
        .with_calendar(temporal_rs::Calendar::ISO);
    make_systemtime(
        iso.year(),
        iso.month(),
        iso.day(),
        zdt.hour(),
        zdt.minute(),
        zdt.second(),
        zdt.millisecond(),
    )
}

pub fn format_instant(
    instant: &temporal_rs::Instant,
    locales: Option<Locales>,
    options: Option<ToLocaleStringOptions>,
) -> Result<String, Error> {
    let options = options.unwrap_or_default();
    options.validate()?;
    let time_zone = match &options.time_zone {
        Some(tz) => temporal_rs::TimeZone::try_from_str(tz)?,
        None => temporal_rs::now::Now::new(temporal_rs::sys::LocalHostSystem).time_zone()?,
    };
    let zdt = instant.to_zoned_date_time_iso(time_zone)?;
    let st = zdt_systemtime(&zdt)?;
    format_generic(locales, &options, &st, Kind::DateTime)
}

pub fn format_zoned_date_time(
    zdt: &temporal_rs::ZonedDateTime,
    locales: Option<Locales>,
    options: Option<ToLocaleStringOptions>,
) -> Result<String, Error> {
    let options = options.unwrap_or_default();
    options.validate()?;
    if options.time_zone.is_some() {
        return Err("timeZone option is not allowed for ZonedDateTime.toLocaleString".into());
    }
    let st = zdt_systemtime(zdt)?;
    format_generic(locales, &options, &st, Kind::DateTime)
}

pub fn format_plain_date(
    plain_date: &temporal_rs::PlainDate,
    locales: Option<Locales>,
    options: Option<ToLocaleStringOptions>,
) -> Result<String, Error> {
    let options = options.unwrap_or_default();
    options.validate()?;
    let iso = plain_date.with_calendar(temporal_rs::Calendar::ISO);
    let st = make_systemtime(iso.year(), iso.month(), iso.day(), 0, 0, 0, 0)?;
    format_generic(locales, &options, &st, Kind::Date)
}

pub fn format_plain_time(
    plain_time: &temporal_rs::PlainTime,
    locales: Option<Locales>,
    options: Option<ToLocaleStringOptions>,
) -> Result<String, Error> {
    let options = options.unwrap_or_default();
    options.validate()?;
    let st = make_systemtime(
        2000,
        1,
        1,
        plain_time.hour(),
        plain_time.minute(),
        plain_time.second(),
        plain_time.millisecond(),
    )?;
    format_generic(locales, &options, &st, Kind::Time)
}

pub fn format_plain_year_month(
    plain_year_month: &temporal_rs::PlainYearMonth,
    locales: Option<Locales>,
    options: Option<ToLocaleStringOptions>,
) -> Result<String, Error> {
    let options = options.unwrap_or_default();
    options.validate()?;
    let epoch_ns = plain_year_month.epoch_ns_for_utc().0;
    let zdt = temporal_rs::Instant::try_new(epoch_ns)?
        .to_zoned_date_time_iso(temporal_rs::TimeZone::try_from_str("UTC")?)?;
    let st = make_systemtime(zdt.year(), zdt.month(), zdt.day(), 0, 0, 0, 0)?;
    format_generic(locales, &options, &st, Kind::YearMonth)
}

pub fn format_plain_date_time(
    plain_date_time: &temporal_rs::PlainDateTime,
    locales: Option<Locales>,
    options: Option<ToLocaleStringOptions>,
) -> Result<String, Error> {
    let options = options.unwrap_or_default();
    options.validate()?;
    let iso = plain_date_time.with_calendar(temporal_rs::Calendar::ISO);
    let st = make_systemtime(
        iso.year(),
        iso.month(),
        iso.day(),
        iso.hour(),
        iso.minute(),
        iso.second(),
        iso.millisecond(),
    )?;
    format_generic(locales, &options, &st, Kind::DateTime)
}

pub fn format_plain_month_day(
    plain_month_day: &temporal_rs::PlainMonthDay,
    locales: Option<Locales>,
    options: Option<ToLocaleStringOptions>,
) -> Result<String, Error> {
    let options = options.unwrap_or_default();
    options.validate()?;
    let st = make_systemtime(
        plain_month_day.iso.year,
        plain_month_day.iso.month,
        plain_month_day.iso.day,
        0,
        0,
        0,
        0,
    )?;
    format_generic(locales, &options, &st, Kind::MonthDay)
}

pub fn format_duration(
    duration: &temporal_rs::Duration,
    locales: Option<Locales>,
    options: Option<DurationFormatOptions>,
) -> Result<String, Error> {
    let options = options.unwrap_or_default();
    if options.numbering_system.is_some() {
        return Err("numberingSystem option is not supported by winlocales".into());
    }
    if duration.years() != 0 || duration.months() != 0 {
        return Err("years and months are not supported by winlocales duration formatting".into());
    }
    let locale = resolve_locale(locales);

    let days = i128::from(duration.days()) + i128::from(duration.weeks()) * 7;
    let hours = i128::from(duration.hours());
    let minutes = i128::from(duration.minutes());
    let seconds = i128::from(duration.seconds());
    let subsec_ns = i128::from(duration.milliseconds()) * 1_000_000
        + duration.microseconds() * 1_000
        + duration.nanoseconds();
    let total_ns =
        (((days * 24 + hours) * 60 + minutes) * 60 + seconds) * 1_000_000_000 + subsec_ns;
    let magnitude_ns = total_ns.unsigned_abs();
    let ticks = u64::try_from(magnitude_ns / 100)
        .map_err(|_| Error::Error("Duration is out of range for winlocales formatting".into()))?;
    let negative = duration.sign() == temporal_rs::Sign::Negative || total_ns < 0;

    let frac_digits = options
        .fractional_digits
        .map(|d| d.min(7))
        .unwrap_or(if ticks % 10_000_000 != 0 { 7 } else { 0 });
    let mut pattern = if ticks >= 864_000_000_000 {
        String::from("d':'hh':'mm':'ss")
    } else if ticks >= 36_000_000_000 {
        String::from("hh':'mm':'ss")
    } else {
        String::from("h':'mm':'ss")
    };
    if frac_digits > 0 {
        pattern.push_str("'.'");
        pattern.push_str(&"f".repeat(frac_digits as usize));
    }
    let pat = wide(&pattern);
    let mut buf = [0u16; 256];
    let n = unsafe {
        GetDurationFormatEx(
            loc_ptr(&locale),
            0,
            null_mut(),
            ticks,
            pat.as_ptr(),
            buf.as_mut_ptr(),
            buf.len() as i32,
        )
    };
    if n <= 0 {
        return Err(last_error("GetDurationFormatEx"));
    }
    let s = buf_to_string(&buf, n);
    Ok(if negative && ticks != 0 {
        format!("-{s}")
    } else {
        s
    })
}
