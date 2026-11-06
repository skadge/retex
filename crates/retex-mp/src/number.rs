//! MetaPost's numbers (`mp_number`), in the number system of the instance:
//! `scaled` (`mpmath.w`), `double` (`mpmathdouble.w`) or `decimal`
//! (`mpmathdecimal.w`, with the arithmetic of [`crate::decimal`]).
//!
//! The operations mirror the `number_*` macros of `mp.w`. Those that need
//! the instance (they can overflow, or report an error) are methods of
//! [`Math`]; an error comes back as a [`MathError`] for the interpreter to
//! report, with MetaPost's message and help.

use crate::decimal::{self as dm, Ctx, Dec, Rounding};
use crate::scaled as sc;

/// The number system (`numbersystem`, mplib's `math_mode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    /// 32-bit fixed point, the default.
    #[default]
    Scaled,
    /// IEEE double precision.
    Double,
    /// Decimal floating point with `numberprecision` digits (at most 38
    /// in retex, 1000 in MetaPost).
    Decimal,
}

/// A number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Number {
    /// A scaled, fraction or angle value (the raw integer).
    S(i64),
    /// A double.
    D(f64),
    /// A decimal number.
    Dec(Dec),
}

impl Default for Number {
    fn default() -> Number {
        Number::S(0)
    }
}

/// `fraction_multiplier` of the double system.
const FRACTION_MULTIPLIER: f64 = 4096.0;
/// `angle_multiplier` of the double system.
const ANGLE_MULTIPLIER: f64 = 16.0;
/// `EL_GORDO` of the double system.
const D_EL_GORDO: f64 = f64::MAX / 2.0 - 1.0;

fn round(a: f64) -> f64 {
    (a + 0.5).floor()
}

/// Runs a decimal operation in mpmathdecimal.w's context `set`.
fn dset<R>(f: impl FnOnce(&mut dm::Context) -> R) -> R {
    dm::with_ctx(Ctx::Set, f)
}

/// `decNumberFromInt32`.
fn dint(v: i32) -> Dec {
    Dec::from_i32(v)
}

/// `decNumberIsPositive`: neither zero nor negative (also a NaN).
fn dpositive(d: Dec) -> bool {
    !(d.is_zero() || d.is_negative())
}

/// Two numbers of the same system, as a pair of raw values.
macro_rules! both {
    ($a:expr, $b:expr, |$x:ident, $y:ident| $s:expr, |$u:ident, $v:ident| $d:expr,
     |$p:ident, $q:ident| $m:expr) => {
        match ($a, $b) {
            (Number::S($x), Number::S($y)) => Number::S($s),
            (Number::D($u), Number::D($v)) => Number::D($d),
            (Number::Dec($p), Number::Dec($q)) => Number::Dec($m),
            _ => panic!("numbers of two systems"),
        }
    };
}

/// `number_add` (`set_number_from_addition`).
impl std::ops::Add for Number {
    type Output = Number;
    fn add(self, b: Number) -> Number {
        both!(self, b, |x, y| x + y, |x, y| x + y, |x, y| dset(|c| {
            dm::add(x, y, c)
        }))
    }
}

/// `number_substract` (`set_number_from_substraction`).
impl std::ops::Sub for Number {
    type Output = Number;
    fn sub(self, b: Number) -> Number {
        both!(self, b, |x, y| x - y, |x, y| x - y, |x, y| dset(|c| {
            dm::sub(x, y, c)
        }))
    }
}

/// `number_negate`.
impl std::ops::Neg for Number {
    type Output = Number;
    fn neg(self) -> Number {
        self.negate()
    }
}

impl Number {
    /// The raw scaled value (an `int` in `mpmath.w`'s routines).
    fn s32(self) -> i32 {
        match self {
            Number::S(v) => v as i32,
            _ => panic!("double or decimal number as scaled"),
        }
    }

    /// The decimal value (a `decNumber` in `mpmathdecimal.w`).
    fn dec(self) -> Dec {
        match self {
            Number::Dec(v) => v,
            _ => panic!("scaled or double number as decimal"),
        }
    }

    /// The decimal comparison of two numbers (`decNumberCompare`).
    fn dcompare(self, b: Number) -> Dec {
        dm::compare_dec(self.dec(), b.dec())
    }

    /// `set_number_from_mul` (raw product, no rescaling).
    pub fn mul_raw(self, b: Number) -> Number {
        both!(self, b, |x, y| x * y, |x, y| x * y, |x, y| dset(|c| {
            dm::mul(x, y, c)
        }))
    }

    /// `set_number_from_div` (raw quotient, no rescaling).
    pub fn div_raw(self, b: Number) -> Number {
        both!(self, b, |x, y| x / y, |x, y| x / y, |x, y| dset(|c| {
            dm::div(x, y, c)
        }))
    }

    /// `number_negate`.
    pub fn negate(self) -> Number {
        match self {
            Number::S(v) => Number::S(-v),
            Number::D(v) => {
                let v = -v;
                Number::D(if v == 0.0 { 0.0 } else { v })
            }
            Number::Dec(v) => Number::Dec(v.copy_negate().check_zero()),
        }
    }

    /// `number_half`.
    pub fn half(self) -> Number {
        match self {
            Number::S(v) => Number::S(v / 2),
            Number::D(v) => Number::D(v / 2.0),
            Number::Dec(v) => Number::Dec(dset(|c| dm::div(v, dint(2), c))),
        }
    }

    /// `number_halfp`.
    pub fn halfp(self) -> Number {
        match self {
            Number::S(v) => Number::S(v >> 1),
            Number::D(v) => Number::D(v / 2.0),
            Number::Dec(v) => Number::Dec(dset(|c| dm::div(v, dint(2), c))),
        }
    }

    /// `number_double`.
    pub fn double(self) -> Number {
        match self {
            Number::S(v) => Number::S(v + v),
            Number::D(v) => Number::D(v * 2.0),
            Number::Dec(v) => Number::Dec(dset(|c| dm::mul(v, dint(2), c))),
        }
    }

    /// `number_abs`.
    pub fn abs(self) -> Number {
        match self {
            Number::S(v) => Number::S((v as i32).wrapping_abs() as i64),
            Number::D(v) => Number::D(v.abs()),
            Number::Dec(v) => Number::Dec(dset(|c| dm::abs(v, c))),
        }
    }

    /// `number_add_scaled`: adds `b` (a scaled integer, also negative).
    pub fn add_scaled(self, b: i32) -> Number {
        match self {
            Number::S(v) => Number::S(v + b as i64),
            Number::D(v) => Number::D(v + b as f64 / 65536.0),
            Number::Dec(v) => Number::Dec(dset(|c| {
                let b = dm::div(dint(b), dint(65536), c);
                dm::add(v, b, c)
            })),
        }
    }

    /// `number_multiply_int`.
    pub fn multiply_int(self, b: i32) -> Number {
        match self {
            Number::S(v) => Number::S(b as i64 * v),
            Number::D(v) => Number::D(v * b as f64),
            Number::Dec(v) => Number::Dec(dset(|c| dm::mul(v, dint(b), c))),
        }
    }

    /// `number_divide_int` (also `number_int_div`).
    pub fn divide_int(self, b: i32) -> Number {
        match self {
            Number::S(v) => Number::S(v / b as i64),
            Number::D(v) => Number::D(v / b as f64),
            Number::Dec(v) => Number::Dec(dset(|c| dm::div(v, dint(b), c))),
        }
    }

    /// `number_modulo`.
    pub fn modulo(self, b: Number) -> Number {
        match (self, b) {
            (Number::S(x), Number::S(y)) => Number::S(x % y),
            (Number::D(x), Number::D(y)) => Number::D((x / y).fract() * y),
            (Number::Dec(x), Number::Dec(y)) => Number::Dec(dset(|c| dm::remainder(x, y, c))),
            _ => panic!("numbers of two systems"),
        }
    }

    /// `floor_scaled` (decimal: `decNumberToIntegralValue`, rounding down).
    pub fn floor(self) -> Number {
        match self {
            Number::S(v) => Number::S(v & -65536),
            Number::D(v) => Number::D(v.floor()),
            Number::Dec(v) => Number::Dec(dm::to_integral_value(v, Rounding::Floor)),
        }
    }

    /// `number_equal`.
    pub fn equal(self, b: Number) -> bool {
        match (self, b) {
            (Number::S(x), Number::S(y)) => x == y,
            (Number::D(x), Number::D(y)) => x == y,
            (Number::Dec(_), Number::Dec(_)) => self.dcompare(b).is_zero(),
            _ => panic!("numbers of two systems"),
        }
    }

    /// `number_less`.
    pub fn less(self, b: Number) -> bool {
        match (self, b) {
            (Number::S(x), Number::S(y)) => x < y,
            (Number::D(x), Number::D(y)) => x < y,
            (Number::Dec(_), Number::Dec(_)) => self.dcompare(b).is_negative(),
            _ => panic!("numbers of two systems"),
        }
    }

    /// `number_greater`.
    pub fn greater(self, b: Number) -> bool {
        match (self, b) {
            (Number::Dec(_), Number::Dec(_)) => dpositive(self.dcompare(b)),
            _ => b.less(self),
        }
    }

