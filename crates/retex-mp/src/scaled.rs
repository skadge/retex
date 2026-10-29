//! MetaPost's scaled arithmetic (`mpmath.w`): 32-bit fixed-point numbers.
//!
//! A `scaled` number is a multiple of 2^-16, a `fraction` of 2^-28 and an
//! `angle` of 2^-20 degrees. The routines are those of `mpmath.w`, bit for
//! bit: they compute with doubles where MetaPost does, and correct the last
//! bit the same way. Each one that can overflow sets `arith_error`.

/// 2^16, represents 1.00000.
pub const UNITY: i32 = 0x10000;
/// 2.00000.
pub const TWO: i32 = 2 * UNITY;
/// 3.00000.
pub const THREE: i32 = 3 * UNITY;
/// 0.50000.
pub const HALF_UNIT: i32 = UNITY / 2;
/// 0.75000.
pub const THREE_QUARTER_UNIT: i32 = 3 * (UNITY / 4);
/// 2^31-1, the largest value that MetaPost likes.
pub const EL_GORDO: i32 = 0x7fff_ffff;
/// EL_GORDO / 3.
pub const ONE_THIRD_EL_GORDO: i32 = 0o5252525252;
/// 2^27, represents 0.50000000 as a fraction.
pub const FRACTION_HALF: i32 = 0o1000000000;
/// 2^28, represents 1.00000000 as a fraction.
pub const FRACTION_ONE: i32 = 0o2000000000;
/// 2^29.
pub const FRACTION_TWO: i32 = 0o4000000000;
/// 3 * 2^28.
pub const FRACTION_THREE: i32 = 0o6000000000;
/// 2^30.
pub const FRACTION_FOUR: i32 = 0o10000000000;
/// 45 * 2^20.
pub const FORTY_FIVE_DEG: i32 = 0o264000000;
/// 90 * 2^20.
pub const NINETY_DEG: i32 = 0o550000000;
/// 180 * 2^20.
pub const ONE_EIGHTY_DEG: i32 = 0o1320000000;
/// 360 * 2^20.
pub const THREE_SIXTY_DEG: i32 = 0o2640000000;
/// A fraction approximation to 7/3.
pub const COEF_BOUND: i32 = 0o4525252525;
/// A fraction coefficient less than this is zeroed.
pub const FRACTION_THRESHOLD: i32 = 2685;
/// Half of [`FRACTION_THRESHOLD`].
pub const HALF_FRACTION_THRESHOLD: i32 = 1342;
/// A scaled coefficient less than this is zeroed.
pub const SCALED_THRESHOLD: i32 = 8;
/// Half of [`SCALED_THRESHOLD`].
pub const HALF_SCALED_THRESHOLD: i32 = 4;
/// An angle this small is taken as zero.
pub const NEAR_ZERO_ANGLE: i32 = 26844;
/// `p_over_v` threshold of the linear equations.
pub const P_OVER_V_THRESHOLD: i32 = 0x80000;
/// Threshold of equations.
pub const EQUATION_THRESHOLD: i32 = 64;
/// Threshold of TFM warnings.
pub const TFM_WARN_THRESHOLD: i32 = 4096;

const TWEXP31: f64 = 2147483648.0;
const TWEXP28: f64 = 268435456.0;
const TWEXP16: f64 = 65536.0;
const TWEXP_16: f64 = 1.0 / 65536.0;
const TWEXP_28: f64 = 1.0 / 268435456.0;

/// `halfp`: halving a value known to be nonnegative (as unsigned).
pub fn halfp(a: i32) -> i32 {
    ((a as u32) >> 1) as i32
}

/// `odd`.
pub fn odd(a: i64) -> bool {
    a.abs() % 2 == 1
}

/// The scaled number nearest to `x`, as `printf("%.5f")` and MetaPost's
/// output: rounded to five digits, with the digits needed to read it back.
pub fn to_string(mut s: i32) -> String {
    let mut out = String::new();
    if s < 0 {
        out.push('-');
        s = s.wrapping_neg();
    }
    out.push_str(&(s / UNITY).to_string());
    let mut s = 10 * (s % UNITY) + 5;
    if s != 5 {
        let mut delta = 10;
        out.push('.');
        loop {
            if delta > UNITY {
                s = s + 0o100000 - (delta / 2); // round the final digit
            }
            out.push((b'0' + (s / UNITY) as u8) as char);
            s = 10 * (s % UNITY);
            delta *= 10;
            if s <= delta {
                break;
            }
        }
    }
    out
}

