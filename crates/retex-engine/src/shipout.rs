//! Shipping pages out (*TeX: The Program* §592–§640, LuaTeX's PDF
//! backend positions).
//!
//! `ship_out` prints the `[n]` progress report, walks the box exactly as
//! TeX's `hlist_out`/`vlist_out` do (including the cumulative glue
//! rounding), executes `\openout`/`\write`/`\closeout` whatsits, and hands
//! glyphs, rules and literals to a [`Backend`] in page coordinates.

use crate::Engine;
use crate::glue::Glue;
use crate::nodes::{NodeData, NodeRef, RUNNING, Whatsit, glue_sub, id};
use crate::primitives_gen::{assign_dimen as dp, assign_int as ip};

/// A destination for shipped pages (the PDF writer). Coordinates are in
/// scaled points from the lower-left corner of the page, y upwards.
pub trait Backend {
    /// Starts a page of the given size.
    fn begin_page(&mut self, engine: &Engine, width: i32, height: i32);
    /// Draws character `chr` of font `font` with its origin at (x, y).
    fn glyph(&mut self, engine: &Engine, font: u32, chr: u32, x: i32, y: i32);
    /// Draws a filled rule with its lower-left corner at (x, y).
    fn rule(&mut self, x: i32, y: i32, width: i32, height: i32);
    /// Emits a literal (`\pdfextension literal`) at (x, y).
    fn literal(&mut self, mode: u8, data: &[u8], x: i32, y: i32);
    /// Finishes the page.
    fn end_page(&mut self, engine: &Engine);
    /// Finishes the document.
    fn finish(&mut self, engine: &mut Engine) -> Option<Finished>;

    /// `\pdfextension save` at (x, y).
    fn save(&mut self, x: i32, y: i32) {
        self.literal(0, b"q", x, y);
    }

    /// `\pdfextension restore` at (x, y).
    fn restore(&mut self, x: i32, y: i32) {
        self.literal(0, b"Q", x, y);
    }

    /// `\pdfextension setmatrix` at (x, y).
    fn set_matrix(&mut self, x: i32, y: i32, matrix: &[u8]) {
        let mut d = matrix.to_vec();
        d.extend_from_slice(b" 0 0 cm");
        self.literal(0, &d, x, y);
    }

    /// Allocates a PDF object number (for `\pdfextension obj` and
    /// friends). The default counts from 1 without writing anything.
    fn alloc_object(&mut self, engine: &Engine) -> i32 {
        engine.pdf.next_obj + 1
    }

    /// Writes an object created with `\pdfextension obj`.
    fn write_object(&mut self, _engine: &Engine, _obj: &crate::pdfext::PdfObject) {}
}

/// What the backend reports when the document is finished.
#[derive(Clone, Debug, Default)]
pub struct Finished {
    /// The output file name as printed in "Output written on …".
    pub file: String,
    /// Its size in bytes.
    pub size: u64,
    /// Font files embedded, printed as `<path>` (LuaTeX order).
    pub embedded: Vec<String>,
}

/// The glue-rounding state of a box being shipped (`cur_g`, `cur_glue`).
struct GlueState {
    cur_g: i32,
    cur_glue: f64,
    order: u8,
    sign: u8,
    set: f64,
}

impl GlueState {
    /// TeX's glue computation for one glue node: returns its width.
    fn advance(&mut self, g: &Glue) -> i32 {
        let mut w = g.width - self.cur_g;
        if self.sign != 0 {
            let applies = if self.sign == 1 {
                g.stretch_order == self.order
            } else {
                g.shrink_order == self.order
            };
            if applies {
                if self.sign == 1 {
                    self.cur_glue += f64::from(g.stretch);
                } else {
                    self.cur_glue -= f64::from(g.shrink);
                }
                let t = (self.set * self.cur_glue).clamp(-1_000_000_000.0, 1_000_000_000.0);
                self.cur_g = t.round() as i32;
            }
        }
        w += self.cur_g;
        w
    }
}

