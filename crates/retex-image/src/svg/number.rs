//! Numbers as they are written in content streams.

use std::fmt::Write as _;

/// A number as PDF writes it: at most four decimals, no trailing zeros.
pub(super) fn n(v: f32) -> String {
    let mut s = String::with_capacity(12);
    push_n(&mut s, v);
    s
}

/// Appends [`n`]`(v)` to `out`: a drawing has hundreds of thousands of
/// numbers.
pub(super) fn push_n(out: &mut String, v: f32) {
    if !v.is_finite() {
        out.push('0');
        return;
    }
    // From 2^24 on, single precision has no fractions; the exact digits
    // of a huge number take long to compute, its shortest form does not.
    if v.abs() >= 1e7 {
        let _ = write!(out, "{v}");
        return;
    }
    // In ten-thousandths, exactly (a single-precision number times 10^4 is
    // exact in double precision), rounded half to even: the digits
    // `{:.4}` writes, without its slow exact formatting.
    let x = (f64::from(v) * 10000.0).round_ties_even() as i64;
    if x < 0 {
        out.push('-');
    }
    // The digits from the last one on: at most 11, and the point.
    let mut a = x.unsigned_abs();
    let mut digits = ['0'; 16];
    let mut i = digits.len();
    let mut decimals = 4;
    while decimals > 0 && a.is_multiple_of(10) {
        a /= 10;
        decimals -= 1;
    }
    let point = decimals > 0;
    loop {
        if point && decimals == 0 {
            i -= 1;
            digits[i] = '.';
        }
        i -= 1;
        digits[i] = char::from(b'0' + (a % 10) as u8);
        a /= 10;
        decimals -= 1;
        if a == 0 && decimals < 0 {
            break;
        }
    }
    out.extend(&digits[i..]);
}
