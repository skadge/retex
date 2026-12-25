//! Black overprint: small text and thin lines in black ink alone are set
//! to overprint, as prepress does and as GWG 2022 asks, so that they
//! print over the inks under them instead of knocking a white gap out of
//! them, which misregistration would show.
//!
//! Text smaller than [`TEXT`] and lines (strokes, and rectangles filled
//! as rules) thinner than [`LINE`] whose colour is DeviceCMYK with only
//! the black component (`0 0 0 k`, any tint above 0) get a graphics state
//! with overprint on and overprint mode 1, with which the zero cyan,
//! magenta and yellow leave the inks below as they are. The black itself
//! still replaces the black below. Everything else is drawn with the
//! overprint the document sets.
//!
//! The size of text is the size it is set at (`Tf` and the matrices),
//! or the size its glyphs are drawn at when that is smaller: printers'
//! preflight reads the first, and LuaTeX embeds CFF fonts of 2048 units
//! per em with glyphs drawn 2.048 times larger than their set size.
//!
//! The pages' content streams and the forms they draw are interpreted,
//! with the transformation, the colours, the line width, the text state
//! and the overprint of the graphics state. Before each painting
//! operator, a `gs` that sets the overprint wanted is inserted when it
//! differs from what is in effect. A form drawn in more than one place
//! is changed as its first use needs.

use std::collections::{BTreeMap, BTreeSet};

use retex_pdf_reader::{Dict, Object};

use crate::cmyk::replace_stream;
use crate::content::{self, Token};
use crate::fonts::Fonts;
use crate::state::{self, Interpreter, Overprint, State};
use crate::table::{Entry, Table, name, set};
use retex_pdf_reader::matrix::concat;

/// Text below this size (in PostScript points, as printed) overprints
/// when it is black (GWG 2022: 12 pt).
pub const TEXT: f64 = 12.0;
/// Lines thinner than this (in PostScript points) overprint when they
/// are black (GWG 2022: 2 pt).
pub const LINE: f64 = 2.0;

/// The name of the graphics state resource that sets `o`.
fn resource_name(o: Overprint) -> Vec<u8> {
    format!(
        "RXop{}{}{}",
        u8::from(o.stroke),
        u8::from(o.fill),
        u8::from(o.mode1)
    )
    .into_bytes()
}

/// What black overprint follows besides the common graphics state, whose
/// overprint is the one the document sets.
#[derive(Clone, Default)]
struct Black {
    /// Whether the fill and the stroke colours are black ink alone in
    /// DeviceCMYK.
    fill_black: bool,
    stroke_black: bool,
    /// Whether the fill and stroke spaces are DeviceCMYK.
    fill_cmyk: bool,
    stroke_cmyk: bool,
    /// The overprint in effect (the document's, or one inserted here).
    actual: Overprint,
}

type Gs = State<Black>;

/// Whether CMYK `c` is black ink alone.
fn black_ink(c: &[f64]) -> bool {
    matches!(c, [c, m, y, k] if *c <= 0.0 && *m <= 0.0 && *y <= 0.0 && *k > 0.0)
}

/// What the pass changes, collected before it is written.
struct Pass<'a> {
    t: &'a Table,
    /// Streams rewritten: their new content.
    streams: BTreeMap<u32, Vec<u8>>,
    /// The overprint states inserted, by the object whose resources must
    /// name them (a page or a form).
    used: BTreeMap<u32, BTreeSet<Overprint>>,
    /// The forms already looked at.
    forms: BTreeSet<u32>,
    fonts: Fonts<'a>,
    /// The number of objects set to overprint.
    count: usize,
}

/// Sets black small text and thin black lines to overprint, in every
/// page of `t`. Returns how many objects (text strings, lines) now
/// overprint.
pub fn black(t: &mut Table) -> usize {
    let mut pass = Pass {
        t,
        streams: BTreeMap::new(),
        used: BTreeMap::new(),
        forms: BTreeSet::new(),
        fonts: Fonts::new(t),
        count: 0,
    };
    for (n, page) in pass.t.pages() {
        let res = page.get(b"Resources").and_then(|r| pass.t.dict(r)).cloned();
        let mut it = Interpreter::new(State::new(Black::default()));
        for s in pass.t.content_refs(&page) {
            pass.stream(s, n, res.as_ref(), &mut it, 0);
        }
    }
    let Pass {
        streams,
        used,
        count,
        ..
    } = pass;
    if used.is_empty() {
        return 0;
    }
    for (n, data) in streams {
        replace_stream(t, n, &data);
    }
    let mut states = BTreeMap::new();
    for (owner, set_of) in used {
        for o in set_of {
            let r = *states.entry(o).or_insert_with(|| {
                let mut d = Dict::default();
                set(&mut d, b"Type", name(b"ExtGState"));
                set(&mut d, b"OP", Object::Bool(o.stroke));
                set(&mut d, b"op", Object::Bool(o.fill));
                set(&mut d, b"OPM", Object::Int(i64::from(o.mode1)));
                t.add(Entry::Plain(Object::Dict(d)))
            });
            add_resource(t, owner, &resource_name(o), r);
        }
    }
    count
}

