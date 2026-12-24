//! Decimal floating-point arithmetic for MetaPost's `decimal` number system
//! (`mpmathdecimal.w`), which computes with IBM's decNumber library.
//!
//! This is the arithmetic of the General Decimal Arithmetic specification
//! (speleotrove.com/decimal/decarith.html), the one decNumber implements,
//! written from the specification, decNumber's user's guide and what
//! `mpost -numbersystem=decimal` prints:
//!
//! - numbers keep their exponent (`1.50` is `150E-2`), and every operation
//!   computes the exact result and rounds it to the [`Context`]'s precision,
//!   with the exponent rules of the specification (ideal exponents,
//!   subnormal numbers, `Clamped` zeros, overflow to infinity);
//! - square roots, `exp` and `ln` are correctly rounded with round-half-even
//!   whatever the context's rounding; integer powers use binary
//!   exponentiation with a few more digits, as decNumber does;
//! - the status flags accumulate in the context, as decNumber's do, since
//!   MetaPost inspects them after some operations (`decNumber_check`).
//!
//! A [`Dec`] is `Copy` like MetaPost's other numbers: its coefficient is a
//! `u128`, so it has at most [`MAX_DIGITS`] digits. MetaPost with decNumber
//! accepts a `numberprecision` up to 1000; retex stops at 38 (see
//! `number::Math::set_precision`). Results are computed exactly (or with
//! as many digits as correct rounding needs) with a small big-integer type,
//! then rounded.
//!
//! decNumber's `ln` is not always correctly rounded: when the exact
//! logarithm lies within about 0.07 ulp below a rounding boundary,
//! decNumber may round up (about 1 result in 600 at 34 digits, 1 in 130
//! at 12 digits). Its `exp` misses only results within a few ten
//! thousandths of an ulp of a boundary (2 in 6000). retex rounds both
//! correctly, so such last digits differ from mpost's.

use std::cell::Cell;
use std::cmp::Ordering;

/// The largest precision a [`Dec`] holds (the digits of `u128::MAX`, less
/// one).
pub const MAX_DIGITS: i32 = 38;

/// Rounding algorithms (decNumber's `DEC_ROUND_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rounding {
    /// Round half away from zero (`DEC_ROUND_HALF_UP`, the context's).
    HalfUp,
    /// Round half to even (square root, `exp`, `ln`).
    HalfEven,
    /// Truncate (`DEC_ROUND_DOWN`).
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "for the arithmetic's conformance tests")
    )]
    Down,
    /// Toward minus infinity (`DEC_ROUND_FLOOR`, MetaPost's `floor`).
    Floor,
    /// Toward plus infinity (`DEC_ROUND_CEILING`).
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "for the arithmetic's conformance tests")
    )]
    Ceiling,
}

/// The status flags of a [`Context`] (decNumber's `DEC_*` conditions).
pub mod status {
    /// A string is not a number.
    pub const CONVERSION_SYNTAX: u32 = 0x1;
    /// A finite number divided by zero.
    pub const DIVISION_BY_ZERO: u32 = 0x2;
    /// An integer quotient with too many digits.
    pub const DIVISION_IMPOSSIBLE: u32 = 0x4;
    /// Zero divided by zero.
    pub const DIVISION_UNDEFINED: u32 = 0x8;
    /// Nonzero digits were discarded.
    pub const INEXACT: u32 = 0x20;
    /// The context is not usable for the operation.
    pub const INVALID_CONTEXT: u32 = 0x40;
    /// An invalid operation (the result is NaN).
    pub const INVALID_OPERATION: u32 = 0x80;
    /// The result was too large.
    pub const OVERFLOW: u32 = 0x200;
    /// An exponent was clamped to the range of the context.
    pub const CLAMPED: u32 = 0x400;
    /// Digits (perhaps zeros) were discarded.
    pub const ROUNDED: u32 = 0x800;
    /// The result is subnormal.
    pub const SUBNORMAL: u32 = 0x1000;
    /// The result is subnormal and inexact.
    pub const UNDERFLOW: u32 = 0x2000;
    /// The conditions usually considered errors (`DEC_Errors`).
    pub const ERRORS: u32 = CONVERSION_SYNTAX
        | DIVISION_BY_ZERO
        | DIVISION_IMPOSSIBLE
        | DIVISION_UNDEFINED
        | INVALID_CONTEXT
        | INVALID_OPERATION
        | OVERFLOW
        | UNDERFLOW;

    /// `decContextStatusToString`: the name of the one flag set.
    pub(crate) fn to_string(status: u32) -> &'static str {
        if status == 0 {
            return "No status";
        }
        if status.count_ones() > 1 {
            return "Multiple status";
        }
        match status {
            CONVERSION_SYNTAX => "Conversion syntax",
            DIVISION_BY_ZERO => "Division by zero",
            DIVISION_IMPOSSIBLE => "Division impossible",
            DIVISION_UNDEFINED => "Division undefined",
            INEXACT => "Inexact",
            INVALID_CONTEXT => "Invalid context",
            INVALID_OPERATION => "Invalid operation",
            OVERFLOW => "Overflow",
            CLAMPED => "Clamped",
            ROUNDED => "Rounded",
            SUBNORMAL => "Subnormal",
            UNDERFLOW => "Underflow",
            _ => "Unknown status",
        }
    }
}

use status::*;

/// An arithmetic context (decNumber's `decContext`, without traps).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Context {
    /// The precision, 1 to [`MAX_DIGITS`].
    pub digits: i32,
    /// The largest adjusted exponent.
    pub emax: i64,
    /// The smallest adjusted exponent of a normal number.
    pub emin: i64,
    /// The rounding of the ordinary operations.
    pub round: Rounding,
    /// The flags raised since the last reset.
    pub status: u32,
}

impl Context {
    /// `decContextDefault(DEC_INIT_BASE)`: 9 digits, exponents up to
    /// ±999999999, round half up.
    pub(crate) fn base() -> Context {
        Context {
            digits: 9,
            emax: 999_999_999,
            emin: -999_999_999,
            round: Rounding::HalfUp,
            status: 0,
        }
    }

    fn etiny(&self) -> i64 {
        self.emin - (self.digits as i64 - 1)
    }

    fn invalid(&mut self) -> Dec {
        self.status |= INVALID_OPERATION;
        Dec::nan()
    }
}

/// The two contexts of `mpmathdecimal.w`: `set`, for the ordinary
/// operations, and `limitedset`, with exponents limited to ±999999 as the
/// mathematical functions require.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ctx {
    /// `set`.
    Set,
    /// `limitedset`.
    Limited,
}

thread_local! {
    /// mpmathdecimal.w's static `set` and `limitedset`: like the C library's,
    /// the contexts are shared by the instances (of a thread).
    static CONTEXTS: Cell<[Context; 2]> = Cell::new(initial_contexts(34));
}

fn initial_contexts(digits: i32) -> [Context; 2] {
    let set = Context {
        digits,
        ..Context::base()
    };
    let limited = Context {
        emax: 999_999,
        emin: -999_999,
        ..set
    };
    [set, limited]
}

/// Resets both contexts as `mp_initialize_decimal_math` does.
pub fn reset_contexts(digits: i32) {
    CONTEXTS.with(|c| c.set(initial_contexts(digits)));
}

/// Runs `f` on a context.
pub fn with_ctx<R>(which: Ctx, f: impl FnOnce(&mut Context) -> R) -> R {
    CONTEXTS.with(|c| {
        let mut all = c.get();
        let r = f(&mut all[which as usize]);
        c.set(all);
        r
    })
}

/// Sets the precision of both contexts (`mp_decimal_set_precision`).
pub fn set_digits(digits: i32) {
    CONTEXTS.with(|c| {
        let mut all = c.get();
        all[0].digits = digits;
        all[1].digits = digits;
        c.set(all);
    })
}

// ---------------------------------------------------------------------
// Big unsigned integers, in base 10^9 so that decimal shifts are cheap.

const BASE: u64 = 1_000_000_000;

/// A nonnegative integer: little-endian limbs in base 10^9, without high
/// zero limbs.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
struct Big(Vec<u32>);

/// The number of decimal digits of a coefficient (1 for zero).
fn digits_u128(x: u128) -> i64 {
    if x == 0 { 1 } else { x.ilog10() as i64 + 1 }
}

fn digits_u32(x: u32) -> i64 {
    if x == 0 { 0 } else { x.ilog10() as i64 + 1 }
}

const POW10_U32: [u32; 10] = [
    1,
    10,
    100,
    1_000,
    10_000,
    100_000,
    1_000_000,
    10_000_000,
    100_000_000,
    1_000_000_000,
];

impl Big {
    fn zero() -> Big {
        Big(Vec::new())
    }

    fn from_u128(v: u128) -> Big {
        let mut l = Vec::with_capacity(5);
        let mut v64 = if v >> 64 == 0 {
            v as u64
        } else {
            let mut v = v;
            while v >> 64 != 0 {
                l.push((v % BASE as u128) as u32);
                v /= BASE as u128;
            }
            v as u64
        };
        while v64 > 0 {
            l.push((v64 % BASE) as u32);
            v64 /= BASE;
        }
        Big(l)
    }

