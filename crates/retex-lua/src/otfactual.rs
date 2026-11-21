//! luaotfload's text of `mode=harf` glyphs: `ToUnicode` entries,
//! `ActualText` spans and box displays.
//!
//! A PDF font maps each glyph to one text (its `ToUnicode` CMap entry),
//! but shaping can draw a text with glyphs that do not spell it. As
//! observed with lualatex (Noto Serif Devanagari, Bengali, Tamil, Naskh
//! Arabic, Thai, Hebrew, Latin; the regression tests), luaotfload groups
//! the glyphs of a shaped run by cluster (HarfBuzz's monotone characters
//! clusters, see [`retex_font::harf`]) and, for each group:
//!
//! * a group of one glyph gives the glyph its text, if the glyph has none
//!   yet; if it has another one, the group is wrapped in a span
//!   `/Span<</ActualText<FEFF…>>>BDC` … `EMC` (page `\pdfliteral`s, the
//!   text in UTF-16BE hexadecimal). So in `मनुष्यों का` the `ा` glyph,
//!   first seen for the `ो` of `ष्यों` (drawn as `ा` and an `े` with
//!   anusvara), gets a span `093E` in `का`;
//! * a group of several glyphs is always wrapped in a span (`द्धि`, the
//!   `ि` sign drawn first; `সো`, whose vowel sign is split around the
//!   consonant), and gives its glyphs no text.
//!
//! The text of a glyph is kept per font file, whatever its size and
//! features (one PDF font), from the first shaping on, also for boxes
//! never shipped out. In the `ToUnicode` CMap, a glyph whose text is one
//! character the font maps to it keeps that character's usual entry
//! (Noto Naskh's hamza, also mapped from U+FE80, gets U+FE80); glyphs
//! never given a text keep theirs too, and those without a character
//! (`0x120000` plus the glyph id) get U+FFFD. Groups are the shortest runs of glyphs
//! whose clusters all come after those of the glyphs before them; the
//! group's text runs from its first character to the next group's. In
//! text shaped against its writing direction (Hebrew in a left-to-right
//! box) the base and its mark so form one group.
//!
//! The spans go around the group's glyphs and the kerns between them, not
//! the kern after the last glyph. In discretionaries, the replacement
//! text gets spans, the pre-break and post-break texts do not (but their
//! glyphs get texts). Box displays show the group's text for its first
//! glyph and nothing for the others (luaotfload's `glyph_info` node
//! property).

use retex_engine::Engine;
use retex_engine::nodes::{LateData, NodeData, NodeRef, Whatsit, id, whatsit_sub};
use retex_font::{LoadedFont, ShapedItem};

/// A span to put around the items `first..=last` of a shaped run.
#[derive(Debug, Clone)]
pub(crate) struct Span {
    pub first: usize,
    pub last: usize,
    pub text: Vec<u32>,
}

/// The glyph groups of `items` (shaped from `text`): for each, the indices
/// of its glyph items and its text. `None` when the clusters do not index
/// `text` (the shaper normalized it to another length).
fn groups(items: &[ShapedItem], text: &[u32]) -> Option<Vec<(Vec<usize>, Vec<u32>)>> {
    let glyphs: Vec<(usize, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, it)| match it {
            ShapedItem::Glyph(g) if g.glyph.is_some() => Some((i, g.cluster)),
            _ => None,
        })
        .collect();
    if glyphs.iter().any(|&(_, c)| c >= text.len()) {
        return None;
    }
    let n = glyphs.len();
    let mut suffix_min = vec![usize::MAX; n + 1];
    for k in (0..n).rev() {
        suffix_min[k] = suffix_min[k + 1].min(glyphs[k].1);
    }
    let mut out: Vec<(Vec<usize>, usize)> = Vec::new();
    let mut max = 0usize;
    let mut start = 0usize;
    for k in 0..n {
        max = max.max(glyphs[k].1);
        if max < suffix_min[k + 1] {
            let members: Vec<usize> = glyphs[start..=k].iter().map(|&(i, _)| i).collect();
            out.push((members, suffix_min[start]));
            start = k + 1;
        }
    }
    let mut result = Vec::with_capacity(out.len());
    for (j, (members, from)) in out.iter().enumerate() {
        let to = out.get(j + 1).map_or(text.len(), |g| g.1).max(*from);
        result.push((members.clone(), text[*from..to].to_vec()));
    }
    Some(result)
}

