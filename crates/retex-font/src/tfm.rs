//! TeX font metric (TFM) files (*TeX: The Program* §539–§576).
//!
//! [`Tfm::parse`] reads a TFM file; [`Tfm::scaled`] produces the metrics
//! at a given size with TeX's exact fixed-point scaling (`store_scaled`),
//! so widths match LuaTeX's built-in TFM loader bit for bit.

use crate::Error;

/// One step of a ligature/kerning program (§545).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LigKernStep {
    /// `skip_byte`: >128 means a pointer to the real program start.
    pub skip: u8,
    /// `next_char`.
    pub next: u8,
    /// `op_byte`: ≥128 is a kern; otherwise a ligature type.
    pub op: u8,
    /// `rem_byte`.
    pub rem: u8,
}

/// Character information (§543).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CharInfo {
    /// Index into the width table (0 = character absent).
    pub width_index: u8,
    /// Index into the height table.
    pub height_index: u8,
    /// Index into the depth table.
    pub depth_index: u8,
    /// Index into the italic correction table.
    pub italic_index: u8,
    /// Tag: 0 none, 1 lig/kern program, 2 charlist, 3 extensible.
    pub tag: u8,
    /// Remainder (program start, next larger char, or extensible index).
    pub remainder: u8,
}

/// A parsed TFM file (unscaled).
#[derive(Clone, Debug)]
pub struct Tfm {
    /// Checksum.
    pub checksum: u32,
    /// Design size in scaled points.
    pub design_size: i32,
    /// Smallest character code.
    pub bc: u8,
    /// Largest character code.
    pub ec: u8,
    /// Character info for codes `bc..=ec`.
    pub chars: Vec<CharInfo>,
    /// Raw fix_word tables.
    widths: Vec<u32>,
    heights: Vec<u32>,
    depths: Vec<u32>,
    italics: Vec<u32>,
    kerns: Vec<u32>,
    /// The lig/kern program.
    pub lig_kern: Vec<LigKernStep>,
    /// Extensible recipes (top, mid, bot, rep).
    pub exten: Vec<[u8; 4]>,
    /// Raw parameter words (fix_words; param 1 is the slant).
    params: Vec<u32>,
    /// The right boundary character, if any (§545).
    pub bchar: Option<u8>,
    /// Start of the left boundary lig/kern program, if any.
    pub bchar_label: Option<usize>,
}

/// TeX's fixed-point multiplication of `fix_word`s by a size
/// (`store_scaled`, §571–§572), extended to fix_words of any magnitude
/// (virtual font packets can move by more than 16 design units).
#[derive(Clone, Copy, Debug)]
pub struct FixScaler {
    z: i64,
    alpha: i64,
    beta: i64,
}

impl FixScaler {
    /// A scaler for size `z` (sp, nonnegative).
    pub fn new(z: i32) -> FixScaler {
        // Replace z by z' and compute alpha, beta (§572).
        let mut z = i64::from(z.max(0));
        let mut alpha: i64 = 16;
        while z >= 0o40000000 {
            z /= 2;
            alpha += alpha;
        }
        let beta: i64 = 256 / alpha;
        FixScaler {
            z,
            alpha: alpha * z,
            beta,
        }
    }

    /// `w` (a fix_word: 20 fraction bits) times the size, in sp. For the
    /// values a TFM file can hold (first byte 0 or 255) this is exactly
    /// TeX's `store_scaled`.
    pub fn scale(&self, w: i32) -> i32 {
        let [a, b, c, d] = w.to_be_bytes();
        let (b, c, d) = (i64::from(b), i64::from(c), i64::from(d));
        let z = self.z;
        let sw = ((((d * z) / 256) + (c * z)) / 256 + (b * z)) / self.beta;
        (sw + i64::from(a as i8) * self.alpha) as i32
    }
}

