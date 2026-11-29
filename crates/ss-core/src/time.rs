//! Time in whole milliseconds, and the parsing and formatting rules of 1.1.1
//! (`core/timeutil.py`).
//!
//! The rebuild stores every time as [`Millis`]. Converting a 1.1.1 float of
//! seconds rounds half to even, as `srt_timestamp` does
//! (`round(seconds * 1000)`). The [`legacy`] module keeps the float-based
//! functions for reading and checking 1.1.1 data byte for byte.
//!
//! Typed times follow `to_seconds` and `parse_time`, including what Python's
//! `int()` lets through: a leading `+`, spaces around each part (`" 1: 2"`),
//! underscores between digits (`1_0:00`) and decimal digits from any script
//! (`１２:３４`, which input methods often type). Error messages are the
//! 1.1.1 ones.

use std::fmt;

use crate::bignat::BigNat;

/// Why a time could not be read or written. The messages are the ones 1.1.1
/// shows beside a time box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TimeError {
    #[error("Enter a time, like 00:32:10")]
    Empty,
    #[error("Use MM:SS or HH:MM:SS")]
    WrongShape,
    #[error("Use numbers only, like 00:32:10")]
    NotNumbers,
    #[error("Times cannot be negative")]
    Negative,
    #[error("Invalid seconds")]
    InvalidSeconds,
    #[error("Invalid time")]
    InvalidTime,
    #[error("That time is too long")]
    TooLong,
    #[error("That time is not a real number")]
    NotFinite,
}

/// A time or duration in whole milliseconds.
///
/// Signed so that differences can be taken; every formatter shows a
/// negative value as zero, as 1.1.1 does with `max(0, ...)`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(transparent)]
pub struct Millis(i64);

impl Millis {
    pub const ZERO: Self = Self(0);

    #[must_use]
    pub const fn from_millis(ms: i64) -> Self {
        Self(ms)
    }

    #[must_use]
    pub const fn as_millis(self) -> i64 {
        self.0
    }

    /// Whole seconds as milliseconds, saturating at the largest time.
    #[must_use]
    pub const fn from_secs(secs: u64) -> Self {
        let ms = secs.saturating_mul(1000);
        Self(if ms > i64::MAX as u64 {
            i64::MAX
        } else {
            ms as i64
        })
    }

    /// A 1.1.1 float of seconds, rounded half to even to the millisecond
    /// (`round(seconds * 1000)`, the `srt_timestamp` rule).
    ///
    /// # Errors
    ///
    /// [`TimeError::NotFinite`] for NaN or infinity, and
    /// [`TimeError::TooLong`] if the result does not fit.
    pub fn from_secs_f64(secs: f64) -> Result<Self, TimeError> {
        let scaled = secs * 1000.0;
        if !scaled.is_finite() {
            return Err(TimeError::NotFinite);
        }
        let rounded = scaled.round_ties_even();
        // i64::MAX is not a float; 2^63 is, and is the first value too large.
        if !(-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&rounded) {
            return Err(TimeError::TooLong);
        }
        #[allow(clippy::cast_possible_truncation)]
        Ok(Self(rounded as i64))
    }

