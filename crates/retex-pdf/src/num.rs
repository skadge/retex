//! Units, unit conversion and number formatting.
//!
//! # Units
//!
//! TeX measures everything in *scaled points* (`sp`): 65536 sp = 1 pt, and
//! 72.27 pt = 1 in (*TeX: The Program*, §458). PDF user space is measured in
//! *big points* (`bp`): 72 bp = 1 in. Hence
//!
//! ```text
//! bp = sp × 7200 / (7227 × 65536)
//! ```
//!
//! This module performs that conversion exactly, with 128-bit integer
//! arithmetic on the rational value, and rounds only once at the end. LuaTeX
//! behaves the same way as far as black-box testing can tell: on thousands of
//! random positions, the printed coordinates are always the exact rational
//! value rounded to the nearest multiple of 10⁻ᵈ bp, where *d* is
//! `\pdfvariable decimaldigits`.
//!
//! # Number formatting
//!
//! LuaTeX prints fixed-point numbers with at most *d* decimals and strips
//! trailing zeros and a trailing decimal point: `841.89`, `595.276`, `612`,
//! `-1.992`, `0`. [`write_fixed`] mirrors that.
//!
//! `\pdfvariable decimaldigits` is clamped to the range 3..=5 (values outside
//! the range behave like the nearest bound), and LuaTeX reads it once, when
//! the first page is shipped out. Font sizes in `Tf` operators are printed
//! with two more digits than coordinates, but never more than six.

/// A TeX dimension in scaled points (2⁻¹⁶ pt).
pub type Sp = i32;

/// Numerator of the sp → bp conversion factor.
const BP_NUM: i128 = 7200;
/// Denominator of the sp → bp conversion factor (7227 × 65536).
pub(crate) const BP_DEN: i128 = 7227 * 65536;

/// The decimal precision used for coordinates, `\pdfvariable decimaldigits`.
///
/// Construct it with [`DecimalDigits::new`], which clamps to the range LuaTeX
/// accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DecimalDigits {
    digits: u32,
    pdftex: bool,
}

impl DecimalDigits {
    /// LuaLaTeX's value: the LaTeX format sets `\pdfvariable decimaldigits=3`.
    pub const LUALATEX: DecimalDigits = DecimalDigits {
        digits: 3,
        pdftex: false,
    };

    /// Creates the precision from a `\pdfvariable decimaldigits` value,
    /// clamping it to 3..=5 like LuaTeX does.
    pub fn new(value: i64) -> Self {
        DecimalDigits {
            digits: value.clamp(3, 5) as u32,
            pdftex: false,
        }
    }

    /// The precision of pdfTeX's output from `\pdfdecimaldigits`, as
    /// observed with pdfTeX 1.40.28: positions with 0 to 4 decimals (5 and
    /// more give 4), font sizes with 4 whatever the value, and `TJ`
    /// adjustments rounded to the nearest unit ([`Self::is_pdftex`]).
    pub fn pdftex(value: i64) -> Self {
        DecimalDigits {
            digits: value.clamp(0, 4) as u32,
            pdftex: true,
        }
    }

    /// Number of decimals used for coordinates and dimensions.
    pub fn get(self) -> u32 {
        self.digits
    }

    /// Number of decimals used for font sizes in `Tf`: two more than for
    /// coordinates, at most six (LuaTeX); 4 (pdfTeX).
    pub fn font_size_digits(self) -> u32 {
        if self.pdftex {
            4
        } else {
            (self.digits + 2).min(6)
        }
    }

    /// Whether this is pdfTeX's output, whose `TJ` adjustments are rounded
    /// to the nearest thousandth of the font size (LuaTeX drops moves of
    /// less than 0.95).
    pub fn is_pdftex(self) -> bool {
        self.pdftex
    }
}

impl Default for DecimalDigits {
    fn default() -> Self {
        DecimalDigits::LUALATEX
    }
}

/// 10 to the power `n`.
pub(crate) fn pow10(n: u32) -> i128 {
    10i128.pow(n)
}

/// Divides `n` by `d` (`d > 0`) and rounds to the nearest integer, ties away
/// from zero.
pub(crate) fn round_div(n: i128, d: i128) -> i128 {
    debug_assert!(d > 0);
    if n >= 0 {
        div(2 * n + d, 2 * d)
    } else {
        -div(-2 * n + d, 2 * d)
    }
}

