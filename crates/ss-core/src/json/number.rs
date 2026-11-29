//! Number text exactly as Python writes it.

use crate::bignat::BigNat;

/// Python's `repr(float)`: the shortest digits that read back to the same
/// value, in fixed notation when the decimal exponent is from -4 to 15, and
/// otherwise as `d.ddde±XX` with at least two exponent digits.
///
/// Examples: `0.1`, `1.0`, `1e-05`, `1.5e-07`, `1e+16`, `-0.0`, `nan`, `inf`.
/// (JSON writes the non-finite ones as `NaN`, `Infinity`, `-Infinity`.)
#[must_use]
pub fn py_float_repr(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.to_owned();
    }
    // Rust's `{:e}` gives the shortest round-trip digits, as Python's
    // David Gay `repr` does, for example `1.5e-7`. The two differ only when
    // the value lies exactly halfway between two shortest candidates; Python
    // then takes the even digit (`tie_to_even`).
    let scientific = format!("{value:e}");
    let (negative, body) = match scientific.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, scientific.as_str()),
    };
    let (mantissa, exponent) = body.split_once('e').unwrap_or((body, "0"));
    let exponent: i64 = exponent.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    // value = 0.DIGITS * 10^point
    let (digits, point) = tie_to_even(value.abs(), digits, exponent + 1);
    let count = i64::try_from(digits.len()).unwrap_or(i64::MAX);

    let mut out = String::with_capacity(digits.len() + 8);
    if negative {
        out.push('-');
    }
    if point <= -4 || point > 16 {
        let (first, rest) = digits.split_at(1.min(digits.len()));
        out.push_str(first);
        if !rest.is_empty() {
            out.push('.');
            out.push_str(rest);
        }
        let shown = point - 1;
        out.push('e');
        out.push(if shown < 0 { '-' } else { '+' });
        out.push_str(&format!("{:02}", shown.unsigned_abs()));
    } else if point <= 0 {
        out.push_str("0.");
        out.extend(std::iter::repeat_n(
            '0',
            usize::try_from(-point).unwrap_or(0),
        ));
        out.push_str(&digits);
    } else if point >= count {
        out.push_str(&digits);
        out.extend(std::iter::repeat_n(
            '0',
            usize::try_from(point - count).unwrap_or(0),
        ));
        out.push_str(".0");
    } else {
        let split = usize::try_from(point).unwrap_or(0);
        out.push_str(&digits[..split]);
        out.push('.');
        out.push_str(&digits[split..]);
    }
    out
}

/// The exact value of a finite, positive `value` as significant digits
/// (no trailing zeros) and a point (value = 0.DIGITS × 10^point), when the
/// digits are few enough for a tie to be possible. `None` otherwise.
fn exact_digits(value: f64) -> Option<(String, i64)> {
    let bits = value.to_bits();
    let raw_exponent = i64::try_from((bits >> 52) & 0x7ff).ok()?;
    let fraction = bits & ((1u64 << 52) - 1);
    let (mut mantissa, mut exponent) = if raw_exponent == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1u64 << 52), raw_exponent - 1075)
    };
    if mantissa == 0 {
        return None;
    }
    let zeros = mantissa.trailing_zeros();
    mantissa >>= zeros;
    exponent += i64::from(zeros);
    let (mut text, point) = if exponent >= 0 {
        if value >= 1e19 {
            // Not divisible by 5, so no trailing zeros: 20 digits or more.
            return None;
        }
        let mut whole = BigNat::from_u64(mantissa);
        for _ in 0..exponent {
            whole.mul_small(2);
        }
        let text = whole.to_string();
        let point = i64::try_from(text.len()).ok()?;
        (text, point)
    } else {
        // value = mantissa × 5^k / 10^k. With k above 26, 5^k alone has more
        // than 18 digits, so no tie between 17-digit candidates can occur.
        let k = u32::try_from(-exponent).ok()?;
        if k > 26 {
            return None;
        }
        let scaled = u128::from(mantissa) * 5u128.pow(k);
        let text = scaled.to_string();
        let point = i64::try_from(text.len()).ok()? - i64::from(k);
        (text, point)
    };
    let kept = text.trim_end_matches('0').len();
    text.truncate(kept);
    Some((text, point))
}