    fn to_u128(&self) -> u128 {
        let mut v: u128 = 0;
        for &d in self.0.iter().rev() {
            v = v * BASE as u128 + d as u128;
        }
        v
    }

    fn pow10(k: u64) -> Big {
        let mut l = vec![0u32; (k / 9) as usize];
        l.push(POW10_U32[(k % 9) as usize]);
        Big(l)
    }

    fn norm(mut self) -> Big {
        while self.0.last() == Some(&0) {
            self.0.pop();
        }
        self
    }

    fn is_zero(&self) -> bool {
        self.0.is_empty()
    }

    fn is_odd(&self) -> bool {
        self.0.first().is_some_and(|d| d % 2 == 1)
    }

    /// The number of decimal digits (0 for zero).
    fn digits(&self) -> i64 {
        match self.0.last() {
            None => 0,
            Some(&t) => 9 * (self.0.len() as i64 - 1) + digits_u32(t),
        }
    }

    fn cmp(&self, o: &Big) -> Ordering {
        self.0
            .len()
            .cmp(&o.0.len())
            .then_with(|| self.0.iter().rev().cmp(o.0.iter().rev()))
    }

    fn add(&self, o: &Big) -> Big {
        let (a, b) = if self.0.len() >= o.0.len() {
            (self, o)
        } else {
            (o, self)
        };
        let mut r = Vec::with_capacity(a.0.len() + 1);
        let mut carry = 0u64;
        for (i, &x) in a.0.iter().enumerate() {
            let s = x as u64 + b.0.get(i).copied().unwrap_or(0) as u64 + carry;
            r.push((s % BASE) as u32);
            carry = s / BASE;
        }
        if carry > 0 {
            r.push(carry as u32);
        }
        Big(r)
    }

    /// `self - o`, for `self >= o`.
    fn sub(&self, o: &Big) -> Big {
        let mut r = Vec::with_capacity(self.0.len());
        let mut borrow = 0i64;
        for (i, &x) in self.0.iter().enumerate() {
            let mut s = x as i64 - o.0.get(i).copied().unwrap_or(0) as i64 - borrow;
            if s < 0 {
                s += BASE as i64;
                borrow = 1;
            } else {
                borrow = 0;
            }
            r.push(s as u32);
        }
        debug_assert_eq!(borrow, 0);
        Big(r).norm()
    }

    fn add_small(&self, a: u32) -> Big {
        self.add(&Big::from_u128(a as u128))
    }

    fn sub_small(&self, a: u32) -> Big {
        self.sub(&Big::from_u128(a as u128))
    }

    fn mul(&self, o: &Big) -> Big {
        if self.is_zero() || o.is_zero() {
            return Big::zero();
        }
        let mut r = vec![0u64; self.0.len() + o.0.len()];
        for (i, &x) in self.0.iter().enumerate() {
            let mut carry = 0u64;
            for (j, &y) in o.0.iter().enumerate() {
                let t = r[i + j] + x as u64 * y as u64 + carry;
                r[i + j] = t % BASE;
                carry = t / BASE;
            }
            let mut k = i + o.0.len();
            while carry > 0 {
                let t = r[k] + carry;
                r[k] = t % BASE;
                carry = t / BASE;
                k += 1;
            }
        }
        Big(r.into_iter().map(|d| d as u32).collect()).norm()
    }

    fn mul_small(&self, m: u32) -> Big {
        let mut r = Vec::with_capacity(self.0.len() + 2);
        let mut carry = 0u64;
        for &x in &self.0 {
            let t = x as u64 * m as u64 + carry;
            r.push((t % BASE) as u32);
            carry = t / BASE;
        }
        while carry > 0 {
            r.push((carry % BASE) as u32);
            carry /= BASE;
        }
        Big(r).norm()
    }

    /// `self * 10^k`.
    fn shl10(&self, k: u64) -> Big {
        if self.is_zero() {
            return Big::zero();
        }
        let mut l = vec![0u32; (k / 9) as usize];
        l.extend_from_slice(&self.0);
        Big(l).mul_small(POW10_U32[(k % 9) as usize])
    }

    /// The quotient and remainder of `self / 10^k`.
    fn split10(&self, k: u64) -> (Big, Big) {
        let limbs = (k / 9) as usize;
        if limbs >= self.0.len() {
            return (Big::zero(), self.clone());
        }
        let low = &self.0[..limbs];
        let high = Big(self.0[limbs..].to_vec());
        let (q, rem) = high.divmod_small(POW10_U32[(k % 9) as usize]);
        let mut r = low.to_vec();
        r.push(rem);
        (q, Big(r).norm())
    }

    fn divmod_small(&self, d: u32) -> (Big, u32) {
        let mut q = vec![0u32; self.0.len()];
        let mut rem = 0u64;
        for i in (0..self.0.len()).rev() {
            let cur = rem * BASE + self.0[i] as u64;
            q[i] = (cur / d as u64) as u32;
            rem = cur % d as u64;
        }
        (Big(q).norm(), rem as u32)
    }

    /// Knuth's algorithm D, in base 10^9.
    fn divmod(&self, d: &Big) -> (Big, Big) {
        assert!(!d.is_zero(), "division by zero");
        if self.cmp(d) == Ordering::Less {
            return (Big::zero(), self.clone());
        }
        if d.0.len() == 1 {
            let (q, r) = self.divmod_small(d.0[0]);
            return (q, Big::from_u128(r as u128));
        }
        let n = d.0.len();
        let norm = (BASE / (d.0[n - 1] as u64 + 1)) as u32;
        let mut u = self.mul_small(norm).0;
        let v = d.mul_small(norm).0;
        if u.len() == self.0.len() {
            u.push(0);
        }
        // `u` may have gained a limb from the normalization already; it
        // needs one more than `self` either way.
        while u.len() < self.0.len() + 1 {
            u.push(0);
        }
        let m = u.len() - n - 1;
        let mut q = vec![0u32; m + 1];
        let (vt, vs) = (v[n - 1] as u64, v[n - 2] as u64);
        for j in (0..=m).rev() {
            let num = u[j + n] as u64 * BASE + u[j + n - 1] as u64;
            let mut qhat = num / vt;
            let mut rhat = num % vt;
            while qhat >= BASE || qhat * vs > rhat * BASE + u[j + n - 2] as u64 {
                qhat -= 1;
                rhat += vt;
                if rhat >= BASE {
                    break;
                }
            }
            // u[j..=j+n] -= qhat * v
            let mut borrow = 0i64;
            let mut carry = 0u64;
            for i in 0..n {
                let p = qhat * v[i] as u64 + carry;
                carry = p / BASE;
                let mut t = u[i + j] as i64 - (p % BASE) as i64 - borrow;
                if t < 0 {
                    t += BASE as i64;
                    borrow = 1;
                } else {
                    borrow = 0;
                }
                u[i + j] = t as u32;
            }
            let mut t = u[j + n] as i64 - carry as i64 - borrow;
            if t < 0 {
                // Added back: qhat was one too large.
                t += BASE as i64;
                u[j + n] = t as u32;
                qhat -= 1;
                let mut c = 0u64;
                for i in 0..n {
                    let s = u[i + j] as u64 + v[i] as u64 + c;
                    u[i + j] = (s % BASE) as u32;
                    c = s / BASE;
                }
                u[j + n] = ((u[j + n] as u64 + c) % BASE) as u32;
            } else {
                u[j + n] = t as u32;
            }
            q[j] = qhat as u32;
        }
        u.truncate(n);
        let (r, _) = Big(u).norm().divmod_small(norm);
        (Big(q).norm(), r)
    }

    /// The integer square root, and whether it is exact.
    fn isqrt(&self) -> (Big, bool) {
        if self.is_zero() {
            return (Big::zero(), true);
        }
        let mut x = Big::pow10(((self.digits() + 1) / 2) as u64);
        loop {
            let y = x.add(&self.divmod(&x).0).divmod_small(2).0;
            if y.cmp(&x) != Ordering::Less {
                break;
            }
            x = y;
        }
        let exact = x.mul(&x) == *self;
        (x, exact)
    }

    /// The number of trailing decimal zeros (0 for zero).
    fn trailing_zeros(&self) -> u64 {
        let mut n = 0;
        for &d in &self.0 {
            if d == 0 {
                n += 9;
            } else {
                let mut d = d;
                while d % 10 == 0 {
                    d /= 10;
                    n += 1;
                }
                return n;
            }
        }
        0
    }
}

// ---------------------------------------------------------------------
// Numbers.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Finite,
    Inf,
    NaN,
}

/// A decimal number: a finite number `(-1)^sign * coefficient * 10^exponent`,
/// an infinity or a (quiet) NaN.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dec {
    lo: u64,
    hi: u64,
    exp: i32,
    neg: bool,
    kind: Kind,
}

impl Default for Dec {
    fn default() -> Dec {
        Dec::ZERO
    }
}

