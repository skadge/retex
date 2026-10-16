//! Reading TeX font metric (TFM) files (*TeX: The Program* §539–§576).
//!
//! In IniTeX mode, when no `define_font` callback is installed, LuaTeX
//! loads TFM files itself. This module parses a TFM file into a
//! [`FontInfo`]: character dimensions scaled to the requested size with
//! TeX's exact `store_scaled` arithmetic, the font parameters, and the
//! ligature/kerning program in the engine's generic form
//! ([`LigKernStep`]).

use std::collections::HashMap;

use crate::fonts::{CharMetrics, FontInfo, FontKind, LEFT_BOUNDARY, LigKernStep, LigOp};

/// Why a TFM file could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TfmError {
    /// The file is shorter than its header claims, or the header is
    /// inconsistent.
    Malformed,
}

/// Reads big-endian 16-bit halves.
fn half(d: &[u8], i: usize) -> Result<u32, TfmError> {
    let a = *d.get(i).ok_or(TfmError::Malformed)? as u32;
    let b = *d.get(i + 1).ok_or(TfmError::Malformed)? as u32;
    Ok((a << 8) | b)
}

/// A TFM word as four bytes.
fn word(d: &[u8], w: usize) -> Result<[u8; 4], TfmError> {
    let i = w * 4;
    if i + 4 > d.len() {
        return Err(TfmError::Malformed);
    }
    Ok([d[i], d[i + 1], d[i + 2], d[i + 3]])
}

/// TeX's scaling of fix_words to a size `z` (§571–§572).
struct Scaler {
    z: i32,
    alpha: i32,
    beta: i32,
}

impl Scaler {
    fn new(size: i32) -> Scaler {
        let mut z = size;
        let mut alpha = 16;
        while z >= 0o40000000 {
            z /= 2;
            alpha += alpha;
        }
        let beta = 256 / alpha;
        Scaler {
            z,
            alpha: alpha * z,
            beta,
        }
    }

    /// `store_scaled`: the fix_word `w` scaled; `None` if the first byte is
    /// neither 0 nor 255.
    fn scale(&self, w: [u8; 4]) -> Option<i32> {
        let (a, b, c, d) = (w[0] as i64, w[1] as i64, w[2] as i64, w[3] as i64);
        let z = self.z as i64;
        let sw = (((d * z) / 256 + c * z) / 256 + b * z) / self.beta as i64;
        match a {
            0 => Some(sw as i32),
            255 => Some((sw - self.alpha as i64) as i32),
            _ => None,
        }
    }
}

