//! luaotfload's node processor: OpenType shaping applied to node lists.
//!
//! A *run* is a sequence of unprocessed glyphs of one OpenType font,
//! possibly interrupted by discretionaries whose lists hold only such
//! glyphs. Runs are shaped with [`retex_font::Shaper`] and the glyph nodes
//! are replaced by the result (glyphs, ligatures with their components,
//! font kerns). Shaped glyphs are marked as processed (subtype bit 256),
//! as LuaTeX's `node.protect_glyphs` does.
//!
//! Discretionaries take part in shaping as luaotfload does. Observed with
//! `luatex` (Latin Modern and Linux Libertine, see the regression tests):
//!
//! * The unbroken text (each discretionary replaced by its replacement
//!   list) is shaped as a whole. Its glyphs that come entirely from text
//!   before a discretionary stay in front of it, those entirely from text
//!   after it stay behind it; everything in between (kerns across the
//!   break point, ligatures that span it) becomes the replacement list. So
//!   a kern between `n` and `t` gives `n{-||[k]}t`, and `of\-fice` gives
//!   `o{f-|ﬁ|ﬃ}ce`.
//! * The pre-break list is the characters the replacement took from the
//!   left followed by the pre-break text, shaped on their own; the
//!   post-break list likewise. The glyph outside next to them only adds a
//!   kern at the boundary: in bold Libertine (no `ffl` ligature)
//!   `af\-fluent` gives `a{f-|f[k]|ﬀ[k]}luent`, without an `fl` ligature
//!   in the post-break list.
//! * Glyphs before a discretionary that the text before it shapes
//!   differently when the pre-break text follows (a ligature with its
//!   first character, a substitution whose context reaches into it) go
//!   into the discretionary too, in all three lists: with added `s t`
//!   and `e s` ligatures (in this order), `fes\-tival` gives
//!   `f{(es)-|t|e(st)}ival`. When the replacement then reaches the end of
//!   the run (`fes\-t`), those glyphs keep their unbroken forms in the
//!   pre-break list: `f{e s-|t|e(st)}`.
//! * Contextual lookups in the pre-break and post-break texts see the
//!   text before and after the discretionary.
//! * When two discretionaries follow each other directly, nothing is
//!   shaped across them (`W\-\-o` gets no kern). This includes two that a
//!   ligature has made neighbours by taking the text between them: in
//!   EB Garamond Italic, `ef\-fi\-e` gives `e{f-|ﬁ|ﬃ}{-||}e`, without the
//!   kern between `ﬃ` and `e`.
//! * In base mode, the discretionaries of hyphenation and of explicit
//!   hyphens get no boundary kern before their pre-break text, nor
//!   explicit hyphens in their replacement (as with TFM fonts).
//!
//! `mode=harf` fonts (polyglossia's default) differ, as HarfBuzz reports
//! where breaking the shaped text is safe: a discretionary also takes the
//! glyphs on either side up to a boundary without a kern (`AV\-AV` puts
//! the whole word into it), its pre-break and post-break texts get no
//! kern with the glyphs outside, and discretionaries whose glyphs overlap
//! become one, with the first one's pre-break and the last one's
//! post-break text (`W\-\-o` gives `{W-|o|W[k]o}`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use retex_engine::Engine;
use retex_engine::nodes::{GlyphData, NodeData, NodeRef, glyph_sub, id, kern_sub};
use retex_font::{LoadedFont, ShapedItem};

use crate::luaotfload::loaded_font;
use crate::otfactual;

/// Protection bit LuaTeX sets in the subtype of processed glyphs.
const PROTECTED: u16 = 256;

/// The unprocessed glyph `p` in font `font`, if it is one.
fn is_raw_glyph(e: &Engine, p: NodeRef, font: u32) -> bool {
    let n = e.nodes.get(p);
    matches!(&n.data, NodeData::Glyph(g) if g.font == font && n.subtype < PROTECTED)
}

/// The nodes of the list starting at `head`, if all are unprocessed glyphs
/// of `font`.
fn glyph_list(e: &Engine, head: NodeRef, font: u32) -> Option<Vec<NodeRef>> {
    let mut v = Vec::new();
    let mut p = head;
    while !p.is_null() {
        if !is_raw_glyph(e, p, font) {
            return None;
        }
        v.push(p);
        p = e.nodes.next(p);
    }
    Some(v)
}

fn disc_lists(e: &Engine, d: NodeRef) -> [NodeRef; 3] {
    match &e.nodes.get(d).data {
        NodeData::Disc {
            pre, post, replace, ..
        } => [*pre, *post, *replace],
        _ => [NodeRef::NULL; 3],
    }
}

fn set_disc_lists(e: &mut Engine, d: NodeRef, lists: [NodeRef; 3]) {
    if let NodeData::Disc {
        pre, post, replace, ..
    } = &mut e.nodes.get_mut(d).data
    {
        [*pre, *post, *replace] = lists;
    }
}

/// How many characters of context [`context`] collects on each side.
const CONTEXT_LEN: usize = 8;

/// The text around a run that contextual lookups can see: from `p`
/// onwards (or backwards), glue counts as a space and glyphs of `font` as
/// their characters; anything else ends it. Observed with luaotfload (Inter's
/// `calt`: `A) v` keeps the default `)`, `A)\kern0pt v`, `A)~v` and
/// `A)\penalty0 v` get the capital form).
fn context(e: &Engine, mut p: NodeRef, font: u32, forward: bool) -> Vec<u32> {
    let mut out = Vec::new();
    while !p.is_null() && out.len() < CONTEXT_LEN {
        match &e.nodes.get(p).data {
            NodeData::Glue { .. } => out.push(0x20),
            NodeData::Glyph(g) if g.font == font => out.push(g.chr),
            _ => break,
        }
        p = if forward {
            e.nodes.next(p)
        } else {
            e.nodes.prev(p)
        };
    }
    if !forward {
        out.reverse();
    }
    out
}

fn chr(e: &Engine, p: NodeRef) -> u32 {
    match &e.nodes.get(p).data {
        NodeData::Glyph(g) => g.chr,
        _ => 0,
    }
}

/// A run: glyph segments separated by discretionaries
/// (`segs.len() == discs.len() + 1`).
struct DiscRun {
    segs: Vec<Vec<NodeRef>>,
    discs: Vec<NodeRef>,
    /// Pre, post and replacement glyphs of each discretionary.
    lists: Vec<[Vec<NodeRef>; 3]>,
}