impl Dec {
    /// Zero (`decNumberZero`).
    pub const ZERO: Dec = Dec {
        lo: 0,
        hi: 0,
        exp: 0,
        neg: false,
        kind: Kind::Finite,
    };

    fn finite(neg: bool, c: u128, exp: i64) -> Dec {
        Dec {
            lo: c as u64,
            hi: (c >> 64) as u64,
            exp: exp as i32,
            neg,
            kind: Kind::Finite,
        }
    }

    fn inf(neg: bool) -> Dec {
        Dec {
            kind: Kind::Inf,
            neg,
            ..Dec::ZERO
        }
    }

    fn nan() -> Dec {
        Dec {
            kind: Kind::NaN,
            ..Dec::ZERO
        }
    }

    /// The coefficient of a finite number.
    pub(crate) fn coef(self) -> u128 {
        (self.hi as u128) << 64 | self.lo as u128
    }

    fn big(self) -> Big {
        Big::from_u128(self.coef())
    }

    fn ndigits(self) -> i64 {
        digits_u128(self.coef())
    }

    fn adjusted(self) -> i64 {
        self.exp as i64 + self.ndigits() - 1
    }

    /// `decNumberIsNegative`: the sign is set (also for -0, -Infinity).
    pub(crate) fn is_negative(self) -> bool {
        self.neg
    }

    /// `decNumberIsZero`.
    pub(crate) fn is_zero(self) -> bool {
        self.kind == Kind::Finite && self.coef() == 0
    }

    /// `decNumberIsSpecial`: an infinity or a NaN.
    pub(crate) fn is_special(self) -> bool {
        self.kind != Kind::Finite
    }

    /// `decNumberIsInfinite`.
    pub(crate) fn is_infinite(self) -> bool {
        self.kind == Kind::Inf
    }

    /// `decNumberIsNaN`.
    pub(crate) fn is_nan(self) -> bool {
        self.kind == Kind::NaN
    }

    /// `decNumberFromInt32`.
    pub(crate) fn from_i32(v: i32) -> Dec {
        Dec::finite(v < 0, v.unsigned_abs() as u128, 0)
    }

    /// `decNumberCopyNegate`.
    pub(crate) fn copy_negate(self) -> Dec {
        Dec {
            neg: !self.neg,
            ..self
        }
    }

    /// `decNumberCopyAbs`.
    pub(crate) fn copy_abs(self) -> Dec {
        Dec { neg: false, ..self }
    }

    /// `checkZero`: a negative zero becomes `decNumberZero` (0E0).
    pub(crate) fn check_zero(self) -> Dec {
        if self.is_zero() && self.neg {
            Dec::ZERO
        } else {
            self
        }
    }

    /// `decNumberFromString` (to-number).
    pub(crate) fn from_str(s: &str, ctx: &mut Context) -> Dec {
        const KEEP: usize = 60;
        let b = s.as_bytes();
        let mut i = 0;
        let mut neg = false;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            neg = b[i] == b'-';
            i += 1;
        }
        let rest = s[i..].to_ascii_lowercase();
        if rest == "inf" || rest == "infinity" {
            return Dec::inf(neg);
        }
        if let Some(payload) = rest.strip_prefix("nan")
            && payload.bytes().all(|c| c.is_ascii_digit())
        {
            return Dec { neg, ..Dec::nan() };
        }
        let mut sig: Vec<u8> = Vec::new();
        let (mut sticky, mut dropped, mut frac) = (false, 0i64, 0i64);
        let (mut any, mut point) = (false, false);
        while i < b.len() {
            let c = b[i];
            if c.is_ascii_digit() {
                any = true;
                if point {
                    frac += 1;
                }
                let d = c - b'0';
                if sig.is_empty() && d == 0 {
                } else if sig.len() < KEEP {
                    sig.push(d);
                } else {
                    dropped += 1;
                    sticky |= d != 0;
                }
            } else if c == b'.' && !point {
                point = true;
            } else {
                break;
            }
            i += 1;
        }
        if !any {
            ctx.status |= CONVERSION_SYNTAX;
            return Dec::nan();
        }
        let mut exp = 0i64;
        if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
            i += 1;
            let mut eneg = false;
            if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
                eneg = b[i] == b'-';
                i += 1;
            }
            if i == b.len() {
                ctx.status |= CONVERSION_SYNTAX;
                return Dec::nan();
            }
            while i < b.len() && b[i].is_ascii_digit() {
                exp = (exp * 10 + (b[i] - b'0') as i64).min(1_000_000_000_000_000);
                i += 1;
            }
            if eneg {
                exp = -exp;
            }
        }
        if i != b.len() {
            ctx.status |= CONVERSION_SYNTAX;
            return Dec::nan();
        }
        let mut c = Big::zero();
        for chunk in sig.chunks(9) {
            let mut v = 0u32;
            for &d in chunk {
                v = v * 10 + d as u32;
            }
            c = c.shl10(chunk.len() as u64).add_small(v);
        }
        let round = ctx.round;
        finish(neg, c, exp - frac + dropped, sticky, ctx, round)
    }

    /// `decNumberToString` (to-scientific-string).
    pub(crate) fn to_sci_string(self) -> String {
        let sign = if self.neg { "-" } else { "" };
        match self.kind {
            Kind::Inf => return format!("{sign}Infinity"),
            Kind::NaN => return format!("{sign}NaN"),
            Kind::Finite => {}
        }
        let digits = self.coef().to_string();
        let exp = self.exp as i64;
        let adj = exp + digits.len() as i64 - 1;
        if exp <= 0 && adj >= -6 {
            if exp == 0 {
                return format!("{sign}{digits}");
            }
            let point = digits.len() as i64 + exp;
            return if point > 0 {
                let (a, b) = digits.split_at(point as usize);
                format!("{sign}{a}.{b}")
            } else {
                format!("{sign}0.{}{digits}", "0".repeat((-point) as usize))
            };
        }
        let (a, b) = digits.split_at(1);
        let point = if b.is_empty() { "" } else { "." };
        let esign = if adj < 0 { '-' } else { '+' };
        format!("{sign}{a}{point}{b}E{esign}{}", adj.abs())
    }

    /// `decNumberTrim`: removes the trailing zeros of the coefficient that
    /// are fractional, and all of them when the exponent is positive (as
    /// mpost shows: `10e5` prints as `1E+6`, `100000` as `100000`); a zero
    /// gets exponent 0.
    pub(crate) fn trim(self) -> Dec {
        if self.kind != Kind::Finite || self.exp == 0 {
            return self;
        }
        let mut c = self.coef();
        if c == 0 {
            return Dec { exp: 0, ..self };
        }
        let mut exp = self.exp as i64;
        while c.is_multiple_of(10) && exp != 0 {
            c /= 10;
            exp += 1;
        }
        Dec::finite(self.neg, c, exp)
    }

    /// `decNumberToInt32`: the integer, when the exponent is zero and it
    /// fits; otherwise 0 with `Invalid_operation`.
    pub(crate) fn to_i32(self, ctx: &mut Context) -> i32 {
        if self.kind == Kind::Finite && self.exp == 0 {
            let c = self.coef();
            if self.neg && c <= 1 << 31 {
                return (c as i64).wrapping_neg() as i32;
            }
            if !self.neg && c < 1 << 31 {
                return c as i32;
            }
        }
        ctx.status |= INVALID_OPERATION;
        0
    }

    /// `decNumberToUInt32`.
    pub(crate) fn to_u32(self, ctx: &mut Context) -> u32 {
        if self.kind == Kind::Finite && self.exp == 0 {
            let c = self.coef();
            if c <= u32::MAX as u128 && !(self.neg && c != 0) {
                return c as u32;
            }
        }
        ctx.status |= INVALID_OPERATION;
        0
    }

    /// The double nearest to the number (`sscanf` of its string).
    pub(crate) fn to_f64(self) -> f64 {
        match self.kind {
            Kind::NaN => f64::NAN,
            Kind::Inf => {
                if self.neg {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }
            }
            Kind::Finite => self.to_sci_string().parse().unwrap_or(0.0),
        }
    }

    /// mpmathdecimal.w's `decNumberFromDouble`: the double's decimal
    /// expansion to 325 places (`%.325lf`), converted in the context.
    pub(crate) fn from_f64(v: f64, ctx: &mut Context) -> Dec {
        let s = if v.is_nan() {
            "nan".to_string()
        } else if v.is_infinite() {
            if v < 0.0 { "-inf" } else { "inf" }.to_string()
        } else {
            format!("{v:.325}")
        };
        Dec::from_str(&s, ctx)
    }
}