    /// Seconds as a float, for code that still works in seconds.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn as_secs_f64(self) -> f64 {
        self.0 as f64 / 1000.0
    }

    #[must_use]
    pub const fn saturating_add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }

    #[must_use]
    pub const fn saturating_sub(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }

    #[must_use]
    pub const fn checked_add(self, other: Self) -> Option<Self> {
        match self.0.checked_add(other.0) {
            Some(ms) => Some(Self(ms)),
            None => None,
        }
    }

    fn clamped(self) -> u64 {
        u64::try_from(self.0).unwrap_or(0)
    }

    /// `HH:MM:SS` with the seconds cut off, not rounded (1.1.1 `timestamp`,
    /// used by `[HH:MM:SS]` lines). Hours grow past 99.
    #[must_use]
    pub fn timestamp(self) -> String {
        let (h, m, s) = split_u64(self.clamped() / 1000);
        format_timestamp(&h.to_string(), m, s)
    }

    /// `HH:MM:SS,mmm` for SubRip subtitles (1.1.1 `srt_timestamp`).
    #[must_use]
    pub fn srt_timestamp(self) -> String {
        let ms = self.clamped();
        let (h, m, s) = split_u64(ms / 1000);
        format_srt(&h.to_string(), m, s, ms % 1000)
    }

    /// Plain words, such as `1 hr 4 min`, `2 min 5 sec` or `45 sec`
    /// (1.1.1 `human_duration`; seconds round half to even).
    #[must_use]
    pub fn human_duration(self) -> String {
        let ms = self.clamped();
        let mut secs = ms / 1000;
        let rest = ms % 1000;
        if rest > 500 || (rest == 500 && secs % 2 == 1) {
            secs += 1;
        }
        let (h, m, s) = split_u64(secs);
        format_human(&h.to_string(), h == 0, m, s)
    }

    /// Elapsed time for progress labels: `H:MM:SS`, or `M:SS` under an hour
    /// (1.1.1 `clock`).
    #[must_use]
    pub fn clock(self) -> String {
        let (h, m, s) = split_u64(self.clamped() / 1000);
        format_clock(&h.to_string(), h == 0, m, s)
    }

    /// The text a time box shows: `HH:MM:SS`, with `.mmm` only when there
    /// are milliseconds (1.1.1 `CutReview._format_time`). [`parse_time`]
    /// reads it back exactly.
    #[must_use]
    pub fn time_input(self) -> String {
        let ms = self.clamped();
        let base = Self::from_secs(ms / 1000).timestamp();
        if ms.is_multiple_of(1000) {
            base
        } else {
            format!("{base}.{:03}", ms % 1000)
        }
    }
}

impl fmt::Display for Millis {
    /// The [`Millis::time_input`] form.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.time_input())
    }
}

fn split_u64(secs: u64) -> (u64, u32, u32) {
    let h = secs / 3600;
    let rest = secs % 3600;
    // Both below 60.
    let m = u32::try_from(rest / 60).unwrap_or(0);
    let s = u32::try_from(rest % 60).unwrap_or(0);
    (h, m, s)
}

fn split_big(mut secs: BigNat) -> (BigNat, u32, u32) {
    let s = secs.divmod_small(60);
    let m = secs.divmod_small(60);
    (secs, m, s)
}

fn format_timestamp(h: &str, m: u32, s: u32) -> String {
    format!("{h:0>2}:{m:02}:{s:02}")
}

fn format_srt(h: &str, m: u32, s: u32, ms: u64) -> String {
    format!("{h:0>2}:{m:02}:{s:02},{ms:03}")
}

fn format_clock(h: &str, under_an_hour: bool, m: u32, s: u32) -> String {
    if under_an_hour {
        format!("{m}:{s:02}")
    } else {
        format!("{h}:{m:02}:{s:02}")
    }
}

fn format_human(h: &str, under_an_hour: bool, m: u32, s: u32) -> String {
    if !under_an_hour {
        format!("{h} hr {m} min")
    } else if m > 0 {
        if m < 10 && s > 0 {
            format!("{m} min {s} sec")
        } else {
            format!("{m} min")
        }
    } else {
        format!("{s} sec")
    }
}

/// Python's `str.isspace()`: Unicode white space plus the four ASCII
/// separators U+001C to U+001F, which `str.strip()` and `int()` also remove.
fn is_py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// The first code point of each run of ten decimal digits (Unicode general
/// category Nd) in Unicode 14.0, the version Python 3.11 uses. Python's
/// `int()` and `float()` accept any of these digits.
const DIGIT_ZEROS: [u32; 66] = [
    0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66,
    0xDE6, 0xE50, 0xED0, 0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90,
    0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10,
    0x104A0, 0x10D30, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0, 0x11650,
    0x116C0, 0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0, 0x16A60, 0x16AC0, 0x16B50,
    0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E950, 0x1FBF0,
];

/// The value of a decimal digit from any script, or `None`.
fn decimal_digit(c: char) -> Option<u8> {
    let code = u32::from(c);
    if c.is_ascii_digit() {
        return u8::try_from(code - 0x30).ok();
    }
    let at = DIGIT_ZEROS.partition_point(|&zero| zero <= code);
    let zero = *DIGIT_ZEROS.get(at.checked_sub(1)?)?;
    let offset = code - zero;
    if offset < 10 {
        u8::try_from(offset).ok()
    } else {
        None
    }
}

/// One part of a typed time, read as Python's `int()` reads it.
struct PyInt {
    negative: bool,
    /// `None` when larger than `u64`.
    magnitude: Option<u64>,
}