/// `slow_add`: `x+y`, checked for overflow.
pub fn slow_add(x: i32, y: i32, arith_error: &mut bool) -> i32 {
    if x >= 0 {
        if y <= EL_GORDO - x {
            x + y
        } else {
            *arith_error = true;
            EL_GORDO
        }
    } else if -y <= EL_GORDO + x {
        x + y
    } else {
        *arith_error = true;
        -EL_GORDO
    }
}

/// `make_fraction`: `floor(2^28 p/q + 1/2)` (`q` is not zero).
pub fn make_fraction(p: i32, q: i32, arith_error: &mut bool) -> i32 {
    make_with(TWEXP28, p, q, arith_error)
}

/// `make_scaled`: `floor(2^16 p/q + 1/2)` (`q` is not zero).
pub fn make_scaled(p: i32, q: i32, arith_error: &mut bool) -> i32 {
    make_with(TWEXP16, p, q, arith_error)
}

fn make_with(scale: f64, p: i32, q: i32, arith_error: &mut bool) -> i32 {
    let mut d = scale * p as f64 / q as f64;
    if (p ^ q) >= 0 {
        d += 0.5;
        if d >= TWEXP31 {
            *arith_error = true;
            return EL_GORDO;
        }
        let mut i = d as i32;
        if d == i as f64
            && ((if q > 0 { -q } else { q }) & 0o77777).wrapping_mul(((i & 0o37777) << 1) - 1)
                & 0o4000
                != 0
        {
            i -= 1;
        }
        i
    } else {
        d -= 0.5;
        if d <= -TWEXP31 {
            *arith_error = true;
            return -EL_GORDO;
        }
        let mut i = d as i32;
        if d == i as f64
            && ((if q > 0 { q } else { -q }) & 0o77777).wrapping_mul(((i & 0o37777) << 1) + 1)
                & 0o4000
                != 0
        {
            i += 1;
        }
        i
    }
}

/// `take_fraction`: `floor(p f/2^28 + 1/2)`, `f` a fraction.
pub fn take_fraction(p: i32, q: i32, arith_error: &mut bool) -> i32 {
    take_with(TWEXP_28, p, q, arith_error)
}

/// `take_scaled`: `floor(p f/2^16 + 1/2)`, `f` a scaled number.
pub fn take_scaled(p: i32, q: i32, arith_error: &mut bool) -> i32 {
    take_with(TWEXP_16, p, q, arith_error)
}

fn take_with(scale: f64, p: i32, q: i32, arith_error: &mut bool) -> i32 {
    let mut d = p as f64 * q as f64 * scale;
    let low = (p & 0o77777).wrapping_mul(q & 0o77777);
    if (p ^ q) >= 0 {
        d += 0.5;
        if d >= TWEXP31 {
            if d != TWEXP31 || (low & 0o40000) == 0 {
                *arith_error = true;
            }
            return EL_GORDO;
        }
        let mut i = d as i32;
        if d == i as f64 && (low & 0o40000) != 0 {
            i -= 1;
        }
        i
    } else {
        d -= 0.5;
        let low = (-(p & 0o77777)).wrapping_mul(q & 0o77777);
        if d <= -TWEXP31 {
            if d != -TWEXP31 || (low & 0o40000) == 0 {
                *arith_error = true;
            }
            return -EL_GORDO;
        }
        let mut i = d as i32;
        if d == i as f64 && (low & 0o40000) != 0 {
            i += 1;
        }
        i
    }
}

/// `round_decimals`: the scaled value of the decimal fraction `.d0d1...`
/// (the digits as ASCII).
pub fn round_decimals(digits: &[u8]) -> i32 {
    let mut a: u32 = 0;
    for l in (0..digits.len()).rev() {
        if l < 16 {
            a = (a + (digits[l] - b'0') as u32 * TWO as u32) / 10;
        }
    }
    halfp((a + 1) as i32)
}

/// `velocity`: MetaPost's fudge factor for the first control point of a
/// curve leaving at angle θ and arriving at angle φ, given their sines and
/// cosines as fractions and the tension `t` (scaled).
pub fn velocity(st: i32, ct: i32, sf: i32, cf: i32, t: i32, ae: &mut bool) -> i32 {
    let acc = take_fraction(st - sf / 16, sf - st / 16, ae);
    let acc = take_fraction(acc, ct - cf, ae);
    let mut num = FRACTION_TWO + take_fraction(acc, 379625062, ae);
    let denom =
        FRACTION_THREE + take_fraction(ct, 497706707, ae) + take_fraction(cf, 307599661, ae);
    if t != UNITY {
        num = make_scaled(num, t, ae);
    }
    if num / 4 >= denom {
        FRACTION_FOUR
    } else {
        make_fraction(num, denom, ae)
    }
}

