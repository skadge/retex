//! Packaging: `hpack` and `vpackage` (*TeX: The Program* §644–§679).
//!
//! The over/underfull box messages follow TeX82; LuaTeX's box display adds
//! the box direction (see [`crate::showbox`]).

use crate::Callback;
use crate::Engine;
use crate::build::PackSpec;
use crate::nodes::{BoxData, NodeData, NodeRef, glue_sub, id};
use crate::primitives_gen::{assign_dimen as dp, assign_int as ip};

/// Totals of stretch and shrink by glue order (`total_stretch`,
/// `total_shrink`).
#[derive(Default, Clone, Copy)]
struct Totals {
    stretch: [i32; 5],
    shrink: [i32; 5],
}

impl Totals {
    #[inline]
    fn add(&mut self, g: &crate::glue::Glue) {
        let so = (g.stretch_order as usize).min(4);
        let ho = (g.shrink_order as usize).min(4);
        self.stretch[so] = self.stretch[so].wrapping_add(g.stretch);
        self.shrink[ho] = self.shrink[ho].wrapping_add(g.shrink);
    }

    fn stretch_order(&self) -> u8 {
        (1..5).rev().find(|&o| self.stretch[o] != 0).unwrap_or(0) as u8
    }

    fn shrink_order(&self) -> u8 {
        (1..5).rev().find(|&o| self.shrink[o] != 0).unwrap_or(0) as u8
    }
}

impl Engine {
    /// With `\tracinglostchars` 4 or more (LaTeX's setting), reports glyph
    /// `p` if its font lacks its character, as LuaTeX does each time it
    /// measures the glyph (when packing a box and in each line-breaking
    /// pass): `Missing character: There is no ペ (U+30DA) in font cmr10!`
    /// on its own line, whatever `\tracingonline` (observed).
    #[inline]
    pub(crate) fn check_lost_char(&mut self, p: NodeRef) {
        if self.eqtb.int(ip::TRACINGLOSTCHARS) < 4 {
            return;
        }
        let NodeData::Glyph(g) = self.nodes.data(p) else {
            return;
        };
        let (f, c) = (g.font, g.chr);
        // Observed: with a `glyph_not_found` callback the character is
        // reported once, to the callback, when it is shipped out.
        if self.fonts.char_metrics(f, c).is_some() || self.has_callback(Callback::GlyphNotFound) {
            return;
        }
        self.printer.print_nl("Missing character: There is no ");
        self.printer.print_char(c);
        self.print_lost_char_code(c);
        self.printer.print_str(" in font ");
        let name = self.font(f).name.clone();
        self.printer.print_bytes(&name);
        self.printer.print_char('!' as u32);
        self.printer.print_nl("");
    }

    /// Reports character `c` of font `f`, which the font lacks, when it is
    /// shipped out (observed): with `\tracinglostchars` 1 in the log only
    /// (unless `\tracingonline`), from 2 on the terminal too, and with 3
    /// as an error (context, no help).
    ///
    /// A `glyph_not_found` callback gets the font and the character
    /// instead, whatever `\tracinglostchars` (observed).
    pub(crate) fn shipout_lost_char(&mut self, f: u32, c: u32) {
        let args = [
            crate::CallbackArg::Int(f.into()),
            crate::CallbackArg::Int(c.into()),
        ];
        if self
            .value_callback(Callback::GlyphNotFound, &args)
            .is_some()
        {
            return;
        }
        let level = self.eqtb.int(ip::TRACINGLOSTCHARS);
        if level <= 0 {
            return;
        }
        if level == 1 {
            self.begin_diagnostic();
        }
        self.printer.print_nl("Missing character: There is no ");
        self.printer.print_char(c);
        self.print_lost_char_code(c);
        self.printer.print_str(" in font ");
        let name = self.font(f).name.clone();
        self.printer.print_bytes(&name);
        self.printer.print_char('!' as u32);
        if level == 1 {
            self.end_diagnostic(false);
        } else {
            self.printer.print_nl("");
        }
        if level == 3 {
            self.help(&[]);
            self.error();
        }
    }