/// Metrics at a given size.
#[derive(Clone, Debug)]
pub struct ScaledTfm {
    /// Size in scaled points.
    pub size: i32,
    /// Width, height, depth and italic correction by character code.
    pub chars: Vec<(u8, [i32; 4])>,
    /// Kerns (scaled), indexed like the TFM kern table.
    pub kerns: Vec<i32>,
    /// Parameters (`\fontdimen1`… ; index 0 is param 1).
    pub params: Vec<i32>,
}

fn be16(d: &[u8], i: usize) -> Result<u16, Error> {
    let b = d.get(i..i + 2).ok_or(Error::Malformed("tfm: truncated"))?;
    Ok(u16::from_be_bytes([b[0], b[1]]))
}

fn be32(d: &[u8], i: usize) -> Result<u32, Error> {
    let b = d.get(i..i + 4).ok_or(Error::Malformed("tfm: truncated"))?;
    Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

impl Tfm {
    /// Parses a TFM file.
    pub fn parse(d: &[u8]) -> Result<Tfm, Error> {
        let h = |i: usize| be16(d, 2 * i).map(usize::from);
        let (lf, lh, bc, ec, nw, nh, nd, ni, nl, nk, ne, np) = (
            h(0)?,
            h(1)?,
            h(2)?,
            h(3)?,
            h(4)?,
            h(5)?,
            h(6)?,
            h(7)?,
            h(8)?,
            h(9)?,
            h(10)?,
            h(11)?,
        );
        let bad = Error::Malformed("tfm: inconsistent header");
        if lf * 4 > d.len() || lh < 2 || bc > ec + 1 || ec > 255 {
            return Err(bad);
        }
        let nc = if bc > ec { 0 } else { ec - bc + 1 };
        if lf != 6 + lh + nc + nw + nh + nd + ni + nl + nk + ne + np
            || nw == 0
            || nh == 0
            || nd == 0
            || ni == 0
        {
            return Err(bad);
        }
        let word = |i: usize| be32(d, 4 * i);
        let header_at = 6;
        let checksum = word(header_at)?;
        let design = word(header_at + 1)?;
        // A fix_word with 20 fraction bits; TeX divides by 16 to get sp.
        let design_size = (design as i32) >> 4;
        let ci_at = header_at + lh;
        let mut chars = Vec::with_capacity(nc);
        for k in 0..nc {
            let w = word(ci_at + k)?;
            let [a, b, c, e] = w.to_be_bytes();
            chars.push(CharInfo {
                width_index: a,
                height_index: b >> 4,
                depth_index: b & 15,
                italic_index: c >> 2,
                tag: c & 3,
                remainder: e,
            });
        }
        let mut at = ci_at + nc;
        let mut table = |n: usize| -> Result<Vec<u32>, Error> {
            let v = (0..n)
                .map(|i| word(at + i))
                .collect::<Result<Vec<_>, _>>()?;
            at += n;
            Ok(v)
        };
        let widths = table(nw)?;
        let heights = table(nh)?;
        let depths = table(nd)?;
        let italics = table(ni)?;
        let lk_words = table(nl)?;
        let kerns = table(nk)?;
        let ext_words = table(ne)?;
        let params = table(np)?;
        let lig_kern: Vec<LigKernStep> = lk_words
            .iter()
            .map(|w| {
                let [skip, next, op, rem] = w.to_be_bytes();
                LigKernStep {
                    skip,
                    next,
                    op,
                    rem,
                }
            })
            .collect();
        // Boundary character information (§573).
        let mut bchar = None;
        let mut bchar_label = None;
        if let Some(first) = lig_kern.first()
            && first.skip == 255
        {
            bchar = Some(first.next);
        }
        if let Some(last) = lig_kern.last()
            && last.skip == 255
        {
            bchar_label = Some(usize::from(last.op) * 256 + usize::from(last.rem));
        }
        let exten = ext_words.iter().map(|w| w.to_be_bytes()).collect();
        Ok(Tfm {
            checksum,
            design_size,
            bc: bc as u8,
            ec: ec as u8,
            chars,
            widths,
            heights,
            depths,
            italics,
            kerns,
            lig_kern,
            exten,
            params,
            bchar,
            bchar_label,
        })
    }

    /// Character info for `c`, if the character exists.
    pub fn char_info(&self, c: u32) -> Option<CharInfo> {
        if c < u32::from(self.bc) || c > u32::from(self.ec) {
            return None;
        }
        let ci = self.chars[(c - u32::from(self.bc)) as usize];
        (ci.width_index > 0).then_some(ci)
    }

    /// Scales the font to `size` (sp; negative = `scaled` × −1000 as TeX's
    /// `\font … scaled` passes it), using TeX's `store_scaled` (§571–§572).
    pub fn scaled(&self, size: i32) -> ScaledTfm {
        let z0 = if size >= 0 {
            size
        } else {
            retex_arith::xn_over_d(self.design_size, -size, 1000)
                .map(|r| r.quotient)
                .unwrap_or(self.design_size)
        };
        let scaler = FixScaler::new(z0);
        let store = |w: u32| scaler.scale(w as i32);
        let mut chars = Vec::new();
        for (k, ci) in self.chars.iter().enumerate() {
            if ci.width_index == 0 {
                continue;
            }
            let g = |t: &[u32], i: u8| t.get(usize::from(i)).map_or(0, |w| store(*w));
            chars.push((
                self.bc + k as u8,
                [
                    g(&self.widths, ci.width_index),
                    g(&self.heights, ci.height_index),
                    g(&self.depths, ci.depth_index),
                    g(&self.italics, ci.italic_index),
                ],
            ));
        }
        let kerns = self.kerns.iter().map(|w| store(*w)).collect();
        let mut params = Vec::with_capacity(self.params.len().max(7));
        for (k, w) in self.params.iter().enumerate() {
            if k == 0 {
                // The slant is a pure number (§575).
                let [a, b, c, d] = w.to_be_bytes();
                let mut sw = i64::from(a);
                if sw > 127 {
                    sw -= 256;
                }
                sw = sw * 256 + i64::from(b);
                sw = sw * 256 + i64::from(c);
                params.push((sw * 0o20 + i64::from(d) / 0o20) as i32);
            } else {
                params.push(store(*w));
            }
        }
        // TeX supplies at least seven parameters (§575).
        while params.len() < 7 {
            params.push(0);
        }
        ScaledTfm {
            size: z0,
            chars,
            kerns,
            params,
        }
    }

    /// The lig/kern program start for character `c`, if it has one.
    pub fn lig_kern_start(&self, c: u32) -> Option<usize> {
        let ci = self.char_info(c)?;
        if ci.tag != 1 {
            return None;
        }
        let mut i = usize::from(ci.remainder);
        let step = self.lig_kern.get(i)?;
        if step.skip > 128 {
            i = usize::from(step.op) * 256 + usize::from(step.rem);
        }
        Some(i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_garbage() {
        assert!(Tfm::parse(b"").is_err());
        assert!(Tfm::parse(&[0u8; 48]).is_err());
    }

    #[test]
    fn cmr10_matches_tex() {
        let Some(path) = std::process::Command::new("kpsewhich")
            .arg("cmr10.tfm")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .filter(|s| !s.is_empty())
        else {
            return;
        };
        let t = Tfm::parse(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(t.design_size, 10 * 65536);
        let s = t.scaled(-1000);
        // Values TeX reports: \fontcharwd\tenrm`A = 7.50002pt (491521 sp),
        // \fontdimen2 = 3.33333pt (218453 sp).
        let a = s.chars.iter().find(|(c, _)| *c == b'A').unwrap().1;
        assert_eq!(a[0], 491521);
        assert_eq!(s.params[1], 218453);
    }
}