/// Rounds a result to the context: the coefficient `c` at exponent `e`,
/// with `sticky` set when nonzero digits were lost below `c`'s last digit
/// (then `c` has more digits than the precision). Handles subnormal
/// results, zeros out of range, and overflow.
fn finish(neg: bool, c: Big, e: i64, sticky: bool, ctx: &mut Context, round: Rounding) -> Dec {
    let p = ctx.digits as i64;
    let etiny = ctx.etiny();
    if c.is_zero() {
        debug_assert!(!sticky);
        let e2 = e.clamp(etiny, ctx.emax);
        if e2 != e {
            ctx.status |= CLAMPED;
        }
        return Dec::finite(neg, 0, e2);
    }
    let len = c.digits();
    if e + len - 1 < ctx.emin {
        ctx.status |= SUBNORMAL;
        if e < etiny {
            let (q, inexact) = round_off(&c, (etiny - e) as u64, sticky, neg, round);
            ctx.status |= ROUNDED;
            if inexact {
                ctx.status |= INEXACT | UNDERFLOW;
            }
            if q.is_zero() {
                ctx.status |= CLAMPED;
            }
            return Dec::finite(neg, q.to_u128(), etiny);
        }
        debug_assert!(!sticky);
        return Dec::finite(neg, c.to_u128(), e);
    }
    let (mut c, mut e) = (c, e);
    if len > p {
        let (q, inexact) = round_off(&c, (len - p) as u64, sticky, neg, round);
        c = q;
        e += len - p;
        if c.digits() > p {
            c = c.split10(1).0;
            e += 1;
        }
        ctx.status |= ROUNDED;
        if inexact {
            ctx.status |= INEXACT;
        }
    } else {
        debug_assert!(!sticky);
    }
    if e + c.digits() - 1 > ctx.emax {
        ctx.status |= OVERFLOW | INEXACT | ROUNDED;
        let inf = match round {
            Rounding::HalfUp | Rounding::HalfEven => true,
            Rounding::Down => false,
            Rounding::Floor => neg,
            Rounding::Ceiling => !neg,
        };
        return if inf {
            Dec::inf(neg)
        } else {
            Dec::finite(neg, 10u128.pow(p as u32) - 1, ctx.emax - p + 1)
        };
    }
    Dec::finite(neg, c.to_u128(), e)
}

/// The finite number `c * 10^e` when it needs no rounding and is normal
/// (the common case, without big integers).
fn exact_normal(neg: bool, c: u128, e: i64, ctx: &Context) -> Option<Dec> {
    let len = digits_u128(c);
    if c == 0 || len > ctx.digits as i64 {
        return None;
    }
    let adj = e + len - 1;
    (adj >= ctx.emin && adj <= ctx.emax).then(|| Dec::finite(neg, c, e))
}

/// Drops the `k >= 1` last digits of `c` (and the `sticky` ones beyond),
/// rounding: the shortened coefficient, and whether nonzero digits were
/// discarded.
fn round_off(c: &Big, k: u64, sticky: bool, neg: bool, round: Rounding) -> (Big, bool) {
    debug_assert!(k >= 1);
    let (q, ord) = if k as i64 > c.digits() {
        // All digits go, and they are less than half a unit.
        (Big::zero(), Ordering::Less)
    } else {
        let (q, r) = c.split10(k);
        if r.is_zero() && !sticky {
            return (q, false);
        }
        let ord = match r.cmp(&Big::pow10(k - 1).mul_small(5)) {
            Ordering::Equal if sticky => Ordering::Greater,
            o => o,
        };
        (q, ord)
    };
    let up = match round {
        Rounding::HalfUp => ord != Ordering::Less,
        Rounding::HalfEven => ord == Ordering::Greater || (ord == Ordering::Equal && q.is_odd()),
        Rounding::Down => false,
        Rounding::Floor => neg,
        Rounding::Ceiling => !neg,
    };
    (if up { q.add_small(1) } else { q }, true)
}

/// The result of an operation with a NaN operand: the first NaN.
fn nan_operand(a: Dec, b: Dec) -> Dec {
    if a.is_nan() { a } else { b }
}

/// The magnitudes of two finite numbers compared.
fn cmp_mag(a: Dec, b: Dec) -> Ordering {
    match (a.coef() == 0, b.coef() == 0) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Less,
        (false, true) => return Ordering::Greater,
        _ => {}
    }
    let (aa, ab) = (a.adjusted(), b.adjusted());
    if aa != ab {
        return aa.cmp(&ab);
    }
    let d = a.exp as i64 - b.exp as i64;
    if d == 0 {
        return a.coef().cmp(&b.coef());
    }
    if d > 0 {
        a.big().shl10(d as u64).cmp(&b.big())
    } else {
        a.big().cmp(&b.big().shl10((-d) as u64))
    }
}

/// The numerical comparison of two numbers, `None` when one is a NaN.
pub fn compare(a: Dec, b: Dec) -> Option<Ordering> {
    if a.is_nan() || b.is_nan() {
        return None;
    }
    let sgn = |x: Dec| -> i32 {
        if x.is_zero() {
            0
        } else if x.neg {
            -1
        } else {
            1
        }
    };
    if a.is_infinite() || b.is_infinite() {
        let rank = |x: Dec| -> i32 {
            if x.is_infinite() {
                if x.neg { -2 } else { 2 }
            } else {
                0
            }
        };
        let (ra, rb) = (rank(a), rank(b));
        if ra != 0 && rb != 0 {
            return Some(ra.cmp(&rb));
        }
        return Some(if ra != 0 { ra.cmp(&0) } else { 0.cmp(&rb) });
    }
    let (sa, sb) = (sgn(a), sgn(b));
    if sa != sb {
        return Some(sa.cmp(&sb));
    }
    if sa == 0 {
        return Some(Ordering::Equal);
    }
    let m = cmp_mag(a, b);
    Some(if sa < 0 { m.reverse() } else { m })
}

/// `decNumberCompare`: -1, 0 or 1, or a NaN.
pub fn compare_dec(a: Dec, b: Dec) -> Dec {
    match compare(a, b) {
        None => nan_operand(a, b),
        Some(Ordering::Less) => Dec::from_i32(-1),
        Some(Ordering::Equal) => Dec::ZERO,
        Some(Ordering::Greater) => Dec::from_i32(1),
    }
}

/// `decNumberAdd`.
pub fn add(a: Dec, b: Dec, ctx: &mut Context) -> Dec {
    add_signed(a, b, false, ctx)
}

/// `decNumberSubtract`.
pub fn sub(a: Dec, b: Dec, ctx: &mut Context) -> Dec {
    add_signed(a, b, true, ctx)
}

fn add_signed(a: Dec, b: Dec, negate_b: bool, ctx: &mut Context) -> Dec {
    if a.is_nan() || b.is_nan() {
        return nan_operand(a, b);
    }
    let bneg = b.neg ^ negate_b;
    if a.is_infinite() || b.is_infinite() {
        if a.is_infinite() && b.is_infinite() && a.neg != bneg {
            return ctx.invalid();
        }
        return Dec::inf(if a.is_infinite() { a.neg } else { bneg });
    }
    let p = ctx.digits as i64;
    let round = ctx.round;
    let (ae, be) = (a.exp as i64, b.exp as i64);
    let zero_sign = (a.neg && bneg) || (a.neg != bneg && round == Rounding::Floor);
    let (az, bz) = (a.coef() == 0, b.coef() == 0);
    if az && bz {
        return finish(zero_sign, Big::zero(), ae.min(be), false, ctx, round);
    }
    if az || bz {
        // The other operand, at the smaller exponent if it fits.
        let (yneg, y, ze) = if az { (bneg, b, ae) } else { (a.neg, a, be) };
        let ye = y.exp as i64;
        if ye <= ze {
            return finish(yneg, y.big(), ye, false, ctx, round);
        }
        let room = (p - y.ndigits()).max(0);
        let d = ye - ze;
        if d > room {
            ctx.status |= ROUNDED;
        }
        let d = d.min(room);
        return finish(yneg, y.big().shl10(d as u64), ye - d, false, ctx, round);
    }
    // `x` has the larger exponent.
    let (xn, x, yn, y) = if ae >= be {
        (a.neg, a, bneg, b)
    } else {
        (bneg, b, a.neg, a)
    };
    let (xe, ye) = (x.exp as i64, y.exp as i64);
    let d = xe - ye;
    let kk = (p + 2 - x.ndigits()).max(0);
    if d >= kk + y.ndigits() {
        // `y` is less than a unit of the last of the digits kept: it only
        // decides the rounding.
        let xc = x.big().shl10(kk as u64);
        let c = if xn == yn { xc } else { xc.sub_small(1) };
        return finish(xn, c, xe - kk, true, ctx, round);
    }
    if d < 38
        && let Some(xs) = x.coef().checked_mul(10u128.pow(d as u32))
    {
        let yc = y.coef();
        let r = if xn == yn {
            xs.checked_add(yc).map(|c| (xn, c))
        } else if xs > yc {
            Some((xn, xs - yc))
        } else if xs < yc {
            Some((yn, yc - xs))
        } else {
            None
        };
        if let Some((neg, c)) = r
            && let Some(r) = exact_normal(neg, c, ye, ctx)
        {
            return r;
        }
    }
    let xc = x.big().shl10(d as u64);
    let yc = y.big();
    let (neg, c) = if xn == yn {
        (xn, xc.add(&yc))
    } else {
        match xc.cmp(&yc) {
            Ordering::Greater => (xn, xc.sub(&yc)),
            Ordering::Less => (yn, yc.sub(&xc)),
            Ordering::Equal => (zero_sign, Big::zero()),
        }
    };
    finish(neg, c, ye, false, ctx, round)
}