/// `ab_vs_cd`: the sign of `ab - cd`, computed exactly.
#[allow(clippy::manual_swap)] // as in `mpmath.w`
pub fn ab_vs_cd(a: i32, b: i32, c: i32, d: i32) -> i32 {
    let (mut a, mut b, mut c, mut d) = (a, b, c, d);
    if a < 0 {
        a = -a;
        b = -b;
    }
    if c < 0 {
        c = -c;
        d = -d;
    }
    if d <= 0 {
        if b >= 0 {
            return if (a == 0 || b == 0) && (c == 0 || d == 0) {
                0
            } else {
                1
            };
        }
        if d == 0 {
            return if a == 0 { 0 } else { -1 };
        }
        let q = a;
        a = c;
        c = q;
        let q = -b;
        b = -d;
        d = q;
    } else if b <= 0 {
        if b < 0 && a > 0 {
            return -1;
        }
        return if c == 0 { 0 } else { -1 };
    }
    loop {
        let q = a / d;
        let r = c / b;
        if q != r {
            return if q > r { 1 } else { -1 };
        }
        let q = a % d;
        let r = c % b;
        if r == 0 {
            return if q != 0 { 1 } else { 0 };
        }
        if q == 0 {
            return -1;
        }
        a = b;
        b = q;
        c = d;
        d = r;
    }
}

/// `crossing_point`: the fraction `t` in [0,1] where the quadratic
/// Bernstein polynomial B(a,b,c;t) goes from positive to negative, or
/// `FRACTION_ONE+1` if there is none.
pub fn crossing_point(a: i32, b: i32, c: i32) -> i32 {
    const NO: i32 = FRACTION_ONE + 1;
    if a < 0 {
        return 0;
    }
    if c >= 0 {
        if b >= 0 {
            if c > 0 || (a == 0 && b == 0) {
                return NO;
            }
            return FRACTION_ONE;
        }
        if a == 0 {
            return 0;
        }
    } else if a == 0 && b <= 0 {
        return 0;
    }
    let mut d = 1;
    let mut x0 = a;
    let mut x1 = a - b;
    let mut x2 = b - c;
    loop {
        let x = (x1 + x2) / 2;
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
                    return NO;
                }
                x1 = x;
                d = d + d + 1;
            }
        }
        if d >= FRACTION_ONE {
            break;
        }
    }
    d - FRACTION_ONE
}

/// `round_unscaled`: a scaled number rounded to an integer.
pub fn round_unscaled(x: i32) -> i32 {
    if x >= 32768 {
        1 + ((x - 32768) / 65536)
    } else if x >= -32768 {
        0
    } else {
        -(1 + ((-(x + 1) - 32768) / 65536))
    }
}

/// `fraction_to_round_scaled`: a fraction rounded to a scaled number.
pub fn fraction_to_round_scaled(x: i32) -> i32 {
    if x >= 2048 {
        1 + ((x - 2048) / 4096)
    } else if x >= -2048 {
        0
    } else {
        -(1 + ((-(x + 1) - 2048) / 4096))
    }
}

/// `square_rt` of a positive scaled number (the caller handles `x <= 0`).
pub fn square_rt(x: i32) -> i32 {
    let mut x = x;
    let mut k: i32 = 23;
    let mut q: i32 = 2;
    while x < FRACTION_TWO {
        k -= 1;
        x = x + x + x + x;
    }
    let mut y: i32;
    if x < FRACTION_FOUR {
        y = 0;
    } else {
        x -= FRACTION_FOUR;
        y = 1;
    }
    loop {
        x += x;
        y += y;
        if x >= FRACTION_FOUR {
            x -= FRACTION_FOUR;
            y += 1;
        }
        x += x;
        y = y + y - q;
        q += q;
        if x >= FRACTION_FOUR {
            x -= FRACTION_FOUR;
            y += 1;
        }
        if y > q {
            y -= q;
            q += 2;
        } else if y <= 0 {
            q -= 2;
            y += q;
        }
        k -= 1;
        if k == 0 {
            break;
        }
    }
    halfp(q)
}