fn py_int(text: &str) -> Option<PyInt> {
    let text = text.trim_matches(is_py_space);
    let (negative, body) = match text.chars().next() {
        Some('-') => (true, &text[1..]),
        Some('+') => (false, &text[1..]),
        _ => (false, text),
    };
    let mut magnitude = Some(0u64);
    let mut previous_was_digit = false;
    let mut any = false;
    for c in body.chars() {
        if c == '_' {
            if !previous_was_digit {
                return None;
            }
            previous_was_digit = false;
            continue;
        }
        let digit = decimal_digit(c)?;
        magnitude = magnitude
            .and_then(|m| m.checked_mul(10))
            .and_then(|m| m.checked_add(u64::from(digit)));
        previous_was_digit = true;
        any = true;
    }
    if !any || !previous_was_digit {
        return None;
    }
    Some(PyInt {
        negative: negative && magnitude != Some(0),
        magnitude,
    })
}

/// `MM:SS` or `HH:MM:SS` as whole seconds (1.1.1 `to_seconds`). Minutes
/// may exceed 59 in the two-part form (`100:00` is 6000 seconds).
///
/// # Errors
///
/// The 1.1.1 messages: [`TimeError::WrongShape`], [`TimeError::NotNumbers`],
/// [`TimeError::Negative`], [`TimeError::InvalidSeconds`] (two parts) and
/// [`TimeError::InvalidTime`] (three parts). [`TimeError::TooLong`] when
/// the total does not fit in 64 bits (Python has no limit).
pub fn to_seconds(value: &str) -> Result<u64, TimeError> {
    let parts: Vec<&str> = value.trim_matches(is_py_space).split(':').collect();
    if parts.len() != 2 && parts.len() != 3 {
        return Err(TimeError::WrongShape);
    }
    let nums = parts
        .iter()
        .map(|p| py_int(p))
        .collect::<Option<Vec<_>>>()
        .ok_or(TimeError::NotNumbers)?;
    if nums.iter().any(|n| n.negative) {
        return Err(TimeError::Negative);
    }
    let at_least_60 = |n: &PyInt| n.magnitude.is_none_or(|m| m >= 60);
    let value = |n: &PyInt| n.magnitude.ok_or(TimeError::TooLong);
    match nums.as_slice() {
        [minutes, seconds] => {
            if at_least_60(seconds) {
                return Err(TimeError::InvalidSeconds);
            }
            value(minutes)?
                .checked_mul(60)
                .and_then(|m| m.checked_add(seconds.magnitude.unwrap_or(0)))
                .ok_or(TimeError::TooLong)
        }
        [hours, minutes, seconds] => {
            if at_least_60(minutes) || at_least_60(seconds) {
                return Err(TimeError::InvalidTime);
            }
            value(hours)?
                .checked_mul(3600)
                .and_then(|h| h.checked_add(minutes.magnitude.unwrap_or(0) * 60))
                .and_then(|h| h.checked_add(seconds.magnitude.unwrap_or(0)))
                .ok_or(TimeError::TooLong)
        }
        _ => Err(TimeError::WrongShape),
    }
}

/// `HH:MM:SS`, `MM:SS` or either with a fraction (`01:02:03.5`) as float
/// seconds, exactly as 1.1.1 `parse_time` computes them.
///
/// # Errors
///
/// [`TimeError::Empty`] for blank text, then as [`to_seconds`]; a fraction
/// that is not all digits is [`TimeError::NotNumbers`].
pub fn parse_time_secs(value: &str) -> Result<f64, TimeError> {
    let text = value.trim_matches(is_py_space);
    if text.is_empty() {
        return Err(TimeError::Empty);
    }
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    #[allow(clippy::cast_precision_loss)]
    let mut seconds = to_seconds(whole)? as f64;
    if !fraction.is_empty() {
        let ascii: Option<String> = fraction
            .chars()
            .map(|c| decimal_digit(c).map(|d| char::from(b'0' + d)))
            .collect();
        let ascii = ascii.ok_or(TimeError::NotNumbers)?;
        let part: f64 = format!("0.{ascii}")
            .parse()
            .map_err(|_| TimeError::NotNumbers)?;
        seconds += part;
    }
    Ok(seconds)
}

/// A typed time as [`Millis`]: [`parse_time_secs`], then rounded half to
/// even to the millisecond.
///
/// # Errors
///
/// As [`parse_time_secs`], or [`TimeError::TooLong`].
pub fn parse_time(value: &str) -> Result<Millis, TimeError> {
    Millis::from_secs_f64(parse_time_secs(value)?)
}