/// `decNumberMultiply`.
pub fn mul(a: Dec, b: Dec, ctx: &mut Context) -> Dec {
    if a.is_nan() || b.is_nan() {
        return nan_operand(a, b);
    }
    let neg = a.neg != b.neg;
    if a.is_infinite() || b.is_infinite() {
        if a.is_zero() || b.is_zero() {
            return ctx.invalid();
        }
        return Dec::inf(neg);
    }
    let e = a.exp as i64 + b.exp as i64;
    let c = match a.coef().checked_mul(b.coef()) {
        Some(c) => {
            if let Some(r) = exact_normal(neg, c, e, ctx) {
                return r;
            }
            Big::from_u128(c)
        }
        None => a.big().mul(&b.big()),
    };
    let round = ctx.round;
    finish(neg, c, e, false, ctx, round)
}

/// `decNumberDivide`.
pub fn div(a: Dec, b: Dec, ctx: &mut Context) -> Dec {
    if a.is_nan() || b.is_nan() {
        return nan_operand(a, b);
    }
    let neg = a.neg != b.neg;
    let round = ctx.round;
    if a.is_infinite() {
        if b.is_infinite() {
            return ctx.invalid();
        }
        return Dec::inf(neg);
    }
    if b.is_infinite() {
        let etiny = ctx.etiny();
        ctx.status |= CLAMPED;
        return Dec::finite(neg, 0, etiny);
    }
    if b.is_zero() {
        if a.is_zero() {
            ctx.status |= DIVISION_UNDEFINED;
            return Dec::nan();
        }
        ctx.status |= DIVISION_BY_ZERO;
        return Dec::inf(neg);
    }
    let ideal = a.exp as i64 - b.exp as i64;
    if a.is_zero() {
        return finish(neg, Big::zero(), ideal, false, ctx, round);
    }
    let p = ctx.digits as i64;
    let s = (p + 1 + b.ndigits() - a.ndigits()).max(0);
    let (mut q, r) = a.big().shl10(s as u64).divmod(&b.big());
    let mut e = ideal - s;
    if r.is_zero() {
        let tz = (q.trailing_zeros() as i64).min(ideal - e);
        if tz > 0 {
            q = q.split10(tz as u64).0;
            e += tz;
        }
        return finish(neg, q, e, false, ctx, round);
    }
    finish(neg, q, e, true, ctx, round)
}

/// `decNumberAbs`.
pub fn abs(a: Dec, ctx: &mut Context) -> Dec {
    if a.is_nan() {
        return a;
    }
    if a.is_infinite() {
        return Dec::inf(false);
    }
    let round = ctx.round;
    finish(false, a.big(), a.exp as i64, false, ctx, round)
}

/// `decNumberPlus` (the number rounded to the context; -0 becomes 0).
pub fn plus(a: Dec, ctx: &mut Context) -> Dec {
    if a.is_nan() {
        return a;
    }
    if a.is_infinite() {
        return a;
    }
    let round = ctx.round;
    let neg = a.neg && a.coef() != 0;
    finish(neg, a.big(), a.exp as i64, false, ctx, round)
}

/// `decNumberMinus`: `0 - a`, the zero with the exponent of `a`.
pub fn minus(a: Dec, ctx: &mut Context) -> Dec {
    if a.kind != Kind::Finite {
        return sub(Dec::ZERO, a, ctx);
    }
    sub(Dec::finite(false, 0, a.exp as i64), a, ctx)
}

/// `decNumberReduce`: plus, then without trailing zeros (a zero gets
/// exponent 0).
pub fn reduce(a: Dec, ctx: &mut Context) -> Dec {
    let r = plus(a, ctx);
    if r.kind != Kind::Finite {
        return r;
    }
    let mut c = r.coef();
    if c == 0 {
        return Dec::finite(a.neg, 0, 0);
    }
    let mut e = r.exp as i64;
    while c.is_multiple_of(10) {
        c /= 10;
        e += 1;
    }
    Dec::finite(r.neg, c, e)
}

/// `decNumberToIntegralValue` with a rounding: the integer near `a`; no
/// flags.
pub fn to_integral_value(a: Dec, round: Rounding) -> Dec {
    if a.kind != Kind::Finite || a.exp >= 0 {
        return a;
    }
    let (q, _) = round_off(&a.big(), (-(a.exp as i64)) as u64, false, a.neg, round);
    Dec::finite(a.neg, q.to_u128(), 0)
}

/// `decNumberRemainder`: `a - b*trunc(a/b)`, with the sign of `a`.
pub fn remainder(a: Dec, b: Dec, ctx: &mut Context) -> Dec {
    if a.is_nan() || b.is_nan() {
        return nan_operand(a, b);
    }
    if a.is_infinite() {
        return ctx.invalid();
    }
    let round = ctx.round;
    if b.is_infinite() {
        return finish(a.neg, a.big(), a.exp as i64, false, ctx, round);
    }
    if b.is_zero() {
        if a.is_zero() {
            ctx.status |= DIVISION_UNDEFINED;
            return Dec::nan();
        }
        return ctx.invalid();
    }
    let p = ctx.digits as i64;
    let e = (a.exp as i64).min(b.exp as i64);
    if !a.is_zero() && a.adjusted() - b.adjusted() > p {
        ctx.status |= DIVISION_IMPOSSIBLE;
        return Dec::nan();
    }
    if a.is_zero() || cmp_mag(a, b) == Ordering::Less {
        let ac = a.big().shl10((a.exp as i64 - e) as u64);
        return finish(a.neg, ac, e, false, ctx, round);
    }
    let ac = a.big().shl10((a.exp as i64 - e) as u64);
    let bc = b.big().shl10((b.exp as i64 - e) as u64);
    let (q, r) = ac.divmod(&bc);
    if q.digits() > p {
        ctx.status |= DIVISION_IMPOSSIBLE;
        return Dec::nan();
    }
    finish(a.neg, r, e, false, ctx, round)
}

/// `decNumberSquareRoot`, correctly rounded half-even.
pub fn sqrt(a: Dec, ctx: &mut Context) -> Dec {
    if a.is_nan() {
        return a;
    }
    let ideal = (a.exp as i64).div_euclid(2);
    if a.is_zero() {
        return finish(a.neg, Big::zero(), ideal, false, ctx, Rounding::HalfEven);
    }
    if a.neg {
        return ctx.invalid();
    }
    if a.is_infinite() {
        return a;
    }
    let p = ctx.digits as i64;
    let e = a.exp as i64;
    let odd = e.rem_euclid(2);
    let c1 = a.big().shl10(odd as u64);
    let e1 = e - odd;
    let t = ((2 * (p + 1) - c1.digits() + 1) / 2).max(0);
    let (mut s, exact) = c1.shl10(2 * t as u64).isqrt();
    let mut er = e1 / 2 - t;
    if exact {
        let tz = (s.trailing_zeros() as i64).min(ideal - er);
        if tz > 0 {
            s = s.split10(tz as u64).0;
            er += tz;
        }
    }
    finish(false, s, er, !exact, ctx, Rounding::HalfEven)
}

// ---------------------------------------------------------------------
// The mathematical functions, correctly rounded by Ziv's strategy:
// approximate with more digits and a bound on the error, until both ends
// of the interval round to the same number.

/// decNumber's restrictions on the mathematical functions: the context
/// within ±999999, and a nonzero finite operand with an adjusted exponent
/// in [-1999997, 999999] (bounds as mpost shows them).
fn math_restrictions(a: Dec, ctx: &mut Context) -> bool {
    if ctx.emax > 999_999 || ctx.emin < -999_999 {
        ctx.status |= INVALID_CONTEXT;
        return false;
    }
    if a.kind == Kind::Finite && a.coef() != 0 {
        let adj = a.adjusted();
        if !(-1_999_997..=999_999).contains(&adj) {
            ctx.status |= INVALID_OPERATION;
            return false;
        }
    }
    true
}

/// Rounds `m * 10^e`, known to within `err` units of `m`, if both ends of
/// the interval round to the same number.
fn ziv(neg: bool, m: &Big, e: i64, err: u32, ctx: &mut Context, round: Rounding) -> Option<Dec> {
    let errb = Big::from_u128(err as u128);
    if m.cmp(&errb) != Ordering::Greater {
        return None;
    }
    let mut c1 = *ctx;
    let mut c2 = *ctx;
    let lo = finish(neg, m.sub(&errb), e, true, &mut c1, round);
    let hi = finish(neg, m.add(&errb), e, true, &mut c2, round);
    if lo != hi {
        return None;
    }
    Some(finish(neg, m.clone(), e, true, ctx, round))
}

thread_local! {
    /// ln 2 and ln 10 to the most digits computed so far.
    static LOG_CONSTS: std::cell::RefCell<(u64, Big, Big)> =
        const { std::cell::RefCell::new((0, Big(Vec::new()), Big(Vec::new()))) };
}