impl Engine {
    /// Ships box `p` out (`ship_out`).
    pub fn ship_out(&mut self, p: NodeRef) {
        let tracing = self.eqtb.int(ip::TRACINGOUTPUT) > 0;
        if tracing {
            self.printer.print_nl("");
            self.printer.print_ln();
            self.printer.print_str("Completed box being shipped out");
        }
        if self.printer.term_offset > self.printer.max_print_line.saturating_sub(9) {
            self.printer.print_ln();
        } else if self.printer.term_offset > 0 || self.printer.file_offset > 0 {
            self.printer.print_char(' ' as u32);
        }
        self.printer.print_char('[' as u32);
        let mut j = 9;
        while j > 0 && self.eqtb.count[j].val == 0 {
            j -= 1;
        }
        for k in 0..=j {
            self.printer.print_int(self.eqtb.count[k].val.into());
            if k < j {
                self.printer.print_char('.' as u32);
            }
        }
        self.printer.update_terminal();
        if tracing {
            self.printer.print_char(']' as u32);
            self.begin_diagnostic();
            self.show_box(p);
            self.end_diagnostic(true);
        }
        self.ship_box(p);
        if !tracing {
            self.printer.print_char(']' as u32);
        }
        self.dead_cycles = 0;
        self.printer.update_terminal();
        self.nodes.flush_list(p);
    }

    /// Ships the contents of box `p`.
    fn ship_box(&mut self, p: NodeRef) {
        let Some(b) = self.nodes.box_data(p).cloned() else {
            return;
        };
        let pdf = self.eqtb.int(ip::OUTPUTMODE) > 0;
        if pdf && self.total_pages == 0 {
            self.print_map_file_note();
        }
        // Page size and origin.
        let h_origin = self.eqtb.dimen(crate::backend::H_ORIGIN);
        let v_origin = self.eqtb.dimen(crate::backend::V_ORIGIN);
        let h_off = self.eqtb.dimen(dp::HOFFSET);
        let v_off = self.eqtb.dimen(dp::VOFFSET);
        let mut width = self.eqtb.dimen(dp::PAGEWIDTH);
        let mut height = self.eqtb.dimen(dp::PAGEHEIGHT);
        if width <= 0 {
            width = b.width + 2 * (h_origin + h_off);
        }
        if height <= 0 {
            height = b.height + b.depth + 2 * (v_origin + v_off);
        }
        let mut backend = if pdf { self.backend.take() } else { None };
        if let Some(be) = backend.as_mut() {
            be.begin_page(self, width, height);
        }
        let mut walker = Walker {
            backend,
            h_origin: h_origin + h_off,
            v_origin: v_origin + v_off,
            page_height: height,
        };
        let cur_h = 0;
        let cur_v = b.height;
        if self.nodes.id(p) == id::VLIST {
            self.vlist_out(&mut walker, p, cur_h, cur_v);
        } else {
            self.hlist_out(&mut walker, p, cur_h, cur_v);
        }
        if let Some(mut be) = walker.backend.take() {
            be.end_page(self);
            self.backend = Some(be);
        }
        self.total_pages += 1;
    }

    /// Prints LuaTeX's note about reading the font map file at the first
    /// page: `{/path/pdftex.map}`.
    fn print_map_file_note(&mut self) {
        let path = self.kpse.as_ref().and_then(|k| {
            k.borrow_mut()
                .find_file("pdftex.map", retex_kpath::FileFormat::Map)
        });
        if let Some(path) = path {
            self.printer.print_char('{' as u32);
            self.printer.print_bytes(path.to_string_lossy().as_bytes());
            self.printer.print_char('}' as u32);
        }
    }