/// The float-based formatters of 1.1.1, for checking and reproducing its
/// output from float seconds. New code formats [`Millis`] instead.
///
/// They match Python exactly, including huge values (every digit of the
/// hours) and NaN, which `timestamp` and `clock` show as zero.
pub mod legacy {
    use super::{
        BigNat, TimeError, format_clock, format_human, format_srt, format_timestamp, split_big,
    };

    /// `int(max(0.0, x))`.
    fn whole_seconds(x: f64) -> Result<BigNat, TimeError> {
        let x = if x > 0.0 { x } else { 0.0 };
        BigNat::from_integral_f64(x.trunc()).ok_or(TimeError::NotFinite)
    }

    /// `round(x)` with Python's half-to-even rule, then `max(0, ...)`.
    fn rounded(x: f64) -> Result<BigNat, TimeError> {
        if !x.is_finite() {
            return Err(TimeError::NotFinite);
        }
        let r = x.round_ties_even();
        BigNat::from_integral_f64(if r > 0.0 { r } else { 0.0 }).ok_or(TimeError::NotFinite)
    }

    /// 1.1.1 `timestamp`.
    ///
    /// # Errors
    ///
    /// [`TimeError::NotFinite`] for positive infinity (NaN gives zero).
    pub fn timestamp(seconds: f64) -> Result<String, TimeError> {
        let (h, m, s) = split_big(whole_seconds(seconds)?);
        Ok(format_timestamp(&h.to_string(), m, s))
    }

    /// 1.1.1 `srt_timestamp`.
    ///
    /// # Errors
    ///
    /// [`TimeError::NotFinite`] for NaN, infinity, or a value whose
    /// milliseconds overflow a float.
    pub fn srt_timestamp(seconds: f64) -> Result<String, TimeError> {
        let mut ms = rounded(seconds * 1000.0)?;
        let millis = ms.divmod_small(1000);
        let (h, m, s) = split_big(ms);
        Ok(format_srt(&h.to_string(), m, s, u64::from(millis)))
    }

    /// 1.1.1 `human_duration`; `None` and NaN are "unknown length".
    ///
    /// # Errors
    ///
    /// [`TimeError::NotFinite`] for positive infinity.
    pub fn human_duration(seconds: Option<f64>) -> Result<String, TimeError> {
        let Some(seconds) = seconds.filter(|s| !s.is_nan()) else {
            return Ok("unknown length".to_owned());
        };
        let (h, m, s) = split_big(rounded(if seconds > 0.0 { seconds } else { 0.0 })?);
        let h_text = h.to_string();
        Ok(format_human(&h_text, h_text == "0", m, s))
    }

