//! The headings of a document whose support code did not mark them (set
//! by a package such as titlesec), found by its table of contents.

use retex_flow::{Block, Group, Heading, Inline, Para, plain};

/// LaTeX's level of the sectioning unit of a hyperref anchor
/// (`section.2`, `subsection.3.1`, `section*.4`): -1 for parts, 0 for
/// chapters, 1 for sections...; `Some(None)` for an appendix (at the top
/// level).
pub fn unit_level(name: &str) -> Option<Option<i32>> {
    let (unit, _) = name.split_once('.')?;
    Some(Some(match unit.trim_end_matches('*') {
        "part" => -1,
        "chapter" => 0,
        "section" => 1,
        "subsection" => 2,
        "subsubsection" => 3,
        "paragraph" => 4,
        "subparagraph" => 5,
        "appendix" => return Some(None),
        _ => return None,
    }))
}

/// Whether a heading is a part's (its hyperref anchor's).
pub fn is_part(l: &[Inline]) -> bool {
    l.iter()
        .any(|i| matches!(i, Inline::Anchor(a) if unit_level(a) == Some(Some(-1))))
}

/// The paragraphs of `blocks` and of their columns, in order.
fn para_places(blocks: &[Block]) -> Vec<(usize, Option<usize>)> {
    let mut out = Vec::new();
    for (k, b) in blocks.iter().enumerate() {
        match b {
            Block::Para(..) => out.push((k, None)),
            Block::Group(Group { blocks: inner, .. }) => out.extend(
                inner
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| matches!(b, Block::Para(..)))
                    .map(|(j, _)| (k, Some(j))),
            ),
            _ => {}
        }
    }
    out
}

fn place_mut(blocks: &mut [Block], at: (usize, Option<usize>)) -> &mut Block {
    match (at.1, &mut blocks[at.0]) {
        (Some(j), Block::Group(Group { blocks: inner, .. })) => &mut inner[j],
        (_, b) => b,
    }
}

fn place(blocks: &[Block], at: (usize, Option<usize>)) -> &Block {
    match (at.1, &blocks[at.0]) {
        (Some(j), Block::Group(Group { blocks: inner, .. })) => &inner[j],
        (_, b) => b,
    }
}

/// The plain text of a line, links' text included.
pub fn line_text(l: &[Inline]) -> String {
    let mut s = String::new();
    for i in &plain(l) {
        match i {
            Inline::Text(t, _) => s.push_str(t),
            Inline::Link(_, inner) => s.push_str(&line_text(inner)),
            Inline::Formula(f) => s.push_str(&line_text(&f.shown)),
            _ => {}
        }
    }
    s
}