    /// `number_lessequal`.
    pub fn lessequal(self, b: Number) -> bool {
        !self.greater(b)
    }

    /// `number_greaterequal`.
    pub fn greaterequal(self, b: Number) -> bool {
        !self.less(b)
    }

    /// `number_nonequalabs`.
    pub fn nonequalabs(self, b: Number) -> bool {
        match (self, b) {
            (Number::S(x), Number::S(y)) => (x as i32).wrapping_abs() != (y as i32).wrapping_abs(),
            (Number::D(x), Number::D(y)) => x.abs() != y.abs(),
            (Number::Dec(x), Number::Dec(y)) => {
                !dm::compare_dec(x.copy_abs(), y.copy_abs()).is_zero()
            }
            _ => panic!("numbers of two systems"),
        }
    }

    /// `number_zero`.
    pub fn is_zero(self) -> bool {
        match self {
            Number::S(v) => v == 0,
            Number::D(v) => v == 0.0,
            Number::Dec(_) => self.equal(Number::Dec(Dec::ZERO)),
        }
    }

    /// `number_nonzero`.
    pub fn nonzero(self) -> bool {
        !self.is_zero()
    }

    /// `number_negative`.
    pub fn negative(self) -> bool {
        match self {
            Number::S(v) => v < 0,
            Number::D(v) => v < 0.0,
            Number::Dec(_) => self.less(Number::Dec(Dec::ZERO)),
        }
    }

    /// `number_nonnegative`.
    pub fn nonnegative(self) -> bool {
        !self.negative()
    }

    /// `number_positive`.
    pub fn positive(self) -> bool {
        match self {
            Number::S(v) => v > 0,
            Number::D(v) => v > 0.0,
            Number::Dec(_) => self.greater(Number::Dec(Dec::ZERO)),
        }
    }

    /// `number_nonpositive`.
    pub fn nonpositive(self) -> bool {
        !self.positive()
    }

    /// `number_odd`.
    pub fn odd(self) -> bool {
        match self {
            Number::S(v) => sc::odd(v as i32 as i64),
            Number::D(v) => sc::odd(round(v * 65536.0) as i32 as i64),
            Number::Dec(_) => self.to_int().wrapping_abs() % 2 == 1,
        }
    }

    /// `number_to_int` (decimal: `decNumberToInt32`, which needs an
    /// exponent of 0, and gives 0 for anything else).
    pub fn to_int(self) -> i32 {
        match self {
            Number::S(v) => v as i32,
            Number::D(v) => v as i32,
            Number::Dec(v) => dset(|c| {
                c.status = 0;
                let r = v.to_i32(c);
                c.status = 0;
                r
            }),
        }
    }

    /// `number_to_scaled`.
    pub fn to_scaled(self) -> i32 {
        match self {
            Number::S(v) => v as i32,
            Number::D(v) => round(v * 65536.0) as i32,
            Number::Dec(v) => {
                let corrected = dset(|c| {
                    let m = dm::mul(dint(65536), v, c);
                    dm::reduce(m, c)
                });
                round(corrected.to_f64()) as i32
            }
        }
    }

    /// `number_to_boolean`.
    pub fn to_boolean(self) -> i32 {
        match self {
            Number::Dec(v) => dset(|c| {
                c.status = 0;
                let r = v.to_u32(c);
                if c.status == dm::status::INVALID_OPERATION {
                    c.status = 0;
                    crate::codes::FALSE_CODE as i32
                } else {
                    r as i32
                }
            }),
            _ => self.to_int(),
        }
    }

    /// `number_to_double`.
    pub fn to_double(self) -> f64 {
        match self {
            Number::S(v) => v as i32 as f64 / 65536.0,
            Number::D(v) => v,
            Number::Dec(v) => v.to_f64(),
        }
    }

    /// `round_unscaled`.
    pub fn round_unscaled(self) -> i32 {
        match self {
            Number::S(v) => sc::round_unscaled(v as i32),
            Number::D(v) => round(v) as i32,
            Number::Dec(v) => round(v.to_f64()) as i32,
        }
    }

    /// `fraction_to_round_scaled`.
    pub fn fraction_to_round_scaled(self) -> Number {
        match self {
            Number::S(v) => Number::S(sc::fraction_to_round_scaled(v as i32) as i64),
            Number::D(v) => Number::D(v / FRACTION_MULTIPLIER),
            Number::Dec(v) => Number::Dec(dset(|c| dm::div(v, dint(4096), c))),
        }
    }

    /// `convert_fraction_to_scaled`.
    pub fn fraction_to_scaled(self) -> Number {
        match self {
            Number::S(v) => Number::S(v / 4096),
            Number::D(v) => Number::D(v / FRACTION_MULTIPLIER),
            Number::Dec(v) => Number::Dec(dset(|c| dm::div(v, dint(4096), c))),
        }
    }

    /// `convert_scaled_to_fraction`.
    pub fn scaled_to_fraction(self) -> Number {
        match self {
            Number::S(v) => Number::S(v * 4096),
            Number::D(v) => Number::D(v * FRACTION_MULTIPLIER),
            Number::Dec(v) => Number::Dec(dset(|c| dm::mul(v, dint(4096), c))),
        }
    }

    /// `convert_angle_to_scaled`.
    pub fn angle_to_scaled(self) -> Number {
        match self {
            Number::S(v) => Number::S(if v >= 0 {
                (v + 8) / 16
            } else {
                -((-v + 8) / 16)
            }),
            Number::D(v) => Number::D(v / ANGLE_MULTIPLIER),
            Number::Dec(v) => Number::Dec(dset(|c| dm::div(v, dint(16), c))),
        }
    }

    /// `convert_scaled_to_angle`.
    pub fn scaled_to_angle(self) -> Number {
        match self {
            Number::S(v) => Number::S(v * 16),
            Number::D(v) => Number::D(v * ANGLE_MULTIPLIER),
            Number::Dec(v) => Number::Dec(dset(|c| dm::mul(v, dint(16), c))),
        }
    }

    /// `number_tostring` / `print_number` (decimal: the trimmed number in
    /// scientific notation, `mp_decnumber_tostring`).
    pub fn to_string_mp(self) -> String {
        match self {
            Number::S(v) => sc::to_string(v as i32),
            Number::D(v) => format_g17(v),
            Number::Dec(v) => v.trim().to_sci_string(),
        }
    }
}

/// C's `%.17g`.
pub fn format_g17(v: f64) -> String {
    format_g(v, 17)
}

/// C's `%.<p>g`.
pub fn format_g(v: f64, p: usize) -> String {
    if v.is_nan() {
        return if v.is_sign_negative() { "-nan" } else { "nan" }.into();
    }
    if v.is_infinite() {
        return if v < 0.0 { "-inf" } else { "inf" }.into();
    }
    if v == 0.0 {
        return if v.is_sign_negative() { "-0" } else { "0" }.into();
    }
    let p = p.max(1);
    if p == 17
        && let Some(s) = format_g17_fixed(v)
    {
        return s;
    }
    format_g_exact(v, p)
}

/// `%.17g` of a value it writes without an exponent (from 10^-4 to
/// 10^17), from the 17 digits computed exactly with integers; None for
/// the others. (Rust's exact formatting of 17 digits often needs its
/// slow big-number path.)
fn format_g17_fixed(v: f64) -> Option<String> {
    let a = v.abs();
    if !(1e-5..1e17).contains(&a) {
        return None;
    }
    // a = m * 2^e.
    let bits = a.to_bits();
    let m = u128::from((bits & ((1 << 52) - 1)) | (1 << 52));
    let e = ((bits >> 52) & 0x7ff) as i32 - 1075;
    // round(a * 10^s), half to even, for 0 <= s <= 21.
    let scaled = |s: i32| -> u128 {
        let t = m * 10u128.pow(s as u32);
        if e >= 0 {
            t << e
        } else {
            let sh = (-e) as u32;
            let q = t >> sh;
            let rem = t & ((1u128 << sh) - 1);
            let half = 1u128 << (sh - 1);
            if rem > half || (rem == half && q & 1 == 1) {
                q + 1
            } else {
                q
            }
        }
    };
    // The decimal exponent x of a rounded to 17 digits: 10^16 <= D < 10^17
    // with D = round(a * 10^(16 - x)).
    let mut x = a.log10().floor() as i32;
    let mut d;
    let mut tries = 0;
    loop {
        let s = 16 - x;
        if !(0..=21).contains(&s) {
            return None;
        }
        d = scaled(s);
        tries += 1;
        if d >= 100_000_000_000_000_000 {
            x += 1;
        } else if d < 10_000_000_000_000_000 {
            x -= 1;
        } else {
            break;
        }
        if tries > 3 {
            return None;
        }
    }
    if !(-4..17).contains(&x) {
        return None;
    }
    let decimals = (16 - x) as u32;
    let unit = 10u128.pow(decimals);
    let mut out = String::with_capacity(24);
    if v < 0.0 {
        out.push('-');
    }
    out.push_str(&(d / unit).to_string());
    let frac = d % unit;
    if decimals > 0 && frac != 0 {
        let digits = format!("{frac:0width$}", width = decimals as usize);
        out.push('.');
        out.push_str(digits.trim_end_matches('0'));
    }
    Some(out)
}

