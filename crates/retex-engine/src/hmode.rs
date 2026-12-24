//! Characters and spaces in horizontal mode (*TeX: The Program*
//! §1034–§1044, LuaTeX style).
//!
//! In LuaTeX a character simply becomes a glyph node: ligatures and kerns
//! are applied later (see [`crate::nodeproc`]). The space factor is
//! maintained as in TeX82. Interword glue made from the font or from
//! `\spaceskip` has subtype `spaceskip`; glue from `\xspaceskip` has
//! subtype `xspaceskip`.

use crate::Engine;
use crate::cmd::Cmd;
use crate::glue::Glue;
use crate::nodes::glue_sub;
use crate::primitives_gen::{assign_glue as gp, assign_int as ip};

/// Whether a glue specification is zero (TeX's `zero_glue` test).
#[inline]
fn is_zero(g: &Glue) -> bool {
    g.width == 0 && g.stretch == 0 && g.shrink == 0
}

impl Engine {
    /// Characters in horizontal mode: appends glyph nodes for the current
    /// character and the characters that follow; on return the next
    /// non-character token is current (TeX's main loop, `goto reswitch`).
    pub(crate) fn main_loop_char(&mut self) {
        let tracing = self.eqtb.int(ip::TRACINGCOMMANDS) > 0;
        // pdfTeX mode: TeX82 forms ligatures and kerns within the run of
        // characters only; its first glyph is marked.
        let mut first = self.pdftex && !std::mem::take(&mut self.char_run_goes_on);
        loop {
            self.append_char(self.cur_chr);
            if first {
                first = false;
                let t = self.cur_list().tail;
                if self.nodes.id(t) == crate::nodes::id::GLYPH {
                    let s = self.nodes.subtype(t);
                    self.nodes
                        .set_subtype(t, s | crate::nodes::glyph_sub::RUN_START);
                }
            }
            if tracing {
                // LuaTeX reports every character when tracing commands.
                self.get_x_token();
                self.char_run_goes_on = self.pdftex
                    && matches!(
                        self.cur_cmd,
                        Cmd::Letter | Cmd::OtherChar | Cmd::CharGiven | Cmd::CharNum
                    );
                return;
            }
            self.get_next();
            if matches!(self.cur_cmd, Cmd::Letter | Cmd::OtherChar | Cmd::CharGiven) {
                continue;
            }
            // What a macro expands to here is executed by main control
            // (`goto reswitch`), as after the big switch.
            self.exec_context = true;
            self.x_token();
            self.exec_context = false;
            match self.cur_cmd {
                Cmd::Letter | Cmd::OtherChar | Cmd::CharGiven => continue,
                Cmd::CharNum => {
                    self.scan_char_num();
                    self.cur_chr = self.cur_val as u32;
                    continue;
                }
                _ => return,
            }
        }
    }

    /// Appends one character in the current font and adjusts the space
    /// factor (`adjust_space_factor`).
    #[inline]
    fn append_char(&mut self, c: u32) {
        let s = self.eqtb.sf.get(c) as i32;
        let cl = self.cur_list_mut();
        if s == 1000 {
            cl.space_factor = 1000;
        } else if s < 1000 {
            if s > 0 {
                cl.space_factor = s;
            }
        } else if cl.space_factor < 1000 {
            cl.space_factor = 1000;
        } else {
            cl.space_factor = s;
        }
        let f = self.eqtb.cur_font.val;
        if self.pdftex {
            self.pdftex_auto_kern(f, c, true);
        }
        let g = self.new_char_node(f, c);
        self.tail_append(g);
        if self.pdftex {
            self.pdftex_auto_kern(f, c, false);
        }
    }

    /// pdfTeX's kern before (`\pdfprependkern`, `\knbccode`) or after
    /// (`\pdfappendkern`, `\knaccode`) character `c` of font `f`, in
    /// thousandths of the font's quad. A kern before a character adds to
    /// one after the character before it (observed).
    fn pdftex_auto_kern(&mut self, f: u32, c: u32, before: bool) {
        use crate::backend::pdftex_par as pp;
        use crate::fonts::{FONT_KNAC_CODE, FONT_KNBC_CODE};
        let (on, code) = if before {
            (pp::PREPEND_KERN, FONT_KNBC_CODE)
        } else {
            (pp::APPEND_KERN, FONT_KNAC_CODE)
        };
        if self.eqtb.int(on) <= 0 {
            return;
        }
        let k = self.font_pdftex_code(f, c, code);
        if k == 0 {
            return;
        }
        let w = self.quad_part(f, k);
        let tail = self.cur_list().tail;
        if before
            && self.nodes.id(tail) == crate::nodes::id::KERN
            && self.nodes.subtype(tail) == crate::nodes::kern_sub::PDFTEX_AUTO
            && let crate::nodes::NodeData::Kern { kern, .. } = self.nodes.data_mut(tail)
        {
            *kern += w;
            return;
        }
        let p = self.new_kern_node(w, crate::nodes::kern_sub::PDFTEX_AUTO);
        self.tail_append(p);
    }

