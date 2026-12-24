//! Affine transformations and the boxes they map, shared by the passes
//! that interpret content streams.

use crate::boxes::Rect;

/// An affine transformation `[a b c d e f]`.
pub(crate) type Matrix = [f64; 6];

pub(crate) const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `m` then `n` (PDF's order: `m × n`).
pub(crate) fn concat(m: &Matrix, n: &Matrix) -> Matrix {
    [
        m[0] * n[0] + m[1] * n[2],
        m[0] * n[1] + m[1] * n[3],
        m[2] * n[0] + m[3] * n[2],
        m[2] * n[1] + m[3] * n[3],
        m[4] * n[0] + m[5] * n[2] + n[4],
        m[4] * n[1] + m[5] * n[3] + n[5],
    ]
}

/// The point (`x`, `y`) transformed by `m`.
pub(crate) fn apply(m: &Matrix, x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// The box of `r` transformed by `m`.
pub(crate) fn transform(m: &Matrix, r: &Rect) -> Rect {
    let mut out = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for (x, y) in [(r[0], r[1]), (r[2], r[1]), (r[0], r[3]), (r[2], r[3])] {
        let (x, y) = apply(m, x, y);
        out[0] = out[0].min(x);
        out[1] = out[1].min(y);
        out[2] = out[2].max(x);
        out[3] = out[3].max(y);
    }
    out
}

/// The inverse of `m`, or the identity if it has none.
pub(crate) fn invert(m: &Matrix) -> Matrix {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-12 {
        return IDENTITY;
    }
    let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
    [a, b, c, d, -(m[4] * a + m[5] * c), -(m[4] * b + m[5] * d)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverse_undoes_the_transformation() {
        let m = [2.0, 1.0, -1.0, 4.0, 10.0, -3.0];
        for (got, want) in concat(&m, &invert(&m)).iter().zip(IDENTITY) {
            assert!((got - want).abs() < 1e-12);
        }
        assert_eq!(invert(&[1.0, 2.0, 2.0, 4.0, 0.0, 0.0]), IDENTITY);
    }

    #[test]
    fn a_rotated_box_is_the_box_of_its_four_corners() {
        let quarter = [0.0, 1.0, -1.0, 0.0, 0.0, 0.0];
        assert_eq!(
            transform(&quarter, &[1.0, 2.0, 4.0, 3.0]),
            [-3.0, 1.0, -2.0, 4.0]
        );
    }
}