/// `pyth_add`: sqrt(a^2+b^2).
pub fn pyth_add(a: i32, b: i32, ae: &mut bool) -> i32 {
    let mut a = a.wrapping_abs();
    let mut b = b.wrapping_abs();
    if a < b {
        std::mem::swap(&mut a, &mut b);
    }
    if b > 0 {
        let big = if a < FRACTION_TWO {
            false
        } else {
            a /= 4;
            b /= 4;
            true
        };
        loop {
            let r = make_fraction(b, a, ae);
            let r = take_fraction(r, r, ae);
            if r == 0 {
                break;
            }
            let r = make_fraction(r, FRACTION_FOUR + r, ae);
            a += take_fraction(a + a, r, ae);
            b = take_fraction(b, r, ae);
        }
        if big {
            if a < FRACTION_TWO {
                a = a + a + a + a;
            } else {
                *ae = true;
                a = EL_GORDO;
            }
        }
    }
    a
}

/// `pyth_sub`: sqrt(a^2-b^2) for |a| > |b| (the caller handles the rest).
pub fn pyth_sub(a: i32, b: i32, ae: &mut bool) -> i32 {
    let mut a = a.wrapping_abs();
    let mut b = b.wrapping_abs();
    let big = if a < FRACTION_FOUR {
        false
    } else {
        a = halfp(a);
        b = halfp(b);
        true
    };
    loop {
        let r = make_fraction(b, a, ae);
        let r = take_fraction(r, r, ae);
        if r == 0 {
            break;
        }
        let r = make_fraction(r, FRACTION_FOUR - r, ae);
        a -= take_fraction(a + a, r, ae);
        b = take_fraction(b, r, ae);
    }
    if big {
        a *= 2;
    }
    a
}

const SPEC_LOG: [i32; 29] = [
    0, 93032640, 38612034, 17922280, 8662214, 4261238, 2113709, 1052693, 525315, 262400, 131136,
    65552, 32772, 16385, 8192, 4096, 2048, 1024, 512, 256, 128, 64, 32, 16, 8, 4, 2, 1, 1,
];

fn two_to_the(k: i32) -> i32 {
    1 << k as u32
}

/// `m_log`: 2^8 ln(x) of a positive scaled number, scaled (the caller
/// handles `x <= 0`).
pub fn m_log(x: i32) -> i32 {
    let mut x = x;
    let mut y: i32 = 1302456956 + 4 - 100;
    let mut z: i32 = 27595 + 6553600;
    while x < FRACTION_FOUR {
        x *= 2;
        y -= 93032639;
        z -= 48782;
    }
    y += z / UNITY;
    let mut k = 2;
    while x > FRACTION_FOUR + 4 {
        let mut z = ((x - 1) / two_to_the(k)) + 1;
        while x < FRACTION_FOUR + z {
            z = halfp(z + 1);
            k += 1;
        }
        y += SPEC_LOG[k as usize];
        x -= z;
    }
    y / 8
}

/// `m_exp`: exp(x/2^8), scaled.
pub fn m_exp(x: i32, ae: &mut bool) -> i32 {
    if x > 174436200 {
        *ae = true;
        return EL_GORDO;
    }
    if x < -197694359 {
        return 0;
    }
    let (mut y, mut z);
    if x <= 0 {
        z = -8 * x;
        y = 0o4000000;
    } else {
        z = if x <= 127919879 {
            1023359037 - 8 * x
        } else {
            8 * (174436200 - x)
        };
        y = EL_GORDO;
    }
    let mut k = 1;
    while z > 0 {
        while z >= SPEC_LOG[k as usize] {
            z -= SPEC_LOG[k as usize];
            y = y - 1 - ((y - two_to_the(k - 1)) / two_to_the(k));
        }
        k += 1;
    }
    if x <= 127919879 { (y + 8) / 16 } else { y }
}

const SPEC_ATAN: [i32; 27] = [
    0, 27855475, 14718068, 7471121, 3750058, 1876857, 938658, 469357, 234682, 117342, 58671, 29335,
    14668, 7334, 3667, 1833, 917, 458, 229, 115, 57, 29, 14, 7, 4, 2, 1,
];

