//! Compare JSON's decimal values, not their nearest binary floats. A normalized
//! pair (n, e) denotes n × 10^e, with no trailing zeroes in a nonzero n.
use serde_json::Number;
use std::cmp::Ordering;

fn decimal(raw: &str) -> Option<(i128, i32)> {
    let (base, exp) = raw.split_once(['e', 'E']).unwrap_or((raw, "0"));
    let unsigned = base.trim_start_matches('-');
    let (whole, frac) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let frac = frac.trim_end_matches('0');
    let prefix = if frac.is_empty() {
        whole.trim_end_matches('0')
    } else {
        whole
    };
    let magnitude = prefix
        .bytes()
        .chain(frac.bytes())
        .try_fold(0_i128, |n, digit| {
            n.checked_mul(10)?.checked_add((digit - b'0') as i128)
        })?;
    if magnitude == 0 {
        return Some((0, 0));
    }
    let power = exp
        .parse::<i32>()
        .ok()?
        .checked_add((whole.len() - prefix.len()) as i32)?
        .checked_sub(frac.len() as i32)?;
    let signed = if raw.starts_with('-') {
        -magnitude
    } else {
        magnitude
    };
    Some((signed, power))
}

pub(super) fn exact(raw: &str) -> bool {
    let Ok(value) = raw.parse::<Number>() else {
        return false;
    };
    value.is_i64() || value.is_u64() || decimal(raw) == Some(parts(&value))
}

fn parts(value: &Number) -> (i128, i32) {
    if let Some(mut n) = value.as_i128() {
        let mut power = 0;
        while n != 0 && n % 10 == 0 {
            n /= 10;
            power += 1;
        }
        return (n, power);
    }
    // serde_json emits at most 17 significant digits for a finite f64.
    decimal(&value.to_string()).expect("finite JSON decimal")
}

pub(super) fn integer(value: &Number) -> bool {
    value.as_i128().is_some() || parts(value).1 >= 0
}

pub(super) fn compare(a: &Number, b: &Number) -> Ordering {
    if let (Some(x), Some(y)) = (a.as_i128(), b.as_i128()) {
        return x.cmp(&y);
    }
    let (x, p) = parts(a);
    let (y, q) = parts(b);
    // Only one side is scaled. Saturation preserves the ordering since the
    // unscaled coefficient fits in 20 digits, far below 10^38.
    let scale = |n: i128, e: i32| n.saturating_mul(10_i128.pow(e.min(38) as u32));
    let common = p.min(q);
    scale(x, p - common).cmp(&scale(y, q - common))
}

pub(super) fn multiple(a: &Number, by: &Number) -> bool {
    let (x, p) = parts(a);
    let (mut divisor, q) = parts(by);
    if divisor <= 0 || x == 0 || p < q {
        return divisor > 0 && x == 0;
    }
    // Cancel powers of ten instead of expanding exponents. A normalized
    // divisor cannot have both a factor 2 and a factor 5.
    for _ in 0..p - q {
        if divisor % 2 == 0 {
            divisor /= 2;
        } else if divisor % 5 == 0 {
            divisor /= 5;
        } else {
            break;
        }
    }
    x % divisor == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(s: &str) -> Number {
        s.parse().unwrap()
    }

    #[test]
    fn rejects_rounding_without_rejecting_equivalent_decimal_spellings() {
        assert!(exact(&u64::MAX.to_string()));
        assert!(exact(&i64::MIN.to_string()));
        for token in ["-0.000", "0.10", "100.0e-2"] {
            assert!(exact(token), "{token}");
        }
        for token in [
            "0.100000000000000001",
            "9007199254740993.0",
            "1e-999999",
            "1e999999",
        ] {
            assert!(!exact(token), "{token}");
        }
    }

    #[test]
    fn mixed_scales_preserve_order_sign_and_integrality() {
        assert!(compare(&n("9007199254740992.0"), &n("9007199254740993")).is_lt());
        for pair in ["-1e200", "-1", "-0.1", "0", "1e-200", "1e200"].windows(2) {
            assert!(compare(&n(pair[0]), &n(pair[1])).is_lt());
        }
        assert_eq!(compare(&n("1200"), &n("1.2e3")), Ordering::Equal);
        assert!(integer(&n("-1.5e2")));
        assert!(!integer(&n("1e-80")));
    }

    #[test]
    fn decimal_multiples_are_exact_and_do_not_expand_large_exponents() {
        for (value, unit) in [
            ("0", "10"),
            ("-0.3", "0.1"),
            ("1", "0.125"),
            ("2.5", "0.25"),
            ("1e200", "1e-200"),
        ] {
            assert!(multiple(&n(value), &n(unit)));
        }
        for (value, unit) in [("0.1", "0.2"), ("25", "10"), ("1e200", "3"), ("1", "0.03")] {
            assert!(!multiple(&n(value), &n(unit)));
        }
    }
}
