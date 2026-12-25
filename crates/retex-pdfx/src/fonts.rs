//! The widths and the size of fonts, for where text ends and how large it
//! prints.

use std::collections::BTreeMap;

use retex_font::cff::{self, Index, op};
use retex_pdf_reader::matrix::{Matrix, concat};
use retex_pdf_reader::{Dict, Object, string};

use crate::content::Token;
use crate::state::Text;
use crate::table::{Entry, Table};

/// A font's widths, to know where text ends.
pub struct Font {
    /// Two-byte codes (a Type 0 font).
    two_bytes: bool,
    first: u32,
    widths: Vec<f64>,
    /// Type 0: (first code, widths) runs and the default width.
    cid_widths: Vec<(u32, u32, f64)>,
    default: f64,
    /// Glyph space to text space (Type 3: its FontMatrix's a).
    scale: f64,
    /// How much larger the glyphs are drawn than the font size says: a
    /// CFF font's own FontMatrix (some give their glyphs in 2048 units
    /// per em) against the usual 1/1000.
    pub size_scale: f64,
    /// A Type 3 font, whose FontMatrix is part of its size as set.
    type3: bool,
}

impl Font {
    /// The scale of the size that is checked against the set size: the
    /// smaller of the set and the drawn size, except for Type 3 fonts.
    pub fn checked_scale(&self) -> f64 {
        if self.type3 {
            self.size_scale
        } else {
            self.size_scale.min(1.0)
        }
    }

    fn read(t: &Table, d: &Dict) -> Font {
        let num = |o: Option<&Object>| o.and_then(|o| t.resolve(o)).and_then(Object::as_f64);
        let subtype = d.get(b"Subtype").and_then(Object::as_name);
        if subtype == Some(b"Type0") {
            let desc = d
                .get(b"DescendantFonts")
                .and_then(|a| t.resolve(a))
                .and_then(|a| match a {
                    Object::Array(a) => a.first(),
                    _ => None,
                })
                .and_then(|f| t.dict(f));
            let mut runs = Vec::new();
            let mut default = 1000.0;
            if let Some(desc) = desc {
                default = num(desc.get(b"DW")).unwrap_or(1000.0);
                if let Some(Object::Array(w)) = desc.get(b"W").and_then(|w| t.resolve(w)) {
                    let mut i = 0;
                    while i < w.len() {
                        let Some(c) = w[i].as_f64() else { break };
                        match w.get(i + 1).and_then(|v| t.resolve(v)) {
                            Some(Object::Array(list)) => {
                                for (k, v) in list.iter().enumerate() {
                                    let c = c as u32 + k as u32;
                                    runs.push((c, c, v.as_f64().unwrap_or(default)));
                                }
                                i += 2;
                            }
                            Some(o) => {
                                let (Some(last), Some(width)) =
                                    (o.as_f64(), w.get(i + 2).and_then(Object::as_f64))
                                else {
                                    break;
                                };
                                runs.push((c as u32, last as u32, width));
                                i += 3;
                            }
                            None => break,
                        }
                    }
                }
            }
            runs.sort_by_key(|r| r.0);
            let size_scale = desc.map_or(1.0, |d| cff_scale(t, d));
            return Font {
                two_bytes: true,
                first: 0,
                widths: Vec::new(),
                cid_widths: runs,
                default,
                scale: 0.001,
                size_scale,
                type3: false,
            };
        }
        let scale = match d.get(b"FontMatrix").and_then(|m| t.resolve(m)) {
            Some(Object::Array(m)) => m.first().and_then(Object::as_f64).unwrap_or(0.001),
            _ => 0.001,
        };
        let widths = match d.get(b"Widths").and_then(|w| t.resolve(w)) {
            Some(Object::Array(w)) => w.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect(),
            _ => Vec::new(),
        };
        Font {
            two_bytes: false,
            first: num(d.get(b"FirstChar")).unwrap_or(0.0) as u32,
            widths,
            cid_widths: Vec::new(),
            default: if subtype == Some(b"Type3") {
                0.0
            } else {
                500.0
            },
            // Type 3 glyphs are as large as their FontMatrix makes them.
            size_scale: if subtype == Some(b"Type3") {
                scale / 0.001
            } else {
                cff_scale(t, d)
            },
            scale,
            type3: subtype == Some(b"Type3"),
        }
    }

    /// The codes of string `s` with their widths in text space units
    /// (before the size), and whether each is a space (code 32).
    fn glyphs(&self, s: &[u8]) -> Vec<(f64, bool)> {
        if self.two_bytes {
            s.chunks(2)
                .map(|c| {
                    let code = (u32::from(c[0]) << 8) | u32::from(*c.get(1).unwrap_or(&0));
                    let i = self.cid_widths.partition_point(|r| r.1 < code);
                    let w = match self.cid_widths.get(i) {
                        Some(&(a, b, w)) if a <= code && code <= b => w,
                        _ => self.default,
                    };
                    (w * self.scale, false)
                })
                .collect()
        } else {
            s.iter()
                .map(|&c| {
                    let w = u32::from(c)
                        .checked_sub(self.first)
                        .and_then(|i| self.widths.get(i as usize))
                        .copied()
                        .unwrap_or(self.default);
                    (w * self.scale, c == 32)
                })
                .collect()
        }
    }
}

/// The fonts of a file, each read once.
pub struct Fonts<'a> {
    t: &'a Table,
    read: BTreeMap<u32, Font>,
}