/// `n / d` (truncating), in 64-bit arithmetic when both operands fit: a
/// 128-bit division is a slow library call, and positions on a page always
/// fit.
#[inline]
pub(crate) fn div(n: i128, d: i128) -> i128 {
    match (i64::try_from(n), i64::try_from(d)) {
        (Ok(n), Ok(d)) => i128::from(n / d),
        _ => n / d,
    }
}

/// Converts `sp` to bp, scaled by 10^`digits` and rounded to the nearest
/// integer (ties away from zero).
///
/// `sp_to_scaled_bp(65536, 3)` is `996` (1 pt = 0.99626… bp).
pub fn sp_to_scaled_bp(sp: i64, digits: u32) -> i64 {
    round_div(sp as i128 * BP_NUM * pow10(digits), BP_DEN) as i64
}

/// The exact value of `sp` in bp, multiplied by `scale × BP_DEN`. This is an
/// integer and lets callers compare exact positions with scaled quantities.
pub(crate) fn sp_to_bp_times_den(sp: i64, scale: i128) -> i128 {
    sp as i128 * BP_NUM * scale
}

/// Appends the fixed-point number `value × 10^-digits` in LuaTeX's style:
/// no trailing zeros, no trailing point, no negative zero.
pub fn write_fixed(out: &mut Vec<u8>, value: i64, digits: u32) {
    if value < 0 {
        out.push(b'-');
    }
    let abs = value.unsigned_abs();
    let unit = 10u64.pow(digits);
    let int = abs / unit;
    let mut frac = abs % unit;
    out.extend_from_slice(int.to_string().as_bytes());
    if frac != 0 {
        let mut width = digits;
        while frac.is_multiple_of(10) {
            frac /= 10;
            width -= 1;
        }
        out.push(b'.');
        let s = frac.to_string();
        for _ in s.len() as u32..width {
            out.push(b'0');
        }
        out.extend_from_slice(s.as_bytes());
    }
}

/// Formats a fixed-point number like [`write_fixed`], returning a `String`.
pub fn format_fixed(value: i64, digits: u32) -> String {
    let mut v = Vec::new();
    write_fixed(&mut v, value, digits);
    // `write_fixed` only emits ASCII digits, '-' and '.'.
    String::from_utf8(v).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_formatting() {
        assert_eq!(format_fixed(841890, 3), "841.89");
        assert_eq!(format_fixed(595276, 3), "595.276");
        assert_eq!(format_fixed(612000, 3), "612");
        assert_eq!(format_fixed(-1992, 3), "-1.992");
        assert_eq!(format_fixed(0, 3), "0");
        assert_eq!(format_fixed(1, 3), "0.001");
        assert_eq!(format_fixed(-10, 3), "-0.01");
        assert_eq!(format_fixed(996264, 5), "9.96264");
        assert_eq!(format_fixed(10331253, 6), "10.331253");
    }

    #[test]
    fn conversion_matches_luatex() {
        // Values observed in LuaTeX output (decimaldigits = 3).
        assert_eq!(format_fixed(sp_to_scaled_bp(9782559, 3), 3), "148.712");
        assert_eq!(format_fixed(sp_to_scaled_bp(46515935, 3), 3), "707.125");
        assert_eq!(format_fixed(sp_to_scaled_bp(39158276, 3), 3), "595.276");
        assert_eq!(format_fixed(sp_to_scaled_bp(55380990, 3), 3), "841.89");
        // A4 at 10pt: the font size 655360 sp.
        assert_eq!(format_fixed(sp_to_scaled_bp(655360, 5), 5), "9.96264");
        // 7.77pt = 509215 sp prints as 7.74098 (not 7.74097).
        assert_eq!(format_fixed(sp_to_scaled_bp(509215, 5), 5), "7.74098");
        // Rounding is to nearest, not truncation.
        assert_eq!(sp_to_scaled_bp(8649814, 3), 131493);
    }

    #[test]
    fn rounding_is_symmetric() {
        assert_eq!(round_div(5, 10), 1);
        assert_eq!(round_div(-5, 10), -1);
        assert_eq!(round_div(4, 10), 0);
        assert_eq!(round_div(-4, 10), 0);
        assert_eq!(sp_to_scaled_bp(-9782559, 3), -148712);
    }

    #[test]
    fn decimal_digits_clamp() {
        assert_eq!(DecimalDigits::new(0).get(), 3);
        assert_eq!(DecimalDigits::new(7).get(), 5);
        assert_eq!(DecimalDigits::new(3).font_size_digits(), 5);
        assert_eq!(DecimalDigits::new(4).font_size_digits(), 6);
        assert_eq!(DecimalDigits::new(5).font_size_digits(), 6);
    }
}
