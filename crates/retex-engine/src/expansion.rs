//! Font expansion (hz): `\adjustspacing`, `\expandglyphsinfont`,
//! `\efcode` and the `expansion_factor` of glyph and kern nodes.
//!
//! A font made expandable with `\expandglyphsinfont f stretch shrink step`
//! (limits and step in thousandths of the glyph widths) can be widened or
//! narrowed horizontally to justify a line, so that less glue stretching
//! or shrinking is needed. LuaTeX keeps no expanded font copies: each glyph
//! node carries its own `expansion_factor` (in millionths of the width), and
//! the backend draws it scaled horizontally (LuaTeX manual, *font
//! expansion*; Hàn Thế Thành's thesis, chapter 4).
//!
//! The arithmetic below was established by black-box tests against LuaTeX
//! 1.22:
//!
//! * A glyph of width *w* with `\efcode` *e* (default 1000) can stretch by
//!   round(*w*·stretch·*e*/10⁶) and shrink by round(*w*·shrink·*e*/10⁶). A
//!   font kern between two glyphs of an expandable font contributes
//!   round(*k*·limit·*ē*/10⁶), where *ē* is the integer mean of the two
//!   `\efcode`s. Since kerns are usually negative, they reduce both the
//!   stretchability and the shrinkability of the line.
//! * With `\adjustspacing` ≥ 2 the line breaker adds these amounts to the
//!   line's stretch and shrink: the shortfall is first taken up by font
//!   expansion and only the remainder by glue (badness 0 when expansion
//!   suffices). With 3, kerns do not take part.
//! * When a line of a paragraph is packaged (any `\adjustspacing` > 0), the
//!   ratio *r* = round(1000·shortfall/total font stretch or shrink), at most
//!   1000 in magnitude, sets each glyph's factor to
//!   round(*r*·limit·*e*/(10⁶·step))·step·1000 (negative when shrinking),
//!   and each expandable kern's `expansion_factor` (an amount in sp) to its
//!   full stretch amount when the line stretches, or its full shrink amount
//!   when it shrinks, whatever the ratio. The glue then takes up the rest.
//!   A line with infinitely stretchable glue is not expanded when it
//!   stretches (it is when it shrinks). Explicit `\hbox`es are never
//!   expanded.
//! * An expanded glyph is round(*w*·factor/10⁶) wider; a kern is wider by
//!   its `expansion_factor`. `\showbox` shows neither.

use crate::Engine;
use crate::nodes::{NodeData, NodeRef, id, kern_sub};
use crate::primitives_gen::assign_int as ip;
use crate::protrusion::round_div;

/// The expansion parameters of a font (`\expandglyphsinfont`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FontExpansion {
    /// Maximal stretch, in thousandths.
    pub stretch: i32,
    /// Maximal shrink, in thousandths.
    pub shrink: i32,
    /// Step, in thousandths.
    pub step: i32,
}

/// Width `w` expanded by `ef` millionths.
#[inline]
pub fn expanded_width(w: i32, ef: i32) -> i32 {
    if ef == 0 {
        w
    } else {
        round_div(i64::from(w) * (1_000_000 + i64::from(ef)), 1_000_000) as i32
    }
}

/// Stretch and shrink totals of font expansion in a list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FontStretch {
    /// Total stretch (sp).
    pub stretch: i32,
    /// Total shrink (sp).
    pub shrink: i32,
}

impl Engine {
    /// The expansion parameters of font `f`, if it is expandable.
    #[inline]
    pub fn font_expansion(&self, f: u32) -> Option<FontExpansion> {
        self.font(f).expansion
    }

    /// `\efcode` of character `c` in font `f` (1000 by default).
    pub fn ef_code(&self, f: u32, c: u32) -> i32 {
        self.font(f).char_codes[2].get(&c).copied().unwrap_or(1000)
    }

    /// `\expandglyphsinfont f stretch shrink step`.
    pub fn set_font_expansion(&mut self, f: u32, stretch: i32, shrink: i32, step: i32) {
        let e = FontExpansion {
            stretch: stretch.clamp(0, 1000),
            shrink: shrink.clamp(0, 1000),
            step: step.clamp(0, 1000),
        };
        if let Some(fi) = self.fonts.fonts.get_mut(f as usize) {
            fi.expansion = if (e.stretch > 0 || e.shrink > 0) && e.step > 0 {
                Some(e)
            } else {
                None
            };
        }
    }