/// Names graphics state object `r` as `key` in the `ExtGState`
/// resources of page or form `owner`.
fn add_resource(t: &mut Table, owner: u32, key: &[u8], r: u32) {
    let value = Object::Ref(r, 0);
    // The resources: in the object, or another object it refers to; a
    // page that inherits them gets its own copy.
    let res = t
        .get(owner)
        .and_then(Entry::dict)
        .and_then(|d| d.get(b"Resources"))
        .cloned();
    let res_ref = match res {
        Some(Object::Ref(n, _)) => Some(n),
        Some(_) => None,
        None => {
            let inherited = t
                .pages()
                .into_iter()
                .find(|(n, _)| *n == owner)
                .and_then(|(_, p)| p.get(b"Resources").and_then(|r| t.dict(r)).cloned())
                .unwrap_or_default();
            if let Some(d) = t.get_mut(owner).and_then(Entry::dict_mut) {
                set(d, b"Resources", Object::Dict(inherited));
            }
            None
        }
    };
    // The ExtGState dictionary: direct in the resources, or an object.
    let ext = {
        let res = match res_ref {
            Some(n) => t.get(n).and_then(Entry::dict),
            None => t
                .get(owner)
                .and_then(Entry::dict)
                .and_then(|d| match d.get(b"Resources") {
                    Some(Object::Dict(r)) => Some(r),
                    _ => None,
                }),
        };
        match res.and_then(|r| r.get(b"ExtGState")) {
            Some(Object::Ref(n, _)) => Some(*n),
            _ => None,
        }
    };
    if let Some(e) = ext {
        if let Some(d) = t.get_mut(e).and_then(Entry::dict_mut) {
            set(d, key, value);
        }
        return;
    }
    let res = match res_ref {
        Some(n) => t.get_mut(n).and_then(Entry::dict_mut),
        None => t.get_mut(owner).and_then(Entry::dict_mut).and_then(|d| {
            match d.0.iter_mut().find(|(k, _)| k == b"Resources") {
                Some((_, Object::Dict(r))) => Some(r),
                _ => None,
            }
        }),
    };
    let Some(res) = res else { return };
    match res.0.iter_mut().find(|(k, _)| k == b"ExtGState") {
        Some((_, Object::Dict(e))) => set(e, key, value),
        _ => {
            let mut e = Dict::default();
            set(&mut e, key, value);
            set(res, b"ExtGState", Object::Dict(e));
        }
    }
}