/// C's `%.<p>g`, from Rust's exact formatting.
fn format_g_exact(v: f64, p: usize) -> String {
    // The exponent of the value rounded to p significant digits.
    let e = format!("{:.*e}", p - 1, v);
    let (mantissa, exp) = e.split_once('e').unwrap();
    let x: i32 = exp.parse().unwrap();
    if x < -4 || x >= p as i32 {
        let m = strip_zeros(mantissa);
        let sign = if x < 0 { '-' } else { '+' };
        format!("{m}e{sign}{:02}", x.abs())
    } else {
        let decimals = (p as i32 - 1 - x).max(0) as usize;
        strip_zeros(&format!("{:.*}", decimals, v)).to_string()
    }
}

fn strip_zeros(s: &str) -> &str {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        s
    }
}

/// An error a math routine reports (`mp_error` with `deletions_allowed`).
#[derive(Clone, Debug, PartialEq)]
pub struct MathError {
    /// The message.
    pub msg: String,
    /// The help lines.
    pub help: &'static [&'static str],
}

const NEGATIVE_HELP: &[&str] = &[
    "Since I don't take square roots of negative numbers,",
    "I'm zeroing this one. Proceed, with fingers crossed.",
];

/// A `confusion` in the arithmetic (a division by zero the algorithms
/// rule out): the interpreter stops with "This can't happen", as
/// MetaPost does (`run_guarded` catches the unwinding and reports it).
pub struct Confusion(pub &'static str);

/// A capacity of the instance exceeded where the interpreter is not at
/// hand (the knots of paths): reported as `overflow` by `run_guarded`.
pub struct Overflow(pub &'static str, pub i64);

pub(crate) fn overflow(what: &'static str, n: i64) -> ! {
    std::panic::resume_unwind(Box::new(Overflow(what, n)))
}

pub(crate) fn confusion(what: &'static str) -> ! {
    // Not a panic: no panic hook runs for a confusion of the job.
    std::panic::resume_unwind(Box::new(Confusion(what)))
}

/// The constants of a number system (`math_data`'s numbers, by their
/// names in `mp.w`).
#[derive(Clone, Debug)]
#[allow(missing_docs)]
pub struct Consts {
    pub epsilon_t: Number,
    pub inf_t: Number,
    pub warning_limit_t: Number,
    pub one_third_inf_t: Number,
    pub unity_t: Number,
    pub two_t: Number,
    pub three_t: Number,
    pub half_unit_t: Number,
    pub three_quarter_unit_t: Number,
    pub zero_t: Number,
    pub arc_tol_k: Number,
    pub fraction_one_t: Number,
    pub fraction_half_t: Number,
    pub fraction_three_t: Number,
    pub fraction_four_t: Number,
    pub three_sixty_deg_t: Number,
    pub one_eighty_deg_t: Number,
    pub one_k: Number,
    pub sqrt_8_e_k: Number,
    pub twelve_ln_2_k: Number,
    pub coef_bound_k: Number,
    pub coef_bound_minus_1: Number,
    pub twelvebits_3: Number,
    pub twentysixbits_sqrt2_t: Number,
    pub twentyeightbits_d_t: Number,
    pub twentysevenbits_sqrt2_d_t: Number,
    pub fraction_threshold_t: Number,
    pub half_fraction_threshold_t: Number,
    pub scaled_threshold_t: Number,
    pub half_scaled_threshold_t: Number,
    pub near_zero_angle_t: Number,
    pub p_over_v_threshold_t: Number,
    pub equation_threshold_t: Number,
    pub tfm_warn_threshold_t: Number,
    pub precision_default: Number,
    pub precision_max: Number,
    pub precision_min: Number,
}

impl Consts {
    fn new(mode: Mode) -> Consts {
        match mode {
            Mode::Scaled => {
                let s = |v: i32| Number::S(v as i64);
                Consts {
                    precision_default: s(sc::UNITY * 10),
                    precision_max: s(sc::UNITY * 10),
                    precision_min: s(sc::UNITY * 10),
                    epsilon_t: s(1),
                    inf_t: s(sc::EL_GORDO),
                    warning_limit_t: s(sc::FRACTION_ONE),
                    one_third_inf_t: s(sc::ONE_THIRD_EL_GORDO),
                    unity_t: s(sc::UNITY),
                    two_t: s(sc::TWO),
                    three_t: s(sc::THREE),
                    half_unit_t: s(sc::HALF_UNIT),
                    three_quarter_unit_t: s(sc::THREE_QUARTER_UNIT),
                    zero_t: s(0),
                    arc_tol_k: s(sc::UNITY / 4096),
                    fraction_one_t: s(sc::FRACTION_ONE),
                    fraction_half_t: s(sc::FRACTION_HALF),
                    fraction_three_t: s(sc::FRACTION_THREE),
                    fraction_four_t: s(sc::FRACTION_FOUR),
                    three_sixty_deg_t: s(sc::THREE_SIXTY_DEG),
                    one_eighty_deg_t: s(sc::ONE_EIGHTY_DEG),
                    one_k: s(1024),
                    sqrt_8_e_k: s(112429),
                    twelve_ln_2_k: s(139548960),
                    coef_bound_k: s(sc::COEF_BOUND),
                    coef_bound_minus_1: s(sc::COEF_BOUND - 1),
                    twelvebits_3: s(1365),
                    twentysixbits_sqrt2_t: s(94906266),
                    twentyeightbits_d_t: s(35596755),
                    twentysevenbits_sqrt2_d_t: s(25170707),
                    fraction_threshold_t: s(sc::FRACTION_THRESHOLD),
                    half_fraction_threshold_t: s(sc::HALF_FRACTION_THRESHOLD),
                    scaled_threshold_t: s(sc::SCALED_THRESHOLD),
                    half_scaled_threshold_t: s(sc::HALF_SCALED_THRESHOLD),
                    near_zero_angle_t: s(sc::NEAR_ZERO_ANGLE),
                    p_over_v_threshold_t: s(sc::P_OVER_V_THRESHOLD),
                    equation_threshold_t: s(sc::EQUATION_THRESHOLD),
                    tfm_warn_threshold_t: s(sc::TFM_WARN_THRESHOLD),
                }
            }
            Mode::Double => {
                let d = Number::D;
                let fm = FRACTION_MULTIPLIER;
                let am = ANGLE_MULTIPLIER;
                let unity = 1.0;
                let fraction_threshold = 0.04096;
                let scaled_threshold = 0.000122;
                Consts {
                    precision_default: d(16.0 * 65536.0),
                    precision_max: d(16.0 * 65536.0),
                    precision_min: d(16.0 * 65536.0),
                    epsilon_t: d(2f64.powi(-52)),
                    inf_t: d(D_EL_GORDO),
                    warning_limit_t: d(2f64.powi(52)),
                    one_third_inf_t: d(D_EL_GORDO / 3.0),
                    unity_t: d(unity),
                    two_t: d(2.0),
                    three_t: d(3.0),
                    half_unit_t: d(0.5),
                    three_quarter_unit_t: d(0.75),
                    zero_t: d(0.0),
                    arc_tol_k: d(unity / 4096.0),
                    fraction_one_t: d(fm),
                    fraction_half_t: d(0.5 * fm),
                    fraction_three_t: d(3.0 * fm),
                    fraction_four_t: d(4.0 * fm),
                    three_sixty_deg_t: d(360.0 * am),
                    one_eighty_deg_t: d(180.0 * am),
                    one_k: d(1.0 / 64.0),
                    sqrt_8_e_k: d(1.715_527_769_921_413_6),
                    twelve_ln_2_k: d(8.317_766_166_719_343 * 256.0),
                    coef_bound_k: d((7.0 / 3.0) * fm),
                    coef_bound_minus_1: d((7.0 / 3.0) * fm - 1.0 / 65536.0),
                    twelvebits_3: d(1365.0 / 65536.0),
                    twentysixbits_sqrt2_t: d(94906266.0 / 65536.0),
                    twentyeightbits_d_t: d(35596755.0 / 65536.0),
                    twentysevenbits_sqrt2_d_t: d(25170707.0 / 65536.0),
                    fraction_threshold_t: d(fraction_threshold),
                    half_fraction_threshold_t: d(fraction_threshold / 2.0),
                    scaled_threshold_t: d(scaled_threshold),
                    half_scaled_threshold_t: d(scaled_threshold / 2.0),
                    near_zero_angle_t: d(0.0256 * am),
                    p_over_v_threshold_t: d(0x80000 as f64),
                    equation_threshold_t: d(0.001),
                    tfm_warn_threshold_t: d(0.0625),
                }
            }
            Mode::Decimal => {
                // mp_initialize_decimal_math, in the context `set` at 34
                // digits.
                let x = Number::Dec;
                let i = |v: i32| x(dint(v));
                let fd = |v: f64| x(dset(|c| Dec::from_f64(v, c)));
                let el_gordo = dset(|c| Dec::from_str("1E1000000", c));
                let fm = 4096;
                let coef_bound = (7.0 / 3.0) * fm as f64;
                let fraction_threshold = 0.04096;
                let scaled_threshold = 0.000122;
                Consts {
                    precision_default: i(34),
                    precision_max: i(1000),
                    precision_min: i(2),
                    epsilon_t: fd(2f64.powi(-173)),
                    inf_t: x(el_gordo),
                    warning_limit_t: x(el_gordo),
                    one_third_inf_t: x(dset(|c| dm::div(el_gordo, dint(3), c))),
                    unity_t: i(1),
                    two_t: i(2),
                    three_t: i(3),
                    half_unit_t: x(dset(|c| Dec::from_str("0.5", c))),
                    three_quarter_unit_t: x(dset(|c| Dec::from_str("0.75", c))),
                    zero_t: x(Dec::ZERO),
                    arc_tol_k: x(dset(|c| dm::div(dint(1), dint(4096), c))),
                    fraction_one_t: i(fm),
                    fraction_half_t: i(fm / 2),
                    fraction_three_t: i(3 * fm),
                    fraction_four_t: i(4 * fm),
                    three_sixty_deg_t: i(360 * 16),
                    one_eighty_deg_t: i(180 * 16),
                    one_k: fd(1.0 / 64.0),
                    sqrt_8_e_k: fd(112428.82793 / 65536.0),
                    twelve_ln_2_k: fd(139548959.6165 / 65536.0),
                    coef_bound_k: fd(coef_bound),
                    coef_bound_minus_1: fd(coef_bound - 1.0 / 65536.0),
                    twelvebits_3: fd(1365.0 / 65536.0),
                    twentysixbits_sqrt2_t: fd(94906265.62 / 65536.0),
                    twentyeightbits_d_t: fd(35596754.69 / 65536.0),
                    twentysevenbits_sqrt2_d_t: fd(25170706.63 / 65536.0),
                    fraction_threshold_t: fd(fraction_threshold),
                    half_fraction_threshold_t: fd(fraction_threshold / 2.0),
                    scaled_threshold_t: fd(scaled_threshold),
                    half_scaled_threshold_t: fd(scaled_threshold / 2.0),
                    near_zero_angle_t: fd(0.0256 * 16.0),
                    p_over_v_threshold_t: fd(0x80000 as f64),
                    equation_threshold_t: fd(0.001),
                    tfm_warn_threshold_t: fd(0.0625),
                }
            }
        }
    }
}

/// Knuth's `rng.c` (TAOCP 3.6), the uniform generator of the double
/// system. Its state is the process's in MetaPost (static variables):
/// [`Math`] keeps its own, seeded the same way.
#[derive(Clone, Debug)]
struct KnuthRng {
    ran_x: [i64; 100],
    buf: Vec<i64>,
    ptr: Option<usize>,
}

const KK: usize = 100;
const LL: usize = 37;
const MM: i64 = 1 << 30;
const QUALITY: usize = 1009;
const TT: i32 = 70;

fn mod_diff(x: i64, y: i64) -> i64 {
    (x - y) & (MM - 1)
}

impl KnuthRng {
    fn new() -> KnuthRng {
        KnuthRng {
            ran_x: [0; KK],
            buf: vec![0; QUALITY],
            ptr: None,
        }
    }

    fn ran_array(&mut self, aa: &mut [i64], n: usize) {
        let mut j = 0;
        while j < KK {
            aa[j] = self.ran_x[j];
            j += 1;
        }
        while j < n {
            aa[j] = mod_diff(aa[j - KK], aa[j - LL]);
            j += 1;
        }
        let mut i = 0;
        while i < LL {
            self.ran_x[i] = mod_diff(aa[j - KK], aa[j - LL]);
            i += 1;
            j += 1;
        }
        while i < KK {
            self.ran_x[i] = mod_diff(aa[j - KK], self.ran_x[i - LL]);
            i += 1;
            j += 1;
        }
    }

    fn start(&mut self, seed: i64) {
        let mut x = [0i64; KK + KK - 1];
        let mut ss = (seed + 2) & (MM - 2);
        for xj in x.iter_mut().take(KK) {
            *xj = ss;
            ss <<= 1;
            if ss >= MM {
                ss -= MM - 2;
            }
        }
        x[1] += 1;
        ss = seed & (MM - 1);
        let mut t = TT - 1;
        while t != 0 {
            for j in (1..KK).rev() {
                x[j + j] = x[j];
                x[j + j - 1] = 0;
            }
            for j in (KK..=KK + KK - 2).rev() {
                x[j - (KK - LL)] = mod_diff(x[j - (KK - LL)], x[j]);
                x[j - KK] = mod_diff(x[j - KK], x[j]);
            }
            if ss & 1 != 0 {
                for j in (1..=KK).rev() {
                    x[j] = x[j - 1];
                }
                x[0] = x[KK];
                x[LL] = mod_diff(x[LL], x[KK]);
            }
            if ss != 0 {
                ss >>= 1;
            } else {
                t -= 1;
            }
        }
        self.ran_x[KK - LL..].copy_from_slice(&x[..LL]);
        self.ran_x[..KK - LL].copy_from_slice(&x[LL..KK]);
        for _ in 0..10 {
            self.ran_array(&mut x, KK + KK - 1);
        }
        // `ran_arr_ptr = &ran_arr_started`: the next call cycles.
        self.ptr = None;
    }

    fn next(&mut self) -> i64 {
        if let Some(p) = self.ptr
            && self.buf[p] >= 0
        {
            self.ptr = Some(p + 1);
            return self.buf[p];
        }
        let mut buf = std::mem::take(&mut self.buf);
        self.ran_array(&mut buf, QUALITY);
        buf[KK] = -1;
        self.buf = buf;
        self.ptr = Some(1);
        self.buf[0]
    }
}

/// The arithmetic of an instance: its number system, constants, and the
/// state of its random number generators.
#[derive(Clone, Debug)]
pub struct Math {
    /// The number system.
    pub mode: Mode,
    /// Its constants.
    pub c: Consts,
    /// Set when a computation overflowed (`arith_error`).
    pub arith_error: bool,
    /// Whether the double system's `pyth_add` and `pyth_sub` compute
    /// `a*a+b*b` with a fused multiply-add, as MetaPost binaries built for
    /// x86-64-v3 do (Ubuntu's); TeX Live's own binaries do not, and neither
    /// does retex by default.
    pub fused: bool,
    randoms: [Number; 55],
    j_random: usize,
    knuth: KnuthRng,
    knuth_started: bool,
    /// The decimal system's `PI_decNumber`.
    pi: Dec,
    /// The decimal system's cache of factorials (`factorials`; static in
    /// mpmathdecimal.w, so shared by the instances of a process there).
    factorials: Vec<Dec>,
}

/// mpmathdecimal.w's `PI_STRING`.
const PI_STRING: &str =
    "3.1415926535897932384626433832795028841971693993751058209749445923078164062862";
/// mpmathdecimal.w's `PRECALC_FACTORIALS_CACHESIZE`.
const FACTORIALS_CACHESIZE: usize = 50;

impl Math {
    /// The arithmetic of a number system.
    pub fn new(mode: Mode) -> Math {
        if mode == Mode::Decimal {
            dm::reset_contexts(34);
        }
        let c = Consts::new(mode);
        let pi = if mode == Mode::Decimal {
            dset(|c| Dec::from_str(PI_STRING, c))
        } else {
            Dec::ZERO
        };
        Math {
            mode,
            randoms: [c.zero_t; 55],
            c,
            arith_error: false,
            fused: false,
            j_random: 0,
            knuth: KnuthRng::new(),
            knuth_started: false,
            pi,
            factorials: vec![dint(1)],
        }
    }

    /// `set_precision`, after an assignment to `numberprecision` in
    /// `[precision_min, precision_max]`: the decimal system's precision
    /// becomes `v` digits (`mp_decimal_set_precision`). retex's decimal
    /// numbers have at most [`dm::MAX_DIGITS`] digits: a larger `v` gives
    /// `Err` with the precision used instead, for the interpreter to store
    /// and report. MetaPost takes `decNumberToInt32` of `v`, which is 0 for
    /// a value like `12.0` (and then crashes); retex rounds it.
    pub fn set_precision(&mut self, v: Number) -> Result<(), Number> {
        if self.mode != Mode::Decimal {
            return Ok(());
        }
        let d = v.dec();
        let mut digits = dset(|c| {
            let saved = c.status;
            let r = d.to_i32(c);
            c.status = saved;
            r
        });
        if digits == 0 {
            digits = v.round_unscaled();
        }
        if digits > dm::MAX_DIGITS {
            dm::set_digits(dm::MAX_DIGITS);
            return Err(Number::Dec(dint(dm::MAX_DIGITS)));
        }
        dm::set_digits(digits.max(2));
        Ok(())
    }

    /// `decNumber_check`, then `mp_check_decNumber`: a result that is not a
    /// number becomes zero or `EL_GORDO`, a negative zero zero, and
    /// `arith_error` tells whether the context had an error since the last
    /// check (the context's flags are then cleared).
    fn dcheck(&mut self, d: Dec, which: Ctx) -> Dec {
        let (d, test) = self.decnumber_check(d, which);
        self.arith_error = test;
        d
    }

    /// `decNumber_check`: the number made one MetaPost likes, and whether
    /// the context had an error (its flags are then cleared).
    pub fn decnumber_check(&self, d: Dec, which: Ctx) -> (Dec, bool) {
        let el_gordo = self.c.inf_t.dec();
        dm::with_ctx(which, |c| {
            let mut test = false;
            let mut d = d;
            let st = dm::status::OVERFLOW | dm::status::UNDERFLOW;
            if c.status & st != 0 {
                test = true;
                c.status &= !st;
            }
            if c.status & dm::status::ERRORS != 0 {
                test = true;
                d = Dec::ZERO;
            }
            c.status = 0;
            if d.is_special() {
                test = true;
                d = if !d.is_infinite() {
                    Dec::ZERO
                } else if d.is_negative() {
                    el_gordo.copy_negate()
                } else {
                    el_gordo
                };
            }
            (d.check_zero(), test)
        })
    }

    /// `new_number`: zero.
    pub fn zero(&self) -> Number {
        self.c.zero_t
    }

    /// `set_number_from_scaled`.
    pub fn from_scaled(&self, v: i32) -> Number {
        match self.mode {
            Mode::Scaled => Number::S(v as i64),
            Mode::Double => Number::D(v as f64 / 65536.0),
            Mode::Decimal => Number::Dec(dset(|c| dm::div(dint(v), dint(65536), c))),
        }
    }

    /// `set_number_from_int` (and `_boolean`).
    pub fn from_int(&self, v: i32) -> Number {
        match self.mode {
            Mode::Scaled => Number::S(v as i64),
            Mode::Double => Number::D(v as f64),
            Mode::Decimal => Number::Dec(dint(v)),
        }
    }

    /// `set_number_from_double`.
    pub fn from_double(&self, v: f64) -> Number {
        match self.mode {
            Mode::Scaled => Number::S((v * 65536.0) as i32 as i64),
            Mode::Double => Number::D(v),
            Mode::Decimal => Number::Dec(dset(|c| Dec::from_f64(v, c))),
        }
    }

    /// `set_number_from_int_mul`.
    pub fn from_int_mul(&self, b: Number, c: i32) -> Number {
        b.multiply_int(c)
    }

    /// `make_fraction` (decimal: `mp_decimal_make_fraction`).
    pub fn make_fraction(&mut self, p: Number, q: Number) -> Number {
        match (p, q) {
            (Number::S(_), Number::S(_)) => {
                let q = q.s32();
                if q == 0 {
                    confusion("/");
                }
                Number::S(sc::make_fraction(p.s32(), q, &mut self.arith_error) as i64)
            }
            (Number::D(p), Number::D(q)) => Number::D(p / q * FRACTION_MULTIPLIER),
            (Number::Dec(p), Number::Dec(q)) => {
                let r = dset(|c| dm::div(p, q, c));
                let r = self.dcheck(r, Ctx::Set);
                Number::Dec(dset(|c| dm::mul(r, dint(4096), c)))
            }
            _ => panic!("numbers of two systems"),
        }
    }

    /// `take_fraction` (decimal: `mp_decimal_take_fraction`).
    pub fn take_fraction(&mut self, p: Number, q: Number) -> Number {
        match (p, q) {
            (Number::S(_), Number::S(_)) => {
                Number::S(sc::take_fraction(p.s32(), q.s32(), &mut self.arith_error) as i64)
            }
            (Number::D(p), Number::D(q)) => Number::D(p * q / FRACTION_MULTIPLIER),
            (Number::Dec(p), Number::Dec(q)) => Number::Dec(d_take_fraction(p, q)),
            _ => panic!("numbers of two systems"),
        }
    }

    /// `make_scaled`.
    pub fn make_scaled(&mut self, p: Number, q: Number) -> Number {
        match (p, q) {
            (Number::S(_), Number::S(_)) => {
                let q = q.s32();
                if q == 0 {
                    confusion("/");
                }
                Number::S(sc::make_scaled(p.s32(), q, &mut self.arith_error) as i64)
            }
            (Number::D(p), Number::D(q)) => Number::D(p / q),
            (Number::Dec(p), Number::Dec(q)) => {
                let r = dset(|c| dm::div(p, q, c));
                Number::Dec(self.dcheck(r, Ctx::Set))
            }
            _ => panic!("numbers of two systems"),
        }
    }

    /// `take_scaled`.
    pub fn take_scaled(&mut self, p: Number, q: Number) -> Number {
        match (p, q) {
            (Number::S(_), Number::S(_)) => {
                Number::S(sc::take_scaled(p.s32(), q.s32(), &mut self.arith_error) as i64)
            }
            (Number::D(p), Number::D(q)) => Number::D(p * q),
            (Number::Dec(p), Number::Dec(q)) => Number::Dec(dset(|c| dm::mul(p, q, c))),
            _ => panic!("numbers of two systems"),
        }
    }

    /// `set_number_from_of_the_way`: `b - t(b-c)`, `t` a fraction.
    pub fn of_the_way(&mut self, t: Number, b: Number, c: Number) -> Number {
        match (t, b, c) {
            (Number::S(t), Number::S(b), Number::S(c)) => Number::S(
                b - sc::take_fraction((b - c) as i32, t as i32, &mut self.arith_error) as i64,
            ),
            (Number::D(t), Number::D(b), Number::D(c)) => {
                Number::D(b - (b - c) * t / FRACTION_MULTIPLIER)
            }
            (Number::Dec(t), Number::Dec(b), Number::Dec(c)) => {
                let d = dset(|ctx| dm::sub(b, c, ctx));
                let r1 = d_take_fraction(d, t);
                let a = dset(|ctx| dm::sub(b, r1, ctx));
                Number::Dec(self.dcheck(a, Ctx::Set))
            }
            _ => panic!("numbers of two systems"),
        }
    }

    /// `slow_add`.
    pub fn slow_add(&mut self, x: Number, y: Number) -> Number {
        match (x, y) {
            (Number::S(_), Number::S(_)) => {
                Number::S(sc::slow_add(x.s32(), y.s32(), &mut self.arith_error) as i64)
            }
            (Number::D(x), Number::D(y)) => {
                if x >= 0.0 {
                    if y <= D_EL_GORDO - x {
                        Number::D(x + y)
                    } else {
                        self.arith_error = true;
                        Number::D(D_EL_GORDO)
                    }
                } else if -y <= D_EL_GORDO + x {
                    Number::D(x + y)
                } else {
                    self.arith_error = true;
                    Number::D(-D_EL_GORDO)
                }
            }
            (Number::Dec(_), Number::Dec(_)) => x + y,
            _ => panic!("numbers of two systems"),
        }
    }

    /// `velocity`.
    pub fn velocity(
        &mut self,
        st: Number,
        ct: Number,
        sf: Number,
        cf: Number,
        t: Number,
    ) -> Number {
        match (st, ct, sf, cf, t) {
            (Number::S(_), Number::S(_), Number::S(_), Number::S(_), Number::S(_)) => {
                Number::S(sc::velocity(
                    st.s32(),
                    ct.s32(),
                    sf.s32(),
                    cf.s32(),
                    t.s32(),
                    &mut self.arith_error,
                ) as i64)
            }
            (Number::D(st), Number::D(ct), Number::D(sf), Number::D(cf), Number::D(t)) => {
                let fm = FRACTION_MULTIPLIER;
                let tf = |p: f64, q: f64| p * q / fm;
                let acc = tf(st - sf / 16.0, sf - st / 16.0);
                let acc = tf(acc, ct - cf);
                let mut num = 2.0 * fm + tf(acc, 2f64.sqrt() * fm);
                let denom = 3.0 * fm
                    + tf(ct, 3.0 * (0.5 * fm) * (5f64.sqrt() - 1.0))
                    + tf(cf, 3.0 * (0.5 * fm) * (3.0 - 5f64.sqrt()));
                if t != 1.0 {
                    num /= t;
                }
                if num / 4.0 >= denom {
                    Number::D(4.0 * fm)
                } else {
                    Number::D(num / denom * fm)
                }
            }
            (
                Number::Dec(st),
                Number::Dec(ct),
                Number::Dec(sf),
                Number::Dec(cf),
                Number::Dec(t),
            ) => Number::Dec(self.d_velocity(st, ct, sf, cf, t)),
            _ => panic!("numbers of two systems"),
        }
    }

    /// `mp_decimal_velocity`.
    fn d_velocity(&mut self, st: Dec, ct: Dec, sf: Dec, cf: Dec, t: Dec) -> Dec {
        let fm = 4096;
        let (i16, fone, fhalf, ftwo) = (dint(16), dint(fm), dint(fm / 2), dint(2 * fm));
        let three = dint(3);
        let (num, denom) = dset(|c| {
            let sqrtfive = dm::sqrt(dint(5), c);
            let arg1 = dm::div(sf, i16, c);
            let arg1 = dm::sub(st, arg1, c);
            let arg2 = dm::div(st, i16, c);
            let arg2 = dm::sub(sf, arg2, c);
            let acc = d_take_fraction_in(arg1, arg2, c);
            let arg2 = dm::sub(ct, cf, c);
            let acc = d_take_fraction_in(acc, arg2, c);
            let arg1 = dm::sqrt(dint(2), c);
            let arg1 = dm::mul(arg1, fone, c);
            let r1 = d_take_fraction_in(acc, arg1, c);
            let mut num = dm::add(ftwo, r1, c);
            let arg1 = dm::sub(sqrtfive, dint(1), c);
            let arg1 = dm::mul(arg1, fhalf, c);
            let arg1 = dm::mul(arg1, three, c);
            let arg2 = dm::sub(three, sqrtfive, c);
            let arg2 = dm::mul(arg2, fhalf, c);
            let arg2 = dm::mul(arg2, three, c);
            let r1 = d_take_fraction_in(ct, arg1, c);
            let r2 = d_take_fraction_in(cf, arg2, c);
            let denom = dm::add(dint(3 * fm), r1, c);
            let denom = dm::add(denom, r2, c);
            if !dm::compare_dec(t, dint(1)).is_zero() {
                num = dm::div(num, t, c);
            }
            (num, denom)
        });
        let r2 = dset(|c| dm::div(num, dint(4), c));
        let ret = if dm::compare_dec(denom, r2).is_negative() {
            dint(4 * fm)
        } else {
            self.make_fraction(Number::Dec(num), Number::Dec(denom))
                .dec()
        };
        self.dcheck(ret, Ctx::Set)
    }

    /// `ab_vs_cd`: the sign of `ab-cd`, as a number.
    pub fn ab_vs_cd(&mut self, a: Number, b: Number, c: Number, d: Number) -> Number {
        match (a, b, c, d) {
            (Number::S(_), Number::S(_), Number::S(_), Number::S(_)) => {
                Number::S(sc::ab_vs_cd(a.s32(), b.s32(), c.s32(), d.s32()) as i64)
            }
            (Number::D(a), Number::D(b), Number::D(c), Number::D(d)) => {
                let (ab, cd) = (a * b, c * d);
                Number::D(if ab > cd {
                    1.0
                } else if ab < cd {
                    -1.0
                } else {
                    0.0
                })
            }
            (Number::Dec(a), Number::Dec(b), Number::Dec(c), Number::Dec(d)) => {
                let (ab, cd) = dset(|ctx| (dm::mul(a, b, ctx), dm::mul(c, d, ctx)));
                let r = dm::compare_dec(ab, cd);
                Number::Dec(self.dcheck(r, Ctx::Set))
            }
            _ => panic!("numbers of two systems"),
        }
    }

    /// `crossing_point`.
    pub fn crossing_point(&mut self, a: Number, b: Number, c: Number) -> Number {
        match (a, b, c) {
            (Number::S(_), Number::S(_), Number::S(_)) => {
                Number::S(sc::crossing_point(a.s32(), b.s32(), c.s32()) as i64)
            }
            (Number::D(a), Number::D(b), Number::D(c)) => Number::D(d_crossing_point(a, b, c)),
            (Number::Dec(a), Number::Dec(b), Number::Dec(c)) => {
                let r = dec_crossing_point(a, b, c);
                Number::Dec(self.dcheck(r, Ctx::Set))
            }
            _ => panic!("numbers of two systems"),
        }
    }

    /// `square_rt`.
    pub fn sqrt(&mut self, x: Number) -> Result<Number, (Number, MathError)> {
        // The decimal system tests the sign, so -0 is negative there.
        let (nonpositive, negative) = match x {
            Number::Dec(v) => (!dpositive(v), v.is_negative()),
            _ => (x.nonpositive(), x.negative()),
        };
        if nonpositive {
            if negative {
                let msg = format!("Square root of {} has been replaced by 0", x.to_string_mp());
                return Err((
                    self.zero(),
                    MathError {
                        msg,
                        help: NEGATIVE_HELP,
                    },
                ));
            }
            return Ok(self.zero());
        }
        Ok(match x {
            Number::S(v) => Number::S(sc::square_rt(v as i32) as i64),
            Number::D(v) => Number::D(v.sqrt()),
            Number::Dec(v) => {
                let r = dset(|c| dm::sqrt(v, c));
                Number::Dec(self.dcheck(r, Ctx::Set))
            }
        })
    }

    /// `pyth_add`.
    pub fn pyth_add(&mut self, a: Number, b: Number) -> Number {
        match (a, b) {
            (Number::S(_), Number::S(_)) => {
                Number::S(sc::pyth_add(a.s32(), b.s32(), &mut self.arith_error) as i64)
            }
            (Number::D(a), Number::D(b)) => {
                let (a, b) = (a.abs(), b.abs());
                let r = if self.fused {
                    a.mul_add(a, b * b)
                } else {
                    a * a + b * b
                }
                .sqrt();
                if r.is_infinite() {
                    self.arith_error = true;
                    Number::D(D_EL_GORDO)
                } else {
                    Number::D(r)
                }
            }
            (Number::Dec(a), Number::Dec(b)) => {
                let (a, b) = (a.copy_abs(), b.copy_abs());
                let r = dset(|c| {
                    let asq = dm::mul(a, a, c);
                    let bsq = dm::mul(b, b, c);
                    let s = dm::add(asq, bsq, c);
                    dm::sqrt(s, c)
                });
                Number::Dec(self.dcheck(r, Ctx::Set))
            }
            _ => panic!("numbers of two systems"),
        }
    }

    /// `pyth_sub`.
    pub fn pyth_sub(&mut self, a: Number, b: Number) -> Result<Number, (Number, MathError)> {
        let (aa, bb) = match (a, b) {
            (Number::Dec(a), Number::Dec(b)) => {
                (Number::Dec(a.copy_abs()), Number::Dec(b.copy_abs()))
            }
            _ => (a.abs(), b.abs()),
        };
        if aa.lessequal(bb) {
            let err = if aa.less(bb) {
                let msg = format!(
                    "Pythagorean subtraction {}+-+{} has been replaced by 0",
                    match aa {
                        Number::S(_) => aa.to_string_mp(),
                        _ => a.to_string_mp(),
                    },
                    match bb {
                        Number::S(_) => bb.to_string_mp(),
                        _ => b.to_string_mp(),
                    }
                );
                Some(MathError {
                    msg,
                    help: NEGATIVE_HELP,
                })
            } else {
                None
            };
            if self.mode == Mode::Decimal {
                self.dcheck(Dec::ZERO, Ctx::Set);
            }
            return match err {
                Some(e) => Err((self.zero(), e)),
                None => Ok(self.zero()),
            };
        }
        Ok(match (aa, bb) {
            (Number::S(a), Number::S(b)) => {
                Number::S(sc::pyth_sub(a as i32, b as i32, &mut self.arith_error) as i64)
            }
            (Number::D(a), Number::D(b)) => Number::D(
                if self.fused {
                    a.mul_add(a, -(b * b))
                } else {
                    a * a - b * b
                }
                .sqrt(),
            ),
            (Number::Dec(a), Number::Dec(b)) => {
                let r = dset(|c| {
                    let asq = dm::mul(a, a, c);
                    let bsq = dm::mul(b, b, c);
                    let d = dm::sub(asq, bsq, c);
                    dm::sqrt(d, c)
                });
                Number::Dec(self.dcheck(r, Ctx::Set))
            }
            _ => panic!("numbers of two systems"),
        })
    }

    /// `m_log`.
    pub fn m_log(&mut self, x: Number) -> Result<Number, (Number, MathError)> {
        if x.nonpositive() {
            let msg = format!("Logarithm of {} has been replaced by 0", x.to_string_mp());
            if self.mode == Mode::Decimal {
                self.dcheck(Dec::ZERO, Ctx::Set);
            }
            return Err((
                self.zero(),
                MathError {
                    msg,
                    help: &[
                        "Since I don't take logs of non-positive numbers,",
                        "I'm zeroing this one. Proceed, with fingers crossed.",
                    ],
                },
            ));
        }
        Ok(match x {
            Number::S(v) => Number::S(sc::m_log(v as i32) as i64),
            Number::D(v) => Number::D(v.ln() * 256.0),
            Number::Dec(v) => {
                let r = dm::with_ctx(Ctx::Limited, |c| dm::ln(v, c));
                let r = self.dcheck(r, Ctx::Limited);
                let r = dset(|c| dm::mul(r, dint(256), c));
                Number::Dec(self.dcheck(r, Ctx::Set))
            }
        })
    }

    /// `m_exp`.
    pub fn m_exp(&mut self, x: Number) -> Number {
        match x {
            Number::S(v) => Number::S(sc::m_exp(v as i32, &mut self.arith_error) as i64),
            Number::D(v) => {
                let r = (v / 256.0).exp();
                if r.is_infinite() && v > 0.0 {
                    self.arith_error = true;
                    Number::D(D_EL_GORDO)
                } else {
                    Number::D(r)
                }
            }
            Number::Dec(v) => {
                let temp = dset(|c| dm::div(v, dint(256), c));
                let (mut r, clamped) = dm::with_ctx(Ctx::Limited, |c| {
                    c.status = 0;
                    let r = dm::exp(temp, c);
                    (r, c.status & dm::status::CLAMPED != 0)
                });
                if clamped {
                    if dpositive(v) {
                        self.arith_error = true;
                        r = self.c.inf_t.dec();
                    } else {
                        r = Dec::ZERO;
                    }
                }
                let r = self.dcheck(r, Ctx::Limited);
                dm::with_ctx(Ctx::Limited, |c| c.status = 0);
                Number::Dec(r)
            }
        }
    }

    /// `n_arg`: the angle of `(x,y)`.
    pub fn n_arg(&mut self, x: Number, y: Number) -> Result<Number, (Number, MathError)> {
        if x.is_zero() && y.is_zero() {
            if self.mode == Mode::Decimal {
                self.dcheck(Dec::ZERO, Ctx::Set);
            }
            return Err((
                self.zero(),
                MathError {
                    msg: "angle(0,0) is taken as zero".into(),
                    help: &[
                        "The `angle' between two identical points is undefined.",
                        "I'm zeroing this one. Proceed, with fingers crossed.",
                    ],
                },
            ));
        }
        Ok(match (x, y) {
            (Number::S(_), Number::S(_)) => Number::S(sc::n_arg(x.s32(), y.s32()) as i64),
            (Number::D(x), Number::D(y)) => {
                let x = if x == 0.0 { 0.0 } else { x };
                let y = if y == 0.0 { 0.0 } else { y };
                let r = y.atan2(x) * (180.0 / std::f64::consts::PI) * ANGLE_MULTIPLIER;
                Number::D(if r == 0.0 { 0.0 } else { r })
            }
            (Number::Dec(x), Number::Dec(y)) => {
                let pi = self.pi;
                let r = dset(|c| {
                    let oneeighty_angle = dm::div(dint(180 * 16), pi, c);
                    let atan2val = dec_atan2(y.check_zero(), x.check_zero(), pi, c);
                    dm::mul(atan2val, oneeighty_angle, c).check_zero()
                });
                Number::Dec(self.dcheck(r, Ctx::Set))
            }
            _ => panic!("numbers of two systems"),
        })
    }

    /// `n_sin_cos`: the cosine and the sine (fractions) of an angle.
    pub fn sin_cos(&mut self, z: Number) -> (Number, Number) {
        match z {
            Number::S(v) => {
                let (c, s) = sc::n_sin_cos(v as i32, &mut self.arith_error);
                (Number::S(c as i64), Number::S(s as i64))
            }
            Number::D(v) => {
                let fm = FRACTION_MULTIPLIER;
                let rad = v / ANGLE_MULTIPLIER;
                if rad == 90.0 || rad == -270.0 {
                    (Number::D(0.0), Number::D(fm))
                } else if rad == -90.0 || rad == 270.0 {
                    (Number::D(0.0), Number::D(-fm))
                } else if rad == 180.0 || rad == -180.0 {
                    (Number::D(-fm), Number::D(0.0))
                } else {
                    let rad = rad * std::f64::consts::PI / 180.0;
                    (Number::D(rad.cos() * fm), Number::D(rad.sin() * fm))
                }
            }
            Number::Dec(v) => {
                let (c, s) = self.d_sin_cos(v);
                (Number::Dec(c), Number::Dec(s))
            }
        }
    }

    /// `mp_decimal_sin_cos`.
    fn d_sin_cos(&mut self, z: Dec) -> (Dec, Dec) {
        let fm = dint(4096);
        let tmp = z.to_f64() / 16.0;
        let (n_cos, n_sin) = if tmp == 90.0 || tmp == -270.0 {
            (Dec::ZERO, fm)
        } else if tmp == -90.0 || tmp == 270.0 {
            (Dec::ZERO, fm.copy_negate())
        } else if tmp == 180.0 || tmp == -180.0 {
            (fm.copy_negate(), Dec::ZERO)
        } else {
            let pi = self.pi;
            let rad = dset(|c| {
                let r = dm::mul(z, pi, c);
                dm::div(r, dint(180 * 16), c)
            });
            let (s, c) = self.sinecosine(rad);
            dset(|ctx| (dm::mul(c, fm, ctx), dm::mul(s, fm, ctx)))
        };
        let n_cos = self.dcheck(n_cos, Ctx::Set);
        let n_sin = self.dcheck(n_sin, Ctx::Set);
        (n_cos, n_sin)
    }

    /// mpmathdecimal.w's `sinecosine`: the sine and the cosine of an angle
    /// in radians, by their Taylor series (with its factorial cache).
    fn sinecosine(&mut self, theangle: Dec) -> (Dec, Dec) {
        let mut c = Dec::ZERO; // the sine
        let mut s = Dec::ZERO; // the cosine
        let digits = dset(|ctx| ctx.digits);
        let prec = (digits / 2).max(34);
        let minusone = dint(-1);
        let limited = |f: &mut dyn FnMut(&mut dm::Context) -> Dec| dm::with_ctx(Ctx::Limited, f);
        for n in 0..prec {
            let p = limited(&mut |ctx| dm::power_int(minusone, n as u32, ctx));
            let mut pxa = if n == 0 {
                dint(1)
            } else {
                limited(&mut |ctx| dm::power_int(theangle, 2 * n as u32, ctx))
            };
            let last = self.factorials.len() - 1;
            let mut fac;
            if ((2 * n) as usize) < last {
                fac = self.factorials[(2 * n) as usize];
            } else {
                fac = self.factorials[last];
                for i in last + 1..=(2 * n) as usize {
                    fac = dset(|ctx| dm::mul(fac, dint(i as i32), ctx));
                    if i < FACTORIALS_CACHESIZE {
                        self.factorials.push(fac);
                    }
                }
            }
            dset(|ctx| {
                pxa = dm::div(pxa, fac, ctx);
                pxa = dm::mul(pxa, p, ctx);
                s = dm::add(s, pxa, ctx);
                fac = dm::mul(fac, dint(2 * n + 1), ctx);
            });
            let pxa = limited(&mut |ctx| dm::power_int(theangle, 2 * n as u32 + 1, ctx));
            dset(|ctx| {
                let pxa = dm::div(pxa, fac, ctx);
                let pxa = dm::mul(pxa, p, ctx);
                c = dm::add(c, pxa, ctx);
            });
        }
        (c, s)
    }

    /// `init_randoms`.
    pub fn init_randoms(&mut self, seed: i32) {
        let fraction_one = match self.mode {
            Mode::Scaled => sc::FRACTION_ONE,
            // `fraction_multiplier` in mpmathdouble.w and mpmathdecimal.w
            Mode::Double | Mode::Decimal => 4096,
        };
        let mut j = seed.wrapping_abs();
        while j >= fraction_one {
            j /= 2;
        }
        let mut k = 1;
        for i in 0..=54 {
            let jj = k;
            k = j - k;
            j = jj;
            if k < 0 {
                k += fraction_one;
            }
            self.randoms[(i * 21) % 55] = self.from_int(j);
        }
        self.new_randoms();
        self.new_randoms();
        self.new_randoms();
        if self.mode != Mode::Scaled {
            self.knuth.start(seed as u32 as i64);
            self.knuth_started = true;
        }
    }

    /// `new_randoms`.
    fn new_randoms(&mut self) {
        let one = self.c.fraction_one_t;
        for k in 0..=23 {
            let mut x = self.randoms[k] - self.randoms[k + 31];
            if x.negative() {
                x = x + one;
            }
            self.randoms[k] = x;
        }
        for k in 24..=54 {
            let mut x = self.randoms[k] - self.randoms[k - 24];
            if x.negative() {
                x = x + one;
            }
            self.randoms[k] = x;
        }
        self.j_random = 54;
    }

    fn next_random(&mut self) -> Number {
        if self.j_random == 0 {
            self.new_randoms();
        } else {
            self.j_random -= 1;
        }
        self.randoms[self.j_random]
    }

    /// `m_unif_rand`: uniform in `[0,x)`.
    pub fn unif_rand(&mut self, x: Number) -> Number {
        let abs_x = x.abs();
        let y = match self.mode {
            Mode::Scaled => {
                let u = self.next_random();
                self.take_fraction(abs_x, u)
            }
            Mode::Double | Mode::Decimal => {
                if !self.knuth_started {
                    self.knuth.start(314159);
                    self.knuth_started = true;
                }
                let op = self.knuth.next() as u32;
                if self.mode == Mode::Double {
                    let u = op as f64 / (MM as f64);
                    Number::D(abs_x.to_double() * u)
                } else {
                    // mp_next_unif_random
                    let u = dset(|c| dm::div(dint(op as i32), dint(MM as i32), c));
                    let u = self.dcheck(u, Ctx::Set);
                    Number::Dec(dset(|c| dm::mul(abs_x.dec(), u, c)))
                }
            }
        };
        if y.equal(abs_x) {
            self.zero()
        } else if x.greater(self.zero()) {
            y
        } else {
            y.negate()
        }
    }

    /// `m_norm_rand`: a normal deviate.
    pub fn norm_rand(&mut self) -> Number {
        loop {
            let (mut xa, mut u);
            loop {
                let v = self.next_random() - self.c.fraction_half_t;
                xa = self.take_fraction(self.c.sqrt_8_e_k, v);
                u = self.next_random();
                if xa.abs().less(u) {
                    break;
                }
            }
            xa = self.make_fraction(xa, u);
            let la = self.m_log(u).unwrap_or_else(|(z, _)| z);
            let la = self.c.twelve_ln_2_k - la;
            let r = self.ab_vs_cd(self.c.one_k, la, xa, xa);
            if !r.negative() {
                return xa;
            }
        }
    }
}

/// `mp_decimal_take_fraction`: `p*q/4096`.
fn d_take_fraction(p: Dec, q: Dec) -> Dec {
    dset(|c| d_take_fraction_in(p, q, c))
}

fn d_take_fraction_in(p: Dec, q: Dec, c: &mut dm::Context) -> Dec {
    let r = dm::mul(p, q, c);
    dm::div(r, dint(4096), c)
}

/// `mp_decimal_crossing_point` (before its `mp_check_decNumber`).
fn dec_crossing_point(a: Dec, b: Dec, c: Dec) -> Dec {
    let fone = dint(4096);
    let no_crossing = dint(4097);
    if a.is_negative() {
        return Dec::ZERO;
    }
    if !c.is_negative() {
        if !b.is_negative() {
            if dpositive(c) || (a.is_zero() && b.is_zero()) {
                return no_crossing;
            }
            return fone;
        }
        if a.is_zero() {
            return Dec::ZERO;
        }
    } else if a.is_zero() && !dpositive(b) {
        return Dec::ZERO;
    }
    // Bisection, with `d` a double as in mpmathdecimal.w.
    let epsilonf = 2f64.powi(-52);
    let fraction_one = 4096.0;
    let gt = |x: Dec, y: Dec| dpositive(dm::compare_dec(x, y));
    dset(|ctx| {
        let mut d = epsilonf;
        let mut x0 = a;
        let mut x1 = dm::sub(a, b, ctx);
        let mut x2 = dm::sub(b, c, ctx);
        let scratch2 = Dec::from_f64(1e-12, ctx);
        loop {
            let x = dm::add(x1, x2, ctx);
            let x = dm::div(x, dint(2), ctx);
            let x = dm::add(x, scratch2, ctx);
            let scratch = dm::sub(x1, x0, ctx);
            if gt(scratch, x0) {
                x2 = x;
                x0 = dm::add(x0, x0, ctx);
                d += d;
            } else {
                let xx = dm::add(scratch, x, ctx);
                if gt(xx, x0) {
                    x2 = x;
                    x0 = dm::add(x0, x0, ctx);
                    d += d;
                } else {
                    x0 = dm::sub(x0, xx, ctx);
                    if !gt(x, x0) {
                        let scratch = dm::add(x, x2, ctx);
                        if !gt(scratch, x0) {
                            return no_crossing;
                        }
                    }
                    x1 = x;
                    d = d + d + epsilonf;
                }
            }
            if d >= fraction_one {
                break;
            }
        }
        let scratch = Dec::from_f64(d, ctx);
        dm::sub(scratch, fone, ctx)
    })
}

/// mpmathdecimal.w's `decNumberAtan` (from libdfp): the series after two
/// halvings of the argument.
fn dec_atan(x_orig: Dec, c: &mut dm::Context) -> Dec {
    let one = dint(1);
    let mut x = x_orig;
    if x.is_zero() {
        return x;
    }
    for _ in 0..2 {
        let y = dm::mul(x, x, c);
        let y = dm::add(y, one, c);
        let y = dm::sqrt(y, c);
        let y = dm::sub(y, one, c);
        x = dm::div(y, x, c);
        if x.is_zero() {
            return x;
        }
    }
    let mut f = x;
    let mut g = one;
    let mut result = x;
    let mx2 = dm::mul(x, x, c);
    let mx2 = dm::minus(mx2, c);
    for _ in 0..2 * c.digits {
        f = dm::mul(f, mx2, c);
        g = dm::add(g, dint(2), c);
        let term = dm::div(f, g, c);
        result = dm::add(result, term, c);
    }
    let result = dm::add(result, result, c);
    dm::add(result, result, c)
}

/// mpmathdecimal.w's `decNumberAtan2`.
fn dec_atan2(y: Dec, x: Dec, pi: Dec, c: &mut dm::Context) -> Dec {
    if !x.is_infinite() && !y.is_zero() && !y.is_infinite() && !x.is_zero() {
        let temp = dm::div(y, x, c);
        let mut result = dec_atan(temp, c);
        if x.is_negative() {
            result = if y.is_negative() {
                dm::sub(result, pi, c)
            } else {
                dm::add(result, pi, c)
            };
        }
        return result;
    }
    let mut result = if y.is_infinite() && x.is_infinite() {
        let r = dm::div(pi, dint(4), c);
        if x.is_negative() {
            let three = Dec::from_f64(3.0, c);
            dm::mul(r, three, c)
        } else {
            r
        }
    } else if !y.is_zero() && !x.is_infinite() {
        dm::div(pi, dint(2), c)
    } else if x.is_negative() {
        pi
    } else {
        Dec::ZERO
    };
    if y.is_negative() {
        result = dm::minus(result, c);
    }
    result
}

fn d_crossing_point(a: f64, b: f64, c: f64) -> f64 {
    let fm = FRACTION_MULTIPLIER;
    let epsilon = 2f64.powi(-52);
    let no = fm + 1.0;
    if a < 0.0 {
        return 0.0;
    }
    if c >= 0.0 {
        if b >= 0.0 {
            if c > 0.0 || (a == 0.0 && b == 0.0) {
                return no;
            }
            return fm;
        }
        if a == 0.0 {
            return 0.0;
        }
    } else if a == 0.0 && b <= 0.0 {
        return 0.0;
    }
    let mut d = epsilon;
    let mut x0 = a;
    let mut x1 = a - b;
    let mut x2 = b - c;
    loop {
        let x = (x1 + x2) / 2.0 + 1e-12;
        if x1 - x0 > x0 {
            x2 = x;
            x0 += x0;
            d += d;
        } else {
            let xx = x1 + x - x0;
            if xx > x0 {
                x2 = x;
                x0 += x0;
                d += d;
            } else {
                x0 -= xx;
                if x <= x0 && x + x2 <= x0 {
                    return no;
                }
                x1 = x;
                d = d + d + epsilon;
            }
        }
        if d >= fm {
            break;
        }
    }
    d - fm
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g_format() {
        assert_eq!(format_g17(0.1), "0.10000000000000001");
        assert_eq!(format_g17(1.0), "1");
        assert_eq!(format_g17(1e20), "1e+20");
        assert_eq!(format_g17(-2.5), "-2.5");
        assert_eq!(format_g(1234567.0, 6), "1.23457e+06");
    }

    /// The integer `%.17g` writes the digits of the exact formatting.
    #[test]
    fn format_g17_as_exact() {
        let mut seed = 0x853c_49e6_748f_ea9bu64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut vals = vec![
            1e-5,
            1e-4,
            0.0001,
            9.999999999999999e-5,
            0.1,
            0.5,
            1.0,
            1234567890123456.5,
            1234567890123457.5,
            9.999999999999999e16,
            1e16,
            99999999999999999.0,
            4095.99998,
            32767.0 + 65535.0 / 65536.0,
            2f64.powi(53),
            2f64.powi(53) + 2.0,
        ];
        for _ in 0..300_000 {
            let r = next();
            let v = match r % 5 {
                0 => f64::from_bits(r >> 2 | 0x3e00_0000_0000_0000) % 1e17,
                1 => (r >> 11) as f64 / 7.0,
                2 => ((r >> 14) % 100_000_000) as f64 / 65536.0,
                // Ties at the 17th digit: halves of 17-digit integers.
                3 => ((r >> 10) % 9_000_000_000_000_000) as f64 + 0.5,
                _ => f64::from_bits(r),
            };
            if v.is_finite() {
                vals.push(if r & 2 == 0 { v } else { -v });
            }
        }
        let mut fast = 0;
        for v in &vals {
            if let Some(s) = format_g17_fixed(*v) {
                assert_eq!(s, format_g_exact(*v, 17), "{v:e}");
                fast += 1;
            }
        }
        // Most of them take the integer path.
        assert!(fast * 2 > vals.len(), "{fast} of {}", vals.len());
    }

    #[test]
    fn modes_agree_on_simple_values() {
        let mut s = Math::new(Mode::Scaled);
        let mut d = Math::new(Mode::Double);
        let half_s = s.make_fraction(s.from_int(1), s.from_int(2));
        let half_d = d.make_fraction(d.from_int(1), d.from_int(2));
        assert_eq!(half_s, s.c.fraction_half_t);
        assert_eq!(half_d, d.c.fraction_half_t);
        assert_eq!(s.from_scaled(sc::UNITY).to_string_mp(), "1");
        assert_eq!(d.from_scaled(sc::UNITY).to_string_mp(), "1");
    }
}
