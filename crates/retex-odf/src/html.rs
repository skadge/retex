//! The HTML front end: the flowing document (`flow.rs`) as one HTML
//! file. Headings are headings, the title, authors and abstract the
//! document's header, lists lists, tables tables, floats figures with
//! their captions, footnotes notes at the end with links both ways,
//! references links to their labels' anchors. The text is in the
//! document's fonts (embedded) and sizes, the paragraphs keep TeX's
//! alignment, indents, spaces and baselines, two-column text is in two
//! columns (one on narrow screens); lengths are relative to the size of
//! most of the text, so that the page scales with the browser's font
//! size. Pictures (formulas, TikZ pictures, PDF figures) are SVG in the
//! page, images (PNG, JPEG) data URLs; large pictures are images.
//!
//! As [`HtmlOptions`] say, the fonts, images and pictures can instead be
//! files beside the page, and the document pages of its own per chapter
//! or section, with links between them.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use crate::flow::{
    Block, Field, Flow, Formula, Frame, Inline, Label, ParaStyle, TabKind, TextStyle, plain,
};

/// The size of most of the text, in CSS pixels.
const TEXT_PX: f64 = 18.0;

/// Pictures drawn as images have this many pixels per CSS pixel.
const RASTER_SCALE: f64 = 2.0;

/// With the files beside the pages, SVG pictures larger than this (in
/// bytes) are files of their own; smaller ones (formulas) stay in the
/// page.
const SVG_INLINE_MAX: usize = 16 * 1024;

/// Where the document is split into pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Split {
    /// One page.
    #[default]
    None,
    /// A page per heading of the top level (chapters, or the sections of
    /// a document without chapters).
    Chapter,
    /// A page per heading of the two top levels.
    Section,
}

/// How to write the HTML document.
#[derive(Clone, Debug)]
pub struct HtmlOptions {
    /// Where the document is split into pages.
    pub split: Split,
    /// The fonts, images, pictures and style sheet as files in
    /// `<stem>_files/` (otherwise in the page). Splitting implies it.
    pub files: bool,
    /// SVG pictures larger than this (in bytes) are drawn as PNG or JPEG
    /// images, at twice their size in CSS pixels.
    pub raster_above: usize,
}

impl Default for HtmlOptions {
    fn default() -> Self {
        HtmlOptions {
            split: Split::None,
            files: false,
            raster_above: 500_000,
        }
    }
}

/// Writes `flow` as HTML: the files (path relative to the output
/// directory, data), the first page `<stem>.html` first; the others are
/// the pages `<stem>-N.html` and the files of `<stem>_files/`.
pub fn write_files(flow: &Flow, opts: &HtmlOptions, stem: &str) -> Vec<(String, Vec<u8>)> {
    let files = opts.files || opts.split != Split::None;
    let mut h = Html {
        flow,
        base: flow.text_size().max(1.0),
        notes: Vec::new(),
        pictures: 0,
        lists: HashMap::new(),
        list_css: String::new(),
        used_text: vec![false; flow.text_styles.len()],
        used_math: false,
        used_para: vec![false; flow.para_styles.len()],
        assets: Assets {
            dir: files.then(|| format!("{stem}_files")),
            files: Vec::new(),
            urls: HashMap::new(),
        },
        raster_above: opts.raster_above,
        heading_ids: false,
        heading_no: 0,
        headings: Vec::new(),
        in_box: false,
        chars: HashMap::new(),
    };
    let blocks = recover_headings(page_tops(flow, flow.joined_blocks_with_pages()));
    let pages = split(&h, blocks, opts.split);
    let paged = pages.len() > 1;
    h.heading_ids = paged;
    let title = flow.title.clone().unwrap_or_else(|| "Document".to_owned());
    let lang = flow
        .lang
        .as_deref()
        .map_or(String::new(), |l| format!(" lang=\"{}\"", esc(l)));
    let names: Vec<String> = (0..pages.len())
        .map(|k| {
            if k == 0 {
                format!("{stem}.html")
            } else {
                format!("{stem}-{k}.html")
            }
        })
        .collect();
    // The pages' bodies (with their footnotes) and headings.
    let mut bodies = Vec::with_capacity(pages.len());
    let mut headings = Vec::with_capacity(pages.len());
    for (k, page) in pages.iter().enumerate() {
        let first_note = h.notes.len();
        let body = h.blocks(page, k == 0);
        let notes = h.notes_html(first_note);
        headings.push(std::mem::take(&mut h.headings));
        bodies.push(format!("{body}{notes}"));
    }
    // Links to PDF pages whose anchor is not in the text (a page of
    // floats only) go to the closest page before it that has one.
    let all: HashSet<String> = bodies
        .iter()
        .flat_map(|b| ids(b).map(str::to_owned))
        .collect();
    for b in &mut bodies {
        *b = page_links(b, &all);
    }
    // The page of each id, for the links between pages.
    let mut owner: HashMap<String, usize> = HashMap::new();
    if paged {
        for (k, b) in bodies.iter().enumerate() {
            for id in ids(b) {
                owner.entry(id.to_owned()).or_insert(k);
            }
        }
    }
    let css = h.css(paged);
    let style = match &h.assets.dir {
        Some(dir) => {
            h.assets
                .files
                .push((format!("{dir}/style.css"), css.into_bytes()));
            format!("<link rel=\"stylesheet\" href=\"{dir}/style.css\">\n")
        }
        None => format!("<style>\n{css}</style>\n"),
    };
    let mut out = Vec::with_capacity(pages.len() + h.assets.files.len());
    for (k, body) in bodies.into_iter().enumerate() {
        let (body, page_title, (side, top, bottom)) = if paged {
            let page_title = match headings[k].first() {
                Some(head) if k > 0 => format!("{} \u{b7} {title}", head.text),
                _ => title.clone(),
            };
            (
                link_pages(&body, k, &owner, &names),
                page_title,
                navigation(k, &names, &headings, &title),
            )
        } else {
            (body, title.clone(), Default::default())
        };
        let html = format!(
            "<!DOCTYPE html>\n<html{lang}>\n<head>\n<meta charset=\"utf-8\">\n\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
             <meta name=\"generator\" content=\"retex {}\">\n<title>{}</title>\n{style}</head>\n\
             <body{}>\n{side}<main>\n{top}{body}{bottom}</main>\n</body>\n</html>\n",
            env!("CARGO_PKG_VERSION"),
            esc(&page_title),
            if paged { " class=\"paged\"" } else { "" },
        );
        out.push((names[k].clone(), html.into_bytes()));
    }
    out.append(&mut h.assets.files);
    out
}

/// The pages of `blocks`: what comes before the first heading where the
/// document is split, then a page from each such heading.
fn split(h: &Html, blocks: Vec<Block>, how: Split) -> Vec<Vec<Block>> {
    // The top level of the headings but parts (which start pages too).
    fn least(blocks: &[Block]) -> Option<usize> {
        blocks
            .iter()
            .filter_map(|b| match b {
                Block::Heading(level, _, l) if !is_part(l) => Some(*level),
                Block::Columns(_, _, inner) => least(inner),
                _ => None,
            })
            .min()
    }
    let below = match how {
        Split::None => return vec![blocks],
        Split::Chapter => 0,
        Split::Section => 1,
    };
    let Some(first) = least(&blocks) else {
        return vec![blocks];
    };
    let at = |b: &Block| matches!(b, Block::Heading(level, ..) if *level <= first + below);
    // Text in columns is cut at those headings too.
    let mut flat: Vec<Block> = Vec::with_capacity(blocks.len());
    for b in blocks {
        match b {
            Block::Columns(n, gap, inner) if inner.iter().any(at) => {
                let mut part: Vec<Block> = Vec::new();
                for b in inner {
                    if at(&b) && !part.is_empty() {
                        flat.push(Block::Columns(n, gap, std::mem::take(&mut part)));
                    }
                    part.push(b);
                }
                if !part.is_empty() {
                    flat.push(Block::Columns(n, gap, part));
                }
            }
            b => flat.push(b),
        }
    }
    let starts = |b: &Block| match b {
        Block::Columns(_, _, inner) => inner.first().is_some_and(at),
        b => at(b),
    };
    // A line of a table of contents: a link to a sectioning unit's
    // anchor first.
    let contents_line = |b: &Block| match b {
        Block::Para(_, l) => matches!(
            l.iter().find(|i| !matches!(i, Inline::Anchor(_))),
            Some(Inline::Link(href, _)) if href.strip_prefix('#').and_then(unit_level).is_some()
        ),
        _ => false,
    };
    let mut pages: Vec<Vec<Block>> = vec![Vec::new()];
    let mut flat = flat.into_iter().peekable();
    while let Some(b) = flat.next() {
        // The table of contents' heading stays on the first page, with
        // the title page.
        let contents = pages.len() == 1 && flat.peek().is_some_and(contents_line);
        if starts(&b) && !contents {
            // Anchors alone just before the heading (hyperref's
            // \phantomsection) go with it.
            let mut moved = Vec::new();
            while let Some(last) = pages.last_mut()
                && last.last().is_some_and(|p| h.only_anchors(p))
            {
                moved.insert(0, last.pop().expect("a block"));
            }
            if pages.last().is_some_and(|p| !p.is_empty()) {
                pages.push(Vec::new());
            }
            pages.last_mut().expect("a page").append(&mut moved);
        }
        pages.last_mut().expect("a page").push(b);
    }
    pages
}