impl Pass<'_> {
    /// Interprets (and rewrites) content stream `n`, drawn by `owner`
    /// (a page or a form) with resources `res`, from the state of `it`.
    fn stream(
        &mut self,
        n: u32,
        owner: u32,
        res: Option<&Dict>,
        it: &mut Interpreter<Black>,
        depth: usize,
    ) {
        if depth > 12 {
            return;
        }
        let t = self.t;
        let Some(Entry::Stream { dict, data }) = t.get(n) else {
            return;
        };
        let Ok(decoded) = retex_pdf_reader::filter::decode(dict, data) else {
            return;
        };
        let tokens = content::parse(&decoded);
        let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
        let mut operands: Vec<Token> = Vec::new();
        let mut changed = false;
        for tok in tokens {
            let op = match tok {
                Token::Op(op) => op,
                Token::Operand(_) => {
                    operands.push(tok);
                    continue;
                }
                Token::InlineImage { .. } => {
                    let document = it.gs.overprint;
                    changed |= self.want(&mut it.gs, document, owner, &mut out);
                    out.append(&mut operands);
                    out.push(tok);
                    continue;
                }
            };
            let nums = content::numbers(&operands).unwrap_or_default();
            // The overprint the operator paints with, if it paints.
            let mut paint: Option<Overprint> = None;
            it.step(t, res, &op, &operands, &nums);
            if let Some(paints) = state::painting(&op) {
                let path = it.take_path();
                let gs = &it.gs;
                if paints.fills || paints.strokes {
                    let mut o = gs.overprint;
                    let mut set_here = false;
                    let has_path = path.bbox.is_some();
                    let rule = path.rects_only && path.thinnest < LINE;
                    if has_path && paints.fills && rule && gs.own.fill_black {
                        o.fill = true;
                        o.mode1 = true;
                        set_here = true;
                    }
                    let thin = gs.drawn_line_width() < LINE;
                    if has_path && paints.strokes && thin && gs.own.stroke_black {
                        o.stroke = true;
                        o.mode1 = true;
                        set_here = true;
                    }
                    if set_here {
                        self.count += 1;
                    }
                    paint = Some(o);
                }
            }
            let gs = &mut it.gs;
            match op.as_slice() {
                b"gs" => {
                    if let Some(d) = state::ext_gstate(t, res, &operands) {
                        gs.own.actual.set(d);
                    }
                }
                b"k" | b"K" if nums.len() == 4 => {
                    if op == b"k" {
                        gs.own.fill_cmyk = true;
                        gs.own.fill_black = black_ink(&nums);
                    } else {
                        gs.own.stroke_cmyk = true;
                        gs.own.stroke_black = black_ink(&nums);
                    }
                }
                b"g" | b"rg" => {
                    gs.own.fill_cmyk = false;
                    gs.own.fill_black = false;
                }
                b"G" | b"RG" => {
                    gs.own.stroke_cmyk = false;
                    gs.own.stroke_black = false;
                }
                b"cs" | b"CS" => {
                    let cmyk = matches!(operands.last(),
                        Some(Token::Operand(o)) if is_device_cmyk(t, o, res));
                    // The initial colour of DeviceCMYK is black.
                    if op == b"cs" {
                        gs.own.fill_cmyk = cmyk;
                        gs.own.fill_black = cmyk;
                    } else {
                        gs.own.stroke_cmyk = cmyk;
                        gs.own.stroke_black = cmyk;
                    }
                }
                b"sc" | b"scn" => gs.own.fill_black = gs.own.fill_cmyk && black_ink(&nums),
                b"SC" | b"SCN" => gs.own.stroke_black = gs.own.stroke_cmyk && black_ink(&nums),
                b"sh" => paint = Some(gs.overprint),
                b"Do" => {
                    changed |= self.want(gs, gs.overprint, owner, &mut out);
                    if let Some(f) = state::xobject(t, res, &operands) {
                        self.form(f, gs, res, depth);
                    }
                }
                // Text.
                b"Tj" | b"TJ" | b"'" | b"\"" => {
                    // The size the text is set at, or the size its glyphs
                    // are drawn at if smaller: a CFF font whose outlines
                    // are in 2048 units per em under a matrix of 1/1000
                    // (as LuaTeX embeds them) is set at half its size,
                    // which is what printers' preflight reads.
                    let scale = gs
                        .text
                        .font
                        .map_or(1.0, |f| self.fonts.get(f).checked_scale());
                    let trm = concat(it.tm, gs.ctm);
                    let size =
                        gs.text.size.abs() * scale * (trm[2] * trm[2] + trm[3] * trm[3]).sqrt();
                    let mut o = gs.overprint;
                    let fills = matches!(gs.text.render, 0 | 2 | 4 | 6);
                    let strokes = matches!(gs.text.render, 1 | 2 | 5 | 6);
                    let small = size < TEXT && gs.text.render != 3 && gs.text.render != 7;
                    // Text drawn with both fill and stroke overprints only
                    // when both are black.
                    let fill_ok = !fills || gs.own.fill_black;
                    let stroke_ok = !strokes || gs.own.stroke_black;
                    if small && fill_ok && stroke_ok && (fills || strokes) {
                        if fills {
                            o.fill = true;
                        }
                        if strokes {
                            o.stroke = true;
                        }
                        o.mode1 = true;
                        if o != gs.overprint {
                            self.count += 1;
                        }
                    }
                    paint = Some(o);
                }
                _ => {}
            }
            if let Some(o) = paint {
                changed |= self.want(gs, o, owner, &mut out);
            }
            out.append(&mut operands);
            out.push(Token::Op(op));
        }
        out.append(&mut operands);
        if changed {
            self.streams.insert(n, content::write(&out));
        }
    }

    /// Makes overprint `o` the one in effect, inserting a `gs` into
    /// `out` if it is not; the resources of `owner` will name it.
    /// Returns whether one was inserted.
    fn want(&mut self, gs: &mut Gs, o: Overprint, owner: u32, out: &mut Vec<Token>) -> bool {
        if gs.own.actual == o {
            return false;
        }
        out.push(Token::Operand(Object::Name(resource_name(o))));
        out.push(Token::Op(b"gs".to_vec()));
        self.used.entry(owner).or_default().insert(o);
        gs.own.actual = o;
        true
    }

    /// Form XObject `n`, drawn with `gs` (resources `res` of what draws
    /// it, for a form without its own): interpreted once.
    fn form(&mut self, n: u32, gs: &Gs, res: Option<&Dict>, depth: usize) {
        let t = self.t;
        let Some(Entry::Stream { dict, .. }) = t.get(n) else {
            return;
        };
        if dict.get(b"Subtype").and_then(Object::as_name) != Some(b"Form") || !self.forms.insert(n)
        {
            return;
        }
        let mut g = gs.clone();
        if let Some(m) = state::form_matrix(t, dict) {
            g.ctm = concat(m, g.ctm);
        }
        let own = dict.get(b"Resources").and_then(|r| t.dict(r)).cloned();
        if own.is_none() {
            // A form without resources uses those of what draws it: the
            // graphics states cannot be named in it.
            return;
        }
        let mut it = Interpreter::new(g);
        self.stream(n, n, own.as_ref().or(res), &mut it, depth + 1);
    }
}