/// Text compared: its words, in lowercase.
fn norm(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// In a document whose headings the support code did not mark (set by
/// a package such as titlesec), the headings that the table of contents
/// links to: the paragraph with the heading's hyperref anchor, or the
/// next one with the entry's text. A heading in two paragraphs (a part's
/// number above its title) is one.
pub fn recover_headings(mut blocks: Vec<Block>) -> Vec<Block> {
    fn has_heading(blocks: &[Block]) -> bool {
        blocks.iter().any(|b| match b {
            Block::Heading(..) => true,
            Block::Group(Group { blocks: inner, .. }) => has_heading(inner),
            _ => false,
        })
    }
    if has_heading(&blocks) {
        return blocks;
    }
    let places = para_places(&blocks);
    let lines: Vec<&[Inline]> = places
        .iter()
        .map(|&p| match place(&blocks, p) {
            Block::Para(Para { content: l, .. }) => l.as_slice(),
            _ => &[],
        })
        .collect();
    // The entries of the tables of contents: anchor, level, text.
    let mut toc = vec![false; places.len()];
    let mut entries: Vec<(String, Option<i32>, String)> = Vec::new();
    for (k, l) in lines.iter().enumerate() {
        let first = l.iter().find(|i| !matches!(i, Inline::Anchor(_)));
        if let Some(Inline::Link(href, inner)) = first
            && let Some(name) = href.strip_prefix('#')
            && let Some(level) = unit_level(name)
        {
            toc[k] = true;
            entries.push((name.to_owned(), level, norm(&line_text(inner))));
        }
    }
    let texts: Vec<String> = lines.iter().map(|l| norm(&line_text(l))).collect();
    let anchored = |k: usize, name: &str| {
        lines[k]
            .iter()
            .any(|i| matches!(i, Inline::Anchor(a) if a == name))
    };
    // The headings found: paragraph, entry, whether the paragraph has
    // the anchor.
    let mut found: Vec<(usize, usize, bool)> = Vec::new();
    let mut from = 0;
    for (e, (name, _, text)) in entries.iter().enumerate() {
        let by_anchor = (from..places.len()).find(|&k| {
            !toc[k]
                && anchored(k, name)
                && !texts[k].is_empty()
                && texts[k].len() <= 2 * text.len() + 8
        });
        let at = by_anchor.map(|k| (k, true)).or_else(|| {
            (from..places.len())
                .find(|&k| !toc[k] && !text.is_empty() && texts[k] == *text)
                .map(|k| (k, false))
        });
        if let Some((k, has)) = at {
            found.push((k, e, has));
            from = k + 1;
        }
    }
    if found.is_empty() {
        return blocks;
    }
    // The levels: parts first, then the top level of the others.
    let parts = found.iter().any(|&(_, e, _)| entries[e].1 == Some(-1));
    let top = found
        .iter()
        .filter_map(|&(_, e, _)| entries[e].1)
        .filter(|&l| l >= 0)
        .min()
        .unwrap_or(1);
    let level = |l: Option<i32>| -> usize {
        match l {
            Some(-1) => 1,
            l => (l.unwrap_or(top) - top + 1 + i32::from(parts)).max(1) as usize,
        }
    };
    let mut gone = vec![false; places.len()];
    for &(k, e, has) in &found {
        let (name, l, text) = &entries[e];
        // The anchor moved to the heading.
        if !has {
            for &p in &places {
                if let Block::Para(Para { content: line, .. }) = place_mut(&mut blocks, p) {
                    line.retain(|i| !matches!(i, Inline::Anchor(a) if a == name));
                }
            }
        }
        // The rest of the heading in the next paragraph.
        let next = k + 1;
        let more = next < places.len()
            && !toc[next]
            && texts[k] != *text
            && !texts[next].is_empty()
            && text.ends_with(&texts[next])
            && !texts[k].ends_with(&texts[next]);
        let rest = if more {
            gone[next] = true;
            match place(&blocks, places[next]) {
                Block::Para(Para { content: l, .. }) => l.clone(),
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        };
        let b = place_mut(&mut blocks, places[k]);
        if let Block::Para(Para {
            style: s,
            content: line,
            start,
        }) = b
        {
            let mut line = std::mem::take(line);
            if !has {
                line.insert(0, Inline::Anchor(name.clone()));
            }
            if more {
                line.push(Inline::Break);
                line.extend(rest);
            }
            *b = Block::Heading(Heading {
                level: level(*l),
                style: *s,
                content: line,
                label: None,
                start: start.take(),
            });
        }
    }
    // The paragraphs joined to headings go.
    for (k, &p) in places.iter().enumerate().rev() {
        if gone[k] {
            match p {
                (i, None) => {
                    blocks.remove(i);
                }
                (i, Some(j)) => {
                    if let Block::Group(Group { blocks: inner, .. }) = &mut blocks[i] {
                        inner.remove(j);
                    }
                }
            }
        }
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sectioning_anchors() {
        assert_eq!(unit_level("part.1"), Some(Some(-1)));
        assert_eq!(unit_level("subsection.3.1"), Some(Some(2)));
        assert_eq!(unit_level("section*.23"), Some(Some(1)));
        assert_eq!(unit_level("appendix.A"), Some(None));
        assert_eq!(unit_level("figure.1"), None);
        assert_eq!(unit_level("page.4"), None);
    }
}