impl<'a> Fonts<'a> {
    pub fn new(t: &'a Table) -> Fonts<'a> {
        Fonts {
            t,
            read: BTreeMap::new(),
        }
    }

    /// The font object `n`.
    pub fn get(&mut self, n: u32) -> &Font {
        let t = self.t;
        self.read.entry(n).or_insert_with(|| {
            let d = t.get(n).and_then(Entry::dict).cloned().unwrap_or_default();
            Font::read(t, &d)
        })
    }

    /// Moves text matrix `tm` past string or kern `p`, shown in text state
    /// `text` in its font `f`.
    pub fn advance(&mut self, text: &Text, f: u32, tm: &mut Matrix, p: &Object) {
        let tx = match p {
            Object::String(s) => {
                let bytes = string::bytes(s);
                self.get(f)
                    .glyphs(&bytes)
                    .into_iter()
                    .map(|(w, space)| {
                        let word = if space { text.word_spacing } else { 0.0 };
                        (w * text.size + text.char_spacing + word) * text.scale
                    })
                    .sum()
            }
            o => -o.as_f64().unwrap_or(0.0) / 1000.0 * text.size * text.scale,
        };
        *tm = concat([1.0, 0.0, 0.0, 1.0, tx, 0.0], *tm);
    }
}

/// The strings and kerns that the operands of a text-showing operator
/// give.
pub fn shown(operands: &[Token]) -> Vec<&Object> {
    match operands.last() {
        Some(Token::Operand(Object::Array(a))) => a.iter().collect(),
        Some(Token::Operand(o)) => vec![o],
        _ => Vec::new(),
    }
}

/// The scale of a CFF font's glyphs against the usual 1/1000 of the font
/// size, from the FontMatrix of its Top DICT and, for a CID-keyed font,
/// of its first Font DICT; `d` is the font (or its descendant) dictionary.
fn cff_scale(t: &Table, d: &Dict) -> f64 {
    let desc = if d.get(b"Type").and_then(Object::as_name) == Some(b"FontDescriptor") {
        Some(d)
    } else {
        d.get(b"FontDescriptor").and_then(|f| t.dict(f))
    };
    let Some(Object::Ref(n, _)) = desc.and_then(|d| d.get(b"FontFile3")) else {
        return 1.0;
    };
    let Some(Entry::Stream { dict, data }) = t.get(*n) else {
        return 1.0;
    };
    let Ok(cff) = retex_pdf_reader::filter::decode(dict, data) else {
        return 1.0;
    };
    let Some((scale, bbox)) = cff_matrix_scale(&cff) else {
        return 1.0;
    };
    // Glyphs whose outlines are in other units than the font matrix says
    // (2048 per em under a matrix of 1/1000) are drawn that much larger:
    // the CFF's FontBBox against the descriptor's tells by how much.
    let desc_box = desc
        .and_then(|d| d.get(b"FontBBox"))
        .and_then(|b| t.resolve(b))
        .and_then(crate::press::rect);
    if let (Some(b), Some(d)) = (bbox, desc_box) {
        let ratio = (b[3] - b[1]) / (d[3] - d[1]);
        if ratio.is_finite() && (1.2..10.0).contains(&ratio) {
            return scale * ratio;
        }
    }
    scale
}

/// The vertical scale of CFF data's font matrix, divided by 1/1000, and
/// its FontBBox.
fn cff_matrix_scale(c: &[u8]) -> Option<(f64, Option<[f64; 4]>)> {
    fn numbers<const N: usize>(d: &cff::Dict, op: u16) -> Option<[f64; N]> {
        let v: Vec<f64> = d.get(op)?.iter().map(|o| o.as_f64()).collect();
        v.try_into().ok()
    }
    let matrix = |d: &cff::Dict| numbers::<6>(d, op::FONT_MATRIX);
    let names = Index::parse(c, usize::from(*c.get(2)?)).ok()?;
    let tops = Index::parse(c, names.end).ok()?;
    let top = cff::Dict::parse(tops.get(c, 0)?).ok()?;
    let mut m = matrix(&top).unwrap_or([0.001, 0.0, 0.0, 0.001, 0.0, 0.0]);
    // CID-keyed: the Font DICT's matrix follows the Top DICT's.
    if let Some(at) = top.int(op::FD_ARRAY)
        && let Ok(at) = usize::try_from(at)
        && let Ok(fds) = Index::parse(c, at)
        && let Some(fd) = fds.get(c, 0)
        && let Ok(fd) = cff::Dict::parse(fd)
        && let Some(f) = matrix(&fd)
    {
        m = concat(f, m);
    }
    let scale = (m[2] * m[2] + m[3] * m[3]).sqrt() / 0.001;
    let bbox = numbers::<4>(&top, op::FONT_BBOX);
    (scale > 0.05 && scale < 50.0).then_some((scale, bbox))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_checked_at_the_smaller_of_its_set_and_drawn_sizes() {
        let font = |size_scale, type3| Font {
            two_bytes: false,
            first: 0,
            widths: Vec::new(),
            cid_widths: Vec::new(),
            default: 500.0,
            scale: 0.001,
            size_scale,
            type3,
        };
        // A CFF font of 2048 units per em under a 1/1000 matrix: its set
        // size; a Type 3 font: its FontMatrix's size.
        assert_eq!(font(2.048, false).checked_scale(), 1.0);
        assert_eq!(font(0.5, false).checked_scale(), 0.5);
        assert_eq!(font(10.0, true).checked_scale(), 10.0);
    }
}