/// `n_arg`: the angle of (x,y), not both zero (the caller handles that).
pub fn n_arg(x: i32, y: i32) -> i32 {
    const NEGATE_X: i32 = 1;
    const NEGATE_Y: i32 = 2;
    const SWITCH_X_AND_Y: i32 = 4;
    const FIRST: i32 = 1;
    let (mut x, mut y) = (x, y);
    let mut octant;
    if x >= 0 {
        octant = FIRST;
    } else {
        x = -x;
        octant = FIRST + NEGATE_X;
    }
    if y < 0 {
        y = -y;
        octant += NEGATE_Y;
    }
    if x < y {
        std::mem::swap(&mut x, &mut y);
        octant += SWITCH_X_AND_Y;
    }
    while x >= FRACTION_TWO {
        x = halfp(x);
        y = halfp(y);
    }
    let mut z = 0;
    if y > 0 {
        while x < FRACTION_ONE {
            x += x;
            y += y;
        }
        let mut k = 0;
        loop {
            y += y;
            k += 1;
            if y > x {
                z += SPEC_ATAN[k];
                let t = x;
                x += y / two_to_the(2 * k as i32);
                y -= t;
            }
            if k == 15 {
                break;
            }
        }
        loop {
            y += y;
            k += 1;
            if y > x {
                z += SPEC_ATAN[k];
                y -= x;
            }
            if k == 26 {
                break;
            }
        }
    }
    // The octants in Gray code: first 1, second 5, third 6, fourth 2,
    // fifth 4, sixth 8, seventh 7, eighth 3.
    match octant {
        1 => z,
        5 => NINETY_DEG - z,
        6 => NINETY_DEG + z,
        2 => ONE_EIGHTY_DEG - z,
        4 => z - ONE_EIGHTY_DEG,
        8 => -z - NINETY_DEG,
        7 => z - NINETY_DEG,
        _ => -z,
    }
}

/// `n_sin_cos`: the cosine and sine (fractions) of an angle.
pub fn n_sin_cos(z: i32, ae: &mut bool) -> (i32, i32) {
    let mut z = z;
    while z < 0 {
        z += THREE_SIXTY_DEG;
    }
    z %= THREE_SIXTY_DEG;
    let q = z / FORTY_FIVE_DEG;
    z %= FORTY_FIVE_DEG;
    let mut x = FRACTION_ONE;
    let mut y = x;
    if !odd(q as i64) {
        z = FORTY_FIVE_DEG - z;
    }
    let mut k = 1;
    while z > 0 {
        if z >= SPEC_ATAN[k] {
            z -= SPEC_ATAN[k];
            let t = x;
            x = t + y / two_to_the(k as i32);
            y -= t / two_to_the(k as i32);
        }
        k += 1;
    }
    if y < 0 {
        y = 0;
    }
    match q {
        1 => std::mem::swap(&mut x, &mut y),
        2 => {
            let t = x;
            x = -y;
            y = t;
        }
        3 => x = -x,
        4 => {
            x = -x;
            y = -y;
        }
        5 => {
            let t = x;
            x = -y;
            y = -t;
        }
        6 => {
            let t = x;
            x = y;
            y = -t;
        }
        7 => y = -y,
        _ => {}
    }
    let r = pyth_add(x, y, ae);
    (make_fraction(x, r, ae), make_fraction(y, r, ae))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printing() {
        assert_eq!(to_string(UNITY), "1");
        assert_eq!(to_string(-UNITY / 2), "-0.5");
        assert_eq!(to_string(1), "0.00002");
        assert_eq!(to_string(EL_GORDO), "32767.99998");
        assert_eq!(to_string(round_decimals(b"1")), "0.1");
    }

    #[test]
    fn products_and_quotients() {
        let mut ae = false;
        assert_eq!(make_fraction(1, 3, &mut ae), 89478485);
        assert_eq!(
            take_fraction(3 * UNITY, FRACTION_HALF, &mut ae),
            3 * UNITY / 2
        );
        assert_eq!(make_scaled(1, 3, &mut ae), 21845);
        assert!(!ae);
        assert_eq!(pyth_add(3 * UNITY, 4 * UNITY, &mut ae), 5 * UNITY);
        assert_eq!(square_rt(4 * UNITY), 2 * UNITY);
    }

    #[test]
    fn angles() {
        let mut ae = false;
        // 45 degrees, to the precision MetaPost shows angles with.
        assert_eq!((n_arg(UNITY, UNITY) + 8) / 16, 45 * UNITY);
        assert_eq!(n_arg(-UNITY, 0), ONE_EIGHTY_DEG);
        let (c, s) = n_sin_cos(NINETY_DEG, &mut ae);
        assert_eq!((c, s), (0, FRACTION_ONE));
    }
}