thread_local! {
    /// Glyphs given a kern after them by a single adjustment, with their
    /// kerns before and after, for [`take_injections`].
    static INJECTIONS: std::cell::RefCell<Vec<(NodeRef, i32, i32)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The glyphs [`process_list`] gave a kern after them through a single
/// adjustment (`palt`), with their kerns before and after: luaotfload
/// records those as the glyph's `injections` property, which luatexja
/// reads to keep the kern with its character.
pub fn take_injections() -> Vec<(NodeRef, i32, i32)> {
    INJECTIONS.with(|v| std::mem::take(&mut *v.borrow_mut()))
}

/// Shapes all runs of unprocessed glyphs in the list starting at `head`
/// (luaotfload's node mode); `rtl` tells whether the list is a right to left
/// box's. Returns the (possibly new) head of the list.
pub fn process_list(e: &mut Engine, head: NodeRef, rtl: bool) -> NodeRef {
    let mut head = head;
    let mut marks: HashMap<u32, bool> = HashMap::new();
    // The text direction: the box's or the paragraph's (its local_par
    // node), changed by direction nodes.
    let mut base_rtl = rtl;
    let mut dirs: Vec<bool> = Vec::new();
    let mut p = head;
    while !p.is_null() {
        let node = e.nodes.get(p);
        // A run starts at a glyph or, in node mode, at a discretionary
        // followed by one (`$x$-T` kerns the hyphen of its replacement
        // with the `T`, as observed).
        let start = match &node.data {
            NodeData::Glyph(g) if node.subtype < PROTECTED => {
                loaded_font(e, g.font).map(|lf| (g.font, lf, None))
            }
            NodeData::Disc { .. } => disc_run_start(e, p).and_then(|(f, l)| {
                loaded_font(e, f)
                    .filter(|lf| lf.request.mode == retex_font::Mode::Node)
                    .map(|lf| (f, lf, Some(l)))
            }),
            _ => None,
        };
        match (&node.data, start) {
            (_, Some((font, lf, lists))) => {
                let mut run = match lists {
                    None => DiscRun {
                        segs: vec![vec![p]],
                        discs: Vec::new(),
                        lists: Vec::new(),
                    },
                    Some(l) => DiscRun {
                        segs: vec![Vec::new(), Vec::new()],
                        discs: vec![p],
                        lists: vec![l],
                    },
                };
                let mut q = e.nodes.next(p);
                while !q.is_null() {
                    if is_raw_glyph(e, q, font) {
                        run.segs.last_mut().expect("segment").push(q);
                    } else if e.nodes.id(q) == id::DISC {
                        let [pre, post, rep] = disc_lists(e, q);
                        let (Some(a), Some(b), Some(c)) = (
                            glyph_list(e, pre, font),
                            glyph_list(e, post, font),
                            glyph_list(e, rep, font),
                        ) else {
                            break;
                        };
                        run.discs.push(q);
                        run.lists.push([a, b, c]);
                        run.segs.push(Vec::new());
                    } else {
                        break;
                    }
                    q = e.nodes.next(q);
                }
                let first = p;
                let marks = *marks.entry(font).or_insert_with(|| {
                    let mut chars = Vec::new();
                    font_chars(e, head, font, &mut chars);
                    lf.shaper.has_marks(&lf.file, &lf.tex, &chars)
                });
                let rtl = dirs.last().copied().unwrap_or(base_rtl);
                let ctx = if lf.shaper.uses_context {
                    (
                        context(e, e.nodes.prev(first), font, false),
                        context(e, q, font, true),
                        marks,
                        rtl,
                    )
                } else {
                    (Vec::new(), Vec::new(), marks, rtl)
                };
                let space = contextual_space(e, &lf, font, &run, q);
                let new_first = if run.discs.is_empty() {
                    shape_plain(e, &lf, &run.segs[0], &ctx)
                } else {
                    shape_runs(e, &lf, run, &ctx)
                };
                if lf.request.mode != retex_font::Mode::Base {
                    space_kerns(e, &lf, font, new_first, q);
                    widen_space(e, q, space);
                }
                if lf.request.mode == retex_font::Mode::Harf && lf.file.bitmap_bboxes.is_some() {
                    unimaged_to_null_font(e, &lf, font, new_first, q);
                }
                if first == head {
                    head = new_first;
                }
                p = q;
            }
            (NodeData::LocalPar { dir, .. }, _) => {
                base_rtl = *dir == 1;
                p = e.nodes.next(p);
            }
            (NodeData::Dir { dir, .. }, _) => {
                if node.subtype == 0 {
                    dirs.push(*dir == 1);
                } else {
                    dirs.pop();
                }
                p = e.nodes.next(p);
            }
            (NodeData::Disc { .. }, _) => {
                let lists = disc_lists(e, p);
                let rtl = dirs.last().copied().unwrap_or(base_rtl);
                let new = lists.map(|l| {
                    if l.is_null() {
                        l
                    } else {
                        process_list(e, l, rtl)
                    }
                });
                set_disc_lists(e, p, new);
                p = e.nodes.next(p);
            }
            _ => p = e.nodes.next(p),
        }
    }
    head
}

/// For a discretionary `d` whose lists hold only unprocessed glyphs of
/// one font (at least one), followed by such a glyph: the font and the
/// lists' glyphs.
fn disc_run_start(e: &Engine, d: NodeRef) -> Option<(u32, [Vec<NodeRef>; 3])> {
    let next = e.nodes.next(d);
    if next.is_null() {
        return None;
    }
    let n = e.nodes.get(next);
    let font = match &n.data {
        NodeData::Glyph(g) if n.subtype < PROTECTED => g.font,
        _ => return None,
    };
    let [pre, post, rep] = disc_lists(e, d);
    let lists = [
        glyph_list(e, pre, font)?,
        glyph_list(e, post, font)?,
        glyph_list(e, rep, font)?,
    ];
    if lists.iter().all(Vec::is_empty) {
        return None;
    }
    Some((font, lists))
}

/// In a mode=harf colour bitmap font, the glyphs from `first` to before
/// `after` without an image (characters missing from the font, zero
/// width joiners) go to the null font, so that they take no room (as
/// observed with Noto Color Emoji; LuaTeX then reports a missing
/// character at shipout for those that are not ignorable).
fn unimaged_to_null_font(
    e: &mut Engine,
    lf: &LoadedFont,
    font: u32,
    first: NodeRef,
    after: NodeRef,
) {
    let Some(boxes) = &lf.file.bitmap_bboxes else {
        return;
    };
    let mut p = first;
    while !p.is_null() && p != after {
        if let NodeData::Glyph(g) = &mut e.nodes.get_mut(p).data
            && g.font == font
            && !lf
                .tex
                .glyph(g.chr)
                .is_some_and(|gid| boxes.get(usize::from(gid)).is_some_and(Option::is_some))
        {
            g.font = 0;
        }
        p = e.nodes.next(p);
    }
}

/// luaotfload's kerning with spaces (observed with lualatex, in node and
/// harf modes): glue right before the shaped run starting at `first`
/// gets the font's kern between the space and the run's first glyph,
/// and glue at `after`, right after the run, the kern between its last
/// glyph and the space (Erewhon kerns a space and T by -34 units, Source
/// Serif V and a space by -39). Only the glue's width changes; any glue
/// of positive width counts (not the zero-width glue that ends LaTeX's
/// `\hspace*`, nor `\hfil`), but only directly next to the glyph, and
/// only in the glyph's font with its kerning on.
fn space_kerns(e: &mut Engine, lf: &LoadedFont, font: u32, first: NodeRef, after: NodeRef) {
    let Some(space) = lf.tex.glyph(32) else {
        return;
    };
    let gid = |e: &Engine, p: NodeRef| -> Option<u16> {
        match &e.nodes.get(p).data {
            NodeData::Glyph(g) if g.font == font => lf.tex.glyph(g.chr),
            _ => None,
        }
    };
    let add = |e: &mut Engine, glue: NodeRef, k: i32| {
        if k != 0
            && let NodeData::Glue { spec, .. } = &mut e.nodes.get_mut(glue).data
            && spec.width > 0
        {
            spec.width += k;
        }
    };
    let before = e.nodes.prev(first);
    // The glyphs at the ends, inside any ActualText spans.
    let mut glyph = first;
    while !glyph.is_null() && glyph != after && otfactual::is_span_literal(e, glyph) {
        glyph = e.nodes.next(glyph);
    }
    if !before.is_null()
        && e.nodes.id(before) == id::GLUE
        && let Some(g) = gid(e, glyph)
    {
        let k = lf.shaper.pair_kern(&lf.file, &lf.tex, space, g);
        add(e, before, k);
    }
    if !after.is_null() && e.nodes.id(after) == id::GLUE {
        let mut last = e.nodes.prev(after);
        while !last.is_null() && last != before && otfactual::is_span_literal(e, last) {
            last = e.nodes.prev(last);
        }
        if let Some(g) = gid(e, last) {
            let k = lf.shaper.pair_kern(&lf.file, &lf.tex, g, space);
            add(e, after, k);
        }
    }
}

/// Adds `change` to the width of the glue `glue` next to a run, if it has
/// one (see [`space_kerns`]).
fn widen_space(e: &mut Engine, glue: NodeRef, change: i32) {
    if change != 0
        && let NodeData::Glue { spec, .. } = &mut e.nodes.get_mut(glue).data
        && spec.width > 0
    {
        spec.width += change;
    }
}

/// How much wider the space at `after`, right after `run`, is than the
/// font's in mode=harf (see `HarfFace::space_width`).
fn contextual_space(e: &Engine, lf: &LoadedFont, font: u32, run: &DiscRun, after: NodeRef) -> i32 {
    if lf.request.mode != retex_font::Mode::Harf || after.is_null() || e.nodes.id(after) != id::GLUE
    {
        return 0;
    }
    let seg = run.segs.last().map_or(&[][..], Vec::as_slice);
    let before: Vec<u32> = seg[seg.len().saturating_sub(CONTEXT_LEN)..]
        .iter()
        .map(|&p| chr(e, p))
        .collect();
    let next = context(e, e.nodes.next(after), font, true);
    let checked =
        |t: &[u32]| needs_harfbuzz(lf, t) || t.iter().any(|c| (0xAC00..=0xD7A3).contains(c));
    if !checked(&before) && !checked(&next) {
        return 0;
    }
    let Some(nominal) = e.font(font).shaped_space.or_else(|| {
        let g = lf.tex.glyph(0x20)?;
        Some(lf.tex.glyph_metrics(g).width)
    }) else {
        return 0;
    };
    lf.harf()
        .and_then(|h| h.space_width(&lf.tex, &before, &next))
        .map_or(0, |w| w - nominal)
}

/// Whether the script of `text`, or the one the request of `lf` names, needs
/// HarfBuzz.
fn needs_harfbuzz(lf: &LoadedFont, text: &[u32]) -> bool {
    retex_font::harf::needs_harfbuzz(text) || retex_font::harf::complex_script(&lf.request)
}

/// Builds nodes for shaped `items`; `src[i]` is the original glyph node of
/// input character `i`, whose data and attributes the new glyph inherits.
///
/// A glyph that comes from a single source glyph reuses that node (once;
/// `reused` collects them), as luaotfload changes glyph nodes in place: the
/// node keeps its identity, so Lua properties set before shaping survive
/// (tagpdf marks discretionary hyphens in `pre_shaping_filter` and rewrites
/// them in `post_shaping_filter`).
fn build(
    e: &mut Engine,
    items: &[ShapedItem],
    src: &[NodeRef],
    reused: &mut HashSet<NodeRef>,
    mode: retex_font::Mode,
) -> Vec<NodeRef> {
    let base = mode == retex_font::Mode::Base;
    let mut out = Vec::with_capacity(items.len());
    let Some(&last_src) = src.last() else {
        return out;
    };
    let source = |k: usize| src.get(k).copied().unwrap_or(last_src);
    for it in items {
        match it {
            ShapedItem::Glyph(g) => {
                let s = source(g.cluster);
                let mut data = match &e.nodes.get(s).data {
                    NodeData::Glyph(d) => d.clone(),
                    _ => GlyphData::default(),
                };
                let attr = e.nodes.get(s).attr.clone();
                data.chr = g.code;
                data.xoffset = g.x_offset;
                data.yoffset = g.y_offset;
                data.components = NodeRef::NULL;
                // Observed: shaped glyphs lose the character bit in every
                // mode; in base mode, where TeX's own ligaturing runs,
                // ligatures are marked as such (box displays show
                // "(ligature …)").
                let mut subtype = PROTECTED;
                if !g.components.is_empty() {
                    let mut ch = NodeRef::NULL;
                    let mut tail = NodeRef::NULL;
                    for (k, &c) in g.components.iter().enumerate() {
                        let n = e.nodes.copy_node(source(g.cluster + k));
                        if let NodeData::Glyph(gd) = &mut e.nodes.get_mut(n).data {
                            gd.chr = c;
                        }
                        if ch.is_null() {
                            ch = n;
                        } else {
                            e.nodes.link(tail, n);
                        }
                        tail = n;
                    }
                    data.components = ch;
                    // In node mode luaotfload keeps the components but does
                    // not mark the glyph as a ligature (observed subtype
                    // 256), so box displays show no "(ligature …)".
                    // Observed: `tlig`'s are marked in mode=harf too.
                    let tlig = mode == retex_font::Mode::Harf
                        && retex_font::shape::is_tlig_ligature(g.code);
                    subtype = if base || tlig {
                        PROTECTED | glyph_sub::LIGATURE
                    } else {
                        PROTECTED
                    };
                }
                let n = if data.components.is_null() && reused.insert(s) {
                    let node = e.nodes.get_mut(s);
                    node.subtype = subtype;
                    node.data = NodeData::Glyph(data);
                    s
                } else {
                    let n = e.nodes.alloc(id::GLYPH, subtype, NodeData::Glyph(data));
                    e.nodes.get_mut(n).attr = attr;
                    n
                };
                if let Some((l, r)) = g.injection {
                    INJECTIONS.with(|v| v.borrow_mut().push((n, l, r)));
                }
                out.push(n);
            }
            ShapedItem::Kern(k) => {
                let attr = e.nodes.get(last_src).attr.clone();
                let n = e.nodes.new_kern(*k, kern_sub::FONT);
                // luaotfload copies its kerns: they get the current line.
                e.nodes.sync_as_copied(n);
                e.nodes.get_mut(n).attr = attr;
                out.push(n);
            }
        }
    }
    // Kerns take the attributes of the glyph before them.
    for i in 1..out.len() {
        if e.nodes.id(out[i]) == id::KERN {
            let a = e.nodes.get(out[i - 1]).attr.clone();
            e.nodes.get_mut(out[i]).attr = a;
        }
    }
    out
}

/// Links `nodes` into a list and returns its head.
fn link_all(e: &mut Engine, nodes: &[NodeRef]) -> NodeRef {
    for w in nodes.windows(2) {
        e.nodes.link(w[0], w[1]);
    }
    if let Some(&f) = nodes.first() {
        e.nodes.get_mut(f).prev = NodeRef::NULL;
    }
    if let Some(&l) = nodes.last() {
        e.nodes.get_mut(l).next = NodeRef::NULL;
    }
    nodes.first().copied().unwrap_or(NodeRef::NULL)
}

/// Frees glyph nodes (each a single node in some list), except those
/// reused by [`build`].
fn free_glyphs(e: &mut Engine, nodes: &[NodeRef], reused: &HashSet<NodeRef>) {
    for &n in nodes {
        if !reused.contains(&n) {
            e.nodes.get_mut(n).next = NodeRef::NULL;
            e.nodes.flush_list(n);
        }
    }
}

/// Replaces the nodes from `first` to `last` (inclusive) of a list by
/// `new`; returns the node now in the place of `first`.
/// Links `new` between `prev` and `next` (either may be null), replacing
/// what was there. Returns the first node after `prev`.
fn splice(e: &mut Engine, prev: NodeRef, next: NodeRef, new: &[NodeRef]) -> NodeRef {
    let mut cur = prev;
    for &n in new {
        if cur.is_null() {
            e.nodes.get_mut(n).prev = NodeRef::NULL;
        } else {
            e.nodes.link(cur, n);
        }
        cur = n;
    }
    if cur.is_null() {
        return next;
    }
    e.nodes.link(cur, next);
    if !next.is_null() {
        e.nodes.get_mut(next).prev = cur;
    }
    new.first().copied().unwrap_or(next)
}

/// Shapes a run of glyphs without discretionaries.
/// Context characters before and after a run (see [`context`]), and
/// whether the list holds a combining mark of the run's font (see
/// `Shaper::has_marks`).
/// The text before and after a run, whether its font's characters
/// include marks, and whether it is right to left.
type Context = (Vec<u32>, Vec<u32>, bool, bool);

/// Shapes `text`: with HarfBuzz for mode=harf fonts when the text needs it
/// (complex scripts, right to left) and for the joining scripts (Arabic)
/// in node mode, else with retex's own shaper.
fn shape_text(
    lf: &LoadedFont,
    before: &[u32],
    text: &[u32],
    after: &[u32],
    marks: bool,
    rtl: bool,
) -> Vec<retex_font::ShapedItem> {
    let harf = lf.request.mode == retex_font::Mode::Harf;
    let use_hb = if harf {
        // HarfBuzz also forms the ligatures of emoji joined with zero
        // width joiners (observed with Noto Color Emoji: a couple kissing
        // is one glyph), and handles colour bitmap fonts' glyphs without
        // an image (see `HarfFace::shape`).
        // So does an instance of a variable font (HarfBuzz varies its
        // positioning, see `retex_font::variations`).
        rtl || needs_harfbuzz(lf, text)
            || text.contains(&0x200D)
            || text.iter().any(|&c| {
                retex_font::normalize::combining_class(c) != 0 && lf.tex.char(c).is_none()
            })
            || lf.file.bitmap_bboxes.is_some()
            || lf.instance.is_some()
    } else {
        lf.request.mode == retex_font::Mode::Node
            && text
                .iter()
                .any(|&c| retex_font::harf::joining_script(&[c]) && lf.tex.char(c).is_some())
    };
    if use_hb && let Some(h) = lf.harf() {
        return h.shape(&lf.tex, text, rtl);
    }
    let mut items = lf
        .shaper
        .shape_marked(&lf.file, &lf.tex, before, text, after, marks);
    if rtl {
        mirror_mark_offsets(lf, &mut items);
    }
    items
}

/// Right-to-left text: a mark's horizontal offset counts from the left
/// edge of its base, towards the left (as LuaTeX applies it there), not
/// from the end of the base. retex's shaper gives `anchors − advances`
/// (the advances from the base to the mark); the offset is then
/// `−(anchors)`. Observed with node-mode Hebrew in DejaVu Sans.
fn mirror_mark_offsets(lf: &LoadedFont, items: &mut [retex_font::ShapedItem]) {
    use retex_font::ShapedItem;
    let mut since_base = 0i32;
    for it in items.iter_mut() {
        match it {
            ShapedItem::Glyph(g) if g.x_offset == 0 && g.y_offset == 0 => {
                since_base = g
                    .glyph
                    .map(|gid| lf.tex.glyph_metrics(gid).width)
                    .unwrap_or(0);
            }
            ShapedItem::Glyph(g) => {
                if g.x_offset != 0 {
                    g.x_offset = -(g.x_offset + since_base);
                }
                since_base += g
                    .glyph
                    .map(|gid| lf.tex.glyph_metrics(gid).width)
                    .unwrap_or(0);
            }
            ShapedItem::Kern(k) => since_base += *k,
        }
    }
}

/// The characters of font `font` in the list `head`, discretionaries
/// included.
fn font_chars(e: &Engine, head: NodeRef, font: u32, out: &mut Vec<u32>) {
    let mut p = head;
    while !p.is_null() {
        match &e.nodes.get(p).data {
            NodeData::Glyph(g) if g.font == font => out.push(chr(e, p)),
            NodeData::Disc { .. } => {
                for l in disc_lists(e, p) {
                    font_chars(e, l, font, out);
                }
            }
            _ => {}
        }
        p = e.nodes.next(p);
    }
}

fn shape_plain(e: &mut Engine, lf: &Arc<LoadedFont>, run: &[NodeRef], ctx: &Context) -> NodeRef {
    let chars: Vec<u32> = run.iter().map(|&n| chr(e, n)).collect();
    let items = shape_text(lf, &ctx.0, &chars, &ctx.1, ctx.2, ctx.3);
    let unchanged = items.len() == run.len()
        && items.iter().zip(&chars).all(|(it, &c)| {
            matches!(it, ShapedItem::Glyph(g) if g.code == c && g.components.is_empty()
                && g.x_offset == 0 && g.y_offset == 0)
        });
    let first = run[0];
    let last = *run.last().expect("non-empty run");
    let mode = lf.request.mode;
    let (prev, next) = (e.nodes.get(first).prev, e.nodes.next(last));
    if unchanged {
        for &n in run {
            let node = e.nodes.get_mut(n);
            node.subtype = (node.subtype & !glyph_sub::CHARACTER) | PROTECTED;
        }
        let spans = otfactual::mark(e, lf, &items, run, &chars, true);
        if spans.is_empty() {
            return first;
        }
        let new = otfactual::insert_spans(e, run.to_vec(), 0, &spans);
        return splice(e, prev, next, &new);
    }
    let mut reused = HashSet::new();
    let new = build(e, &items, run, &mut reused, mode);
    let spans = otfactual::mark(e, lf, &items, &new, &chars, true);
    let new = otfactual::insert_spans(e, new, 0, &spans);
    let new_first = splice(e, prev, next, &new);
    free_glyphs(e, run, &reused);
    new_first
}

fn n_chars(it: &ShapedItem) -> usize {
    match it {
        ShapedItem::Glyph(g) => g.components.len().max(1),
        ShapedItem::Kern(_) => 0,
    }
}

/// Shapes a run with discretionaries as described in the module
/// documentation. Returns `None` (leaving the nodes untouched) when the
/// run cannot be handled that way. The items `dropped` (indices, in
/// increasing order) of the shaped unbroken text are left out: kerns
/// between discretionaries that are neighbours.
fn shape_disc_run(
    e: &mut Engine,
    lf: &Arc<LoadedFont>,
    run: &DiscRun,
    ctx: &Context,
    dropped: &[usize],
) -> Option<NodeRef> {
    let k = run.discs.len();
    let mode = lf.request.mode;
    let base = mode == retex_font::Mode::Base;
    let harf = lf.request.mode == retex_font::request::Mode::Harf;
    // The run's neighbours, before its glyphs move into new lists.
    let first = run.segs[0].first().copied().unwrap_or(run.discs[0]);
    let last = run
        .segs
        .last()
        .and_then(|s| s.last().copied())
        .unwrap_or(*run.discs.last().expect("a discretionary"));
    let (prev, next) = (e.nodes.get(first).prev, e.nodes.next(last));
    if !harf && run.segs[1..k].iter().any(Vec::is_empty) {
        return None;
    }
    // The unbroken text and the start of each replacement in it.
    let mut usrc: Vec<NodeRef> = Vec::new();
    let mut starts = Vec::with_capacity(k);
    for i in 0..k {
        usrc.extend(&run.segs[i]);
        starts.push(usrc.len());
        usrc.extend(&run.lists[i][2]);
    }
    usrc.extend(&run.segs[k]);
    let uchars: Vec<u32> = usrc.iter().map(|&n| chr(e, n)).collect();
    if lf.shaper.changes_text(&lf.tex, &uchars, ctx.2) {
        return None;
    }
    // A pre-break or post-break text, with the text before or after it
    // as context for contextual lookups.
    let shape = |src: &[NodeRef], before: &[u32], after: &[u32]| {
        let chars: Vec<u32> = src.iter().map(|&n| chr(e, n)).collect();
        shape_text(lf, before, &chars, after, ctx.2, ctx.3)
    };
    let mut u = shape_text(lf, &ctx.0, &uchars, &ctx.1, ctx.2, ctx.3);
    for &i in dropped.iter().rev() {
        u.remove(i);
    }
    let u = u;
    let n = u.len();
    let is_kern = |i: usize| matches!(u[i], ShapedItem::Kern(_));
    let unsafe_at = |i: usize| matches!(&u[i], ShapedItem::Glyph(g) if g.unsafe_to_break);
    struct Piece {
        pre: (Vec<ShapedItem>, Vec<NodeRef>),
        post: (Vec<ShapedItem>, Vec<NodeRef>),
        lo: usize,
        hi: usize,
        /// Where the replacement list starts (after `lo` for an explicit
        /// hyphen, whose kern with the glyph before it goes).
        rep_lo: usize,
        /// The discretionary, and those merged into it (harf mode).
        disc: NodeRef,
        merged: Vec<NodeRef>,
    }
    let glyph_id = |it: &ShapedItem| match it {
        ShapedItem::Glyph(g) => g.glyph,
        ShapedItem::Kern(_) => None,
    };
    // The items of `u` each discretionary takes: (lo, hi, a, b).
    let mut regions: Vec<(usize, usize, usize, usize)> = Vec::with_capacity(k);
    // For each discretionary whose region the pre-break text extends to
    // the left, where it would start otherwise (a character index).
    let mut pulled: Vec<Option<usize>> = Vec::with_capacity(k);
    // For each discretionary, where the characters before it end that have
    // a glyph when the line breaks there.
    let mut kept: Vec<usize> = Vec::with_capacity(k);
    for (&a, lists) in starts.iter().zip(&run.lists) {
        let b = a + lists[2].len();
        // In node mode, glyphs before the discretionary that the text
        // before it shapes differently when followed by the pre-break text
        // go into the discretionary (observed: with an added `s t`
        // ligature followed by an `e s` one, `fes\-tival` gives
        // `f{(es)-|t|e(st)}ival`, where the unbroken text has no `e s`).
        // From the first glyph after the previous discretionary.
        let prev_b = regions.last().map_or(0, |r| r.3);
        let from = u
            .iter()
            .filter_map(|it| match it {
                ShapedItem::Glyph(g) if g.cluster >= prev_b => Some(g.cluster),
                _ => None,
            })
            .min()
            .unwrap_or(a)
            .min(a);
        let mut cut = a;
        let mut kept_end = a;
        if lf.request.mode == retex_font::Mode::Node && from < a && !lists[0].is_empty() {
            let mut src: Vec<u32> = uchars[from..a].to_vec();
            src.extend(lists[0].iter().map(|&p| chr(e, p)));
            let items = shape_text(lf, &ctx.0, &src, &[], ctx.2, ctx.3);
            let glyphs = |items: &[ShapedItem], off: usize| -> Vec<(usize, usize, Option<u16>)> {
                items
                    .iter()
                    .filter_map(|it| match it {
                        ShapedItem::Glyph(g) => Some((off + g.cluster, n_chars(it), g.glyph)),
                        ShapedItem::Kern(_) => None,
                    })
                    .collect()
            };
            let broken = glyphs(&items, from);
            let ends = broken.iter().filter(|g| g.0 < a).map(|g| g.0 + g.1);
            kept_end = ends.max().unwrap_or(from);
            let unbroken: Vec<_> = glyphs(&u, 0)
                .into_iter()
                .filter(|&(c, k, _)| c >= from && c + k <= a)
                .collect();
            for (i, &(c, k, g)) in broken.iter().enumerate() {
                if c >= a {
                    break;
                }
                if unbroken.get(i) != Some(&(c, k, g)) {
                    cut = c.min(unbroken.get(i).map_or(c, |u| u.0));
                    break;
                }
            }
        }
        // The items of `u` entirely before the replacement stay in front
        // of the discretionary; those entirely after it, behind.
        let mut lo = 0;
        while lo < n
            && match &u[lo] {
                ShapedItem::Glyph(g) => g.cluster + n_chars(&u[lo]) <= cut,
                ShapedItem::Kern(_) => true,
            }
        {
            lo += 1;
        }
        while lo > 0 && is_kern(lo - 1) {
            lo -= 1;
        }
        let mut s = 0;
        while s < n
            && match &u[n - 1 - s] {
                ShapedItem::Glyph(g) => g.cluster >= b,
                ShapedItem::Kern(_) => true,
            }
        {
            s += 1;
        }
        while s > 0 && is_kern(n - s) {
            s -= 1;
        }
        let mut hi = n - s;
        if harf {
            // Out to boundaries where breaking is safe: no kern there, and
            // no glyph HarfBuzz marks unsafe to break before (`बु\-द्धि`
            // puts the whole word into the discretionary, as observed).
            while lo > 0 && (is_kern(lo - 1) || (lo < n && (is_kern(lo) || unsafe_at(lo)))) {
                lo -= 1;
            }
            while hi < n && (is_kern(hi) || unsafe_at(hi) || (hi > 0 && is_kern(hi - 1))) {
                hi += 1;
            }
        }
        if hi < lo {
            return None;
        }
        pulled.push((cut < a).then(|| {
            u.iter()
                .filter_map(|it| match it {
                    ShapedItem::Glyph(g) if g.cluster + n_chars(it) <= a => {
                        Some(g.cluster + n_chars(it))
                    }
                    _ => None,
                })
                .max()
                .unwrap_or(0)
        }));
        kept.push(kept_end);
        regions.push((lo, hi, a, b));
    }
    // Two discretionaries that share only a kern are neighbours: a ligature
    // took the text between them. Nothing is kerned across them.
    if !harf && dropped.is_empty() {
        let shared: Vec<usize> = regions.windows(2).flat_map(|r| r[1].0..r[0].1).collect();
        if !shared.is_empty() && shared.iter().all(|&i| is_kern(i)) {
            return shape_disc_run(e, lf, run, ctx, &shared);
        }
    }
    // Groups of discretionaries that become one: overlapping ones in harf
    // mode (elsewhere an overlap is not handled).
    let mut groups: Vec<(usize, usize)> = Vec::new();
    for i in 0..k {
        match groups.last_mut() {
            Some(g) if regions[i].0 < regions[g.1].1 => {
                if !harf {
                    return None;
                }
                g.1 = i;
            }
            _ => groups.push((i, i)),
        }
    }
    let mut pieces: Vec<Piece> = Vec::with_capacity(groups.len());
    for (gi, &(first, last)) in groups.iter().enumerate() {
        let lo = (first..=last).map(|i| regions[i].0).min().unwrap_or(0);
        let hi = (first..=last).map(|i| regions[i].1).max().unwrap_or(0);
        let (a, b) = (regions[first].2, regions[last].3);
        let (pre, post) = (&run.lists[first][0], &run.lists[last][1]);
        // The characters the replacement took from either side.
        let ca = u[..lo]
            .iter()
            .filter_map(|it| match it {
                ShapedItem::Glyph(g) => Some(g.cluster + n_chars(it)),
                ShapedItem::Kern(_) => None,
            })
            .max()
            .unwrap_or(0)
            .min(a);
        let cb = u[hi..]
            .iter()
            .filter_map(|it| match it {
                ShapedItem::Glyph(g) => Some(g.cluster),
                ShapedItem::Kern(_) => None,
            })
            .min()
            .unwrap_or(usrc.len())
            .max(b);
        // Characters before the break that a substitution deletes in the
        // broken text too are not the pre-break text's.
        let ca = if kept[first] <= ca { a } else { ca };
        // Pre-break and post-break texts are shaped on their own; in node
        // mode the glyphs outside add a kern at the boundary.
        let mut psrc = usrc[ca..a].to_vec();
        psrc.extend(pre);
        let mut qsrc = post.clone();
        qsrc.extend(&usrc[b..cb]);
        // Contextual lookups see the text on the other side.
        let mut left: Vec<u32> = ctx.0.clone();
        left.extend(&uchars[..ca]);
        let mut right: Vec<u32> = uchars[cb..].to_vec();
        right.extend(&ctx.1);
        let mut pre_items = shape(&psrc, &left, &[]);
        let mut post_items = shape(&qsrc, &[], &right);
        // Observed: when the region reaches the end of the run, the glyphs
        // it takes from the left go into the pre-break text unchanged,
        // without the substitutions they make with it (with `e s` and
        // `s t` ligatures as above, `fes\-t` gives `f{e s-|t|e ﬆ}`).
        if first == last
            && hi == n
            && let Some(nca) = pulled[first].filter(|&nca| nca > ca && nca <= a)
        {
            let mut head = shape(&usrc[ca..nca], &left, &[]);
            let mut lsrc: Vec<u32> = left.clone();
            lsrc.extend(&uchars[ca..nca]);
            let mut tail = shape(&psrc[nca - ca..], &lsrc, &[]);
            for it in &mut tail {
                if let ShapedItem::Glyph(g) = it {
                    g.cluster += nca - ca;
                }
            }
            head.append(&mut tail);
            pre_items = head;
        }
        // Observed in base mode, where TeX's own kerning runs, as with TFM
        // fonts: the discretionaries of explicit hyphens (subtype 2) and
        // of hyphenation (3) get no kern with the glyph before them in
        // their pre-break text, nor (explicit hyphens) in their
        // replacement. luaotfload's node mode kerns them.
        let sub = e.nodes.get(run.discs[first]).subtype;
        let left_kerns = !(base && matches!(sub, 2 | 3));
        let mut rep_lo = lo;
        if base && sub == 2 {
            while rep_lo < hi && is_kern(rep_lo) {
                rep_lo += 1;
            }
        }
        if !harf {
            // No glyph stands between this discretionary and a neighbour.
            let after_disc = gi > 0 && regions[groups[gi - 1].1].1 == lo;
            let before_disc = groups.get(gi + 1).is_some_and(|g| regions[g.0].0 == hi);
            if left_kerns
                && !after_disc
                && let (Some(l), Some(r)) = (
                    lo.checked_sub(1).and_then(|i| glyph_id(&u[i])),
                    pre_items.first().and_then(glyph_id),
                )
            {
                let k = lf.shaper.pair_kern(&lf.file, &lf.tex, l, r);
                if k != 0 {
                    pre_items.insert(0, ShapedItem::Kern(k));
                }
            }
            if !before_disc
                && let (Some(l), Some(r)) = (
                    post_items.last().and_then(glyph_id),
                    u.get(hi).and_then(glyph_id),
                )
            {
                let k = lf.shaper.pair_kern(&lf.file, &lf.tex, l, r);
                if k != 0 {
                    post_items.push(ShapedItem::Kern(k));
                }
            }
        }
        pieces.push(Piece {
            pre: (pre_items, psrc),
            post: (post_items, qsrc),
            lo,
            hi,
            rep_lo,
            disc: run.discs[first],
            merged: run.discs[first + 1..=last].to_vec(),
        });
    }
    // Build the new list (in this order: the original glyph nodes go to
    // the first list taking their characters), then give the glyphs their
    // texts: those of the unbroken text (the main list and the
    // replacements, which get the spans), then the pre-break and
    // post-break texts.
    let texts: Vec<[Vec<u32>; 2]> = pieces
        .iter()
        .map(|pc| [&pc.pre.1, &pc.post.1].map(|src| src.iter().map(|&n| chr(e, n)).collect()))
        .collect();
    let mut reused = HashSet::new();
    let mut unodes = vec![NodeRef::NULL; n];
    let mut built = |e: &mut Engine, lo: usize, hi: usize, reused: &mut HashSet<NodeRef>| {
        let nodes = build(e, &u[lo..hi], &usrc, reused, mode);
        unodes[lo..hi].copy_from_slice(&nodes);
        nodes
    };
    struct Built {
        at: usize,
        before: Vec<NodeRef>,
        pre: Vec<NodeRef>,
        post: Vec<NodeRef>,
        rep: Vec<NodeRef>,
    }
    let mut parts: Vec<Built> = Vec::with_capacity(pieces.len());
    let mut pos = 0usize;
    for pc in &pieces {
        let before = built(e, pos, pc.lo, &mut reused);
        let pre = build(e, &pc.pre.0, &pc.pre.1, &mut reused, mode);
        let post = build(e, &pc.post.0, &pc.post.1, &mut reused, mode);
        let rep = built(e, pc.rep_lo, pc.hi, &mut reused);
        parts.push(Built {
            at: pos,
            before,
            pre,
            post,
            rep,
        });
        pos = pc.hi;
    }
    let tail = built(e, pos, n, &mut reused);
    let spans = otfactual::mark(e, lf, &u, &unodes, &uchars, true);
    let mut out: Vec<NodeRef> = Vec::new();
    for ((pc, b), [pre_text, post_text]) in pieces.iter().zip(parts).zip(&texts) {
        otfactual::mark(e, lf, &pc.pre.0, &b.pre, pre_text, false);
        otfactual::mark(e, lf, &pc.post.0, &b.post, post_text, false);
        out.extend(otfactual::insert_spans(e, b.before, b.at, &spans));
        let rep = otfactual::insert_spans(e, b.rep, pc.rep_lo, &spans);
        let d = pc.disc;
        let lists = [link_all(e, &b.pre), link_all(e, &b.post), link_all(e, &rep)];
        set_disc_lists(e, d, lists);
        out.push(d);
    }
    out.extend(otfactual::insert_spans(e, tail, pos, &spans));
    // Splice, then free the old glyphs.
    let new_first = splice(e, prev, next, &out);
    for seg in &run.segs {
        free_glyphs(e, seg, &reused);
    }
    for l in &run.lists {
        for part in l {
            free_glyphs(e, part, &reused);
        }
    }
    // Discretionaries merged into another one (their glyphs are freed).
    for &d in pieces.iter().flat_map(|pc| &pc.merged) {
        set_disc_lists(e, d, [NodeRef::NULL; 3]);
        e.nodes.get_mut(d).next = NodeRef::NULL;
        e.nodes.flush_list(d);
    }
    Some(new_first)
}

/// How a ligature spans two neighbouring discretionaries (in node mode).
enum Span {
    /// One substitution makes it (`f\-f\-l` with Latin Modern's `ﬄ`).
    Direct,
    /// It is made from a ligature that spans the first one (`ﬀ` and `i`
    /// giving `ﬃ` in Latin Modern).
    Chained,
}

/// The first discretionary `i` of `run` (at least 1) such that a ligature
/// of the unbroken text spans it and discretionary `i - 1`, and how. Only
/// discretionaries `i` with empty post-break and replacement lists, and
/// text after them, are considered.
fn spanned_pair(
    lf: &LoadedFont,
    e: &Engine,
    run: &DiscRun,
    ctx: &Context,
) -> Option<(usize, Span)> {
    let mut chars: Vec<u32> = Vec::new();
    let mut at: Vec<(usize, usize)> = Vec::with_capacity(run.discs.len());
    for (seg, lists) in run.segs.iter().zip(&run.lists) {
        chars.extend(seg.iter().map(|&n| chr(e, n)));
        let a = chars.len();
        chars.extend(lists[2].iter().map(|&n| chr(e, n)));
        at.push((a, chars.len()));
    }
    chars.extend(run.segs.last()?.iter().map(|&n| chr(e, n)));
    if lf.shaper.changes_text(&lf.tex, &chars, ctx.2) {
        return None;
    }
    let u = shape_text(lf, &ctx.0, &chars, &ctx.1, ctx.2, ctx.3);
    for i in 1..run.discs.len() {
        let ((a1, b1), (a2, b2)) = (at[i - 1], at[i]);
        if !run.lists[i][1].is_empty() || !run.lists[i][2].is_empty() || run.segs[i + 1].is_empty()
        {
            continue;
        }
        let Some(g) = u.iter().find_map(|it| match it {
            ShapedItem::Glyph(g) if g.cluster < a1 && g.cluster + n_chars(it) > b2 => Some(g),
            _ => None,
        }) else {
            continue;
        };
        // The boundaries between the inputs of the substitution.
        let mut bounds = vec![g.cluster];
        if g.parts.is_empty() {
            bounds.extend((1..=g.components.len()).map(|k| g.cluster + k));
        } else {
            for &n in &g.parts {
                bounds.push(bounds.last().copied().unwrap_or(0) + n);
            }
        }
        let at_bound = |x: usize| bounds.contains(&x);
        return match (at_bound(a1) && at_bound(b1), at_bound(a2) && at_bound(b2)) {
            (true, true) => Some((i, Span::Direct)),
            (false, true) => Some((i, Span::Chained)),
            _ => None,
        };
    }
    None
}

/// Removes discretionary `d` from its list and frees it.
fn unlink(e: &mut Engine, d: NodeRef) {
    let (prev, next) = (e.nodes.prev(d), e.nodes.next(d));
    if !prev.is_null() {
        e.nodes.link(prev, next);
    }
    if !next.is_null() {
        e.nodes.get_mut(next).prev = prev;
    }
    let n = e.nodes.get_mut(d);
    n.prev = NodeRef::NULL;
    n.next = NodeRef::NULL;
}

/// Appends node `n` to the list starting at `head`; returns the head.
fn append(e: &mut Engine, head: NodeRef, n: NodeRef) -> NodeRef {
    if head.is_null() {
        return n;
    }
    let t = e.nodes.tail_of(head);
    e.nodes.link(t, n);
    head
}

/// Shapes a run with discretionaries. A ligature spanning two
/// discretionaries is handled first, as observed with luaotfload (Latin
/// Modern, hyphenation `suf-f-i-cently`):
///
/// * made by one substitution, the second discretionary is dropped:
///   `of\-f\-l` gives `o{f-|ﬂ|ﬄ}`;
/// * made from a ligature spanning the first one, the text is shaped in
///   two parts, split at the second discretionary, which moves to the end
///   of the first one's post-break and replacement lists:
///   `of\-f\-i` gives `o{f-|f{-||}|ﬀ{-||}}i`.
fn shape_runs(e: &mut Engine, lf: &Arc<LoadedFont>, mut run: DiscRun, ctx: &Context) -> NodeRef {
    if lf.request.mode == retex_font::Mode::Node
        && let Some((i, span)) = spanned_pair(lf, e, &run, ctx)
    {
        let d2 = run.discs[i];
        match span {
            Span::Direct => {
                unlink(e, d2);
                let [pre, _, _] = run.lists.remove(i);
                free_glyphs(e, &pre, &HashSet::new());
                set_disc_lists(e, d2, [NodeRef::NULL; 3]);
                e.nodes.flush_list(d2);
                run.discs.remove(i);
                let seg = run.segs.remove(i + 1);
                run.segs[i].extend(seg);
                return shape_runs(e, lf, run, ctx);
            }
            Span::Chained => {
                unlink(e, d2);
                let right = DiscRun {
                    segs: run.segs.split_off(i + 1),
                    discs: run.discs.split_off(i + 1),
                    lists: run.lists.split_off(i + 1),
                };
                run.discs.pop();
                run.lists.pop();
                let d1 = run.discs[i - 1];
                let first = shape_runs(e, lf, run, &(ctx.0.clone(), Vec::new(), ctx.2, ctx.3));
                let rctx = (Vec::new(), ctx.1.clone(), ctx.2, ctx.3);
                let rfirst = if right.discs.is_empty() {
                    shape_plain(e, lf, &right.segs[0], &rctx)
                } else {
                    shape_runs(e, lf, right, &rctx)
                };
                if e.nodes.next(d1) == rfirst {
                    let [pre, post, rep] = disc_lists(e, d1);
                    let copy = e.nodes.copy_node(d2);
                    let post = append(e, post, copy);
                    let rep = append(e, rep, d2);
                    set_disc_lists(e, d1, [pre, post, rep]);
                } else {
                    let before = e.nodes.prev(rfirst);
                    e.nodes.link(before, d2);
                    e.nodes.link(d2, rfirst);
                }
                return first;
            }
        }
    }
    shape_disc_run(e, lf, &run, ctx, &[])
        .unwrap_or_else(|| shape_separately(e, lf, &run, ctx.2, ctx.3))
}

/// Shapes the segments and discretionary lists of `run` independently.
fn shape_separately(
    e: &mut Engine,
    lf: &Arc<LoadedFont>,
    run: &DiscRun,
    marks: bool,
    rtl: bool,
) -> NodeRef {
    let mut first = run.segs[0].first().map_or(run.discs[0], |_| NodeRef::NULL);
    for (i, seg) in run.segs.iter().enumerate() {
        if !seg.is_empty() {
            let f = shape_plain(e, lf, seg, &(Vec::new(), Vec::new(), marks, rtl));
            if i == 0 {
                first = f;
            }
        }
        if let Some(&d) = run.discs.get(i) {
            let lists = disc_lists(e, d);
            let new = lists.map(|l| {
                if l.is_null() {
                    l
                } else {
                    process_list(e, l, false)
                }
            });
            set_disc_lists(e, d, new);
        }
    }
    first
}