/// If `value` lies exactly halfway between two `digits.len()`-digit
/// decimals, returns the one with the even last digit when it also reads
/// back to `value` (David Gay's rounding, which Python uses).
fn tie_to_even(value: f64, digits: String, point: i64) -> (String, i64) {
    let Some((exact, exact_point)) = exact_digits(value) else {
        return (digits, point);
    };
    let n = digits.len();
    if exact.len() != n + 1 || !exact.ends_with('5') || n == 0 {
        return (digits, point);
    }
    let mut candidate: Vec<u8> = exact.as_bytes()[..n].to_vec();
    let mut candidate_point = exact_point;
    if candidate.last().is_some_and(|d| (d - b'0') % 2 == 1) {
        // Round up, carrying through nines.
        let mut at = n;
        loop {
            if at == 0 {
                candidate.insert(0, b'1');
                candidate.pop();
                candidate_point += 1;
                break;
            }
            at -= 1;
            if candidate[at] == b'9' {
                candidate[at] = b'0';
            } else {
                candidate[at] += 1;
                break;
            }
        }
    }
    let mut candidate = String::from_utf8(candidate).unwrap_or_default();
    let trimmed = candidate.trim_end_matches('0').len().max(1);
    candidate.truncate(trimmed);
    if candidate == digits && candidate_point == point {
        return (digits, point);
    }
    let reads_back = format!("0.{candidate}e{candidate_point}")
        .parse::<f64>()
        .is_ok_and(|parsed| parsed == value);
    if reads_back {
        (candidate, candidate_point)
    } else {
        (digits, point)
    }
}

/// Python's `str(int(value))` for an integral, finite float: every digit,
/// so `1e300` is a 301-digit integer and `-0.0` is `0`.
/// Returns `None` if `value` is not finite or not integral.
#[must_use]
pub fn integral_float_digits(value: f64) -> Option<String> {
    if !value.is_finite() || value.fract() != 0.0 {
        return None;
    }
    let magnitude = BigNat::from_integral_f64(value.abs())?;
    let digits = magnitude.to_string();
    if value < 0.0 && digits != "0" {
        Some(format!("-{digits}"))
    } else {
        Some(digits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::excessive_precision)] // The exact digits are the point.
    fn repr_matches_python() {
        let cases: &[(f64, &str)] = &[
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.0, "1.0"),
            (0.1, "0.1"),
            (-2.5, "-2.5"),
            (0.0001, "0.0001"),
            (0.00001, "1e-05"),
            (1.5e-7, "1.5e-07"),
            (5e-324, "5e-324"),
            (2.2250738585072014e-308, "2.2250738585072014e-308"),
            (1.7976931348623157e308, "1.7976931348623157e+308"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e+16"),
            (1.2345e16, "1.2345e+16"),
            (123456789.123456789, "123456789.12345679"),
            (0.30000000000000004, "0.30000000000000004"),
            (371.40999999999997, "371.40999999999997"),
            (1767268800.125, "1767268800.125"),
            (9007199254740993.0, "9007199254740992.0"),
            // Exactly halfway between two shortest candidates: the even one.
            (1077004770123625.25, "1077004770123625.2"),
            (756716708459839.25, "756716708459839.2"),
            (1152921504606846976.0, "1.152921504606847e+18"),
            (f64::NAN, "nan"),
            (f64::NEG_INFINITY, "-inf"),
        ];
        for (value, text) in cases {
            assert_eq!(py_float_repr(*value), *text, "repr of {value:?}");
        }
    }

    #[test]
    fn integral_digits() {
        assert_eq!(integral_float_digits(-0.0).unwrap(), "0");
        assert_eq!(integral_float_digits(-1.0).unwrap(), "-1");
        assert_eq!(
            integral_float_digits(1e21).unwrap(),
            "1000000000000000000000"
        );
        assert_eq!(
            integral_float_digits(9007199254740993.0).unwrap(),
            "9007199254740992"
        );
        assert!(integral_float_digits(0.5).is_none());
        assert!(integral_float_digits(f64::NAN).is_none());
    }
}