    /// Outputs an hlist box (`hlist_out`); (`cur_h`, `cur_v`) is the box's
    /// reference point in TeX coordinates (v downwards).
    fn hlist_out(&mut self, w: &mut Walker, this_box: NodeRef, mut cur_h: i32, cur_v: i32) {
        let Some(b) = self.nodes.box_data(this_box).cloned() else {
            return;
        };
        let mut gs = GlueState {
            cur_g: 0,
            cur_glue: 0.0,
            order: b.glue_order,
            sign: b.glue_sign,
            set: b.glue_set,
        };
        let base_line = cur_v;
        let mut p = b.head;
        while !p.is_null() {
            let next = self.nodes.next(p);
            let n = self.nodes.get(p);
            match &n.data {
                NodeData::Glyph(g) => {
                    let (font, chr, xo, yo) = (g.font, g.chr, g.xoffset, g.yoffset);
                    let (x, y) = w.pos(cur_h + xo, base_line - yo);
                    if let Some(be) = w.backend.as_deref_mut() {
                        be.glyph(self, font, chr, x, y);
                    }
                    cur_h += self.font_char_dimen(font, chr, 0);
                }
                NodeData::Box(inner) => {
                    let (iw, shift, head) = (inner.width, inner.shift, inner.head);
                    if !head.is_null() {
                        let v = base_line + shift;
                        if n.id == id::VLIST {
                            self.vlist_out(w, p, cur_h, v);
                        } else {
                            self.hlist_out(w, p, cur_h, v);
                        }
                    }
                    cur_h += iw;
                }
                NodeData::Rule {
                    width,
                    depth,
                    height,
                    ..
                } => {
                    let mut ht = *height;
                    let mut dpt = *depth;
                    let wd = *width;
                    if ht == RUNNING {
                        ht = b.height;
                    }
                    if dpt == RUNNING {
                        dpt = b.depth;
                    }
                    let total = ht + dpt;
                    if total > 0 && wd > 0 {
                        let (x, y) = w.pos(cur_h, base_line + dpt);
                        if let Some(be) = w.backend.as_deref_mut() {
                            be.rule(x, y, wd, total);
                        }
                    }
                    cur_h += wd;
                }
                NodeData::Glue { spec, leader } => {
                    let (spec, leader, sub) = (*spec, *leader, n.subtype);
                    let wd = gs.advance(&spec);
                    if sub >= glue_sub::A_LEADERS && !leader.is_null() {
                        self.hlist_leaders(w, leader, cur_h, base_line, wd, &b);
                    }
                    cur_h += wd;
                }
                NodeData::Kern { kern, .. } => cur_h += kern,
                NodeData::Math { surround, glue } => {
                    let g = *glue;
                    cur_h += surround;
                    if g != Glue::ZERO {
                        cur_h += gs.advance(&g);
                    }
                }
                NodeData::MarginKern { width, .. } => cur_h += width,
                NodeData::Whatsit(_) => {
                    let (x, y) = w.pos(cur_h, base_line);
                    self.out_what(w, p, x, y);
                }
                NodeData::Disc { replace, .. } => {
                    // A discretionary that was not broken shows its
                    // replacement text.
                    let r = *replace;
                    let mut q = r;
                    while !q.is_null() {
                        if let NodeData::Glyph(g) = &self.nodes.get(q).data {
                            let (font, chr) = (g.font, g.chr);
                            let (x, y) = w.pos(cur_h, base_line);
                            if let Some(be) = w.backend.as_deref_mut() {
                                be.glyph(self, font, chr, x, y);
                            }
                            cur_h += self.font_char_dimen(font, chr, 0);
                        } else if let NodeData::Kern { kern, .. } = &self.nodes.get(q).data {
                            cur_h += kern;
                        }
                        q = self.nodes.next(q);
                    }
                }
                _ => {}
            }
            p = next;
        }
    }