thread_local! {
    /// Glyphs whose box display differs from their character's, with the
    /// text to show (luaotfload's `glyph_info` property), for
    /// [`take_glyph_infos`].
    static GLYPH_INFOS: std::cell::RefCell<Vec<(NodeRef, String)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The glyphs [`mark`] gave a `glyph_info` text.
pub fn take_glyph_infos() -> Vec<(NodeRef, String)> {
    GLYPH_INFOS.with(|v| std::mem::take(&mut *v.borrow_mut()))
}

/// What box displays show for character `code` of a `mode=harf` font
/// without a `glyph_info` text (see the `glyph_info` callback).
pub(crate) fn default_display(lf: &LoadedFont, code: u32) -> Vec<u32> {
    let t = lf.tex.tounicode(code);
    if t.len() > 1 { t } else { vec![code] }
}

/// Records the texts of the glyphs of a run shaped from `text` (`items`,
/// built into `nodes`, one node per item; null for items not built) in
/// the font's table, and returns the spans the run needs (none unless
/// `spans`). Only for `mode=harf` fonts.
pub(crate) fn mark(
    e: &mut Engine,
    lf: &LoadedFont,
    items: &[ShapedItem],
    nodes: &[NodeRef],
    text: &[u32],
    spans: bool,
) -> Vec<Span> {
    let mut out = Vec::new();
    if lf.request.mode != retex_font::Mode::Harf {
        return out;
    }
    let Some(groups) = groups(items, text) else {
        return out;
    };
    let key = (lf.tex.path.clone(), lf.index());
    let table = e.pdf.harf_tounicode.entry(key).or_default();
    let mut infos = Vec::new();
    for (members, gtext) in groups {
        for (k, &i) in members.iter().enumerate() {
            let (ShapedItem::Glyph(g), Some(&n)) = (&items[i], nodes.get(i)) else {
                continue;
            };
            if n.is_null() {
                continue;
            }
            let shown: &[u32] = if k == 0 { &gtext } else { &[] };
            if shown != default_display(lf, g.code).as_slice() {
                infos.push((n, shown.iter().filter_map(|&c| char::from_u32(c)).collect()));
            }
        }
        let span = if let [i] = members[..] {
            let ShapedItem::Glyph(g) = &items[i] else {
                continue;
            };
            let Some(gid) = g.glyph else { continue };
            match table.get(&gid) {
                Some(t) => *t != gtext,
                None => {
                    table.insert(gid, gtext.clone());
                    false
                }
            }
        } else {
            true
        };
        if span
            && spans
            && let (Some(&first), Some(&last)) = (members.first(), members.last())
        {
            out.push(Span {
                first,
                last,
                text: gtext,
            });
        }
    }
    if !infos.is_empty() {
        GLYPH_INFOS.with(|v| v.borrow_mut().extend(infos));
    }
    out
}

/// A page `\pdfliteral` with `data`, held by reference as luaotfload's
/// are (box displays show `<lua data reference N>`), with the attributes
/// of node `like`.
fn literal(e: &mut Engine, data: Vec<u8>, like: NodeRef) -> NodeRef {
    let reference = e.nodes.lua_refs.take();
    let w = Whatsit::PdfLiteral {
        mode: 1,
        data: LateData::Lua {
            data: data.into(),
            reference,
        },
        late: false,
    };
    let n = e.nodes.alloc(
        id::WHATSIT,
        whatsit_sub::PDF_LITERAL,
        NodeData::Whatsit(Box::new(w)),
    );
    let attr = e.nodes.get(like).attr.clone();
    e.nodes.get_mut(n).attr = attr;
    n
}

/// `/Span<</ActualText<FEFF…>>>BDC` for `text`.
fn bdc(text: &[u32]) -> Vec<u8> {
    let mut s = String::from("/Span<</ActualText<FEFF");
    for c in text.iter().filter_map(|&c| char::from_u32(c)) {
        let mut buf = [0u16; 2];
        for u in c.encode_utf16(&mut buf) {
            s.push_str(&format!("{u:04X}"));
        }
    }
    s.push_str(">>>BDC");
    s.into_bytes()
}

/// Puts the spans around the nodes of `nodes`, which hold items
/// `offset..offset + nodes.len()` of the run (spans not entirely among
/// them are left out).
pub(crate) fn insert_spans(
    e: &mut Engine,
    nodes: Vec<NodeRef>,
    offset: usize,
    spans: &[Span],
) -> Vec<NodeRef> {
    let end = offset + nodes.len();
    let inside: Vec<&Span> = spans
        .iter()
        .filter(|s| s.first >= offset && s.last < end)
        .collect();
    if inside.is_empty() {
        return nodes;
    }
    let mut out = Vec::with_capacity(nodes.len() + 2 * inside.len());
    let mut it = inside.iter().peekable();
    let mut open: Option<usize> = None;
    for (k, n) in nodes.into_iter().enumerate() {
        let i = offset + k;
        if open.is_none()
            && let Some(s) = it.peek()
            && s.first == i
        {
            let b = literal(e, bdc(&s.text), n);
            out.push(b);
            open = Some(s.last);
            it.next();
        }
        out.push(n);
        if open == Some(i) {
            let m = literal(e, b"EMC".to_vec(), n);
            out.push(m);
            open = None;
        }
    }
    out
}

/// Whether `p` is a page `\pdfliteral` (a span's start or end).
pub(crate) fn is_span_literal(e: &Engine, p: NodeRef) -> bool {
    matches!(&e.nodes.get(p).data, NodeData::Whatsit(w)
        if matches!(&**w, Whatsit::PdfLiteral { mode: 1, late: false, .. }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use retex_font::ShapedGlyph;

    fn glyph(gid: u16, cluster: usize) -> ShapedItem {
        ShapedItem::Glyph(ShapedGlyph {
            code: u32::from(gid),
            glyph: Some(gid),
            components: Vec::new(),
            parts: Vec::new(),
            x_offset: 0,
            y_offset: 0,
            cluster,
            injection: None,
            unsafe_to_break: false,
        })
    }

    #[test]
    fn groups_by_monotone_clusters() {
        // उन्हें: उ | न् | ह | ें (a kern after न्).
        let text = [0x909, 0x928, 0x94D, 0x939, 0x947, 0x902];
        let items = [
            glyph(9, 0),
            glyph(271, 1),
            ShapedItem::Kern(-5),
            glyph(88, 3),
            glyph(566, 4),
        ];
        let g = groups(&items, &text).unwrap();
        assert_eq!(g.len(), 4);
        assert_eq!(g[1], (vec![1], vec![0x928, 0x94D]));
        assert_eq!(g[3], (vec![4], vec![0x947, 0x902]));
        // A base and its mark in reverse order are one group.
        let g = groups(&[glyph(15, 1), glyph(12, 0)], &[0x5D1, 0x5BC]).unwrap();
        assert_eq!(g, vec![(vec![0, 1], vec![0x5D1, 0x5BC])]);
        // সো: the split vowel sign's first part, the consonant (cluster 0),
        // then the second part (cluster 1).
        let g = groups(&[glyph(1, 0), glyph(2, 0), glyph(3, 1)], &[0x9B8, 0x9CB]).unwrap();
        assert_eq!(g, vec![(vec![0, 1], vec![0x9B8]), (vec![2], vec![0x9CB])]);
    }

    #[test]
    fn actual_text_hex() {
        assert_eq!(
            bdc(&[0x926, 0x94D, 0x1F600]),
            b"/Span<</ActualText<FEFF0926094DD83DDE00>>>BDC".to_vec()
        );
    }
}
