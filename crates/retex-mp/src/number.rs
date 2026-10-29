//! MetaPost's numbers (`mp_number`), in the number system of the instance:
//! `scaled` (`mpmath.w`) or `double` (`mpmathdouble.w`).
//!
//! The operations mirror the `number_*` macros of `mp.w`. Those that need
//! the instance (they can overflow, or report an error) are methods of
//! [`Math`]; an error comes back as a [`MathError`] for the interpreter to
//! report, with MetaPost's message and help.

use crate::scaled as sc;

/// The number system (`numbersystem`, mplib's `math_mode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    /// 32-bit fixed point, the default.
    #[default]
    Scaled,
    /// IEEE double precision.
    Double,
}

/// A number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Number {
    /// A scaled, fraction or angle value (the raw integer).
    S(i64),
    /// A double.
    D(f64),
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

/// Two numbers of the same system, as a pair of raw values.
macro_rules! both {
    ($a:expr, $b:expr, |$x:ident, $y:ident| $s:expr, |$u:ident, $v:ident| $d:expr) => {
        match ($a, $b) {
            (Number::S($x), Number::S($y)) => Number::S($s),
            (Number::D($u), Number::D($v)) => Number::D($d),
            _ => panic!("numbers of two systems"),
        }
    };
}

/// `number_add` (`set_number_from_addition`).
impl std::ops::Add for Number {
    type Output = Number;
    fn add(self, b: Number) -> Number {
        both!(self, b, |x, y| x + y, |x, y| x + y)
    }
}