    /// 1.1.1 `clock`.
    ///
    /// # Errors
    ///
    /// [`TimeError::NotFinite`] for positive infinity (NaN gives zero).
    pub fn clock(seconds: f64) -> Result<String, TimeError> {
        let (h, m, s) = split_big(whole_seconds(seconds)?);
        let h_text = h.to_string();
        Ok(format_clock(&h_text, h_text == "0", m, s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_unit_tests() {
        // tests/test_timeutil.py
        assert_eq!(to_seconds("00:00"), Ok(0));
        assert_eq!(to_seconds("01:30"), Ok(90));
        assert_eq!(to_seconds("00:01:30"), Ok(90));
        assert_eq!(to_seconds("01:00:00"), Ok(3600));
        assert_eq!(to_seconds("02:15:45"), Ok(2 * 3600 + 15 * 60 + 45));
        for bad in ["", "abc", "01:60", "01:60:00", "-05:00"] {
            assert!(to_seconds(bad).is_err(), "{bad}");
        }
        assert_eq!(parse_time_secs("01:30.5"), Ok(90.5));
        assert_eq!(parse_time_secs("00:00:10.25"), Ok(10.25));
        assert!(parse_time_secs("01:30.abc").is_err());
        assert_eq!(Millis::from_secs(0).timestamp(), "00:00:00");
        assert_eq!(Millis::from_secs(90).timestamp(), "00:01:30");
        assert_eq!(Millis::from_secs(3665).timestamp(), "01:01:05");
        assert_eq!(Millis::from_millis(1500).srt_timestamp(), "00:00:01,500");
        assert_eq!(
            Millis::from_secs_f64(3665.123).unwrap().srt_timestamp(),
            "01:01:05,123"
        );
        assert_eq!(Millis::from_secs(45).human_duration(), "45 sec");
        assert_eq!(Millis::from_secs(125).human_duration(), "2 min 5 sec");
        assert_eq!(Millis::from_secs(3600).human_duration(), "1 hr 0 min");
        assert_eq!(Millis::from_secs(5400).human_duration(), "1 hr 30 min");
        assert_eq!(legacy::human_duration(None).unwrap(), "unknown length");
        assert_eq!(Millis::from_secs(45).clock(), "0:45");
        assert_eq!(Millis::from_secs(125).clock(), "2:05");
        assert_eq!(Millis::from_secs(3665).clock(), "1:01:05");
    }

    #[test]
    fn python_int_forms() {
        assert_eq!(to_seconds("+1:02"), Ok(62));
        assert_eq!(to_seconds(" 1: 2"), Ok(62));
        assert_eq!(to_seconds("1_0:00"), Ok(600));
        assert_eq!(to_seconds("１２:３４"), Ok(754));
        assert_eq!(to_seconds("٣:٠٠"), Ok(180));
        assert_eq!(to_seconds("-0:00"), Ok(0));
        assert_eq!(to_seconds("\u{1f}1:00\u{3000}"), Ok(60));
        for bad in [
            "_1:00", "1_:00", "1__0:00", "+:00", "1 0:00", "+-1:00", "0x1:00", "1e1:00",
        ] {
            assert_eq!(to_seconds(bad), Err(TimeError::NotNumbers), "{bad}");
        }
    }

    #[test]
    fn huge_parts() {
        assert_eq!(
            to_seconds("99999999999999999999999:00"),
            Err(TimeError::TooLong)
        );
        assert_eq!(
            to_seconds("1:99999999999999999999999"),
            Err(TimeError::InvalidSeconds)
        );
        assert_eq!(
            to_seconds("-99999999999999999999999:00"),
            Err(TimeError::Negative)
        );
        assert_eq!(
            to_seconds("5124095576030432:00:00"),
            Err(TimeError::TooLong)
        );
    }

    #[test]
    fn millis_conversions() {
        assert_eq!(Millis::from_secs_f64(0.0005), Ok(Millis::from_millis(0)));
        assert_eq!(Millis::from_secs_f64(0.0015), Ok(Millis::from_millis(2)));
        assert_eq!(Millis::from_secs_f64(f64::NAN), Err(TimeError::NotFinite));
        assert_eq!(Millis::from_secs_f64(1e300), Err(TimeError::TooLong));
        assert_eq!(Millis::from_millis(-5).timestamp(), "00:00:00");
        assert_eq!(Millis::from_millis(2500).human_duration(), "2 sec");
        assert_eq!(Millis::from_millis(3500).human_duration(), "4 sec");
        assert_eq!(Millis::from_millis(3_723_500).time_input(), "01:02:03.500");
        assert_eq!(Millis::from_millis(3_723_000).to_string(), "01:02:03");
        assert_eq!(Millis::from_secs(360_000).timestamp(), "100:00:00");
    }

    /// The two cases in fixtures/golden/DIFFERENCES.md, entry 5.
    #[test]
    fn rounding_to_millis_can_move_a_display_by_one() {
        let near_three = 2.9999999999999996;
        assert_eq!(legacy::timestamp(near_three).unwrap(), "00:00:02");
        assert_eq!(
            Millis::from_secs_f64(near_three).unwrap().timestamp(),
            "00:00:03"
        );
        assert_eq!(legacy::human_duration(Some(3.4996)).unwrap(), "3 sec");
        assert_eq!(
            Millis::from_secs_f64(3.4996).unwrap().human_duration(),
            "4 sec"
        );
        // SRT times never differ.
        assert_eq!(
            legacy::srt_timestamp(near_three).unwrap(),
            Millis::from_secs_f64(near_three).unwrap().srt_timestamp()
        );
    }

    #[test]
    fn digit_table_is_sorted() {
        assert!(DIGIT_ZEROS.windows(2).all(|w| w[0] + 10 <= w[1]));
        assert_eq!(decimal_digit('٩'), Some(9));
        assert_eq!(decimal_digit('²'), None);
        assert_eq!(decimal_digit('a'), None);
        assert_eq!(decimal_digit('\u{1FBF9}'), Some(9));
        assert_eq!(decimal_digit('\u{1FBFA}'), None);
    }
}