/// Parses TFM data. `size` follows [`crate::fonts::FontRequest`]: positive
/// is an `at` size, negative is `-1000 × scale`.
pub fn parse(data: &[u8], name: &[u8], size: i32) -> Result<FontInfo, TfmError> {
    let d = data;
    let lf = half(d, 0)? as usize;
    let lh = half(d, 2)? as usize;
    let bc = half(d, 4)? as usize;
    let mut ec = half(d, 6)? as usize;
    if bc > ec + 1 || ec > 255 {
        return Err(TfmError::Malformed);
    }
    if bc > 255 {
        // bc = 256, ec = 255: no characters.
        ec = 255;
    }
    let nw = half(d, 8)? as usize;
    let nh = half(d, 10)? as usize;
    let nd = half(d, 12)? as usize;
    let ni = half(d, 14)? as usize;
    let nl = half(d, 16)? as usize;
    let nk = half(d, 18)? as usize;
    let ne = half(d, 20)? as usize;
    let np = half(d, 22)? as usize;
    let nc = if bc > ec { 0 } else { ec + 1 - bc };
    if lf != 6 + lh + nc + nw + nh + nd + ni + nl + nk + ne + np
        || lf * 4 > d.len()
        || nw == 0
        || nh == 0
        || nd == 0
        || ni == 0
        || lh < 2
    {
        return Err(TfmError::Malformed);
    }
    let header = 6;
    let char_base = header + lh;
    let width_base = char_base + nc;
    let height_base = width_base + nw;
    let depth_base = height_base + nh;
    let italic_base = depth_base + nd;
    let lig_base = italic_base + ni;
    let kern_base = lig_base + nl;
    let exten_base = kern_base + nk;
    let param_base = exten_base + ne;
    // Design size (§568).
    let ds = word(d, header + 1)?;
    let ds_raw =
        ((ds[0] as i32) << 24) | ((ds[1] as i32) << 16) | ((ds[2] as i32) << 8) | ds[3] as i32;
    if ds[0] > 127 {
        return Err(TfmError::Malformed);
    }
    let mut design_size = ds_raw >> 4;
    if design_size < retex_arith::UNITY {
        design_size = 10 * retex_arith::UNITY;
    }
    let z = if size >= 0 {
        size
    } else {
        retex_arith::xn_over_d(design_size, -size, 1000)
            .map(|r| r.quotient)
            .unwrap_or(design_size)
    };
    let sc = Scaler::new(z);
    let scaled_table = |base: usize, n: usize| -> Result<Vec<i32>, TfmError> {
        let mut v = Vec::with_capacity(n);
        for k in 0..n {
            v.push(sc.scale(word(d, base + k)?).ok_or(TfmError::Malformed)?);
        }
        Ok(v)
    };
    let widths = scaled_table(width_base, nw)?;
    let heights = scaled_table(height_base, nh)?;
    let depths = scaled_table(depth_base, nd)?;
    let italics = scaled_table(italic_base, ni)?;
    let kerns = scaled_table(kern_base, nk)?;
    // Characters.
    let mut chars = HashMap::with_capacity(nc);
    let mut lig_starts: Vec<(u32, usize)> = Vec::new();
    for c in bc..=ec {
        if nc == 0 {
            break;
        }
        let ci = word(d, char_base + c - bc)?;
        if ci[0] == 0 {
            continue;
        }
        let wi = ci[0] as usize;
        let hi = (ci[1] >> 4) as usize;
        let di = (ci[1] & 15) as usize;
        let ii = (ci[2] >> 2) as usize;
        let tag = ci[2] & 3;
        let rem = ci[3] as usize;
        if wi >= nw || hi >= nh || di >= nd || ii >= ni {
            return Err(TfmError::Malformed);
        }
        chars.insert(
            c as u32,
            CharMetrics {
                width: widths[wi],
                height: heights[hi],
                depth: depths[di],
                italic: italics[ii],
                index: c as u32,
            },
        );
        if tag == 1 {
            lig_starts.push((c as u32, rem));
        }
    }
    // The ligature/kerning program (§545, §557).
    let lig_word = |k: usize| word(d, lig_base + k);
    let mut right_boundary = None;
    let mut bchar_label = None;
    if nl > 0 {
        let first = lig_word(0)?;
        if first[0] == 255 {
            right_boundary = Some(first[1] as u32);
        }
        let last = lig_word(nl - 1)?;
        if last[0] == 255 {
            bchar_label = Some(256 * last[2] as usize + last[3] as usize);
        }
    }
    let read_program = |start: usize| -> Result<Vec<LigKernStep>, TfmError> {
        let mut steps = Vec::new();
        let mut k = start;
        let w = lig_word(k)?;
        if w[0] > 128 {
            k = 256 * w[2] as usize + w[3] as usize;
        }
        let mut seen: Vec<u32> = Vec::new();
        for _ in 0..nl.max(1) {
            if k >= nl {
                break;
            }
            let w = lig_word(k)?;
            if w[0] <= 128 {
                let next = w[1] as u32;
                if !seen.contains(&next) {
                    seen.push(next);
                    let op = if w[2] >= 128 {
                        let ki = 256 * (w[2] as usize - 128) + w[3] as usize;
                        LigOp::Kern(*kerns.get(ki).ok_or(TfmError::Malformed)?)
                    } else {
                        LigOp::Lig {
                            op: w[2],
                            chr: w[3] as u32,
                        }
                    };
                    steps.push(LigKernStep { next, op });
                }
            }
            if w[0] >= 128 {
                break;
            }
            k += w[0] as usize + 1;
        }
        Ok(steps)
    };
    let mut lig_kern = HashMap::new();
    for (c, start) in lig_starts {
        if start >= nl {
            return Err(TfmError::Malformed);
        }
        let p = read_program(start)?;
        if !p.is_empty() {
            lig_kern.insert(c, p.into_boxed_slice());
        }
    }
    if let Some(l) = bchar_label
        && l < nl
    {
        let p = read_program(l)?;
        if !p.is_empty() {
            lig_kern.insert(LEFT_BOUNDARY, p.into_boxed_slice());
        }
    }
    // Parameters (§575); at least seven.
    let mut params = vec![0; np.max(7) + 1];
    for k in 1..=np {
        let w = word(d, param_base + k - 1)?;
        if k == 1 {
            let mut sw = w[0] as i32;
            if sw > 127 {
                sw -= 256;
            }
            sw = sw * 256 + w[1] as i32;
            sw = sw * 256 + w[2] as i32;
            params[1] = sw * 16 + (w[3] as i32 / 16);
        } else {
            params[k] = sc.scale(w).ok_or(TfmError::Malformed)?;
        }
    }
    let mut info = FontInfo::null();
    info.name = name.to_vec();
    info.size = z;
    info.design_size = design_size;
    info.params = params;
    info.chars = chars;
    info.kind = FontKind::Tfm;
    info.lig_kern = lig_kern;
    info.right_boundary = right_boundary;
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaling_matches_tex() {
        // 0.5 (fix_word 0x00080000) at 10pt is 5pt.
        let s = Scaler::new(10 * 65536);
        assert_eq!(s.scale([0, 8, 0, 0]), Some(5 * 65536));
        // −0.5 at 10pt.
        assert_eq!(s.scale([255, 248, 0, 0]), Some(-5 * 65536));
        assert_eq!(s.scale([3, 0, 0, 0]), None);
    }

    #[test]
    fn rejects_truncated_files() {
        assert!(parse(&[0, 1], b"x", -1000).is_err());
    }
}