    /// Outputs a vlist box (`vlist_out`).
    fn vlist_out(&mut self, w: &mut Walker, this_box: NodeRef, cur_h: i32, cur_v: i32) {
        let Some(b) = self.nodes.box_data(this_box).cloned() else {
            return;
        };
        let mut gs = GlueState {
            cur_g: 0,
            cur_glue: 0.0,
            order: b.glue_order,
            sign: b.glue_sign,
            set: b.glue_set,
        };
        let left_edge = cur_h;
        let mut cur_v = cur_v - b.height;
        let mut p = b.head;
        while !p.is_null() {
            let next = self.nodes.next(p);
            let n = self.nodes.get(p);
            match &n.data {
                NodeData::Box(inner) => {
                    let (ih, idp, shift, head) =
                        (inner.height, inner.depth, inner.shift, inner.head);
                    if head.is_null() {
                        cur_v += ih + idp;
                    } else {
                        cur_v += ih;
                        let h = left_edge + shift;
                        if n.id == id::VLIST {
                            self.vlist_out(w, p, h, cur_v);
                        } else {
                            self.hlist_out(w, p, h, cur_v);
                        }
                        cur_v += idp;
                    }
                }
                NodeData::Rule {
                    width,
                    depth,
                    height,
                    ..
                } => {
                    let mut wd = *width;
                    if wd == RUNNING {
                        wd = b.width;
                    }
                    let total = height + depth;
                    cur_v += total;
                    if total > 0 && wd > 0 {
                        let (x, y) = w.pos(left_edge, cur_v);
                        if let Some(be) = w.backend.as_deref_mut() {
                            be.rule(x, y, wd, total);
                        }
                    }
                }
                NodeData::Glue { spec, .. } => {
                    let spec = *spec;
                    cur_v += gs.advance(&spec);
                }
                NodeData::Kern { kern, .. } => cur_v += kern,
                NodeData::Whatsit(_) => {
                    let (x, y) = w.pos(left_edge, cur_v);
                    self.out_what(w, p, x, y);
                }
                _ => {}
            }
            p = next;
        }
    }

    /// Rule leaders in an hlist (box leaders are not output yet).
    fn hlist_leaders(
        &mut self,
        w: &mut Walker,
        leader: NodeRef,
        cur_h: i32,
        base_line: i32,
        wd: i32,
        this_box: &crate::nodes::BoxData,
    ) {
        if let NodeData::Rule { height, depth, .. } = &self.nodes.get(leader).data {
            let mut ht = *height;
            let mut dpt = *depth;
            if ht == RUNNING {
                ht = this_box.height;
            }
            if dpt == RUNNING {
                dpt = this_box.depth;
            }
            let total = ht + dpt;
            if total > 0 && wd > 0 {
                let (x, y) = w.pos(cur_h, base_line + dpt);
                if let Some(be) = w.backend.as_deref_mut() {
                    be.rule(x, y, wd, total);
                }
            }
        }
    }

    /// Executes a whatsit at shipout (`out_what`).
    fn out_what(&mut self, w: &mut Walker, p: NodeRef, x: i32, y: i32) {
        let NodeData::Whatsit(wh) = &self.nodes.get(p).data else {
            return;
        };
        match (**wh).clone() {
            Whatsit::Open { stream, name } => self.open_write_stream(stream as i32, &name),
            Whatsit::Write { stream, data } => self.write_out(stream, &data),
            Whatsit::Close { stream } => self.close_write_stream(stream as i32),
            Whatsit::PdfLiteral { mode, data, .. } => {
                let bytes = match data {
                    crate::nodes::LateData::Bytes(b) => b,
                    crate::nodes::LateData::Tokens(t) => {
                        let toks = self.expand_late_tokens(&t);
                        self.print_to_string(|e| e.show_token_list(&toks, 0, toks.len(), i64::MAX))
                    }
                };
                if let Some(be) = w.backend.as_deref_mut() {
                    be.literal(mode, &bytes, x, y);
                }
            }
            Whatsit::LateLua { data, .. } => {
                let code = match data {
                    crate::nodes::LateData::Bytes(b) => b,
                    crate::nodes::LateData::Tokens(t) => {
                        let toks = self.expand_late_tokens(&t);
                        self.print_to_string(|e| e.show_token_list(&toks, 0, toks.len(), i64::MAX))
                    }
                };
                self.run_lua(&code);
            }
            Whatsit::SavePos => {
                self.last_x_pos = x;
                self.last_y_pos = y;
            }
            Whatsit::PdfSave => {
                if let Some(be) = w.backend.as_deref_mut() {
                    be.save(x, y);
                }
            }
            Whatsit::PdfRestore => {
                if let Some(be) = w.backend.as_deref_mut() {
                    be.restore(x, y);
                }
            }
            Whatsit::PdfSetmatrix { data } => {
                if let Some(be) = w.backend.as_deref_mut() {
                    be.set_matrix(x, y, &data);
                }
            }
            Whatsit::PdfColorstack { stack, cmd, data } => {
                let out = self.colorstack_op(stack, cmd, data);
                if let (Some((mode, lit)), Some(be)) = (out, w.backend.as_deref_mut()) {
                    be.literal(mode, &lit, x, y);
                }
            }
            _ => {}
        }
    }