/// `atanh(1/q) * 10^f`, truncated (an error of at most one unit per term).
fn atanh_inv(q: u32, f: u64) -> Big {
    let mut term = Big::pow10(f).divmod_small(q).0;
    let q2 = q * q;
    let mut sum = term.clone();
    let mut k = 1u32;
    loop {
        term = term.divmod_small(q2).0;
        if term.is_zero() {
            break;
        }
        sum = sum.add(&term.divmod_small(2 * k + 1).0);
        k += 1;
    }
    sum
}

/// ln 2 and ln 10 times `10^f`, each within a unit.
fn log_consts(f: u64) -> (Big, Big) {
    LOG_CONSTS.with(|c| {
        let mut c = c.borrow_mut();
        if c.0 < f {
            let g = f + 10;
            let ln2 = atanh_inv(3, g).mul_small(2);
            let ln10 = ln2.mul_small(3).add(&atanh_inv(9, g).mul_small(2));
            *c = (g, ln2, ln10);
        }
        let drop = c.0 - f;
        (c.1.split10(drop).0, c.2.split10(drop).0)
    })
}

/// A signed fixed-point value: magnitude and sign.
type Fix = (bool, Big);

fn fix_add(a: &Fix, b: &Fix) -> Fix {
    if a.0 == b.0 {
        return (a.0, a.1.add(&b.1));
    }
    match a.1.cmp(&b.1) {
        Ordering::Less => (b.0, b.1.sub(&a.1)),
        _ => (a.0, a.1.sub(&b.1)),
    }
}

/// `x * 10^g` truncated toward zero.
fn to_fixed(x: Dec, g: u64) -> Fix {
    let s = x.exp as i64 + g as i64;
    let m = if s >= 0 {
        x.big().shl10(s as u64)
    } else {
        x.big().split10((-s) as u64).0
    };
    (x.neg, m)
}

/// `exp(x) * 10^(f-k)` within 2 units, and `k`; `|x| < 2.4e9`.
fn exp_approx(x: Dec, f: u64) -> (Big, i64) {
    const HALVINGS: u32 = 10;
    let g = f + 12;
    let one = Big::pow10(g);
    let xf = to_fixed(x, g);
    let k = (x.to_f64() / std::f64::consts::LN_10).round() as i64;
    // r = x - k ln 10, with ln 10 to g+10 digits.
    let (_, ln10) = log_consts(g + 10);
    let kl = ln10
        .mul(&Big::from_u128(k.unsigned_abs() as u128))
        .split10(10)
        .0;
    let r = fix_add(&xf, &(k >= 0, kl));
    // exp(|r| / 2^HALVINGS) by its series, then squared.
    let a = r.1.divmod_small(1 << HALVINGS).0;
    let mut sum = one.clone();
    let mut term = one.clone();
    let mut n = 1u32;
    loop {
        term = term.mul(&a).split10(g).0.divmod_small(n).0;
        if term.is_zero() {
            break;
        }
        sum = sum.add(&term);
        n += 1;
    }
    for _ in 0..HALVINGS {
        sum = sum.mul(&sum).split10(g).0;
    }
    if r.0 && !r.1.is_zero() {
        sum = Big::pow10(2 * g).divmod(&sum).0;
    }
    (sum.split10(12).0, k)
}

/// `decNumberExp`, correctly rounded half-even.
pub fn exp(a: Dec, ctx: &mut Context) -> Dec {
    if a.is_nan() {
        return a;
    }
    if !math_restrictions(a, ctx) {
        return Dec::nan();
    }
    if a.is_infinite() {
        return if a.neg { Dec::ZERO } else { a };
    }
    if a.is_zero() {
        return Dec::finite(false, 1, 0);
    }
    let p = ctx.digits as i64;
    let round = Rounding::HalfEven;
    let big_p2 = Big::pow10((p + 2) as u64);
    if a.adjusted() < -(p + 3) {
        // 1 + a, which is within a unit of the last of p+2 digits.
        let c = if a.neg { big_p2.sub_small(1) } else { big_p2 };
        return finish(false, c, -(p + 2), true, ctx, round);
    }
    // Beyond the exponent range: overflow or underflow to zero.
    let ln10 = std::f64::consts::LN_10;
    let v = a.to_f64();
    if v > (ctx.emax + 2) as f64 * ln10 {
        return finish(false, big_p2, 4_000_000_000, true, ctx, round);
    }
    if v < (ctx.etiny() - 2) as f64 * ln10 {
        return finish(false, big_p2, -4_000_000_000, true, ctx, round);
    }
    let mut f = (p + 6) as u64;
    loop {
        let (y, k) = exp_approx(a, f);
        if let Some(r) = ziv(false, &y, k - f as i64, 2, ctx, round) {
            return r;
        }
        f += 20;
    }
}

/// `ln(x) * 10^g` for a positive finite `x`, within `200 + 2g` units.
fn ln_approx(x: Dec, g: u64) -> Fix {
    let len = x.ndigits();
    let adj = x.adjusted();
    // m = x / 10^adj, in [1, 10).
    let m = to_fixed(Dec::finite(false, x.coef(), 1 - len), g).1;
    let one = Big::pow10(g);
    let lead = m.split10(g.saturating_sub(3)).0.to_u128() as f64 / 1000.0;
    let j: u32 = if lead < 1.5 {
        0
    } else if lead < 3.0 {
        1
    } else if lead < 6.0 {
        2
    } else {
        3
    };
    let u = m.divmod_small(1 << j).0;
    // z = (u-1)/(u+1), ln u = 2 atanh z.
    let num = fix_add(&(false, u.clone()), &(true, one.clone()));
    let den = u.add(&one);
    let z = num.1.shl10(g).divmod(&den).0;
    let z2 = z.mul(&z).split10(g).0;
    let mut sum = z.clone();
    let mut term = z;
    let mut k = 1u32;
    loop {
        term = term.mul(&z2).split10(g).0;
        if term.is_zero() {
            break;
        }
        sum = sum.add(&term.divmod_small(2 * k + 1).0);
        k += 1;
    }
    let lnu = (num.0, sum.mul_small(2));
    let (ln2, ln10) = log_consts(g + 10);
    let jl = ln2.mul_small(j).split10(10).0;
    let el = ln10
        .mul(&Big::from_u128(adj.unsigned_abs() as u128))
        .split10(10)
        .0;
    let t = fix_add(&lnu, &(false, jl));
    fix_add(&t, &(adj < 0, el))
}

/// `decNumberLn`, correctly rounded half-even.
pub fn ln(a: Dec, ctx: &mut Context) -> Dec {
    if a.is_nan() {
        return a;
    }
    if !math_restrictions(a, ctx) {
        return Dec::nan();
    }
    if a.neg && !a.is_zero() {
        return ctx.invalid();
    }
    if a.is_zero() {
        return Dec::inf(true);
    }
    if a.is_infinite() {
        return a;
    }
    // ln 1 = 0 exactly (also for 1.000).
    let c = a.coef();
    if a.exp <= 0 && (-(a.exp as i64)) < 39 && c == 10u128.pow((-a.exp) as u32) {
        return Dec::ZERO;
    }
    let p = ctx.digits as i64;
    let mut g = (p + 10) as u64;
    loop {
        let (neg, m) = ln_approx(a, g);
        let err = 200 + 2 * g as u32;
        if let Some(r) = ziv(neg, &m, -(g as i64), err, ctx, Rounding::HalfEven) {
            return r;
        }
        g += 20.max(g / 2);
    }
}

