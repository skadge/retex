//! The soft score of `odt-check`: the structural similarity (SSIM) of
//! the page images, reduced and blurred so that fonts and line breaks
//! wash out and only the layout counts. It ranks the report; it fails
//! nothing.

use super::tolerance as tol;
use crate::raster::Image;

/// A grey image of floats.
struct Grey {
    w: usize,
    h: usize,
    v: Vec<f64>,
}

/// Reduces an image by `f` (box average) to grey levels in 0..1.
fn reduce(img: &Image, f: usize) -> Grey {
    let (w, h) = ((img.width as usize) / f, (img.height as usize) / f);
    let mut v = vec![0.0; w * h];
    let iw = img.width as usize;
    for y in 0..h {
        for x in 0..w {
            let mut s = 0.0;
            for dy in 0..f {
                for dx in 0..f {
                    let i = ((y * f + dy) * iw + x * f + dx) * 3;
                    let p = &img.rgb[i..i + 3];
                    s += (0.299 * f64::from(p[0])
                        + 0.587 * f64::from(p[1])
                        + 0.114 * f64::from(p[2]))
                        / 255.0;
                }
            }
            v[y * w + x] = s / (f * f) as f64;
        }
    }
    Grey { w, h, v }
}

/// A 3x3 binomial blur.
fn blur(g: &Grey) -> Grey {
    let k = [1.0, 2.0, 1.0];
    let mut v = vec![0.0; g.v.len()];
    for y in 0..g.h {
        for x in 0..g.w {
            let (mut s, mut n) = (0.0, 0.0);
            for (dy, ky) in k.iter().enumerate() {
                for (dx, kx) in k.iter().enumerate() {
                    let (xx, yy) = (x as i64 + dx as i64 - 1, y as i64 + dy as i64 - 1);
                    if xx < 0 || yy < 0 || xx >= g.w as i64 || yy >= g.h as i64 {
                        continue;
                    }
                    s += ky * kx * g.v[yy as usize * g.w + xx as usize];
                    n += ky * kx;
                }
            }
            v[y * g.w + x] = s / n;
        }
    }
    Grey { w: g.w, h: g.h, v }
}

/// Mean SSIM over 7x7 windows (step 2) of the common area of two pages.
pub fn page_similarity(a: &Image, b: &Image) -> f64 {
    let f = tol::SCORE_REDUCTION;
    let (ga, gb) = (blur(&reduce(a, f)), blur(&reduce(b, f)));
    let (w, h) = (ga.w.min(gb.w), ga.h.min(gb.h));
    if w < 7 || h < 7 {
        return 0.0;
    }
    let (c1, c2) = (0.01f64.powi(2), 0.03f64.powi(2));
    let (mut total, mut n) = (0.0, 0.0);
    let mut y = 0;
    while y + 7 <= h {
        let mut x = 0;
        while x + 7 <= w {
            let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for yy in y..y + 7 {
                for xx in x..x + 7 {
                    let (p, q) = (ga.v[yy * ga.w + xx], gb.v[yy * gb.w + xx]);
                    sa += p;
                    sb += q;
                    saa += p * p;
                    sbb += q * q;
                    sab += p * q;
                }
            }
            let m = 49.0;
            let (ma, mb) = (sa / m, sb / m);
            let (va, vb, cov) = (saa / m - ma * ma, sbb / m - mb * mb, sab / m - ma * mb);
            total += ((2.0 * ma * mb + c1) * (2.0 * cov + c2))
                / ((ma * ma + mb * mb + c1) * (va + vb + c2));
            n += 1.0;
            x += 2;
        }
        y += 2;
    }
    total / n
}

/// The score of a document: the mean similarity of its pages, a page
/// that only one side has counting 0.
pub fn document_similarity(a: &[Image], b: &[Image]) -> f64 {
    let n = a.len().max(b.len());
    if n == 0 {
        return 0.0;
    }
    let sum: f64 = a.iter().zip(b).map(|(x, y)| page_similarity(x, y)).sum();
    sum / n as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(fill: impl Fn(usize, usize) -> u8) -> Image {
        let (w, h) = (80, 100);
        let mut rgb = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let v = fill(x, y);
                rgb.extend([v, v, v]);
            }
        }
        Image {
            width: w as u32,
            height: h as u32,
            rgb,
        }
    }

    #[test]
    fn similar_pages_score_higher() {
        let block = |top: usize| {
            move |x: usize, y: usize| {
                if (10..70).contains(&x) && (top..top + 30).contains(&y) {
                    0
                } else {
                    255
                }
            }
        };
        let a = page(block(10));
        let b = page(block(12));
        let c = page(block(60));
        let same = page_similarity(&a, &a);
        assert!((same - 1.0).abs() < 1e-9);
        assert!(page_similarity(&a, &b) > page_similarity(&a, &c));
        assert_eq!(document_similarity(&[], &[]), 0.0);
    }
}