/// Whether colour space operand `o` is DeviceCMYK (by name, or a
/// resource of `res` that is that name).
fn is_device_cmyk(t: &Table, o: &Object, res: Option<&Dict>) -> bool {
    match o.as_name() {
        Some(b"DeviceCMYK") => true,
        Some(_) => matches!(
            state::resource(t, res, b"ColorSpace", o).and_then(|v| t.resolve(v)),
            Some(Object::Name(d)) if d == b"DeviceCMYK"
        ),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page file drawing `content` with a font F1 (object 5) and
    /// graphics state resources `ext`.
    fn page(content: &str, ext: Dict) -> Table {
        let mut catalog = Dict::default();
        set(&mut catalog, b"Type", name(b"Catalog"));
        set(&mut catalog, b"Pages", Object::Ref(2, 0));
        let mut pages = Dict::default();
        set(&mut pages, b"Type", name(b"Pages"));
        set(&mut pages, b"Kids", Object::Array(vec![Object::Ref(3, 0)]));
        set(&mut pages, b"Count", Object::Int(1));
        let mut fonts = Dict::default();
        set(&mut fonts, b"F1", Object::Ref(5, 0));
        let mut res = Dict::default();
        set(&mut res, b"Font", Object::Dict(fonts));
        if !ext.0.is_empty() {
            set(&mut res, b"ExtGState", Object::Dict(ext));
        }
        let mut p = Dict::default();
        set(&mut p, b"Type", name(b"Page"));
        set(&mut p, b"Parent", Object::Ref(2, 0));
        set(
            &mut p,
            b"MediaBox",
            Object::Array(vec![
                Object::Int(0),
                Object::Int(0),
                Object::Int(200),
                Object::Int(200),
            ]),
        );
        set(&mut p, b"Contents", Object::Ref(4, 0));
        set(&mut p, b"Resources", Object::Dict(res));
        let mut font = Dict::default();
        set(&mut font, b"Type", name(b"Font"));
        set(&mut font, b"Subtype", name(b"Type1"));
        Table {
            objects: vec![
                None,
                Some(Entry::Plain(Object::Dict(catalog))),
                Some(Entry::Plain(Object::Dict(pages))),
                Some(Entry::Plain(Object::Dict(p))),
                Some(Entry::Stream {
                    dict: Dict::default(),
                    data: content.as_bytes().to_vec(),
                }),
                Some(Entry::Plain(Object::Dict(font))),
            ],
            root: 1,
            info: None,
            id: None,
        }
    }

    fn content(t: &Table) -> String {
        let Some(Entry::Stream { dict, data }) = t.get(4) else {
            panic!("no content");
        };
        let d = retex_pdf_reader::filter::decode(dict, data).unwrap();
        String::from_utf8_lossy(&d)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn small_black_text_and_thin_black_lines_overprint() {
        let mut t = page(
            "BT /F1 9 Tf 0 0 0 0.9 k 10 10 Td (small) Tj ET \
             BT /F1 14 Tf 10 50 Td (large) Tj ET \
             BT /F1 9 Tf 0.5 0 0 1 k 10 90 Td (rich) Tj ET \
             0 0 0 1 K 0.5 w 10 120 m 190 120 l S 3 w 10 130 m 190 130 l S \
             0 0 0 1 k 10 140 180 1 re f 10 150 180 20 re f",
            Dict::default(),
        );
        assert_eq!(black(&mut t), 3);
        assert_eq!(
            content(&t),
            "BT /F1 9 Tf 0 0 0 0.9 k 10 10 Td /RXop011 gs (small) Tj ET \
             BT /F1 14 Tf 10 50 Td /RXop000 gs (large) Tj ET \
             BT /F1 9 Tf 0.5 0 0 1 k 10 90 Td (rich) Tj ET \
             0 0 0 1 K 0.5 w 10 120 m 190 120 l /RXop101 gs S 3 w 10 130 m 190 130 l \
             /RXop000 gs S 0 0 0 1 k 10 140 180 1 re /RXop011 gs f 10 150 180 20 re \
             /RXop000 gs f"
        );
        // The graphics states are named in the page's resources.
        let (_, p) = &t.pages()[0];
        let res = p.get(b"Resources").and_then(|r| t.dict(r)).unwrap();
        let ext = res.get(b"ExtGState").and_then(|e| t.dict(e)).unwrap();
        let on = ext.get(b"RXop011").and_then(|g| t.dict(g)).unwrap();
        assert_eq!(on.get(b"op"), Some(&Object::Bool(true)));
        assert_eq!(on.get(b"OP"), Some(&Object::Bool(false)));
        assert_eq!(on.get(b"OPM"), Some(&Object::Int(1)));
    }

    #[test]
    fn the_size_as_printed_and_the_document_s_overprint() {
        // 1 pt text scaled 10 times by the text matrix is small, by 13
        // times not; text already overprinting is left as it is.
        let mut ext = Dict::default();
        let mut g = Dict::default();
        set(&mut g, b"OP", Object::Bool(true));
        set(&mut g, b"OPM", Object::Int(1));
        set(&mut ext, b"G1", Object::Dict(g));
        let mut t = page(
            "0 0 0 1 k BT /F1 1 Tf 10 0 0 10 10 10 Tm (ten) Tj 13 0 0 13 10 50 Tm (13) Tj ET \
             /G1 gs BT /F1 9 Tf (own) Tj ET",
            ext,
        );
        assert_eq!(black(&mut t), 1);
        assert_eq!(
            content(&t),
            "0 0 0 1 k BT /F1 1 Tf 10 0 0 10 10 10 Tm /RXop011 gs (ten) Tj 13 0 0 13 10 50 Tm \
             /RXop000 gs (13) Tj ET /G1 gs BT /F1 9 Tf (own) Tj ET"
        );
    }

    #[test]
    fn nothing_black_nothing_changed() {
        let mut t = page(
            "0 0 1 0 k BT /F1 9 Tf (cyan) Tj ET 0.2 g 10 10 100 1 re f",
            Dict::default(),
        );
        let before = content(&t);
        assert_eq!(black(&mut t), 0);
        assert_eq!(content(&t), before);
    }

    #[test]
    fn a_text_object_over_two_content_streams() {
        // Producers split a page's content anywhere between two tokens:
        // the text matrix goes on in the second stream.
        let mut t = page("0 0 0 1 k BT /F1 1 Tf 20 0 0 20 10 10 Tm", Dict::default());
        t.objects.push(Some(Entry::Stream {
            dict: Dict::default(),
            data: b"(large) Tj ET".to_vec(),
        }));
        let streams = vec![Object::Ref(4, 0), Object::Ref(6, 0)];
        let page = t.get_mut(3).and_then(Entry::dict_mut).unwrap();
        set(page, b"Contents", Object::Array(streams));
        assert_eq!(black(&mut t), 0);
    }

    #[test]
    fn a_font_set_by_a_graphics_state() {
        let mut g = Dict::default();
        let font = vec![Object::Ref(5, 0), Object::Int(20)];
        set(&mut g, b"Font", Object::Array(font));
        let mut ext = Dict::default();
        set(&mut ext, b"G1", Object::Dict(g));
        let mut t = page("0 0 0 1 k /G1 gs BT 10 10 Td (large) Tj ET", ext);
        assert_eq!(black(&mut t), 0);
    }
}