    /// The stretch and shrink of glyph node `p` through font expansion.
    pub(crate) fn glyph_font_stretch(&self, p: NodeRef) -> FontStretch {
        let Some(g) = self.nodes.glyph(p) else {
            return FontStretch::default();
        };
        let Some(x) = self.font_expansion(g.font) else {
            return FontStretch::default();
        };
        let e = i64::from(self.ef_code(g.font, g.chr));
        let w = i64::from(self.font_char_dimen(g.font, g.chr, 0));
        FontStretch {
            stretch: round_div(w * i64::from(x.stretch) * e, 1_000_000) as i32,
            shrink: round_div(w * i64::from(x.shrink) * e, 1_000_000) as i32,
        }
    }

    /// The stretch and shrink of kern `k` between nodes `prev` and `next`
    /// through font expansion (font kerns between two glyphs of an
    /// expandable font).
    pub(crate) fn kern_font_stretch(
        &self,
        prev: NodeRef,
        k: NodeRef,
        next: NodeRef,
    ) -> FontStretch {
        if prev.is_null() || next.is_null() || self.nodes.subtype(k) != kern_sub::FONT {
            return FontStretch::default();
        }
        let (Some(a), Some(b)) = (self.nodes.glyph(prev), self.nodes.glyph(next)) else {
            return FontStretch::default();
        };
        let Some(x) = self.font_expansion(a.font) else {
            return FontStretch::default();
        };
        let NodeData::Kern { kern, .. } = self.nodes.data(k) else {
            return FontStretch::default();
        };
        let mean = i64::from((self.ef_code(a.font, a.chr) + self.ef_code(b.font, b.chr)) / 2);
        let kw = i64::from(*kern);
        FontStretch {
            stretch: round_div(kw * i64::from(x.stretch) * mean, 1_000_000) as i32,
            shrink: round_div(kw * i64::from(x.shrink) * mean, 1_000_000) as i32,
        }
    }

    /// Font stretch and shrink of the list `p` (a discretionary text):
    /// glyphs, and kerns too if `kerns`.
    pub(crate) fn list_font_stretch(&self, mut p: NodeRef, kerns: bool) -> FontStretch {
        let mut t = FontStretch::default();
        let mut prev = NodeRef::NULL;
        while !p.is_null() {
            let s = match self.nodes.id(p) {
                id::GLYPH => self.glyph_font_stretch(p),
                id::KERN if kerns => self.kern_font_stretch(prev, p, self.nodes.next(p)),
                _ => FontStretch::default(),
            };
            t.stretch += s.stretch;
            t.shrink += s.shrink;
            prev = p;
            p = self.nodes.next(p);
        }
        t
    }