    /// `k` thousandths of the quad of font `f`.
    /// Rounded, halves away from zero (observed: 500 thousandths of
    /// 655361sp are 327681sp).
    fn quad_part(&self, f: u32, k: i32) -> i32 {
        let quad = self.font(f).params.get(6).copied().unwrap_or(0);
        let n = i64::from(quad) * i64::from(k);
        ((n + 500 * n.signum()) / 1000) as i32
    }

    /// pdfTeX's adjustment of an interword glue (`\pdfadjustinterwordglue`)
    /// by the `\knbscode`, `\stbscode` and `\shbscode` of the character
    /// before it, past an automatic kern.
    fn pdftex_adjust_space(&self, g: &mut Glue) {
        use crate::fonts::{FONT_KNBS_CODE, FONT_SHBS_CODE, FONT_STBS_CODE};
        let mut p = self.cur_list().tail;
        if self.nodes.id(p) == crate::nodes::id::KERN
            && self.nodes.subtype(p) == crate::nodes::kern_sub::PDFTEX_AUTO
        {
            p = self.nodes.prev(p);
        }
        let Some((f, c)) = (!p.is_null())
            .then(|| self.nodes.glyph(p))
            .flatten()
            .map(|g| (g.font, g.chr))
        else {
            return;
        };
        g.width += self.quad_part(f, self.font_pdftex_code(f, c, FONT_KNBS_CODE));
        g.stretch += self.quad_part(f, self.font_pdftex_code(f, c, FONT_STBS_CODE));
        g.shrink += self.quad_part(f, self.font_pdftex_code(f, c, FONT_SHBS_CODE));
    }

    /// Whether pdfTeX's interword glue adjustment is on.
    fn pdftex_adjusting_spaces(&self) -> bool {
        self.pdftex
            && self
                .eqtb
                .int(crate::backend::pdftex_par::ADJUST_INTERWORD_GLUE)
                > 0
    }

    /// The interword glue of font `f` (`font_glue`).
    fn font_glue(&self, f: u32) -> Glue {
        let p = &self.font(f).params;
        Glue {
            width: p.get(2).copied().unwrap_or(0),
            stretch: p.get(3).copied().unwrap_or(0),
            shrink: p.get(4).copied().unwrap_or(0),
            ..Glue::ZERO
        }
    }

    /// A space in horizontal mode.
    pub(crate) fn app_space_main(&mut self) {
        // pdfTeX: with the adjustment, every space is the normal one and
        // the space factor is not used (observed).
        if self.cur_list().space_factor == 1000 || self.pdftex_adjusting_spaces() {
            self.append_normal_space();
        } else {
            self.app_space();
        }
    }

    /// `\ ` (explicit space).
    pub(crate) fn app_explicit_space(&mut self) {
        self.append_normal_space();
    }

    /// Appends a normal interword space (§1041).
    pub(crate) fn append_normal_space(&mut self) {
        let ss = self.eqtb.glue(gp::SPACESKIP);
        let mut g = if is_zero(&ss) {
            self.font_glue(self.eqtb.cur_font.val)
        } else {
            ss
        };
        if self.pdftex_adjusting_spaces() {
            self.pdftex_adjust_space(&mut g);
        }
        // TeX82 (pdfTeX) marks the space as \spaceskip only when that is
        // set; LuaTeX always.
        let sub = if self.pdftex && is_zero(&ss) {
            0
        } else {
            glue_sub::SPACE_SKIP
        };
        let p = self.new_glue_node(g, sub);
        self.tail_append(p);
    }

    /// Appends a space when the space factor is not 1000 (`app_space`).
    fn app_space(&mut self) {
        let sf = self.cur_list().space_factor;
        let xs = self.eqtb.glue(gp::XSPACESKIP);
        let p = if sf >= 2000 && !is_zero(&xs) {
            self.new_glue_node(xs, glue_sub::XSPACE_SKIP)
        } else {
            let ss = self.eqtb.glue(gp::SPACESKIP);
            let f = self.eqtb.cur_font.val;
            let mut g = if is_zero(&ss) { self.font_glue(f) } else { ss };
            if sf >= 2000 {
                g.width += self.font(f).params.get(7).copied().unwrap_or(0);
            }
            g.stretch = retex_arith::xn_over_d(g.stretch, sf, 1000)
                .map(|r| r.quotient)
                .unwrap_or(g.stretch);
            g.shrink = retex_arith::xn_over_d(g.shrink, 1000, sf)
                .map(|r| r.quotient)
                .unwrap_or(g.shrink);
            // TeX82 (pdfTeX): a glue of its own, not the parameter.
            self.new_glue_node(g, if self.pdftex { 0 } else { glue_sub::SPACE_SKIP })
        };
        self.tail_append(p);
    }
}