    /// The code of a missing character after the character: ` (U+00E9)`.
    /// pdfTeX shows the character only (observed at `\tracinglostchars`
    /// 1 and 2, as LaTeX sets it).
    fn print_lost_char_code(&mut self, c: u32) {
        if !self.pdftex || self.eqtb.int(ip::TRACINGLOSTCHARS) > 2 {
            self.printer.print_str(&format!(" (U+{c:04X})"));
        }
    }

    /// The dimensions (width, height, depth) of a glyph node. Observed:
    /// the `yoffset` raises or lowers the height, but only a raised glyph
    /// has a smaller depth; a lowered one keeps its depth.
    #[inline]
    pub(crate) fn glyph_dimensions(&self, p: NodeRef) -> (i32, i32, i32) {
        match self.nodes.data(p) {
            NodeData::Glyph(g) => match self.fonts.char_metrics(g.font, g.chr) {
                Some(m) => (
                    crate::expansion::expanded_width(m.width, g.expansion_factor),
                    m.height + g.yoffset,
                    m.depth - g.yoffset.max(0),
                ),
                None => (0, 0, 0),
            },
            _ => (0, 0, 0),
        }
    }

    /// Gives box `r` the direction in [`Engine::pack_dir`], if any.
    fn take_pack_dir(&mut self, r: NodeRef) {
        let dir = std::mem::replace(&mut self.pack_dir, -1);
        if dir >= 0
            && let Some(b) = self.nodes.box_data_mut(r)
        {
            b.dir = dir;
        }
    }