/// LaTeX's level of the sectioning unit of a hyperref anchor
/// (`section.2`, `subsection.3.1`, `section*.4`): -1 for parts, 0 for
/// chapters, 1 for sections...; `Some(None)` for an appendix (at the top
/// level).
fn unit_level(name: &str) -> Option<Option<i32>> {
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

/// `blocks` without the starts of the PDF's pages, the space above the
/// paragraphs at their tops (which TeX drops) that of paragraphs of the
/// same style elsewhere: a paragraph style without space above, used
/// only at the tops of pages or much less than the same style with
/// space above (a table of contents' line at the top of a page),
/// becomes that style.
fn page_tops(flow: &Flow, mut blocks: Vec<Block>) -> Vec<Block> {
    fn starts_page(l: &[Inline]) -> bool {
        l.iter()
            .any(|i| matches!(i, Inline::Field(Field::PageStart { .. }, _)))
    }
    fn walk(blocks: &mut [Block], f: &mut dyn FnMut(&mut usize, &mut Vec<Inline>)) {
        for b in blocks {
            match b {
                Block::Para(s, l) | Block::Heading(_, s, l) => f(s, l),
                Block::List(_, items, _) => items.iter_mut().for_each(|i| walk(i, f)),
                Block::Table { rows, .. } => rows
                    .iter_mut()
                    .flatten()
                    .for_each(|c| walk(&mut c.blocks, f)),
                Block::Columns(_, _, inner) => walk(inner, f),
            }
        }
    }
    let n = flow.para_styles.len();
    let (mut uses, mut tops) = (vec![0usize; n], vec![0usize; n]);
    walk(&mut blocks, &mut |s, l| {
        uses[*s] += 1;
        if starts_page(l) {
            tops[*s] += 1;
        }
    });
    let same = |a: &ParaStyle, b: &ParaStyle| {
        a.parent == b.parent
            && a.align == b.align
            && a.margin_left == b.margin_left
            && a.margin_right == b.margin_right
            && a.indent == b.indent
            && a.line == b.line
            && a.line_at_least == b.line_at_least
            && a.page_break == b.page_break
            && a.keep == b.keep
            && a.frame == b.frame
            && a.drop == b.drop
            && a.tabs.len() == b.tabs.len()
            && a.tabs.iter().zip(&b.tabs).all(|(x, y)| {
                x.kind == y.kind
                    && x.leader == y.leader
                    && x.solid == y.solid
                    && x.position == y.position
            })
    };
    let mut to: Vec<usize> = (0..n).collect();
    for s in 0..n {
        let st = &flow.para_styles[s];
        if st.margin_top != 0.0 || uses[s] == 0 {
            continue;
        }
        if let Some(t) = (0..n)
            .filter(|&t| {
                t != s
                    && uses[t] > tops[t]
                    && flow.para_styles[t].margin_top > 0.0
                    && same(st, &flow.para_styles[t])
            })
            .max_by_key(|&t| uses[t])
            // Used only at the tops of pages, or much less than the
            // style with space above.
            .filter(|&t| tops[s] == uses[s] || uses[t] >= 3 * uses[s])
        {
            to[s] = t;
        }
    }
    walk(&mut blocks, &mut |s, l| {
        *s = to[*s];
        l.retain(|i| !matches!(i, Inline::Field(Field::PageStart { .. }, _)));
    });
    blocks
}

/// Whether a heading is a part's (its hyperref anchor's).
fn is_part(l: &[Inline]) -> bool {
    l.iter()
        .any(|i| matches!(i, Inline::Anchor(a) if unit_level(a) == Some(Some(-1))))
}

/// The paragraphs of `blocks` and of their columns, in order.
fn para_places(blocks: &[Block]) -> Vec<(usize, Option<usize>)> {
    let mut out = Vec::new();
    for (k, b) in blocks.iter().enumerate() {
        match b {
            Block::Para(..) => out.push((k, None)),
            Block::Columns(_, _, inner) => out.extend(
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
        (Some(j), Block::Columns(_, _, inner)) => &mut inner[j],
        (_, b) => b,
    }
}

fn place(blocks: &[Block], at: (usize, Option<usize>)) -> &Block {
    match (at.1, &blocks[at.0]) {
        (Some(j), Block::Columns(_, _, inner)) => &inner[j],
        (_, b) => b,
    }
}

/// The line `l` without the page number of a table of contents' line:
/// a link to a heading, then dots or a tab, and a number.
fn without_page_number(l: &[Inline]) -> Option<Vec<Inline>> {
    let last = l
        .iter()
        .rposition(|i| matches!(i, Inline::Link(href, _) if href.starts_with('#')))?;
    let mut tail = String::new();
    for i in &l[last + 1..] {
        match i {
            Inline::Text(t, _) => tail.push_str(t),
            Inline::Tab => {}
            _ => return None,
        }
    }
    let number: String = tail
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '.')
        .collect();
    let page = !number.is_empty()
        && (number.chars().all(|c| c.is_ascii_digit())
            || number.chars().all(|c| "ivxlcdm".contains(c))
            || number.chars().all(|c| "IVXLCDM".contains(c)));
    page.then(|| l[..=last].to_vec())
}

/// The plain text of a line, links' text included.
fn line_text(l: &[Inline]) -> String {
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
fn recover_headings(mut blocks: Vec<Block>) -> Vec<Block> {
    fn has_heading(blocks: &[Block]) -> bool {
        blocks.iter().any(|b| match b {
            Block::Heading(..) => true,
            Block::Columns(_, _, inner) => has_heading(inner),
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
            Block::Para(_, l) => l.as_slice(),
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
                if let Block::Para(_, line) = place_mut(&mut blocks, p) {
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
                Block::Para(_, l) => l.clone(),
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        };
        let b = place_mut(&mut blocks, places[k]);
        if let Block::Para(s, line) = b {
            let mut line = std::mem::take(line);
            if !has {
                line.insert(0, Inline::Anchor(name.clone()));
            }
            if more {
                line.push(Inline::Break);
                line.extend(rest);
            }
            *b = Block::Heading(level(*l), *s, line);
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
                    if let Block::Columns(_, _, inner) = &mut blocks[i] {
                        inner.remove(j);
                    }
                }
            }
        }
    }
    blocks
}

/// The ids in `html`.
fn ids(html: &str) -> impl Iterator<Item = &str> {
    html.split(" id=\"")
        .skip(1)
        .filter_map(|r| r.split_once('"').map(|(id, _)| id))
}

/// `html` with its links to hyperref's anchors of PDF pages (`page.N`,
/// an index's) that are not among `ids` made links to the closest page
/// before with an anchor (of an Arabic number).
fn page_links(html: &str, ids: &HashSet<String>) -> String {
    let number = |id: &str| id.strip_prefix("page.")?.parse::<u32>().ok();
    let mut pages: Vec<u32> = ids.iter().filter_map(|i| number(i)).collect();
    pages.sort_unstable();
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find(" href=\"#page.") {
        let (before, after) = rest.split_at(at + 8);
        out.push_str(before);
        let id = after.split('"').next().unwrap_or("");
        if !ids.contains(id)
            && let Some(n) = number(id)
            && let Some(p) = pages.iter().rev().find(|&&p| p < n).or(pages.first())
        {
            let _ = write!(out, "page.{p}");
            rest = &after[id.len()..];
            continue;
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Page `k`'s links to anchors of the other pages, made links to them.
fn link_pages(body: &str, k: usize, owner: &HashMap<String, usize>, names: &[String]) -> String {
    let mut out = String::with_capacity(body.len() + body.len() / 64);
    let mut rest = body;
    while let Some(at) = rest.find(" href=\"#") {
        let (before, after) = rest.split_at(at + 7);
        out.push_str(before);
        let id = after[1..].split('"').next().unwrap_or("");
        if let Some(&p) = owner.get(id)
            && p != k
        {
            out.push_str(&names[p]);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// A heading: its level, id and text (in HTML and plain).
struct Heading {
    level: usize,
    id: String,
    html: String,
    text: String,
}

/// The navigation of page `k`: the contents beside it, and the links to
/// the previous and next pages above and below it.
fn navigation(
    k: usize,
    names: &[String],
    headings: &[Vec<Heading>],
    title: &str,
) -> (String, String, String) {
    let label = |p: usize| -> String {
        match headings[p].first() {
            Some(h) if p > 0 => h.html.clone(),
            _ => esc(title),
        }
    };
    let mut side = String::from("<nav class=\"contents\" aria-label=\"Contents\">\n<ul>\n");
    for (p, name) in names.iter().enumerate() {
        let current = if p == k { " aria-current=\"page\"" } else { "" };
        let _ = write!(side, "<li><a href=\"{name}\"{current}>{}</a>", label(p));
        // The current page's headings of the next level.
        if p == k
            && k > 0
            && let Some(top) = headings[k].first().map(|h| h.level)
        {
            let subs: Vec<&Heading> = headings[k]
                .iter()
                .skip(1)
                .filter(|h| h.level == top + 1)
                .collect();
            if !subs.is_empty() {
                side.push_str("\n<ul>\n");
                for head in subs {
                    let _ = writeln!(
                        side,
                        "<li><a href=\"#{}\">{}</a></li>",
                        esc(&head.id),
                        head.html
                    );
                }
                side.push_str("</ul>\n");
            }
        }
        side.push_str("</li>\n");
    }
    side.push_str("</ul>\n</nav>\n");
    let link = |p: Option<usize>, rel: &str| -> String {
        match p {
            Some(p) => format!("<a rel=\"{rel}\" href=\"{}\">{}</a>", names[p], label(p)),
            None => "<span></span>".to_owned(),
        }
    };
    let prev = link(k.checked_sub(1), "prev");
    let next = link((k + 1 < names.len()).then_some(k + 1), "next");
    let contents = format!("<a class=\"up\" href=\"{}\">Contents</a>", names[0]);
    let top = format!("<nav class=\"pager top\">{prev}{contents}{next}</nav>\n");
    let bottom = format!("<nav class=\"pager\">{prev}{contents}{next}</nav>\n");
    (side, top, bottom)
}

/// The files of the document (fonts, images, pictures, the style
/// sheet): in the page or beside it.
struct Assets {
    /// The directory of the files, relative to the pages; `None`: data
    /// URLs.
    dir: Option<String>,
    files: Vec<(String, Vec<u8>)>,
    /// The URL of each file, by its name in the flow.
    urls: HashMap<String, String>,
}

impl Assets {
    /// The URL of file `name` (in the flow) with `data`, a file named
    /// after it.
    fn url(&mut self, name: &str, mime: &str, data: &[u8]) -> String {
        if let Some(u) = self.urls.get(name) {
            return u.clone();
        }
        let url = match &self.dir {
            None => format!("data:{mime};base64,{}", base64(data)),
            Some(dir) => {
                let base = name.rsplit('/').next().unwrap_or(name);
                let mut file = format!("{dir}/{base}");
                let mut n = 1;
                while self.files.iter().any(|(f, _)| *f == file) {
                    n += 1;
                    file = format!("{dir}/{n}-{base}");
                }
                self.files.push((file.clone(), data.to_vec()));
                file
            }
        };
        self.urls.insert(name.to_owned(), url.clone());
        url
    }
}

struct Html<'a> {
    flow: &'a Flow,
    /// The size of most of the text, in points: the unit of lengths.
    base: f64,
    /// The footnotes: label and text.
    notes: Vec<(String, String)>,
    pictures: usize,
    /// The class of each list's labels.
    lists: HashMap<String, String>,
    list_css: String,
    used_text: Vec<bool>,
    /// Whether a formula is MathML.
    used_math: bool,
    used_para: Vec<bool>,
    assets: Assets,
    /// SVG pictures larger than this are drawn as images.
    raster_above: usize,
    /// Whether headings get ids (for the contents beside the pages).
    heading_ids: bool,
    /// The headings written so far.
    heading_no: usize,
    /// The headings of the page being written.
    headings: Vec<Heading>,
    /// Whether the blocks being written are in a box.
    in_box: bool,
    /// The characters of the text written, by font family (`""`: all).
    chars: HashMap<String, BTreeSet<char>>,
}

/// What a paragraph is in the page.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    Title,
    Subtitle,
    Author,
    Abstract,
    Caption,
    /// An entry of a table of contents or of a list of figures.
    Contents,
    /// A paragraph of a quotation (margins at both sides).
    Quote,
    Other,
}

fn role(s: &ParaStyle) -> Role {
    match s.parent.as_str() {
        "Title" => Role::Title,
        "Subtitle" => Role::Subtitle,
        "Author" | "Date" => Role::Author,
        "Abstract" => Role::Abstract,
        "Caption" => Role::Caption,
        "Figure_20_Index_20_1" | "Table_20_Index_20_1" => Role::Contents,
        p if p.starts_with("Contents_20_") => Role::Contents,
        "Standard" if s.margin_left > 1.0 && s.margin_right > 1.0 && s.frame.is_none() => {
            Role::Quote
        }
        _ => Role::Other,
    }
}

impl Html<'_> {
    /// The footnotes from the `first`, at the end of a page.
    fn notes_html(&self, first: usize) -> String {
        let mut notes = String::new();
        if self.notes.len() <= first {
            return notes;
        }
        notes.push_str("<section class=\"footnotes\">\n<hr>\n");
        for (k, (label, body)) in self.notes.iter().enumerate().skip(first) {
            let back = format!(
                "<a class=\"back\" href=\"#fnref{}\">{}</a> ",
                k + 1,
                esc(label)
            );
            // The label in the note's first paragraph.
            let body = match body
                .find("<p")
                .and_then(|p| body[p..].find('>').map(|e| p + e + 1))
            {
                Some(at) => format!("{}{back}{}", &body[..at], &body[at..]),
                None => format!("<p>{back}</p>{body}"),
            };
            let _ = writeln!(
                notes,
                "<div class=\"footnote\" id=\"fn{}\">{body}</div>",
                k + 1
            );
        }
        notes.push_str("</section>\n");
        notes
    }

    /// The text of a line, for a page's title: the raised and lowered
    /// letters of the TeX and LaTeX logos letters of the word.
    fn text_of(&self, l: &[Inline]) -> String {
        let pieces: Vec<(&str, f64)> = l
            .iter()
            .flat_map(|i| match i {
                Inline::Formula(f) => f.shown.as_slice(),
                i => std::slice::from_ref(i),
            })
            .filter_map(|i| match i {
                Inline::Text(t, s) => Some((t.as_str(), self.flow.text_styles[*s].raise)),
                _ => None,
            })
            .collect();
        let mut out = String::new();
        for (k, &(t, raise)) in pieces.iter().enumerate() {
            let prev = k.checked_sub(1).map(|p| pieces[p].0);
            let next = pieces.get(k + 1).map(|p| p.0);
            let logo = |before: char, after: char| {
                prev.is_some_and(|p| p.ends_with(before))
                    && next.is_some_and(|n| n.starts_with(after))
            };
            match t {
                "E" if raise < -0.01 && logo('T', 'X') => out.push('e'),
                "A" if raise > 0.01 && logo('L', 'T') => out.push('a'),
                t => out.push_str(t),
            }
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Whether a block is a paragraph of one picture as wide as most of
    /// the text (with anchors).
    fn picture_alone(&self, b: &Block) -> bool {
        let Block::Para(_, l) = b else {
            return false;
        };
        let mut pictures = l.iter().filter(|i| !matches!(i, Inline::Anchor(_)));
        matches!(
            (pictures.next(), pictures.next()),
            (Some(Inline::Picture { width, .. }), None) if *width > 0.5 * self.flow.text_width
        )
    }

    /// Whether a block is a paragraph of one SVG picture that draws
    /// rules only (unfilled paths: frames).
    fn rules_only(&self, b: &Block) -> bool {
        let Block::Para(_, l) = b else {
            return false;
        };
        let mut pictures = l.iter().filter(|i| !matches!(i, Inline::Anchor(_)));
        let (Some(Inline::Picture { file, .. }), None) = (pictures.next(), pictures.next()) else {
            return false;
        };
        let Some(("image/svg+xml", data)) = self.flow.files.get(file).map(|(m, d)| (*m, d)) else {
            return false;
        };
        let svg = String::from_utf8_lossy(data);
        let body = svg.split("</defs>").nth(1).unwrap_or(&svg);
        let paths: Vec<&str> = body
            .split("<path")
            .skip(1)
            .map(|p| p.split('>').next().unwrap_or(""))
            .collect();
        !paths.is_empty()
            && paths.iter().all(|p| p.contains("fill=\"none\""))
            && ![
                "<use", "<image", "<text", "<rect", "<circle", "<ellipse", "<polygon",
            ]
            .iter()
            .any(|t| body.contains(t))
    }

    /// Whether a block is a paragraph of pictures (and spaces between
    /// them) only.
    fn only_pictures(&self, b: &Block) -> bool {
        let Block::Para(_, l) = b else {
            return false;
        };
        l.iter().any(|i| matches!(i, Inline::Picture { .. }))
            && l.iter().all(|i| match i {
                Inline::Picture { .. } | Inline::Anchor(_) | Inline::Tab => true,
                Inline::Text(t, _) => t.trim().is_empty(),
                _ => false,
            })
    }

    /// Whether a block is a paragraph of anchors only.
    fn only_anchors(&self, b: &Block) -> bool {
        matches!(b, Block::Para(_, l) if !l.is_empty()
            && l.iter().all(|i| matches!(i, Inline::Anchor(_))))
    }

    /// A length in points, relative to the text's size.
    fn rem(&self, v: f64) -> String {
        let r = v / self.base;
        let s = format!("{r:.3}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s == "0" || s == "-0" {
            "0".to_owned()
        } else {
            format!("{s}rem")
        }
    }

    fn para_role(&self, b: &Block) -> Option<Role> {
        match b {
            Block::Para(s, _) => Some(role(&self.flow.para_styles[*s])),
            _ => None,
        }
    }

    /// Whether a block is kept with the next (a float's part).
    fn keep(&self, b: &Block) -> bool {
        match b {
            Block::Para(s, _) | Block::Heading(_, s, _) => self.flow.para_styles[*s].keep,
            Block::Table { keep, .. } => *keep,
            _ => false,
        }
    }

    /// Blocks; `top`: of the document (its header).
    fn blocks(&mut self, blocks: &[Block], top: bool) -> String {
        let mut out = String::new();
        let mut k = 0;
        // The title, authors and date first: the header.
        if top {
            let n = blocks
                .iter()
                .take_while(|b| {
                    matches!(
                        self.para_role(b),
                        Some(Role::Title | Role::Subtitle | Role::Author)
                    )
                })
                .count();
            if n > 0 {
                out.push_str("<header>\n");
                out.push_str(&self.blocks(&blocks[..n], false));
                out.push_str("</header>\n");
                k = n;
            }
        }
        while k < blocks.len() {
            // A float: blocks kept together, with a caption.
            let mut end = k;
            while end + 1 < blocks.len() && self.keep(&blocks[end]) {
                end += 1;
            }
            if end > k
                && blocks[k..=end]
                    .iter()
                    .any(|b| self.para_role(b) == Some(Role::Caption))
            {
                out.push_str("<figure>\n");
                let mut framed = false;
                for (j, b) in blocks[k..=end].iter().enumerate() {
                    // Frames around the pictures of the next paragraph.
                    if j + k < end && self.rules_only(b) && self.only_pictures(&blocks[k + j + 1]) {
                        framed = true;
                        continue;
                    }
                    if std::mem::take(&mut framed) {
                        let html = self.block(b);
                        out.push_str(&html.replacen(" class=\"", " class=\"framed ", 1));
                        continue;
                    }
                    if let Block::Para(s, l) = b
                        && role(&self.flow.para_styles[*s]) == Role::Caption
                    {
                        let class = self.para_class(*s);
                        let content = self.paragraph_content(*s, l);
                        let _ =
                            writeln!(out, "<figcaption class=\"{class}\">{content}</figcaption>");
                    } else {
                        out.push_str(&self.block(b));
                    }
                }
                out.push_str("</figure>\n");
                k = end + 1;
                continue;
            }
            // The abstract's paragraphs together.
            if self.para_role(&blocks[k]) == Some(Role::Abstract) {
                let n = blocks[k..]
                    .iter()
                    .take_while(|b| self.para_role(b) == Some(Role::Abstract))
                    .count();
                out.push_str("<section class=\"abstract\">\n");
                for b in &blocks[k..k + n] {
                    out.push_str(&self.block(b));
                }
                out.push_str("</section>\n");
                k += n;
                continue;
            }
            // A table of contents' entries in a `nav`, a quotation's
            // paragraphs in a `blockquote`.
            if let Some((r, tag)) = match self.para_role(&blocks[k]) {
                Some(Role::Contents) => Some((Role::Contents, "nav class=\"toc\"")),
                Some(Role::Quote) => Some((Role::Quote, "blockquote")),
                _ => None,
            } {
                let n = blocks[k..]
                    .iter()
                    .take_while(|b| self.para_role(b) == Some(r))
                    .count();
                let _ = writeln!(out, "<{tag}>");
                for b in &blocks[k..k + n] {
                    out.push_str(&self.block(b));
                }
                let _ = writeln!(out, "</{}>", tag.split(' ').next().unwrap_or(tag));
                k += n;
                continue;
            }
            // A box of paragraphs (tcolorbox's): its blocks in a frame.
            if !self.in_box
                && let Some(f) = self.frame_of(&blocks[k])
            {
                let mut end = k;
                let mut last = f.last;
                while !last
                    && end + 1 < blocks.len()
                    && let Some(g) = self.frame_of(&blocks[end + 1])
                    && g.same_box(&f)
                {
                    end += 1;
                    last = g.last;
                }
                let html = self.boxed(&blocks[k..=end]);
                out.push_str(&html);
                k = end + 1;
                continue;
            }
            // Verbatim lines: preformatted text.
            if self.is_pre(&blocks[k]) {
                let n = blocks[k..].iter().take_while(|b| self.is_pre(b)).count();
                let mut lines = Vec::with_capacity(n);
                let mut class = String::new();
                let mut size = None;
                for b in &blocks[k..k + n] {
                    if let Block::Para(s, l) = b {
                        if class.is_empty() {
                            class = self.para_class(*s);
                        }
                        size = size.or_else(|| {
                            l.iter().find_map(|i| match i {
                                Inline::Text(_, t) => self.flow.text_styles[*t].size,
                                _ => None,
                            })
                        });
                        lines.push(self.inlines(l));
                    }
                }
                // The lines' spacing from their text's size.
                let style = size.map_or(String::new(), |v| {
                    format!(" style=\"font-size:{};line-height:1.3\"", self.rem(v))
                });
                let _ = writeln!(
                    out,
                    "<pre class=\"{class}\"{style}>{}</pre>",
                    lines.join("\n")
                );
                k += n;
                continue;
            }
            // Frames (`\fbox`) drawn around pictures: a picture of rules
            // only before a paragraph of pictures, which the conversion
            // cut out of it. The pictures get a border instead.
            if k + 1 < blocks.len()
                && self.rules_only(&blocks[k])
                && self.only_pictures(&blocks[k + 1])
            {
                let html = self.block(&blocks[k + 1]);
                out.push_str(&html.replacen(" class=\"", " class=\"framed ", 1));
                k += 2;
                continue;
            }
            let mut html = self.block(&blocks[k]);
            // After a picture alone in its paragraph (a box), the space
            // TeX left below it: the paragraph's baseline is not at the
            // picture's foot, and the space above the next paragraph
            // counts part of the picture again.
            if k > 0
                && self.picture_alone(&blocks[k - 1])
                && let Block::Para(s, _) = &blocks[k]
                && self.flow.para_styles[*s].margin_top > 0.8 * self.base
            {
                let top = format!(
                    " style=\"margin-top:{}\" class=\"",
                    self.rem(0.8 * self.base)
                );
                html = html.replacen(" class=\"", &top, 1);
            }
            out.push_str(&html);
            k += 1;
        }
        out
    }

    /// The frame of the box a block is in (its first paragraph's).
    fn frame_of(&self, b: &Block) -> Option<Frame> {
        match b {
            Block::Para(s, _) | Block::Heading(_, s, _) => self.flow.para_styles[*s].frame.clone(),
            Block::List(_, items, _) => items.first()?.first().and_then(|b| self.frame_of(b)),
            _ => None,
        }
    }

    /// Whether a block is a verbatim line.
    fn is_pre(&self, b: &Block) -> bool {
        matches!(b, Block::Para(s, l) if !l.is_empty()
            && self.flow.para_styles[*s].parent == "Preformatted_20_Text")
    }

    /// A box's blocks: its title (the paragraphs at its start on another
    /// background than its last's) and its body, in its frame.
    fn boxed(&mut self, blocks: &[Block]) -> String {
        let frames: Vec<Option<Frame>> = blocks.iter().map(|b| self.frame_of(b)).collect();
        let body_frame = frames
            .iter()
            .rev()
            .flatten()
            .next()
            .cloned()
            .unwrap_or_default();
        let titles = if blocks.len() > 1 {
            frames
                .iter()
                .take_while(|f| {
                    f.as_ref()
                        .is_some_and(|f| f.background != body_frame.background)
                })
                .count()
                .min(blocks.len() - 1)
        } else {
            0
        };
        let mut style = String::new();
        for (side, rule) in ["top", "bottom", "left", "right"]
            .iter()
            .zip(&body_frame.rules)
        {
            if let Some((w, color)) = rule {
                let _ = write!(style, "border-{side}:{} solid {color};", self.rem(*w));
            }
        }
        if let Some(b) = &body_frame.background {
            let _ = write!(style, "background:{b};");
        }
        // The space above the box: its first paragraph's.
        if let Some(Block::Para(s, _) | Block::Heading(_, s, _)) = blocks.first() {
            let top = self.flow.para_styles[*s].margin_top.min(2.4 * self.base);
            if top > 0.0 {
                let _ = write!(style, "margin-top:{};", self.rem(top));
            }
        }
        let padding = |h: &Self, f: &Frame, top: f64, bottom: f64| {
            format!(
                "padding:{} {} {} {}",
                h.rem(top),
                h.rem(f.padding[3]),
                h.rem(bottom),
                h.rem(f.padding[2])
            )
        };
        let was = std::mem::replace(&mut self.in_box, true);
        let mut out = format!("<div class=\"box\" style=\"{style}\">\n");
        if titles > 0 {
            let f = frames[0].clone().unwrap_or_default();
            let mut title_style = padding(self, &f, f.padding[0], f.padding[1]);
            if let Some(b) = &f.background {
                let _ = write!(title_style, ";background:{b}");
            }
            let inner = self.blocks(&blocks[..titles], false);
            let _ = write!(
                out,
                "<div class=\"box-title\" style=\"{title_style}\">\n{inner}</div>\n"
            );
        }
        let body = &frames[titles..];
        let mut top = body
            .iter()
            .flatten()
            .map(|f| f.padding[0])
            .fold(0.0, f64::max);
        let bottom = body
            .iter()
            .flatten()
            .map(|f| f.padding[1])
            .fold(0.0, f64::max);
        if top == 0.0 {
            top = bottom;
        }
        let body_style = padding(self, &body_frame, top, bottom);
        let inner = self.blocks(&blocks[titles..], false);
        let _ = write!(
            out,
            "<div class=\"box-body\" style=\"{body_style}\">\n{inner}</div>\n</div>\n"
        );
        self.in_box = was;
        out
    }

    fn para_class(&mut self, s: usize) -> String {
        self.used_para[s] = true;
        let st = &self.flow.para_styles[s];
        let mut class = format!("p{s}");
        if st.page_break {
            class.push_str(" pb");
        }
        class
    }

    fn block(&mut self, b: &Block) -> String {
        match b {
            Block::Para(s, l) => {
                if l.is_empty() {
                    return String::new();
                }
                let st = &self.flow.para_styles[*s];
                let tag = match role(st) {
                    Role::Title => "h1",
                    _ => "p",
                };
                let mut class = self.para_class(*s);
                match role(st) {
                    Role::Subtitle => class.push_str(" subtitle"),
                    Role::Author => class.push_str(" author"),
                    Role::Caption => class.push_str(" caption"),
                    _ => {}
                }
                // A line of a table of contents without its page number.
                let stripped = without_page_number(l);
                let l = stripped.as_deref().unwrap_or(l);
                let tabbed = l.iter().any(|i| matches!(i, Inline::Tab)) && !st.tabs.is_empty();
                if self.picture_alone(b)
                    && l.iter().any(|i| {
                        matches!(i, Inline::Picture { width, height, .. }
                        if *width > 2.5 * *height)
                    })
                {
                    class.push_str(" wide");
                }
                let content = if tabbed {
                    let (extra, content) = self.tabbed(*s, l);
                    class.push_str(extra);
                    content
                } else {
                    self.paragraph_content(*s, l)
                };
                format!("<{tag} class=\"{class}\">{content}</{tag}>\n")
            }
            Block::Heading(level, s, l) => {
                let class = self.para_class(*s);
                let content = self.inlines(l);
                let mut id = String::new();
                if self.heading_ids {
                    // The heading's anchor, or an id of its own.
                    let anchor = l.iter().find_map(|i| match i {
                        Inline::Anchor(a) => Some(a.clone()),
                        _ => None,
                    });
                    self.heading_no += 1;
                    let name = match anchor {
                        Some(a) => a,
                        None => {
                            let name = format!("h{}", self.heading_no);
                            id = format!(" id=\"{name}\"");
                            name
                        }
                    };
                    // The heading in the contents: its text, without
                    // anchors, links or notes, on one line.
                    let style = l
                        .iter()
                        .find_map(|i| match i {
                            Inline::Text(_, s) => Some(*s),
                            _ => None,
                        })
                        .unwrap_or(0);
                    let bare: Vec<Inline> = plain(l)
                        .into_iter()
                        .flat_map(|i| match i {
                            Inline::Link(_, inner) => inner,
                            Inline::Break => vec![Inline::Text(" ".to_owned(), style)],
                            i => vec![i],
                        })
                        .filter(|i| {
                            matches!(
                                i,
                                Inline::Text(..) | Inline::Picture { .. } | Inline::Formula(_)
                            )
                        })
                        .collect();
                    let html = self.inlines(&bare);
                    self.headings.push(Heading {
                        level: *level,
                        id: name,
                        html,
                        text: self.text_of(&bare),
                    });
                }
                // The document's title is the first level.
                let level = (*level + 1).min(6);
                format!("<h{level}{id} class=\"{class}\">{content}</h{level}>\n")
            }
            Block::List(labels, items, _) => self.list(labels, items),
            Block::Table {
                widths,
                margin,
                header_rows,
                heights,
                rows,
                ..
            } => self.table(widths, *margin, *header_rows, heights, rows),
            Block::Columns(n, gap, blocks) => {
                let inner = self.blocks(blocks, false);
                format!(
                    "<div class=\"cols\" style=\"column-count:{n};column-gap:{}\">\n{inner}</div>\n",
                    self.rem(*gap)
                )
            }
        }
    }

    /// A paragraph's content (its drop cap).
    fn paragraph_content(&mut self, _s: usize, l: &[Inline]) -> String {
        self.inlines(l)
    }

    /// A paragraph with tabs: a displayed formula and its number, a
    /// table of contents' line; its extra classes and content.
    fn tabbed(&mut self, s: usize, l: &[Inline]) -> (&'static str, String) {
        let mut segments: Vec<&[Inline]> = Vec::new();
        let mut start = 0;
        for (k, i) in l.iter().enumerate() {
            if matches!(i, Inline::Tab) {
                segments.push(&l[start..k]);
                start = k + 1;
            }
        }
        segments.push(&l[start..]);
        let tabs = self.flow.para_styles[s].tabs.clone();
        // A formula centred, its number at the right edge.
        if segments.len() == 3
            && segments[0].is_empty()
            && tabs.first().is_some_and(|t| t.kind == TabKind::Center)
        {
            let c = self.inlines(segments[1]);
            let r = self.inlines(segments[2]);
            return (
                " eq",
                format!("<span></span><span>{c}</span><span>{r}</span>"),
            );
        }
        let mut out = String::new();
        for (k, seg) in segments.iter().enumerate() {
            if k > 0 {
                let stop = tabs.get(k - 1);
                match stop {
                    Some(t) if t.kind == TabKind::Right => {
                        let leader = match (t.leader, t.solid) {
                            (true, true) => " leader line",
                            (true, false) => " leader",
                            _ => "",
                        };
                        let _ = write!(out, "<span class=\"fill{leader}\"></span>");
                    }
                    _ => out.push_str("<span class=\"tab\"></span>"),
                }
            }
            let _ = write!(out, "<span>{}</span>", self.inlines(seg));
        }
        (" tabs", out)
    }

    fn inlines(&mut self, l: &[Inline]) -> String {
        let mut out = String::new();
        let mut l = plain(l);
        // A word of typewriter text broken at its hyphen at the end of a
        // line (`hyphen-base`): no space after the hyphen.
        for k in 1..l.len() {
            if let [Inline::Text(a, sa), Inline::Text(b, sb)] = &mut l[k - 1..=k]
                && self.flow.text_styles[*sa].mono()
                && self.flow.text_styles[*sb].mono()
                && b.starts_with(|c: char| c.is_alphanumeric())
                && let Some(word) = a.strip_suffix("- ")
                && word.ends_with(|c: char| c.is_alphanumeric())
            {
                a.pop();
            }
        }
        // The size of the text around the formulas.
        let size = l.iter().find_map(|i| match i {
            Inline::Text(t, s) if !t.trim().is_empty() => self.flow.text_styles[*s].size,
            _ => None,
        });
        for i in &l {
            match i {
                Inline::Text(t, s) => {
                    self.used_text[*s] = true;
                    let family = self.flow.text_styles[*s].family.clone().unwrap_or_default();
                    self.chars.entry(family).or_default().extend(t.chars());
                    self.chars
                        .entry(String::new())
                        .or_default()
                        .extend(t.chars());
                    let _ = write!(out, "<span class=\"t{s}\">{}</span>", esc(t));
                }
                Inline::Link(href, inner) => {
                    let inner = self.inlines(inner);
                    let _ = write!(out, "<a href=\"{}\">{inner}</a>", esc(href));
                }
                Inline::Picture {
                    file,
                    width,
                    height,
                    above,
                    alt,
                } => out.push_str(&self.picture(file, *width, *height, *above, alt)),
                Inline::Note(label, blocks) => {
                    let body = self.blocks(blocks, false);
                    self.notes.push((label.clone(), body));
                    let k = self.notes.len();
                    let _ = write!(
                        out,
                        "<sup class=\"fnref\"><a href=\"#fn{k}\" id=\"fnref{k}\">{}</a></sup>",
                        esc(label)
                    );
                }
                Inline::Formula(f) => out.push_str(&self.formula(f, size)),
                Inline::Anchor(name) => {
                    let _ = write!(out, "<a id=\"{}\"></a>", esc(name));
                }
                Inline::Break => out.push_str("<br>"),
                Inline::Tab => out.push_str("<span class=\"tab\"></span>"),
                Inline::Field(_, inner) => out.push_str(&self.inlines(inner)),
            }
        }
        out
    }

    /// A formula as MathML, in the size of the text around it, `around`
    /// (its own where there is none), with the spaces at its ends.
    fn formula(&mut self, f: &Formula, around: Option<f64>) -> String {
        self.used_math = true;
        let text = line_text(&f.shown);
        let mut style = String::new();
        let size = around.unwrap_or(f.size);
        if (size - self.base).abs() > 0.05 * self.base {
            let _ = write!(style, "font-size:{};", self.rem(size));
        }
        if let Some(c) = &f.color {
            let _ = write!(style, "color:{c};");
        }
        let mut math = f.math.mathml(f.block);
        if !style.is_empty() {
            math.insert_str("<math".len(), &format!(" style=\"{style}\""));
        }
        let space = |yes: bool| if yes { " " } else { "" };
        format!(
            "{}{math}{}",
            space(text.starts_with(' ')),
            space(text.ends_with(' '))
        )
    }

    /// A picture in a line: SVG in the page, an image as a data URL.
    fn picture(&mut self, file: &str, w: f64, h: f64, above: f64, alt: &str) -> String {
        let Some((mime, data)) = self.flow.files.get(file) else {
            return esc(alt);
        };
        let style = format!(
            "width:{};aspect-ratio:{:.4};vertical-align:{}",
            self.rem(w),
            w / h.max(0.01),
            self.rem(above - h)
        );
        let alt = alt.split_whitespace().collect::<Vec<_>>().join(" ");
        let img = |url: &str| {
            format!(
                "<img class=\"pic\" src=\"{}\" alt=\"{}\" style=\"{style}\">",
                esc(url),
                esc(&alt)
            )
        };
        if *mime != "image/svg+xml" {
            return img(&self.assets.url(file, mime, data));
        }
        // A large picture (a page of a PDF file with its photographs)
        // as an image, at twice its size on the screen.
        if data.len() > self.raster_above {
            let key = format!("{file}#raster");
            let url = match self.assets.urls.get(&key) {
                Some(u) => Some(u.clone()),
                None => {
                    let px = w / self.base * TEXT_PX * RASTER_SCALE;
                    raster(data, px).map(|(ext, mime, bytes)| {
                        let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
                        let url = self.assets.url(&format!("{stem}.{ext}"), mime, &bytes);
                        self.assets.urls.insert(key, url.clone());
                        url
                    })
                }
            };
            if let Some(url) = url {
                return img(&url);
            }
        }
        if self.assets.dir.is_some() && data.len() > SVG_INLINE_MAX {
            return img(&self.assets.url(file, mime, data));
        }
        self.pictures += 1;
        let svg = inline_svg(data, self.pictures);
        let label = if alt.is_empty() {
            String::new()
        } else {
            format!(" aria-label=\"{}\"", esc(&alt))
        };
        format!("<span class=\"pic\" role=\"img\"{label} style=\"{style}\">{svg}</span>")
    }

    fn list(&mut self, labels: &[Label], items: &[Vec<Block>]) -> String {
        let label = labels
            .first()
            .cloned()
            .unwrap_or(Label::Bullet("\u{2022}".into()));
        let (tag, class, start) = self.list_class(&label);
        let start = match start {
            Some(s) if s != 1 => format!(" start=\"{s}\""),
            _ => String::new(),
        };
        let mut out = format!("<{tag} class=\"{class}\"{start}>\n");
        for item in items {
            out.push_str("<li>");
            out.push_str(self.blocks(item, false).trim_end());
            out.push_str("</li>\n");
        }
        let _ = writeln!(out, "</{tag}>");
        out
    }

    /// The element, class and first number of a list with `label`s.
    fn list_class(&mut self, label: &Label) -> (&'static str, String, Option<u32>) {
        let (tag, key, css, start) = match label {
            Label::Number {
                format,
                prefix,
                suffix,
                start,
            } => {
                let style = match format.as_str() {
                    "a" => "lower-alpha",
                    "A" => "upper-alpha",
                    "i" => "lower-roman",
                    "I" => "upper-roman",
                    _ => "decimal",
                };
                let key = format!("n{format}|{prefix}|{suffix}");
                let css = format!(
                    "list-style-type:{style}}}\n.CLASS>li::marker{{content:\"{}\" counter(list-item, {style}) \"{}\\a0\\a0\"",
                    css_str(prefix),
                    css_str(suffix)
                );
                ("ol", key, css, Some(*start))
            }
            Label::Bullet(c) => (
                "ul",
                format!("b{c}"),
                format!("list-style-type:\"{}\\a0\\a0\"", css_str(c)),
                None,
            ),
            Label::Image(file, _) => {
                let flow = self.flow;
                let url = flow
                    .files
                    .get(file)
                    .map(|(m, d)| self.assets.url(file, m, d))
                    .unwrap_or_default();
                // The style sheet is in the files' directory.
                let url = match &self.assets.dir {
                    Some(dir) => url
                        .strip_prefix(&format!("{dir}/"))
                        .map_or(url.clone(), str::to_owned),
                    None => url,
                };
                (
                    "ul",
                    format!("i{file}"),
                    format!("list-style-image:url(\"{url}\")"),
                    None,
                )
            }
        };
        let n = self.lists.len();
        let class = self
            .lists
            .entry(key)
            .or_insert_with(|| {
                let class = format!("l{n}");
                let _ = writeln!(
                    self.list_css,
                    ".{class}{{{}}}",
                    css.replace("CLASS", &class)
                );
                class
            })
            .clone();
        (tag, class, start)
    }

    fn table(
        &mut self,
        widths: &[f64],
        margin: Option<f64>,
        header_rows: usize,
        heights: &[Option<f64>],
        rows: &[Vec<crate::flow::Cell>],
    ) -> String {
        let place = match margin {
            Some(m) => format!("margin-left:{}", self.rem(m)),
            None => "margin-left:auto;margin-right:auto".to_owned(),
        };
        // The columns as wide as their cells (in the browser's fonts).
        let _ = widths;
        let mut out = format!("<table style=\"{place}\">\n");
        let header_rows = header_rows.min(rows.len());
        for (k, row) in rows.iter().enumerate() {
            // A longtable's head: repeated on each page when printed.
            if k == 0 && header_rows > 0 {
                out.push_str("<thead>\n");
            }
            if k == header_rows && header_rows > 0 {
                out.push_str("<tbody>\n");
            }
            // A row's height in a table is its least height.
            match heights.get(k).copied().flatten() {
                Some(h) => {
                    let _ = write!(out, "<tr style=\"height:{}\">", self.rem(h));
                }
                None => out.push_str("<tr>"),
            }
            for c in row {
                let mut span = if c.span > 1 {
                    format!(" colspan=\"{}\"", c.span)
                } else {
                    String::new()
                };
                if c.rows > 1 {
                    let _ = write!(span, " rowspan=\"{}\"", c.rows);
                }
                let mut style = String::new();
                for (on, side) in c.rules.iter().zip(["top", "bottom", "left", "right"]) {
                    if *on {
                        let _ = write!(style, "border-{side}:1px solid;");
                    }
                }
                if c.padding != (0.0, 0.0) {
                    let _ = write!(
                        style,
                        "padding-left:{};padding-right:{};",
                        self.rem(c.padding.0),
                        self.rem(c.padding.1)
                    );
                }
                if let Some(bg) = &c.background {
                    let _ = write!(style, "background-color:{bg};");
                }
                let style = if style.is_empty() {
                    String::new()
                } else {
                    format!(" style=\"{style}\"")
                };
                let body = self.blocks(&c.blocks, false);
                let _ = write!(out, "<td{span}{style}>{}</td>", body.trim_end());
            }
            out.push_str("</tr>\n");
            if k + 1 == header_rows {
                out.push_str("</thead>\n");
            }
        }
        if header_rows > 0 && header_rows < rows.len() {
            out.push_str("</tbody>\n");
        }
        out.push_str("</table>\n");
        out
    }

    /// The fonts, the styles of the paragraphs and text used, the page.
    fn css(&mut self, paged: bool) -> String {
        let f = self.flow;
        let mut css = String::new();
        // The families of the text written.
        let used: Vec<&str> = f
            .text_styles
            .iter()
            .zip(&self.used_text)
            .filter(|(_, u)| **u)
            .filter_map(|(t, _)| t.family.as_deref())
            .collect();
        // The family of most of the text.
        let body_family = f
            .text_styles
            .iter()
            .filter(|t| {
                t.size.is_some_and(|s| (s - self.base).abs() < 0.01) && !t.bold && !t.italic
            })
            .find_map(|t| t.family.clone());
        // The characters of the lists' labels.
        let labels: BTreeSet<char> = self.list_css.chars().collect();
        for font in &f.fonts {
            let Some((_, data)) = f.files.get(&font.file) else {
                continue;
            };
            if !used.contains(&font.family.as_str()) {
                continue;
            }
            // The glyphs of the characters of the text in the font (the
            // body's font: of all the text, for the navigation and the
            // labels), and of ASCII's, as WOFF.
            let mut chars: BTreeSet<char> = (' '..='~').collect();
            chars.extend(self.chars.get(&font.family).into_iter().flatten());
            if body_family.as_deref() == Some(font.family.as_str()) {
                chars.extend(self.chars.get("").into_iter().flatten());
                chars.extend(&labels);
            }
            let woff = crate::webfont::subset(data, &chars)
                .or_else(|| Some(data.clone()))
                .and_then(|d| crate::webfont::woff(&d));
            let (name, mime, format, data) = match &woff {
                Some(w) => {
                    let stem = font
                        .file
                        .rsplit_once('.')
                        .map_or(font.file.as_str(), |s| s.0);
                    (format!("{stem}.woff"), "font/woff", "woff", w)
                }
                None if font.file.ends_with(".otf") => {
                    (font.file.clone(), "font/otf", "opentype", data)
                }
                None => (font.file.clone(), "font/ttf", "truetype", data),
            };
            let url = self.assets.url(&name, mime, data);
            // The style sheet is in the files' directory.
            let url = match &self.assets.dir {
                Some(dir) => url
                    .strip_prefix(&format!("{dir}/"))
                    .map_or(url.clone(), str::to_owned),
                None => url,
            };
            let _ = writeln!(
                css,
                "@font-face{{font-family:\"{}\";font-weight:{};font-style:{};src:url({url}) format(\"{format}\")}}",
                css_str(&font.family),
                if font.bold { "bold" } else { "normal" },
                if font.italic { "italic" } else { "normal" },
            );
        }
        let family = |t: &TextStyle| -> Option<String> {
            let name = t.family.as_deref()?;
            let lower = name.to_ascii_lowercase();
            let generic = if t.mono() {
                "monospace"
            } else if ["sans", "helvet", "arial", "heros", "adventor"]
                .iter()
                .any(|w| lower.contains(w))
            {
                "sans-serif"
            } else {
                "serif"
            };
            Some(format!("\"{}\",{generic}", css_str(name)))
        };
        let width = self.rem(f.text_width);
        // Screens narrower than the text block.
        let narrow_px = format!("{:.0}px", (f.text_width / self.base + 2.0) * TEXT_PX);
        let body_font = body_family
            .as_ref()
            .and_then(|n| f.text_styles.iter().find(|t| t.family.as_ref() == Some(n)))
            .and_then(family)
            .unwrap_or_else(|| "serif".to_owned());
        let _ = write!(
            css,
            "html{{font-size:{TEXT_PX}px;-webkit-text-size-adjust:100%}}\n\
             body{{margin:0;background:#fff;color:#000;color-scheme:light}}\n\
             main{{box-sizing:content-box;max-width:{width};margin:0 auto;padding:2.5rem 1rem 4rem;font-family:{};line-height:1.2;text-align:justify;hyphens:auto;-webkit-hyphens:auto;overflow-wrap:break-word}}\n\
             p,h1,h2,h3,h4,h5,h6,figure,figcaption,table,ul,ol,blockquote{{margin:0;font-size:inherit;font-weight:inherit}}\n\
             h1,h2,h3,h4,h5,h6{{break-after:avoid;hyphens:manual}}\n\
             header{{margin-bottom:1rem}}\n\
             a{{color:inherit;text-decoration-color:#7a8cbf;text-underline-offset:0.15em}}\n\
             a:not([href]){{text-decoration:none}}\n\
             ul,ol{{padding-left:2em}}\n\
             figure{{break-inside:avoid;margin:0.6rem 0}}\n\
             .box{{break-inside:avoid-page}}\n\
             .box-title>:first-child,.box-body>:first-child{{margin-top:0}}\n\
             pre{{margin:0;font:inherit;white-space:pre-wrap;overflow-wrap:anywhere;text-align:left;text-indent:0;hyphens:none;-webkit-hyphens:none}}\n\
             .framed .pic{{outline:1px solid;outline-offset:3px}}\n\
             .cols{{column-fill:balance}}\n\
             .pic{{display:inline-block;max-width:100%;height:auto;line-height:0;text-indent:0}}\n\
             .pic>svg{{display:block;width:100%;height:100%;overflow:visible}}\n\
             table{{border-collapse:collapse;margin-top:0.3rem;margin-bottom:0.3rem}}\n\
             td{{padding:0.1rem 0.45rem;vertical-align:top;text-align:left}}\n\
             .eq{{display:flex;align-items:center;text-indent:0}}\n\
             .eq>:first-child{{flex:1 1 0}}\n\
             .eq>:nth-child(2){{flex:0 1 auto;min-width:0}}\n\
             .eq>:last-child{{flex:1 0 0;text-align:right;white-space:nowrap;padding-left:0.5em}}\n\
             .tabs{{display:flex;align-items:baseline;text-indent:0}}\n\
             .tabs>.fill{{flex:1;min-width:1em}}\n\
             .tabs>.leader{{border-bottom:1px dotted;margin:0 0.3em}}\n\
             .tabs>.line{{border-bottom-style:solid}}\n\
             .tab{{display:inline-block;width:1.5em}}\n\
             .fnref{{line-height:0}}\n\
             .footnotes{{margin-top:2rem;font-size:0.9rem}}\n\
             .footnotes hr{{width:30%;margin:0 0 0.5rem;border:0;border-top:1px solid}}\n\
             .footnote{{margin-bottom:0.3rem}}\n\
             .footnote .back{{text-decoration:none;margin-right:0.3em}}\n\
             @media (max-width:{}) {{.cols{{column-count:1!important}} table{{display:block;max-width:100%;overflow-x:auto}}}}\n\
             @media screen {{h2.pb,h3.pb,h4.pb{{padding-top:1.5rem}}}}\n\
             @media print {{main{{max-width:none;padding:0}} .pb{{break-before:page}}}}\n",
            body_font, narrow_px,
        );
        if paged {
            // The contents beside the text where the screen is wide
            // enough for both.
            let wide = (f.text_width / self.base + 2.0 + 16.0) * TEXT_PX;
            let _ = write!(
                css,
                "nav.contents{{display:none;font-size:0.8rem;line-height:1.3;text-align:left;font-family:{}}}\n\
                 nav.contents ul{{list-style:none;margin:0;padding:0}}\n\
                 nav.contents ul ul{{padding-left:1em;margin:0.3rem 0 0.5rem}}\n\
                 nav.contents li{{margin:0.3rem 0}}\n\
                 nav.contents a,.pager a{{text-decoration:none}}\n\
                 nav.contents a[aria-current]{{font-weight:bold}}\n\
                 nav.contents span,.pager span{{font-size:inherit;font-weight:inherit;font-style:inherit}}\n\
                 .pager{{display:flex;justify-content:space-between;align-items:baseline;gap:1rem;margin-top:3rem;padding-top:0.6rem;border-top:1px solid #ccc;font-size:0.85rem;line-height:1.3;text-align:left;hyphens:manual}}\n\
                 .pager.top{{margin:0 0 2rem;padding:0 0 0.6rem;border-top:0;border-bottom:1px solid #ccc}}\n\
                 .pager>*{{flex:1 1 0}}\n\
                 .pager>.up{{flex:0 0 auto}}\n\
                 .pager>[rel=next]{{text-align:right}}\n\
                 .pager>[rel=prev]::before{{content:\"\\2190\\a0\"}}\n\
                 .pager>[rel=next]::after{{content:\"\\a0\\2192\"}}\n\
                 @media (min-width:{wide:.0}px) {{body.paged{{padding-left:16rem}} \
                 nav.contents{{display:block;position:fixed;top:0;left:0;bottom:0;width:13.5rem;overflow-y:auto;padding:2.5rem 1rem 2rem 1.5rem;border-right:1px solid #ddd;background:#f7f7f5}}}}\n\
                 .pager.top~h2.pb:first-of-type,.pager.top~h3.pb:first-of-type{{padding-top:0}}\n\
                 @media print {{nav.contents,.pager{{display:none}} body.paged{{padding:0}}}}\n",
                body_font,
            );
        }
        if self.used_math {
            css.push_str("math{text-indent:0;hyphens:manual;-webkit-hyphens:manual}\n");
        }
        let mut narrow = String::new();
        for (k, s) in f.para_styles.iter().enumerate() {
            if !self.used_para[k] {
                continue;
            }
            let mut props = String::new();
            // At most two lines or so: a larger space is between parts
            // TeX put apart (a float at the top of a page, the text below).
            if s.margin_top > 0.0 {
                let top = s.margin_top.min(2.4 * self.base);
                let _ = write!(props, "margin-top:{};", self.rem(top));
            }
            if s.margin_left != 0.0 {
                let _ = write!(props, "margin-left:{};", self.rem(s.margin_left));
            }
            if s.margin_right != 0.0 {
                let _ = write!(props, "margin-right:{};", self.rem(s.margin_right));
            }
            if s.indent != 0.0 {
                let _ = write!(props, "text-indent:{};", self.rem(s.indent));
            }
            let align = match s.align.as_str() {
                "center" => "center",
                "end" | "right" => "right",
                "start" | "left" => "left",
                _ => "justify",
            };
            let _ = write!(props, "text-align:{align};");
            if let Some(l) = s.line
                && !s.line_at_least
            {
                let _ = write!(props, "line-height:{};", self.rem(l));
            }
            // A drop cap: the first letter over its lines, the others
            // beside it (TeX's indent for them is the letter's room).
            if let Some((lines, _)) = s.drop {
                let line = s.line.unwrap_or(1.2 * self.base);
                props = props
                    .split(';')
                    .filter(|p| !p.starts_with("margin-left") && !p.starts_with("text-indent"))
                    .collect::<Vec<_>>()
                    .join(";");
                let _ = writeln!(
                    css,
                    ".p{k}::first-letter{{float:left;font-size:{};line-height:1;margin:0.05em 0.08em 0 0}}",
                    self.rem(lines as f64 * line * 0.95)
                );
            }
            let _ = writeln!(css, ".p{k}{{{props}}}");
            // On a narrow screen, text aligned left (justified, its lines
            // would have wide spaces), and headings whose number hangs
            // in the margin in it.
            let mut small = String::new();
            if align == "justify" {
                small.push_str("text-align:left;");
            }
            if s.drop.is_none() && s.margin_left + s.indent < 0.0 {
                let _ = write!(small, "text-indent:{};", self.rem(-s.margin_left));
            }
            if !small.is_empty() {
                let _ = writeln!(narrow, ".p{k}{{{small}}}");
            }
        }
        // Wide and short pictures alone in their paragraphs (boxes of
        // code) keep their size and scroll.
        let _ = writeln!(
            css,
            "@media (max-width:{narrow_px}) {{\n{narrow}.wide{{overflow-x:auto;overflow-y:hidden}}\n.wide>.pic{{max-width:none}}\n}}"
        );
        for (k, t) in f.text_styles.iter().enumerate() {
            if !self.used_text[k] {
                continue;
            }
            let mut props = String::new();
            if let Some(fam) = family(t)
                && t.family != body_family
            {
                let _ = write!(props, "font-family:{fam};");
            }
            if let Some(size) = t.size
                && (size - self.base).abs() > 0.01
            {
                let _ = write!(props, "font-size:{};", self.rem(size));
            }
            if let Some(c) = &t.color
                && c != "#000000"
            {
                let _ = write!(props, "color:{c};");
            }
            if t.bold {
                props.push_str("font-weight:bold;");
            }
            if t.italic {
                props.push_str("font-style:italic;");
            }
            if t.small_caps {
                props.push_str("font-variant:small-caps;");
            }
            if t.underline {
                props.push_str("text-decoration:underline;");
            }
            if let Some((w, c, space)) = &t.border {
                let _ = write!(
                    props,
                    "border:{} solid {c};padding:{};",
                    self.rem(w.max(0.75)),
                    self.rem(*space)
                );
            }
            if t.raise.abs() > 0.01 {
                let _ = write!(props, "vertical-align:{:.3}em;line-height:0;", t.raise);
            }
            if !props.is_empty() {
                let _ = writeln!(css, ".t{k}{{{props}}}");
            }
        }
        css.push_str(&self.list_css);
        css
    }
}

/// An SVG picture to put in the page: its size its box's, its ids its
/// own (prefixed with the picture's number).
fn inline_svg(data: &[u8], k: usize) -> String {
    let s = String::from_utf8_lossy(data);
    let Some(start) = s.find("<svg") else {
        return String::new();
    };
    let s = &s[start..];
    let end = s.find('>').unwrap_or(s.len());
    let mut root = s[..end].to_owned();
    for a in ["width", "height"] {
        let key = format!(" {a}=\"");
        if let Some(p) = root.find(&key) {
            let v0 = p + key.len();
            if let Some(len) = root[v0..].find('"') {
                root.replace_range(v0..v0 + len, "100%");
            }
        }
    }
    let rest = &s[end..];
    let p = format!("i{k}-");
    let rest = rest
        .replace(" id=\"", &format!(" id=\"{p}"))
        .replace("href=\"#", &format!("href=\"#{p}"))
        .replace("url(#", &format!("url(#{p}"));
    let mut out = root;
    out.push_str(&rest);
    out.trim_end().to_owned()
}

/// An SVG picture drawn as an image `px` pixels wide, on white: its
/// extension, media type and data. PNG, or JPEG where that is less than
/// a third of the PNG's size (photographs).
fn raster(svg: &[u8], px: f64) -> Option<(&'static str, &'static str, Vec<u8>)> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?;
    let size = tree.size();
    let scale = (px / f64::from(size.width())).clamp(0.01, 16.0) as f32;
    let w = ((size.width() * scale).ceil() as u32).clamp(1, 8192);
    let h = ((size.height() * scale).ceil() as u32).clamp(1, 8192);
    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    pixmap.fill(tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let png = pixmap.encode_png().ok()?;
    // Opaque (on white): the premultiplied colours are the colours.
    let rgb: Vec<u8> = pixmap
        .data()
        .chunks_exact(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let mut jpeg = Vec::new();
    let encoded = jpeg_encoder::Encoder::new(&mut jpeg, 85).encode(
        &rgb,
        w as u16,
        h as u16,
        jpeg_encoder::ColorType::Rgb,
    );
    if encoded.is_ok() && jpeg.len() * 3 < png.len() {
        Some(("jpg", "image/jpeg", jpeg))
    } else {
        Some(("png", "image/png", png))
    }
}

/// Text in HTML.
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' => {}
            c => out.push(c),
        }
    }
    out
}

/// Text in a CSS string.
fn css_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Data in base64.
pub fn base64(data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &str) -> Inline {
        Inline::Text(t.to_owned(), 0)
    }

    #[test]
    fn contents_lines_lose_their_page_numbers() {
        let link = Inline::Link("#section.2".to_owned(), vec![text("2 Installing")]);
        let line = [link.clone(), text(" ."), text(" ."), text(" 12")];
        assert_eq!(without_page_number(&line).map(|l| l.len()), Some(1));
        let line = [link.clone(), Inline::Tab, text("xiv")];
        assert_eq!(without_page_number(&line).map(|l| l.len()), Some(1));
        // Text after the link that is not a number stays.
        let line = [link, text(" and more")];
        assert!(without_page_number(&line).is_none());
    }

    #[test]
    fn sectioning_anchors() {
        assert_eq!(unit_level("part.1"), Some(Some(-1)));
        assert_eq!(unit_level("subsection.3.1"), Some(Some(2)));
        assert_eq!(unit_level("section*.23"), Some(Some(1)));
        assert_eq!(unit_level("appendix.A"), Some(None));
        assert_eq!(unit_level("figure.1"), None);
        assert_eq!(unit_level("page.4"), None);
    }

    #[test]
    fn links_between_pages() {
        let owner: HashMap<String, usize> = [("a".to_owned(), 0), ("b".to_owned(), 1)]
            .into_iter()
            .collect();
        let names = ["d.html".to_owned(), "d-1.html".to_owned()];
        let body = "<a href=\"#a\">x</a><a href=\"#b\">y</a><a href=\"#c\">z</a>";
        assert_eq!(
            link_pages(body, 0, &owner, &names),
            "<a href=\"#a\">x</a><a href=\"d-1.html#b\">y</a><a href=\"#c\">z</a>"
        );
    }

    #[test]
    fn links_to_pages_without_anchors() {
        let ids: HashSet<String> = ["page.3", "page.7", "fig"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let body = "<a href=\"#page.5\">5</a> <a href=\"#page.7\">7</a> \
                    <a href=\"#page.1\">1</a> <a href=\"#page.ii\">ii</a>";
        assert_eq!(
            page_links(body, &ids),
            "<a href=\"#page.3\">5</a> <a href=\"#page.7\">7</a> \
             <a href=\"#page.3\">1</a> <a href=\"#page.ii\">ii</a>"
        );
    }
}