/// `decNumberPower` for an integral exponent `n >= 0` (the only powers
/// MetaPost computes): the specification's algorithm for integer powers
/// (in its appendix on ANSI X3.274), left-to-right binary exponentiation
/// with each product rounded with the context's rounding, then the result
/// rounded to the precision; but with `precision + elength + 2` digits
/// (where `elength` is the number of digits of `n`) instead of `+ 1`, which
/// is what reproduces decNumber's results (the series of `sind` and `cosd`
/// computed with mpost; they are not always correctly rounded).
pub fn power_int(a: Dec, n: u32, ctx: &mut Context) -> Dec {
    if a.is_nan() {
        return a;
    }
    let neg = a.neg && n % 2 == 1;
    if n == 0 {
        if a.is_zero() {
            return ctx.invalid();
        }
        return Dec::finite(false, 1, 0);
    }
    if a.is_infinite() {
        return Dec::inf(neg);
    }
    if a.is_zero() {
        return Dec::finite(neg, 0, 0);
    }
    let round = ctx.round;
    let w = ctx.digits as i64 + digits_u32(n) + 2;
    let x = a.big();
    let xe = a.exp as i64;
    let (mut c, mut e) = (Big::from_u128(1), 0i64);
    let mut inexact = false;
    let mut mul_w = |c: &Big, e: i64, y: &Big, ye: i64| -> (Big, i64) {
        let r = c.mul(y);
        let len = r.digits();
        if len > w {
            let (mut q, lost) = round_off(&r, (len - w) as u64, false, false, round);
            let mut e2 = e + ye + len - w;
            if q.digits() > w {
                q = q.split10(1).0;
                e2 += 1;
            }
            inexact |= lost;
            (q, e2)
        } else {
            (r, e + ye)
        }
    };
    let top = 31 - n.leading_zeros();
    for bit in (0..=top).rev() {
        if (n >> bit) & 1 == 1 {
            (c, e) = mul_w(&c, e, &x, xe);
        }
        if bit > 0 {
            let c2 = c.clone();
            (c, e) = mul_w(&c, e, &c2, e);
        }
    }
    if inexact {
        ctx.status |= INEXACT | ROUNDED;
    }
    finish(neg, c, e, false, ctx, round)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(digits: i32) -> Context {
        Context {
            digits,
            ..Context::base()
        }
    }

    fn d(s: &str) -> Dec {
        let mut c = ctx(38);
        let r = Dec::from_str(s, &mut c);
        assert_eq!(c.status & !(ROUNDED | INEXACT), 0, "{s}");
        r
    }

    fn check(got: Dec, want: &str) {
        assert_eq!(got.to_sci_string(), want);
    }

    #[test]
    fn big_integers() {
        let a = Big::from_u128(123_456_789_012_345_678_901_234_567_890);
        let b = Big::from_u128(987_654_321_987);
        let (q, r) = a.divmod(&b);
        assert_eq!(q.mul(&b).add(&r), a);
        assert_eq!(r.cmp(&b), Ordering::Less);
        let p = a.mul(&a).mul(&a);
        let (q, r) = p.divmod(&a);
        assert_eq!((q, r.is_zero()), (a.mul(&a), true));
        assert_eq!(Big::pow10(20).isqrt(), (Big::pow10(10), true));
        assert_eq!(Big::from_u128(99).isqrt(), (Big::from_u128(9), false));
        assert_eq!(Big::from_u128(1200).trailing_zeros(), 2);
        let (q, r) = Big::from_u128(123_456_789_012).split10(4);
        assert_eq!((q.to_u128(), r.to_u128()), (12_345_678, 9012));
        assert_eq!(Big::from_u128(5).shl10(12).to_u128(), 5_000_000_000_000);
    }

    #[test]
    fn conversions() {
        // The examples of the specification's to-scientific-string.
        for (c, e, s) in [
            (123, 0, "123"),
            (123, 1, "1.23E+3"),
            (123, 3, "1.23E+5"),
            (123, -1, "12.3"),
            (123, -5, "0.00123"),
            (123, -10, "1.23E-8"),
            (0, 0, "0"),
            (0, -2, "0.00"),
            (0, 2, "0E+2"),
            (5, -6, "0.000005"),
            (50, -7, "0.0000050"),
            (5, -7, "5E-7"),
        ] {
            check(Dec::finite(false, c, e), s);
        }
        check(Dec::finite(true, 123, -12), "-1.23E-10");
        check(Dec::finite(true, 0, 0), "-0");
        check(Dec::inf(true), "-Infinity");
        let mut c = ctx(9);
        check(Dec::from_str("12.70", &mut c), "12.70");
        check(Dec::from_str("017.", &mut c), "17");
        check(Dec::from_str(".5", &mut c), "0.5");
        check(Dec::from_str("0.73e-7", &mut c), "7.3E-8");
        check(Dec::from_str("-infinity", &mut c), "-Infinity");
        assert_eq!(c.status, 0);
        check(Dec::from_str("1.234567891", &mut c), "1.23456789");
        assert_eq!(c.status, INEXACT | ROUNDED);
        c.status = 0;
        check(Dec::from_str("1.000000000", &mut c), "1.00000000");
        assert_eq!(c.status, ROUNDED);
        c.status = 0;
        assert!(Dec::from_str("1e+", &mut c).is_nan());
        assert_eq!(c.status, CONVERSION_SYNTAX);
        // Trim, as mpost prints.
        check(d("1.50e5").trim(), "1.5E+5");
        check(d("100000").trim(), "100000");
        check(d("1200e-1").trim(), "120");
        check(d("0.000").trim(), "0");
        check(d("5.0e-7").trim(), "5E-7");
        let mut c = ctx(34);
        check(
            Dec::from_f64(0.1, &mut c),
            "0.1000000000000000055511151231257827",
        );
        check(
            Dec::from_f64(1.0 / 64.0, &mut c),
            "0.01562500000000000000000000000000000",
        );
        c.status = 0;
        assert_eq!(d("12").to_i32(&mut c), 12);
        assert_eq!(d("12.0").to_i32(&mut c), 0);
        assert_eq!(c.status, INVALID_OPERATION);
        assert_eq!(d("-2147483648").to_i32(&mut c), i32::MIN);
        assert_eq!(d("1.25E+2").to_f64(), 125.0);
    }

    #[test]
    fn arithmetic() {
        let mut c = ctx(9);
        check(add(d("12"), d("7.00"), &mut c), "19.00");
        check(add(d("1E+2"), d("1E+4"), &mut c), "1.01E+4");
        check(sub(d("1.3"), d("1.07"), &mut c), "0.23");
        check(sub(d("1.3"), d("1.30"), &mut c), "0.00");
        check(sub(d("-0"), d("0"), &mut c), "-0");
        check(
            add(d("0.4444444444"), d("0.5555555555"), &mut c),
            "1.00000000",
        );
        check(add(d("1E+20"), d("-1E-20"), &mut c), "1.00000000E+20");
        check(add(d("1E+5"), d("0E-3"), &mut c), "100000.000");
        check(add(d("1E+5"), d("0E-30"), &mut c), "100000.000");
        check(mul(d("1.20"), d("3"), &mut c), "3.60");
        check(mul(d("0.9"), d("-0"), &mut c), "-0.0");
        check(mul(d("654321"), d("654321"), &mut c), "4.28135971E+11");
        for (a, b, r) in [
            ("1", "3", "0.333333333"),
            ("2", "3", "0.666666667"),
            ("5", "2", "2.5"),
            ("1", "10", "0.1"),
            ("12", "12", "1"),
            ("8.00", "2", "4.00"),
            ("2.400", "2.0", "1.20"),
            ("1000", "100", "10"),
            ("1000", "1", "1000"),
            ("2.40E+6", "2", "1.20E+6"),
        ] {
            check(div(d(a), d(b), &mut c), r);
        }
        check(remainder(d("10"), d("6"), &mut c), "4");
        check(remainder(d("10.0"), d("6"), &mut c), "4.0");
        check(remainder(d("3.6"), d("1.3"), &mut c), "1.0");
        check(remainder(d("-1"), d("3"), &mut c), "-1");
        check(remainder(d("1"), d("0.3"), &mut c), "0.1");
        check(to_integral_value(d("-3.7"), Rounding::Floor), "-4");
        check(to_integral_value(d("3.7"), Rounding::Floor), "3");
        check(to_integral_value(d("1E+2"), Rounding::Floor), "1E+2");
        check(reduce(d("1.200"), &mut c), "1.2");
        check(reduce(d("120E+1"), &mut c), "1.2E+3");
        assert_eq!(compare(d("2.1"), d("2.10")), Some(Ordering::Equal));
        assert_eq!(compare(d("-3"), d("2.1")), Some(Ordering::Less));
        assert_eq!(compare(d("1E+3"), d("999.9")), Some(Ordering::Greater));
        // Overflow and underflow.
        let mut c = Context {
            emax: 999,
            emin: -999,
            ..ctx(9)
        };
        check(mul(d("1E+999"), d("10"), &mut c), "Infinity");
        assert_eq!(c.status, OVERFLOW | INEXACT | ROUNDED);
        c.status = 0;
        check(div(d("1E-999"), d("10"), &mut c), "1E-1000");
        assert_eq!(c.status, SUBNORMAL);
        c.status = 0;
        check(div(d("1E-999"), d("3"), &mut c), "3.3333333E-1000");
        check(div(d("1E-1007"), d("3"), &mut c), "0E-1007");
        assert_eq!(
            c.status,
            SUBNORMAL | UNDERFLOW | INEXACT | ROUNDED | CLAMPED
        );
    }

    #[test]
    fn square_roots() {
        let mut c = ctx(9);
        for (a, r) in [
            ("0", "0"),
            ("-0", "-0"),
            ("0.39", "0.624499800"),
            ("100", "10"),
            ("1", "1"),
            ("1.0", "1.0"),
            ("1.00", "1.0"),
            ("7", "2.64575131"),
            ("10", "3.16227766"),
            ("0.0001", "0.01"),
            ("1E-7", "0.000316227766"),
            ("4E+2", "2E+1"),
        ] {
            check(sqrt(d(a), &mut c), r);
        }
        assert!(sqrt(d("-1"), &mut c).is_nan());
        let mut c = ctx(34);
        check(sqrt(d("2"), &mut c), "1.414213562373095048801688724209698");
    }

    #[test]
    fn exponentials_and_logarithms() {
        let mut c = Context {
            emax: 999_999,
            emin: -999_999,
            ..ctx(9)
        };
        for (a, r) in [
            ("-1", "0.367879441"),
            ("0", "1"),
            ("1", "2.71828183"),
            ("0.693147181", "2.00000000"),
            ("-Infinity", "0"),
            ("+Infinity", "Infinity"),
        ] {
            check(exp(d(a), &mut c), r);
        }
        for (a, r) in [
            ("1.000", "0"),
            ("2.71828183", "1.00000000"),
            ("10", "2.30258509"),
            ("+Infinity", "Infinity"),
            ("0", "-Infinity"),
        ] {
            check(ln(d(a), &mut c), r);
        }
        c.digits = 34;
        check(exp(d("1"), &mut c), "2.718281828459045235360287471352662");
        check(ln(d("2"), &mut c), "0.6931471805599453094172321214581766");
        check(
            exp(d("2302585"), &mut c),
            "9.111989258463147766029508430265990E+999999",
        );
        check(
            exp(d("-1E-40"), &mut c),
            "1.000000000000000000000000000000000",
        );
        check(
            exp(d("-2302586"), &mut c),
            "4.0373120592713455653348246065705E-1000001",
        );
        assert!(ln(d("1E+1000000"), &mut c).is_nan());
        assert!(ln(d("1E-1999998"), &mut c).is_nan());
        check(
            ln(d("1E-1999997"), &mut c),
            "-4605163.278232812385898930855394364",
        );
    }

    #[test]
    fn integer_powers() {
        let mut c = ctx(9);
        check(power_int(d("2"), 10, &mut c), "1024");
        check(power_int(d("1.1"), 2, &mut c), "1.21");
        check(power_int(d("10"), 9, &mut c), "1.00000000E+9");
        check(power_int(d("-2"), 3, &mut c), "-8");
        check(power_int(d("0.5"), 0, &mut c), "1");
        check(power_int(d("1.000000001"), 1000, &mut c), "1.00000100");
        c.digits = 34;
        check(
            power_int(d("3.1415926535"), 67, &mut c),
            "2037236598958800537182519287351165",
        );
    }

    /// Runs the specification's testcases (dectest, not in the repository:
    /// `DECTEST_DIR=... cargo test -p retex-mp dectest -- --ignored`), for
    /// the operations and contexts retex supports.
    #[test]
    #[ignore = "needs the dectest files in DECTEST_DIR"]
    fn dectest() {
        let Ok(dir) = std::env::var("DECTEST_DIR") else {
            eprintln!("DECTEST_DIR is not set: skipped");
            return;
        };
        let files = [
            "abs",
            "add",
            "base",
            "compare",
            "divide",
            "exp",
            "ln",
            "minus",
            "multiply",
            "plus",
            "power",
            "reduce",
            "remainder",
            "squareroot",
            "subtract",
            "tointegral",
            "trim",
        ];
        let flag = |name: &str| -> Option<u32> {
            Some(match name.to_ascii_lowercase().as_str() {
                "clamped" => CLAMPED,
                "conversion_syntax" => CONVERSION_SYNTAX,
                "division_by_zero" => DIVISION_BY_ZERO,
                "division_impossible" => DIVISION_IMPOSSIBLE,
                "division_undefined" => DIVISION_UNDEFINED,
                "inexact" => INEXACT,
                "invalid_context" => INVALID_CONTEXT,
                "invalid_operation" => INVALID_OPERATION,
                "overflow" => OVERFLOW,
                "rounded" => ROUNDED,
                "subnormal" => SUBNORMAL,
                "underflow" => UNDERFLOW,
                _ => return None,
            })
        };
        let (mut run, mut failed) = (0, 0);
        for f in files {
            let text = std::fs::read_to_string(format!("{dir}/{f}.decTest")).unwrap();
            let mut ctx = Context::base();
            let (mut supported, mut extended) = (true, true);
            for line in text.lines() {
                let line = line.split("--").next().unwrap().trim();
                if line.is_empty() {
                    continue;
                }
                if let Some((k, v)) = line.split_once(':') {
                    let v = v.trim();
                    match k.trim().to_ascii_lowercase().as_str() {
                        "precision" => ctx.digits = v.parse().unwrap(),
                        "maxexponent" => ctx.emax = v.parse().unwrap(),
                        "minexponent" => ctx.emin = v.parse().unwrap(),
                        "extended" => extended = v == "1",
                        "clamp" => supported = v == "0",
                        "rounding" => {
                            ctx.round = match v {
                                "half_up" => Rounding::HalfUp,
                                "half_even" => Rounding::HalfEven,
                                "down" => Rounding::Down,
                                "floor" => Rounding::Floor,
                                "ceiling" => Rounding::Ceiling,
                                _ => Rounding::Down,
                            };
                            if !matches!(v, "half_up" | "half_even" | "down" | "floor" | "ceiling")
                            {
                                supported = false;
                            } else if k.trim() == "rounding" {
                                supported = true;
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
                if !supported || !extended || ctx.digits > MAX_DIGITS || line.contains('#') {
                    continue;
                }
                // id op operands -> result flags
                let mut toks = Vec::new();
                let mut rest = line;
                while !rest.is_empty() {
                    rest = rest.trim_start();
                    if rest.is_empty() {
                        break;
                    }
                    let q = rest.as_bytes()[0];
                    if q == b'\'' || q == b'"' {
                        let Some(end) = rest[1..].find(q as char) else {
                            toks.clear();
                            break;
                        };
                        let end = end + 1;
                        toks.push(rest[1..end].to_string());
                        rest = &rest[end + 1..];
                    } else {
                        let end = rest.find(' ').unwrap_or(rest.len());
                        toks.push(rest[..end].to_string());
                        rest = &rest[end..];
                    }
                }
                let payload = |t: &String| {
                    let t = t.to_ascii_lowercase();
                    t.find("nan")
                        .is_some_and(|i| t[i + 3..].starts_with(|c: char| c.is_ascii_digit()))
                };
                if toks.iter().any(payload) {
                    continue;
                }
                let Some(arrow) = toks.iter().position(|t| t == "->") else {
                    continue;
                };
                let (id, op) = (&toks[0], toks[1].to_ascii_lowercase());
                let args = &toks[2..arrow];
                let want = &toks[arrow + 1];
                let mut want_flags = 0;
                let mut ok_flags = true;
                for t in &toks[arrow + 2..] {
                    match flag(t) {
                        Some(f) => want_flags |= f,
                        None => ok_flags = false,
                    }
                }
                if !ok_flags
                    || args.iter().any(|a| a.to_ascii_lowercase().contains("snan"))
                    || want.to_ascii_lowercase().contains("snan")
                {
                    continue;
                }
                // Operands, converted exactly.
                let mut exact = Context {
                    digits: MAX_DIGITS,
                    emax: 999_999_999,
                    emin: -999_999_999,
                    ..Context::base()
                };
                let ops: Vec<Dec> = args.iter().map(|a| Dec::from_str(a, &mut exact)).collect();
                if exact.status & (ROUNDED | INEXACT | CONVERSION_SYNTAX) != 0
                    || args.iter().any(|a| {
                        a.chars().filter(|c| c.is_ascii_digit()).count() > 38 && !a.contains('e')
                    })
                {
                    continue;
                }
                let mut c = ctx;
                c.status = 0;
                let r = match op.as_str() {
                    "add" => add(ops[0], ops[1], &mut c),
                    "subtract" => sub(ops[0], ops[1], &mut c),
                    "multiply" => mul(ops[0], ops[1], &mut c),
                    "divide" => div(ops[0], ops[1], &mut c),
                    "remainder" => remainder(ops[0], ops[1], &mut c),
                    "squareroot" => sqrt(ops[0], &mut c),
                    "abs" => abs(ops[0], &mut c),
                    "plus" => plus(ops[0], &mut c),
                    "minus" => minus(ops[0], &mut c),
                    "reduce" => reduce(ops[0], &mut c),
                    "trim" => ops[0].trim(),
                    "tointegral" => to_integral_value(ops[0], c.round),
                    "compare" => compare_dec(ops[0], ops[1]),
                    "tosci" => {
                        c.status = 0;
                        Dec::from_str(&args[0], &mut c)
                    }
                    "exp" | "ln" => {
                        if c.emax > 999_999 || c.emin < -999_999 {
                            continue;
                        }
                        if op == "exp" {
                            exp(ops[0], &mut c)
                        } else {
                            ln(ops[0], &mut c)
                        }
                    }
                    "power" => {
                        let n = ops[1];
                        if n.is_special() || n.neg || n.exp != 0 || n.coef() > 100_000 {
                            continue;
                        }
                        power_int(ops[0], n.coef() as u32, &mut c)
                    }
                    _ => continue,
                };
                if op == "tosci" && exact.status != 0 {
                    continue;
                }
                run += 1;
                let got = r.to_sci_string();
                let want_s = if want.eq_ignore_ascii_case("nan") {
                    "NaN".to_string()
                } else {
                    want.clone()
                };
                if got != want_s || c.status != want_flags {
                    failed += 1;
                    if failed <= 60 {
                        eprintln!(
                            "{f} {id}: {op} {args:?} -> {got} {:x} (want {want_s} {want_flags:x}) p={} emax={}",
                            c.status, c.digits, c.emax
                        );
                    }
                }
            }
        }
        eprintln!("dectest: {run} run, {failed} failed");
        assert_eq!(failed, 0);
    }
}