/// `number_substract` (`set_number_from_substraction`).
impl std::ops::Sub for Number {
    type Output = Number;
    fn sub(self, b: Number) -> Number {
        both!(self, b, |x, y| x - y, |x, y| x - y)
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
            Number::D(_) => panic!("double number as scaled"),
        }
    }

    /// `set_number_from_mul` (raw product, no rescaling).
    pub fn mul_raw(self, b: Number) -> Number {
        both!(self, b, |x, y| x * y, |x, y| x * y)
    }

    /// `set_number_from_div` (raw quotient, no rescaling).
    pub fn div_raw(self, b: Number) -> Number {
        both!(self, b, |x, y| x / y, |x, y| x / y)
    }

    /// `number_negate`.
    pub fn negate(self) -> Number {
        match self {
            Number::S(v) => Number::S(-v),
            Number::D(v) => {
                let v = -v;
                Number::D(if v == 0.0 { 0.0 } else { v })
            }
        }
    }

    /// `number_half`.
    pub fn half(self) -> Number {
        match self {
            Number::S(v) => Number::S(v / 2),
            Number::D(v) => Number::D(v / 2.0),
        }
    }

    /// `number_halfp`.
    pub fn halfp(self) -> Number {
        match self {
            Number::S(v) => Number::S(v >> 1),
            Number::D(v) => Number::D(v / 2.0),
        }
    }

    /// `number_double`.
    pub fn double(self) -> Number {
        match self {
            Number::S(v) => Number::S(v + v),
            Number::D(v) => Number::D(v * 2.0),
        }
    }

    /// `number_abs`.
    pub fn abs(self) -> Number {
        match self {
            Number::S(v) => Number::S((v as i32).wrapping_abs() as i64),
            Number::D(v) => Number::D(v.abs()),
        }
    }

    /// `number_add_scaled`: adds `b` (a scaled integer, also negative).
    pub fn add_scaled(self, b: i32) -> Number {
        match self {
            Number::S(v) => Number::S(v + b as i64),
            Number::D(v) => Number::D(v + b as f64 / 65536.0),
        }
    }

    /// `number_multiply_int`.
    pub fn multiply_int(self, b: i32) -> Number {
        match self {
            Number::S(v) => Number::S(b as i64 * v),
            Number::D(v) => Number::D(v * b as f64),
        }
    }

    /// `number_divide_int` (also `number_int_div`).
    pub fn divide_int(self, b: i32) -> Number {
        match self {
            Number::S(v) => Number::S(v / b as i64),
            Number::D(v) => Number::D(v / b as f64),
        }
    }

    /// `number_modulo`.
    pub fn modulo(self, b: Number) -> Number {
        match (self, b) {
            (Number::S(x), Number::S(y)) => Number::S(x % y),
            (Number::D(x), Number::D(y)) => Number::D((x / y).fract() * y),
            _ => panic!("numbers of two systems"),
        }
    }

    /// `floor_scaled`.
    pub fn floor(self) -> Number {
        match self {
            Number::S(v) => Number::S(v & -65536),
            Number::D(v) => Number::D(v.floor()),
        }
    }

    /// `number_equal`.
    pub fn equal(self, b: Number) -> bool {
        match (self, b) {
            (Number::S(x), Number::S(y)) => x == y,
            (Number::D(x), Number::D(y)) => x == y,
            _ => panic!("numbers of two systems"),
        }
    }

    /// `number_less`.
    pub fn less(self, b: Number) -> bool {
        match (self, b) {
            (Number::S(x), Number::S(y)) => x < y,
            (Number::D(x), Number::D(y)) => x < y,
            _ => panic!("numbers of two systems"),
        }
    }

    /// `number_greater`.
    pub fn greater(self, b: Number) -> bool {
        b.less(self)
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
            _ => panic!("numbers of two systems"),
        }
    }

    /// `number_zero`.
    pub fn is_zero(self) -> bool {
        match self {
            Number::S(v) => v == 0,
            Number::D(v) => v == 0.0,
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
        }
    }

    /// `number_to_int`.
    pub fn to_int(self) -> i32 {
        match self {
            Number::S(v) => v as i32,
            Number::D(v) => v as i32,
        }
    }

    /// `number_to_scaled`.
    pub fn to_scaled(self) -> i32 {
        match self {
            Number::S(v) => v as i32,
            Number::D(v) => round(v * 65536.0) as i32,
        }
    }

    /// `number_to_boolean`.
    pub fn to_boolean(self) -> i32 {
        self.to_int()
    }

    /// `number_to_double`.
    pub fn to_double(self) -> f64 {
        match self {
            Number::S(v) => v as i32 as f64 / 65536.0,
            Number::D(v) => v,
        }
    }

    /// `round_unscaled`.
    pub fn round_unscaled(self) -> i32 {
        match self {
            Number::S(v) => sc::round_unscaled(v as i32),
            Number::D(v) => round(v) as i32,
        }
    }

    /// `fraction_to_round_scaled`.
    pub fn fraction_to_round_scaled(self) -> Number {
        match self {
            Number::S(v) => Number::S(sc::fraction_to_round_scaled(v as i32) as i64),
            Number::D(v) => Number::D(v / FRACTION_MULTIPLIER),
        }
    }

    /// `convert_fraction_to_scaled`.
    pub fn fraction_to_scaled(self) -> Number {
        match self {
            Number::S(v) => Number::S(v / 4096),
            Number::D(v) => Number::D(v / FRACTION_MULTIPLIER),
        }
    }

    /// `convert_scaled_to_fraction`.
    pub fn scaled_to_fraction(self) -> Number {
        match self {
            Number::S(v) => Number::S(v * 4096),
            Number::D(v) => Number::D(v * FRACTION_MULTIPLIER),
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
        }
    }

    /// `convert_scaled_to_angle`.
    pub fn scaled_to_angle(self) -> Number {
        match self {
            Number::S(v) => Number::S(v * 16),
            Number::D(v) => Number::D(v * ANGLE_MULTIPLIER),
        }
    }

    /// `number_tostring` / `print_number`.
    pub fn to_string_mp(self) -> String {
        match self {
            Number::S(v) => sc::to_string(v as i32),
            Number::D(v) => format_g17(v),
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
}

impl Math {
    /// The arithmetic of a number system.
    pub fn new(mode: Mode) -> Math {
        let c = Consts::new(mode);
        Math {
            mode,
            randoms: [c.zero_t; 55],
            c,
            arith_error: false,
            fused: false,
            j_random: 0,
            knuth: KnuthRng::new(),
            knuth_started: false,
        }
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
        }
    }

    /// `set_number_from_int` (and `_boolean`).
    pub fn from_int(&self, v: i32) -> Number {
        match self.mode {
            Mode::Scaled => Number::S(v as i64),
            Mode::Double => Number::D(v as f64),
        }
    }

    /// `set_number_from_double`.
    pub fn from_double(&self, v: f64) -> Number {
        match self.mode {
            Mode::Scaled => Number::S((v * 65536.0) as i32 as i64),
            Mode::Double => Number::D(v),
        }
    }

    /// `set_number_from_int_mul`.
    pub fn from_int_mul(&self, b: Number, c: i32) -> Number {
        b.multiply_int(c)
    }

    /// `make_fraction`.
    pub fn make_fraction(&mut self, p: Number, q: Number) -> Number {
        match (p, q) {
            (Number::S(_), Number::S(_)) => {
                let q = q.s32();
                if q == 0 {
                    panic!("This can't happen (/)");
                }
                Number::S(sc::make_fraction(p.s32(), q, &mut self.arith_error) as i64)
            }
            (Number::D(p), Number::D(q)) => Number::D(p / q * FRACTION_MULTIPLIER),
            _ => panic!("numbers of two systems"),
        }
    }

    /// `take_fraction`.
    pub fn take_fraction(&mut self, p: Number, q: Number) -> Number {
        match (p, q) {
            (Number::S(_), Number::S(_)) => {
                Number::S(sc::take_fraction(p.s32(), q.s32(), &mut self.arith_error) as i64)
            }
            (Number::D(p), Number::D(q)) => Number::D(p * q / FRACTION_MULTIPLIER),
            _ => panic!("numbers of two systems"),
        }
    }

    /// `make_scaled`.
    pub fn make_scaled(&mut self, p: Number, q: Number) -> Number {
        match (p, q) {
            (Number::S(_), Number::S(_)) => {
                let q = q.s32();
                if q == 0 {
                    panic!("This can't happen (/)");
                }
                Number::S(sc::make_scaled(p.s32(), q, &mut self.arith_error) as i64)
            }
            (Number::D(p), Number::D(q)) => Number::D(p / q),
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
            _ => panic!("numbers of two systems"),
        }
    }

    /// `ab_vs_cd`: the sign of `ab-cd`, as a number.
    pub fn ab_vs_cd(&self, a: Number, b: Number, c: Number, d: Number) -> Number {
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
            _ => panic!("numbers of two systems"),
        }
    }

    /// `crossing_point`.
    pub fn crossing_point(&self, a: Number, b: Number, c: Number) -> Number {
        match (a, b, c) {
            (Number::S(_), Number::S(_), Number::S(_)) => {
                Number::S(sc::crossing_point(a.s32(), b.s32(), c.s32()) as i64)
            }
            (Number::D(a), Number::D(b), Number::D(c)) => Number::D(d_crossing_point(a, b, c)),
            _ => panic!("numbers of two systems"),
        }
    }

    /// `square_rt`.
    pub fn sqrt(&self, x: Number) -> Result<Number, (Number, MathError)> {
        if x.nonpositive() {
            if x.negative() {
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
            _ => panic!("numbers of two systems"),
        }
    }

    /// `pyth_sub`.
    pub fn pyth_sub(&mut self, a: Number, b: Number) -> Result<Number, (Number, MathError)> {
        let (aa, bb) = (a.abs(), b.abs());
        if aa.lessequal(bb) {
            if aa.less(bb) {
                let msg = format!(
                    "Pythagorean subtraction {}+-+{} has been replaced by 0",
                    match aa {
                        Number::S(_) => aa.to_string_mp(),
                        Number::D(_) => a.to_string_mp(),
                    },
                    match bb {
                        Number::S(_) => bb.to_string_mp(),
                        Number::D(_) => b.to_string_mp(),
                    }
                );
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
            _ => panic!("numbers of two systems"),
        })
    }

    /// `m_log`.
    pub fn m_log(&self, x: Number) -> Result<Number, (Number, MathError)> {
        if x.nonpositive() {
            let msg = format!("Logarithm of {} has been replaced by 0", x.to_string_mp());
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
        }
    }

    /// `n_arg`: the angle of `(x,y)`.
    pub fn n_arg(&self, x: Number, y: Number) -> Result<Number, (Number, MathError)> {
        if x.is_zero() && y.is_zero() {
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
        }
    }

    /// `init_randoms`.
    pub fn init_randoms(&mut self, seed: i32) {
        let fraction_one = match self.mode {
            Mode::Scaled => sc::FRACTION_ONE,
            Mode::Double => 4096, // `fraction_multiplier` in mpmathdouble.w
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
            self.randoms[(i * 21) % 55] = match self.mode {
                Mode::Scaled => Number::S(j as i64),
                Mode::Double => Number::D(j as f64),
            };
        }
        self.new_randoms();
        self.new_randoms();
        self.new_randoms();
        if self.mode == Mode::Double {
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
            Mode::Double => {
                if !self.knuth_started {
                    self.knuth.start(314159);
                    self.knuth_started = true;
                }
                let op = self.knuth.next() as u32;
                let u = op as f64 / (MM as f64);
                Number::D(abs_x.to_double() * u)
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
