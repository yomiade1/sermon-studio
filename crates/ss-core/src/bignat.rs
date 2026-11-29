//! A tiny unsigned big integer, just enough to turn any integral `f64` into
//! the exact decimal digits Python's `int(float)` gives, and to split huge
//! second counts into hours, minutes and seconds the way 1.1.1 does.
//!
//! Limbs are base 10^9, least significant first. No limb vector is ever empty.

const BASE: u64 = 1_000_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BigNat {
    limbs: Vec<u32>,
}

impl BigNat {
    pub(crate) fn from_u64(mut value: u64) -> Self {
        let mut limbs = Vec::with_capacity(3);
        loop {
            // `value % BASE` is below 10^9, so it fits in a u32.
            limbs.push(u32::try_from(value % BASE).unwrap_or(0));
            value /= BASE;
            if value == 0 {
                break;
            }
        }
        Self { limbs }
    }

    /// The exact value of a finite, non-negative, integral `f64`.
    /// Returns `None` for anything else.
    pub(crate) fn from_integral_f64(value: f64) -> Option<Self> {
        if !value.is_finite() || value < 0.0 || value.fract() != 0.0 {
            return None;
        }
        if value < 18_446_744_073_709_551_616.0 {
            // Below 2^64 and integral: the cast is exact.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            return Some(Self::from_u64(value as u64));
        }
        // value = mantissa * 2^exponent with exponent > 0 here.
        let bits = value.to_bits();
        let raw_exponent = i32::try_from((bits >> 52) & 0x7ff).unwrap_or(0);
        let mantissa = (bits & ((1u64 << 52) - 1)) | (1u64 << 52);
        let exponent = raw_exponent - 1075;
        let mut result = Self::from_u64(mantissa);
        for _ in 0..exponent.max(0) {
            result.mul_small(2);
        }
        Some(result)
    }

    pub(crate) fn mul_small(&mut self, factor: u32) {
        let mut carry: u64 = 0;
        for limb in &mut self.limbs {
            let product = u64::from(*limb) * u64::from(factor) + carry;
            *limb = u32::try_from(product % BASE).unwrap_or(0);
            carry = product / BASE;
        }
        while carry > 0 {
            self.limbs.push(u32::try_from(carry % BASE).unwrap_or(0));
            carry /= BASE;
        }
    }

    /// Divides in place and returns the remainder. `divisor` must not be zero.
    pub(crate) fn divmod_small(&mut self, divisor: u32) -> u32 {
        let divisor = u64::from(divisor.max(1));
        let mut remainder: u64 = 0;
        for limb in self.limbs.iter_mut().rev() {
            let current = remainder * BASE + u64::from(*limb);
            *limb = u32::try_from(current / divisor).unwrap_or(0);
            remainder = current % divisor;
        }
        while self.limbs.len() > 1 && self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
        u32::try_from(remainder).unwrap_or(0)
    }
}

impl std::fmt::Display for BigNat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut digits = String::with_capacity(self.limbs.len() * 9);
        let mut iter = self.limbs.iter().rev();
        if let Some(first) = iter.next() {
            digits.push_str(&first.to_string());
        }
        for limb in iter {
            digits.push_str(&format!("{limb:09}"));
        }
        f.pad_integral(true, "", &digits)
    }
}

#[cfg(test)]
mod tests {
    use super::BigNat;

    #[test]
    fn small_values_print_plainly() {
        assert_eq!(BigNat::from_u64(0).to_string(), "0");
        assert_eq!(BigNat::from_u64(1_000_000_000).to_string(), "1000000000");
        assert_eq!(format!("{:02}", BigNat::from_u64(5)), "05");
    }

    #[test]
    fn integral_floats_are_exact() {
        let cases = [
            (1e16, "10000000000000000"),
            (1e22, "10000000000000000000000"),
            (18_446_744_073_709_551_616.0, "18446744073709551616"),
            (
                1e300,
                "1000000000000000052504760255204420248704468581108159154915854115511802457988908195786371375080447864043704443832883878176942523235360430575644792184786706982848387200926575803737830233794788090059368953234970799945081119038967640880074652742780142494579258788820056842838115669472196386865459400540160",
            ),
        ];
        for (value, digits) in cases {
            assert_eq!(
                BigNat::from_integral_f64(value).unwrap().to_string(),
                digits
            );
        }
        assert!(BigNat::from_integral_f64(0.5).is_none());
        assert!(BigNat::from_integral_f64(-1.0).is_none());
        assert!(BigNat::from_integral_f64(f64::INFINITY).is_none());
    }

    #[test]
    fn division() {
        let exact = 1u128 << 100;
        #[allow(clippy::cast_precision_loss)]
        let mut n = BigNat::from_integral_f64(exact as f64).unwrap();
        assert_eq!(n.to_string(), exact.to_string());
        assert_eq!(u128::from(n.divmod_small(7)), exact % 7);
        assert_eq!(n.to_string(), (exact / 7).to_string());
    }
}