    /// Applies a colour-stack command; returns the literal to emit.
    fn colorstack_op(&mut self, stack: i32, cmd: u8, data: Vec<u8>) -> Option<(u8, Vec<u8>)> {
        use crate::pdfext::colorstack_cmd as c;
        let def = self.pdf.colorstacks.get(stack.max(0) as usize).cloned()?;
        let st = self
            .colorstack_values
            .entry(stack)
            .or_insert_with(|| vec![def.init.clone()]);
        match cmd {
            c::SET => {
                if let Some(top) = st.last_mut() {
                    *top = data;
                } else {
                    st.push(data);
                }
            }
            c::PUSH => st.push(data),
            c::POP => {
                if st.len() > 1 {
                    st.pop();
                }
            }
            _ => {}
        }
        let lit = st.last().cloned().unwrap_or_default();
        Some((
            if def.direct {
                crate::pdfext::literal_mode::DIRECT
            } else {
                crate::pdfext::literal_mode::PAGE
            },
            lit,
        ))
    }

    /// Expands a late token list (as `\write` does) and returns the
    /// expanded tokens.
    fn expand_late_tokens(&mut self, list: &crate::token::TokenList) -> Vec<crate::token::Token> {
        use crate::token::Token;
        use std::rc::Rc;
        self.ins_list(Rc::from(vec![
            Token::RIGHT_BRACE,
            Token::cs(self.cs.end_write),
        ]));
        self.begin_token_list(list.clone(), crate::input::TokKind::WriteText);
        self.ins_list(Rc::from(vec![Token::LEFT_BRACE]));
        let toks = self.scan_toks(false, true);
        self.get_token();
        toks
    }

    /// Finishes the output file at the end of the run and reports it.
    pub fn finish_backend(&mut self) {
        let Some(mut be) = self.backend.take() else {
            return;
        };
        if self.total_pages > 0
            && let Some(fin) = be.finish(self)
        {
            for f in &fin.embedded {
                self.printer.print_nl("<");
                self.printer.print_bytes(f.as_bytes());
                self.printer.print_char('>' as u32);
            }
            let (name, size) = (fin.file, fin.size);
            self.printer.print_nl("Output written on ");
            self.printer.print_bytes(name.as_bytes());
            self.printer.print_str(" (");
            self.printer.print_int(i64::from(self.total_pages));
            self.printer.print_str(if self.total_pages == 1 {
                " page"
            } else {
                " pages"
            });
            self.printer.print_str(", ");
            self.printer.print_int(size as i64);
            self.printer.print_str(" bytes).");
        }
        self.backend = Some(be);
    }
}

/// Converts TeX coordinates to page coordinates for the backend.
struct Walker {
    backend: Option<Box<dyn Backend>>,
    h_origin: i32,
    v_origin: i32,
    page_height: i32,
}

impl Walker {
    /// Page coordinates (from the lower left, y up) of TeX point
    /// (`h`, `v`) measured from the origin, v downwards.
    fn pos(&self, h: i32, v: i32) -> (i32, i32) {
        (self.h_origin + h, self.page_height - (self.v_origin + v))
    }
}