    /// Expands the glyphs of a line of a paragraph (the hlist `list`) so
    /// that it gets closer to width `width`, before it is packaged.
    pub(crate) fn expand_line(&mut self, list: NodeRef, width: i32) {
        let kerns = self.eqtb.int(ip::ADJUSTSPACING) != 3;
        // Natural width with unexpanded glyphs and kerns, and the font
        // stretch and shrink.
        let mut nat: i64 = 0;
        let mut fs = FontStretch::default();
        let mut any = false;
        let mut infinite_stretch = false;
        let mut prev = NodeRef::NULL;
        let mut p = list;
        while !p.is_null() {
            let next = self.nodes.next(p);
            match self.nodes.id(p) {
                id::GLYPH => {
                    let (f, c) = match self.nodes.data_mut(p) {
                        NodeData::Glyph(g) => {
                            g.expansion_factor = 0;
                            (g.font, g.chr)
                        }
                        _ => unreachable!("glyph node without glyph data"),
                    };
                    nat += i64::from(self.font_char_dimen(f, c, 0));
                    if self.font_expansion(f).is_some() {
                        any = true;
                        let s = self.glyph_font_stretch(p);
                        fs.stretch += s.stretch;
                        fs.shrink += s.shrink;
                    }
                }
                id::KERN => {
                    if let NodeData::Kern {
                        kern,
                        expansion_factor,
                    } = self.nodes.data_mut(p)
                    {
                        *expansion_factor = 0;
                        nat += i64::from(*kern);
                    }
                    if kerns {
                        let s = self.kern_font_stretch(prev, p, next);
                        fs.stretch += s.stretch;
                        fs.shrink += s.shrink;
                    }
                }
                id::DISC => {
                    // The replacement text of an unbroken discretionary
                    // is typeset; its glyphs (not its kerns) expand too.
                    let (_, _, r) = self.nodes.disc_lists(p);
                    let mut q = r;
                    while !q.is_null() {
                        if let NodeData::Glyph(g) = self.nodes.data_mut(q) {
                            g.expansion_factor = 0;
                            let f = g.font;
                            if self.font_expansion(f).is_some() {
                                any = true;
                                let s = self.glyph_font_stretch(q);
                                fs.stretch += s.stretch;
                                fs.shrink += s.shrink;
                            }
                        }
                        q = self.nodes.next(q);
                    }
                    nat += i64::from(self.list_natural_width(r));
                }
                _ => {
                    if let NodeData::Glue { spec, .. } = self.nodes.data(p)
                        && spec.stretch_order > 0
                        && spec.stretch != 0
                    {
                        infinite_stretch = true;
                    }
                    nat += i64::from(self.node_natural_width(p));
                }
            }
            prev = p;
            p = next;
        }
        if !any {
            return;
        }
        let x = i64::from(width) - nat;
        if x > 0 && infinite_stretch {
            // Infinitely stretchable glue takes it all (the last line of a
            // paragraph): no expansion.
            return;
        }
        let (ratio, total) = if x > 0 {
            (1, fs.stretch)
        } else if x < 0 {
            (-1, fs.shrink)
        } else {
            return;
        };
        if total <= 0 {
            return;
        }
        let r = (round_div(x.abs() * 1000, i64::from(total))).min(1000) * ratio;
        let mut prev = NodeRef::NULL;
        let mut p = list;
        while !p.is_null() {
            let next = self.nodes.next(p);
            match self.nodes.id(p) {
                id::GLYPH => self.set_glyph_expansion(p, r, x > 0),
                id::DISC => {
                    let (_, _, rl) = self.nodes.disc_lists(p);
                    let mut q = rl;
                    while !q.is_null() {
                        if self.nodes.id(q) == id::GLYPH {
                            self.set_glyph_expansion(q, r, x > 0);
                        }
                        q = self.nodes.next(q);
                    }
                }
                id::KERN if kerns => {
                    let s = self.kern_font_stretch(prev, p, next);
                    let amount = if x > 0 { s.stretch } else { s.shrink };
                    if let NodeData::Kern {
                        expansion_factor, ..
                    } = self.nodes.data_mut(p)
                    {
                        *expansion_factor = amount;
                    }
                }
                _ => {}
            }
            prev = p;
            p = next;
        }
    }

    /// Sets the expansion factor of glyph `p` for the ratio `r`
    /// (thousandths of the full stretch or shrink).
    fn set_glyph_expansion(&mut self, p: NodeRef, r: i64, stretching: bool) {
        let Some((f, c)) = self.nodes.glyph(p).map(|g| (g.font, g.chr)) else {
            return;
        };
        let Some(e) = self.font_expansion(f) else {
            return;
        };
        let limit = i64::from(if stretching { e.stretch } else { e.shrink });
        let code = i64::from(self.ef_code(f, c));
        let step = i64::from(e.step);
        let n = round_div(r * limit * code, 1_000_000 * step);
        if let NodeData::Glyph(g) = self.nodes.data_mut(p) {
            g.expansion_factor = (n * step * 1000) as i32;
        }
    }

    /// The natural width of a node as `hpack` counts it (not glyphs and
    /// kerns, which [`Engine::expand_line`] handles).
    fn node_natural_width(&self, p: NodeRef) -> i32 {
        match self.nodes.data(p) {
            NodeData::Glue { spec, .. } => spec.width,
            NodeData::Box(b) => b.width,
            NodeData::Unset { b, .. } => b.width,
            NodeData::Rule { width, .. } => *width,
            NodeData::MarginKern { width, .. } => *width,
            NodeData::Math { surround, glue } => {
                if glue.width != 0 || glue.stretch != 0 || glue.shrink != 0 {
                    glue.width
                } else {
                    *surround
                }
            }
            _ => 0,
        }
    }

    fn list_natural_width(&self, mut p: NodeRef) -> i32 {
        let mut w = 0;
        while !p.is_null() {
            w += match self.nodes.data(p) {
                NodeData::Glyph(_) => self.glyph_dimensions(p).0,
                NodeData::Kern {
                    kern,
                    expansion_factor,
                } => kern + expansion_factor,
                _ => self.node_natural_width(p),
            };
            p = self.nodes.next(p);
        }
        w
    }
}

#[cfg(test)]
mod tests {
    use super::expanded_width;

    #[test]
    fn expanded_widths() {
        assert_eq!(expanded_width(491_521, 20_000), 501_351);
        assert_eq!(expanded_width(491_521, -20_000), 481_691);
        assert_eq!(expanded_width(327_681, 0), 327_681);
    }
}