    /// Packs the hlist `p` into an hbox (`hpack`). Observed: a kern counts
    /// without its expansion amount (an expanded line in a new `\hbox`,
    /// `node.hpack`), except in the packaging of the line itself; the
    /// widths of `node.dimensions` and the page have it.
    pub fn hpack(&mut self, p: NodeRef, spec: PackSpec) -> NodeRef {
        let expanded = std::mem::take(&mut self.pack_expanded);
        self.fonts.sync_dense();
        self.last_badness = 0;
        let r = self.new_null_box_node(true);
        self.take_pack_dir(r);
        let (mut h, mut d, mut x) = (0i32, 0i32, 0i32);
        let mut tot = Totals::default();
        // `q` trails behind `p`; a temporary head holds the list so that
        // nodes can be moved to the adjustment lists.
        let head = self.nodes.new_temp();
        self.nodes.link(head, p);
        let mut q = head;
        let mut p = p;
        while !p.is_null() {
            let next = self.nodes.next(p);
            match self.nodes.data(p) {
                NodeData::Glyph(_) => {
                    self.check_lost_char(p);
                    let (w, gh, gd) = self.glyph_dimensions(p);
                    x += w;
                    if gh > h {
                        h = gh;
                    }
                    if gd > d {
                        d = gd;
                    }
                }
                NodeData::Box(b) => {
                    x += b.width;
                    let s = b.shift;
                    if b.height - s > h {
                        h = b.height - s;
                    }
                    if b.depth + s > d {
                        d = b.depth + s;
                    }
                }
                NodeData::Unset { b, .. } => {
                    x += b.width;
                    if b.height > h {
                        h = b.height;
                    }
                    if b.depth > d {
                        d = b.depth;
                    }
                }
                NodeData::Rule {
                    width,
                    height,
                    depth,
                    ..
                } => {
                    x += *width;
                    if *height > h {
                        h = *height;
                    }
                    if *depth > d {
                        d = *depth;
                    }
                }
                NodeData::Ins { .. } | NodeData::Mark { .. } | NodeData::Adjust { .. } => {
                    if let Some(at) = self.ts.adjust_tail {
                        // Transfer node p to the adjustment list.
                        self.nodes.set_next(q, next);
                        // Observed: the `prev` of the node after an insert
                        // or a mark still names the node that has left.
                        if !next.is_null() && self.nodes.id(p) == id::ADJUST {
                            self.nodes.set_prev(next, q);
                        }
                        let is_pre = self.nodes.id(p) == id::ADJUST && self.nodes.subtype(p) == 1;
                        if self.nodes.id(p) == id::ADJUST {
                            let l = self.nodes.list_ptr(p);
                            self.nodes.set_list_ptr(p, NodeRef::NULL);
                            self.nodes.free(p);
                            if !l.is_null() {
                                let target = if is_pre {
                                    self.ts.pre_adjust_tail.unwrap_or(at)
                                } else {
                                    at
                                };
                                self.nodes.link(target, l);
                                let t = self.nodes.tail_of(l);
                                if is_pre && self.ts.pre_adjust_tail.is_some() {
                                    self.ts.pre_adjust_tail = Some(t);
                                } else {
                                    self.ts.adjust_tail = Some(t);
                                }
                            }
                        } else {
                            self.nodes.link(at, p);
                            self.nodes.set_next(p, NodeRef::NULL);
                            self.ts.adjust_tail = Some(p);
                        }
                        p = next;
                        continue;
                    }
                }
                NodeData::Glue { spec, leader } => {
                    x += spec.width;
                    tot.add(spec);
                    let (leader, sub) = (*leader, self.nodes.subtype(p));
                    if sub >= glue_sub::A_LEADERS && !leader.is_null() {
                        let (lh, ld) = (self.node_height(leader), self.node_depth(leader));
                        if lh > h {
                            h = lh;
                        }
                        if ld > d {
                            d = ld;
                        }
                    }
                }
                NodeData::Kern {
                    kern,
                    expansion_factor,
                } => x += *kern + if expanded { *expansion_factor } else { 0 },
                NodeData::MarginKern { width, .. } => x += *width,
                NodeData::Math { surround, glue } => {
                    if glue.width != 0 || glue.stretch != 0 || glue.shrink != 0 {
                        x += glue.width;
                        let g = *glue;
                        tot.add(&g);
                    } else {
                        x += *surround;
                    }
                }
                NodeData::Disc { replace, .. } => {
                    // The replacement text is typeset when there is no break.
                    let mut s = *replace;
                    while !s.is_null() {
                        self.check_lost_char(s);
                        let (w, sh, sd) = self.simple_dimensions(s, expanded);
                        x += w;
                        if sh > h {
                            h = sh;
                        }
                        if sd > d {
                            d = sd;
                        }
                        s = self.nodes.next(s);
                    }
                }
                _ => {}
            }
            q = p;
            p = next;
        }
        if let Some(at) = self.ts.adjust_tail {
            self.nodes.set_next(at, NodeRef::NULL);
        }
        if let Some(at) = self.ts.pre_adjust_tail {
            self.nodes.set_next(at, NodeRef::NULL);
        }
        let first = self.nodes.next(head);
        self.nodes.free(head);
        if !first.is_null() {
            self.nodes.set_prev(first, NodeRef::NULL);
        }
        let w = match spec {
            PackSpec::Exactly(w) => w,
            PackSpec::Additional(w) => x + w,
        };
        {
            let b = self.box_mut(r);
            b.head = first;
            b.height = h;
            b.depth = d;
            b.width = w;
        }
        self.ts.last_totals = (tot.stretch, tot.shrink);
        let x = w - x;
        // With the hpack_quality callback, it gets the incident instead
        // of the warning and the overfull rule.
        let quality = self.has_callback(Callback::HpackQuality);
        let mut incident: Option<(&str, i32)> = None;
        let report: Option<()> = if x == 0 {
            None
        } else if x > 0 {
            let o = tot.stretch_order();
            let ts = tot.stretch[o as usize];
            {
                let pdftex = self.pdftex;
                let b = self.box_mut(r);
                b.glue_order = o;
                b.glue_sign = 1;
                if ts != 0 {
                    b.glue_set = crate::nodes::glue_ratio(x, ts, pdftex);
                } else {
                    b.glue_sign = 0;
                    b.glue_set = 0.0;
                }
            }
            if o == 0 && !first.is_null() {
                self.last_badness = retex_arith::badness(x, tot.stretch[0]);
                if self.last_badness > self.eqtb.int(ip::HBADNESS) && quality {
                    let kind = if self.last_badness > 100 {
                        "underfull"
                    } else {
                        "loose"
                    };
                    incident = Some((kind, self.last_badness));
                    None
                } else if self.last_badness > self.eqtb.int(ip::HBADNESS) {
                    self.printer.print_ln();
                    if self.last_badness > 100 {
                        self.diag_capture_start();
                        self.printer.print_nl("Underfull");
                    } else {
                        self.printer.print_nl("Loose");
                    }
                    self.printer.print_str(" \\hbox (badness ");
                    self.printer.print_int(i64::from(self.last_badness));
                    Some(())
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            let o = tot.shrink_order();
            let ts = tot.shrink[o as usize];
            {
                let pdftex = self.pdftex;
                let b = self.box_mut(r);
                b.glue_order = o;
                b.glue_sign = 2;
                if ts != 0 {
                    b.glue_set = crate::nodes::glue_ratio(-x, ts, pdftex);
                } else {
                    b.glue_sign = 0;
                    b.glue_set = 0.0;
                }
            }
            if ts < -x && o == 0 && !first.is_null() {
                self.last_badness = 1_000_000;
                self.box_mut(r).glue_set = 1.0;
                let excess = -x - tot.shrink[0];
                let hfuzz = self.eqtb.dimen(dp::HFUZZ);
                if (excess > hfuzz || self.eqtb.int(ip::HBADNESS) < 100) && quality {
                    incident = Some(("overfull", excess));
                    None
                } else if excess > hfuzz || self.eqtb.int(ip::HBADNESS) < 100 {
                    let ofr = self.eqtb.dimen(dp::OVERFULLRULE);
                    if ofr > 0 && excess > hfuzz {
                        let rule = self.nodes.new_rule(ofr, NULL_RULE, NULL_RULE);
                        if first.is_null() {
                            self.box_mut(r).head = rule;
                        } else {
                            let t = self.nodes.tail_of(first);
                            self.nodes.link(t, rule);
                        }
                    }
                    self.printer.print_ln();
                    self.diag_capture_start();
                    self.printer.print_nl("Overfull \\hbox (");
                    self.printer.print_scaled(excess);
                    self.printer.print_str("pt too wide");
                    Some(())
                } else {
                    None
                }
            } else if o == 0 && !first.is_null() {
                self.last_badness = retex_arith::badness(-x, tot.shrink[0]);
                if self.last_badness > self.eqtb.int(ip::HBADNESS) && quality {
                    incident = Some(("tight", self.last_badness));
                    None
                } else if self.last_badness > self.eqtb.int(ip::HBADNESS) {
                    self.printer.print_ln();
                    self.diag_capture_start();
                    self.printer.print_nl("Tight \\hbox (badness ");
                    self.printer.print_int(i64::from(self.last_badness));
                    Some(())
                } else {
                    None
                }
            } else {
                None
            }
        };
        if report.is_some() {
            self.finish_hbox_diagnostic(r);
        }
        if let Some((kind, detail)) = incident {
            // Observed: a node returned goes at the end of the box's list.
            let p = self.call_pack_quality(Callback::HpackQuality, kind, detail, r);
            if !p.is_null() {
                let head = self.nodes.list_ptr(r);
                if head.is_null() {
                    self.box_mut(r).head = p;
                } else {
                    let t = self.nodes.tail_of(head);
                    self.nodes.link(t, p);
                }
            }
        }
        r
    }

    /// Calls `hpack_quality` or `vpack_quality` for box `r` (observed:
    /// with the box, `\pack_begin_line` and the current line).
    fn call_pack_quality(&mut self, cb: Callback, kind: &str, detail: i32, r: NodeRef) -> NodeRef {
        let (first, last) = (self.ts.pack_begin_line, self.input.line());
        self.figure_callback(cb);
        match self.lua.clone() {
            Some(h) => h.pack_quality(self, cb, kind, detail, r, first, last),
            None => NodeRef::NULL,
        }
    }

    /// The natural width, height and depth of the hlist from `p` up to
    /// `stop` (exclusive), as `hpack` measures it (LuaTeX's
    /// `node.dimensions`).
    pub fn natural_dimensions(&self, mut p: NodeRef, stop: NodeRef) -> (i32, i32, i32) {
        let (mut w, mut h, mut d) = (0i32, 0i32, 0i32);
        while !p.is_null() && p != stop {
            let (pw, ph, pd) = match self.nodes.data(p) {
                NodeData::Glyph(_) => self.glyph_dimensions(p),
                NodeData::Box(b) => (b.width, b.height - b.shift, b.depth + b.shift),
                NodeData::Rule {
                    width,
                    height,
                    depth,
                    ..
                } => (*width, *height, *depth),
                NodeData::Disc { replace, .. } => {
                    let r = *replace;
                    self.natural_dimensions(r, NodeRef::NULL)
                }
                _ => (self.nodes.width(p), 0, 0),
            };
            w += pw;
            h = h.max(ph);
            d = d.max(pd);
            p = self.nodes.next(p);
        }
        (w, h, d)
    }

    /// Like [`natural_dimensions`](Self::natural_dimensions), with the
    /// glue set as in a box with `glue_set`, `sign` (1 stretching, 2
    /// shrinking) and `order` (`node.dimensions` with glue settings).
    /// Observed: the glue widths are rounded as TeX outputs a box
    /// (§625), from the running total of the stretch or shrink, but in
    /// single precision.
    pub fn set_dimensions(
        &self,
        mut p: NodeRef,
        stop: NodeRef,
        glue_set: f64,
        sign: i32,
        order: i32,
    ) -> (i32, i32, i32) {
        let (mut w, mut h, mut d) = (0i64, 0i32, 0i32);
        let (mut cur_glue, mut cur_g) = (0f32, 0i64);
        while !p.is_null() && p != stop {
            if let NodeData::Glue { spec, .. } = self.nodes.data(p) {
                let mut wd = i64::from(spec.width) - cur_g;
                let set = match sign {
                    1 if i32::from(spec.stretch_order) == order => {
                        cur_glue += spec.stretch as f32;
                        true
                    }
                    2 if i32::from(spec.shrink_order) == order => {
                        cur_glue -= spec.shrink as f32;
                        true
                    }
                    _ => false,
                };
                if set {
                    cur_g = (glue_set as f32 * cur_glue).clamp(-1e9, 1e9).round() as i64;
                }
                wd += cur_g;
                w += wd;
            } else {
                let (pw, ph, pd) = self.natural_dimensions(p, self.nodes.next(p));
                w += i64::from(pw);
                h = h.max(ph);
                d = d.max(pd);
            }
            p = self.nodes.next(p);
        }
        (w as i32, h, d)
    }

    /// Width, height and depth of a node in a discretionary text; of a
    /// kern, with its expansion amount if `expanded`.
    fn simple_dimensions(&self, p: NodeRef, expanded: bool) -> (i32, i32, i32) {
        match self.nodes.data(p) {
            NodeData::Glyph(_) => self.glyph_dimensions(p),
            NodeData::Box(b) => (b.width, b.height - b.shift, b.depth + b.shift),
            NodeData::Rule {
                width,
                height,
                depth,
                ..
            } => (*width, *height, *depth),
            NodeData::Kern {
                kern,
                expansion_factor,
            } => (*kern + if expanded { *expansion_factor } else { 0 }, 0, 0),
            _ => (0, 0, 0),
        }
    }

    fn box_mut(&mut self, r: NodeRef) -> &mut BoxData {
        match self.nodes.data_mut(r) {
            NodeData::Box(b) => b,
            _ => unreachable!("box_mut on a non-box node"),
        }
    }

    /// Prints the location and the box for an over/underfull hbox message.
    fn finish_hbox_diagnostic(&mut self, r: NodeRef) {
        if self.ts.output_active {
            self.printer
                .print_str(") has occurred while \\output is active");
        } else {
            let pbl = self.ts.pack_begin_line;
            if pbl != 0 {
                if pbl > 0 {
                    self.printer.print_str(") in paragraph at lines ");
                } else {
                    self.printer.print_str(") in alignment at lines ");
                }
                self.printer.print_int(i64::from(pbl.abs()));
                self.printer.print_str("--");
            } else {
                self.printer.print_str(") detected at line ");
            }
            self.printer.print_int(i64::from(self.input.line()));
        }
        let at = (self.ts.pack_begin_line != 0).then(|| self.ts.pack_begin_line.unsigned_abs());
        self.diag_capture_warning(at);
        if self.diagnostics.is_some() {
            let facts = self.hbox_facts(r);
            if let Some(d) = self.diagnostics.as_mut().and_then(|l| l.last_mut()) {
                d.facts = facts;
            }
        }
        self.printer.print_ln();
        self.ts.font_in_short_display = 0;
        let l = self.nodes.list_ptr(r);
        self.short_display(l);
        self.printer.print_ln();
        self.begin_diagnostic();
        self.show_box(r);
        self.end_diagnostic(true);
    }

    /// Packs a vlist with unlimited depth (`vpack`).
    pub fn vpack(&mut self, p: NodeRef, spec: PackSpec) -> NodeRef {
        self.vpackage(p, spec, retex_arith::MAX_DIMEN)
    }

    /// Packs the vlist `p` into a vbox with maximum depth `l`
    /// (`vpackage`).
    pub(crate) fn vpackage(&mut self, p: NodeRef, spec: PackSpec, l: i32) -> NodeRef {
        self.last_badness = 0;
        let r = self.new_null_box_node(false);
        self.take_pack_dir(r);
        let (mut w, mut d, mut x) = (0i32, 0i32, 0i32);
        let mut tot = Totals::default();
        let mut q = p;
        while !q.is_null() {
            match self.nodes.data(q) {
                NodeData::Box(b) => {
                    x += d + b.height;
                    d = b.depth;
                    if b.width + b.shift > w {
                        w = b.width + b.shift;
                    }
                }
                NodeData::Unset { b, .. } => {
                    x += d + b.height;
                    d = b.depth;
                    if b.width > w {
                        w = b.width;
                    }
                }
                NodeData::Rule {
                    width,
                    height,
                    depth,
                    ..
                } => {
                    x += d + *height;
                    d = *depth;
                    if *width > w {
                        w = *width;
                    }
                }
                NodeData::Glue { spec, leader } => {
                    x += d;
                    d = 0;
                    x += spec.width;
                    tot.add(spec);
                    let leader = *leader;
                    if self.nodes.subtype(q) >= glue_sub::A_LEADERS && !leader.is_null() {
                        let lw = self.nodes.width(leader);
                        if lw > w {
                            w = lw;
                        }
                    }
                }
                NodeData::Kern { kern, .. } => {
                    x += d + *kern;
                    d = 0;
                }
                // Observed: LuaTeX stops at a glyph in a vertical list
                // (Lua code can give `node.vpack` one).
                NodeData::Glyph(_) => self.confusion("vpack"),
                _ => {}
            }
            q = self.nodes.next(q);
        }
        {
            let b = self.box_mut(r);
            b.width = w;
            b.head = p;
        }
        if d > l {
            x += d - l;
            self.box_mut(r).depth = l;
        } else {
            self.box_mut(r).depth = d;
        }
        let h = match spec {
            PackSpec::Exactly(h) => h,
            PackSpec::Additional(h) => x + h,
        };
        self.box_mut(r).height = h;
        self.ts.last_totals = (tot.stretch, tot.shrink);
        let x = h - x;
        let quality = self.has_callback(Callback::VpackQuality);
        let mut incident: Option<(&str, i32)> = None;
        let report = if x == 0 {
            false
        } else if x > 0 {
            let o = tot.stretch_order();
            let ts = tot.stretch[o as usize];
            {
                let pdftex = self.pdftex;
                let b = self.box_mut(r);
                b.glue_order = o;
                b.glue_sign = 1;
                if ts != 0 {
                    b.glue_set = crate::nodes::glue_ratio(x, ts, pdftex);
                } else {
                    b.glue_sign = 0;
                    b.glue_set = 0.0;
                }
            }
            if o == 0 && !p.is_null() {
                self.last_badness = retex_arith::badness(x, tot.stretch[0]);
                if self.last_badness > self.eqtb.int(ip::VBADNESS) && quality {
                    let kind = if self.last_badness > 100 {
                        "underfull"
                    } else {
                        "loose"
                    };
                    incident = Some((kind, self.last_badness));
                    false
                } else if self.last_badness > self.eqtb.int(ip::VBADNESS) {
                    self.printer.print_ln();
                    if self.last_badness > 100 {
                        self.diag_capture_start();
                        self.printer.print_nl("Underfull");
                    } else {
                        self.printer.print_nl("Loose");
                    }
                    self.printer.print_str(" \\vbox (badness ");
                    self.printer.print_int(i64::from(self.last_badness));
                    true
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            let o = tot.shrink_order();
            let ts = tot.shrink[o as usize];
            {
                let pdftex = self.pdftex;
                let b = self.box_mut(r);
                b.glue_order = o;
                b.glue_sign = 2;
                if ts != 0 {
                    b.glue_set = crate::nodes::glue_ratio(-x, ts, pdftex);
                } else {
                    b.glue_sign = 0;
                    b.glue_set = 0.0;
                }
            }
            if ts < -x && o == 0 && !p.is_null() {
                self.last_badness = 1_000_000;
                self.box_mut(r).glue_set = 1.0;
                let excess = -x - tot.shrink[0];
                if (excess > self.eqtb.dimen(dp::VFUZZ) || self.eqtb.int(ip::VBADNESS) < 100)
                    && quality
                {
                    incident = Some(("overfull", excess));
                    false
                } else if excess > self.eqtb.dimen(dp::VFUZZ) || self.eqtb.int(ip::VBADNESS) < 100 {
                    self.printer.print_ln();
                    self.diag_capture_start();
                    self.printer.print_nl("Overfull \\vbox (");
                    self.printer.print_scaled(excess);
                    self.printer.print_str("pt too high");
                    true
                } else {
                    false
                }
            } else if o == 0 && !p.is_null() {
                self.last_badness = retex_arith::badness(-x, tot.shrink[0]);
                if self.last_badness > self.eqtb.int(ip::VBADNESS) && quality {
                    incident = Some(("tight", self.last_badness));
                    false
                } else if self.last_badness > self.eqtb.int(ip::VBADNESS) {
                    self.printer.print_ln();
                    self.diag_capture_start();
                    self.printer.print_nl("Tight \\vbox (badness ");
                    self.printer.print_int(i64::from(self.last_badness));
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        if let Some((kind, detail)) = incident {
            // The callback's return value is not used (observed).
            self.call_pack_quality(Callback::VpackQuality, kind, detail, r);
        }
        if report {
            if self.ts.output_active {
                self.printer
                    .print_str(") has occurred while \\output is active");
            } else {
                let pbl = self.ts.pack_begin_line;
                if pbl != 0 {
                    self.printer.print_str(") in alignment at lines ");
                    self.printer.print_int(i64::from(pbl.abs()));
                    self.printer.print_str("--");
                } else {
                    self.printer.print_str(") detected at line ");
                }
                self.printer.print_int(i64::from(self.input.line()));
            }
            let at = (self.ts.pack_begin_line != 0).then(|| self.ts.pack_begin_line.unsigned_abs());
            self.diag_capture_warning(at);
            // An underfull page: explain why (see `pagenote`).
            if self.ts.output_active
                && self.last_badness > 100
                && self.last_badness < 1_000_000
                && let Some((message, notes, help)) = self.underfull_page_note(self.last_badness)
                && let Some(d) = self.diagnostics.as_mut().and_then(|l| l.last_mut())
                && d.message.starts_with("Underfull \\vbox")
            {
                d.message = message;
                d.facts.push((
                    crate::diag::CATEGORY.to_owned(),
                    crate::diag::LAYOUT.to_owned(),
                ));
                d.notes = notes;
                d.help = help;
            }
            if !self.ts.output_active {
                self.printer.print_ln();
            }
            self.begin_diagnostic();
            self.show_box(r);
            self.end_diagnostic(true);
        }
        r
    }
}

/// The running dimension of rules (`null_flag`).
const NULL_RULE: i32 = crate::typeset::NULL_FLAG;
