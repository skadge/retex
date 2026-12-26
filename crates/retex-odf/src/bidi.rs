//! Text that TeX sets from right to left, and glyphs that are not in the
//! order of their characters.
//!
//! LuaTeX writes the glyphs of right-to-left text in the order of the
//! text, each to the left of the one before. What reads the paragraphs
//! (`para`, `build`) measures lines from left to right. [`logical`] gives
//! the runs of a page the places they would have if the text ran from
//! left to right: right-to-left paragraphs are mirrored in the text
//! block, and right-to-left words in other paragraphs in the space they
//! take. The order of the content is not changed.
//!
//! Shaped text (`ActualText`: the syllables of Indic scripts, whose
//! glyphs are not in the order of the letters) becomes the text given for
//! it, and combining marks, which are set higher or lower than the
//! letters, are part of the run they follow.

use crate::collect::{CAPTURED, Item, Node, Run};
use crate::styles::Fonts;

/// A space between words, in ems (as `retex-svg` takes a kern for one).
const SPACE: f64 = 0.15;

/// Whether `c` is a letter written from right to left.
pub fn is_rtl(c: char) -> bool {
    let digit = matches!(c, '\u{660}'..='\u{669}' | '\u{6f0}'..='\u{6f9}');
    !digit
        && matches!(
            c,
            '\u{590}'..='\u{8ff}'
                | '\u{fb1d}'..='\u{fdff}'
                | '\u{fe70}'..='\u{fefc}'
                | '\u{10800}'..='\u{10fff}'
                | '\u{1e800}'..='\u{1efff}'
        )
}

/// Whether `text` reads from right to left: its first letter does.
pub fn reads_rtl(text: &str) -> bool {
    let letter = text.chars().find(|c| c.is_alphabetic());
    letter.is_some_and(is_rtl)
}

/// Whether `c` combines with the character before it (the blocks of the
/// scripts that fonts have marks for).
pub fn is_mark(c: char) -> bool {
    let n = c as u32;
    match n {
        0x300..=0x36f | 0x483..=0x489 | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x20d0..=0x20ff => true,
        0xfe20..=0xfe2f | 0xfb1e => true,
        0x591..=0x5bd | 0x5bf | 0x5c1 | 0x5c2 | 0x5c4 | 0x5c5 | 0x5c7 => true,
        0x610..=0x61a | 0x64b..=0x65f | 0x670 | 0x6d6..=0x6dc | 0x6df..=0x6e4 => true,
        0x6e7 | 0x6e8 | 0x6ea..=0x6ed | 0x711 | 0x730..=0x74a | 0x8d3..=0x8ff => true,
        // The Indic blocks have one layout.
        0x900..=0xdff => match n & 0x7f {
            0x3d | 0x50 => false,
            0..=3 | 0x3a..=0x4f | 0x51..=0x57 | 0x62 | 0x63 => {
                !c.is_alphabetic() || n & 0x7f >= 0x3e
            }
            _ => false,
        },
        0xe31 | 0xe34..=0xe3a | 0xe47..=0xe4e | 0xeb1 | 0xeb4..=0xebc | 0xec8..=0xece => true,
        0xf71..=0xf87 | 0x102b..=0x103e | 0x17b4..=0x17d3 => true,
        _ => false,
    }
}

/// The letters of a presentation form of Arabic or Hebrew, which some
/// fonts give as the text of their glyphs (`U+FEDF`, a lam at the start of
/// a word); none for other characters.
fn letters(c: char) -> Option<String> {
    // Arabic Presentation Forms-B from U+FE80, the letters in the order of
    // the block with the number of the forms of each.
    const FORMS: &[(&str, u32)] = &[
        ("\u{621}", 1),
        ("\u{622}", 2),
        ("\u{623}", 2),
        ("\u{624}", 2),
        ("\u{625}", 2),
        ("\u{626}", 4),
        ("\u{627}", 2),
        ("\u{628}", 4),
        ("\u{629}", 2),
        ("\u{62a}", 4),
        ("\u{62b}", 4),
        ("\u{62c}", 4),
        ("\u{62d}", 4),
        ("\u{62e}", 4),
        ("\u{62f}", 2),
        ("\u{630}", 2),
        ("\u{631}", 2),
        ("\u{632}", 2),
        ("\u{633}", 4),
        ("\u{634}", 4),
        ("\u{635}", 4),
        ("\u{636}", 4),
        ("\u{637}", 4),
        ("\u{638}", 4),
        ("\u{639}", 4),
        ("\u{63a}", 4),
        ("\u{641}", 4),
        ("\u{642}", 4),
        ("\u{643}", 4),
        ("\u{644}", 4),
        ("\u{645}", 4),
        ("\u{646}", 4),
        ("\u{647}", 4),
        ("\u{648}", 2),
        ("\u{649}", 2),
        ("\u{64a}", 4),
        ("\u{644}\u{622}", 2),
        ("\u{644}\u{623}", 2),
        ("\u{644}\u{625}", 2),
        ("\u{644}\u{627}", 2),
    ];
    // The Persian and Urdu letters of Arabic Presentation Forms-A.
    const PERSIAN: &[(u32, u32, char)] = &[
        (0xfb50, 0xfb51, '\u{671}'),
        (0xfb56, 0xfb59, '\u{67e}'),
        (0xfb66, 0xfb69, '\u{679}'),
        (0xfb7a, 0xfb7d, '\u{686}'),
        (0xfb88, 0xfb89, '\u{688}'),
        (0xfb8a, 0xfb8b, '\u{698}'),
        (0xfb8c, 0xfb8d, '\u{691}'),
        (0xfb8e, 0xfb91, '\u{6a9}'),
        (0xfb92, 0xfb95, '\u{6af}'),
        (0xfb9e, 0xfb9f, '\u{6ba}'),
        (0xfba6, 0xfba9, '\u{6c1}'),
        (0xfbaa, 0xfbad, '\u{6be}'),
        (0xfbae, 0xfbaf, '\u{6d2}'),
        (0xfbfc, 0xfbff, '\u{6cc}'),
    ];
    let n = c as u32;
    match n {
        0xfe80..=0xfefc => {
            let mut at = 0xfe80;
            for (text, count) in FORMS {
                at += count;
                if n < at {
                    return Some((*text).to_owned());
                }
            }
            None
        }
        0xfb50..=0xfbff => PERSIAN
            .iter()
            .find(|(a, b, _)| (*a..=*b).contains(&n))
            .map(|(_, _, c)| c.to_string()),
        // Hebrew letters with points.
        0xfb2a..=0xfb4e => {
            let (letter, points) = match n {
                0xfb2a => (0x5e9, "\u{5c1}"),
                0xfb2b => (0x5e9, "\u{5c2}"),
                0xfb2c => (0x5e9, "\u{5bc}\u{5c1}"),
                0xfb2d => (0x5e9, "\u{5bc}\u{5c2}"),
                0xfb2e => (0x5d0, "\u{5b7}"),
                0xfb2f => (0x5d0, "\u{5b8}"),
                0xfb30..=0xfb4a => (0x5d0 + n - 0xfb30, "\u{5bc}"),
                0xfb4b => (0x5d5, "\u{5b9}"),
                0xfb4c => (0x5d1, "\u{5bf}"),
                0xfb4d => (0x5db, "\u{5bf}"),
                _ => (0x5e4, "\u{5bf}"),
            };
            let mut s = char::from_u32(letter)?.to_string();
            s.push_str(points);
            Some(s)
        }
        _ => None,
    }
}

/// Puts the runs of page `root` in places from left to right, `block` its
/// text block (`[x, y, width, height]`).
pub fn logical(root: &mut Node, fonts: &mut Fonts, block: [f64; 4]) {
    shaped(root, false, fonts);
    // (Most documents end here.)
    if !root.runs().iter().any(|r| r.text.chars().any(is_rtl)) && !any_rtl(root) {
        return;
    }
    place(root, Some(block));
}

fn any_rtl(root: &Node) -> bool {
    let mut any = false;
    root.each_node(&mut |n| any |= from_right(n));
    any
}

/// Whether TeX sets paragraph `n` from right to left.
pub fn from_right(n: &Node) -> bool {
    n.mark.prop("Dir") == Some("R")
}

/// Whether characters at the places `x` follow each other to the left (a
/// list's `1.` in a right-to-left paragraph).
pub fn goes_left(x: &[f64]) -> bool {
    x.windows(2).any(|w| w[1] < w[0] - 0.01)
}

/// The runs of `node` with the text given for them, their marks and, for
/// those from right to left, their places; `right`: in a paragraph that
/// runs so.
fn shaped(node: &mut Node, right: bool, fonts: &mut Fonts) {
    let right = right || from_right(node);
    for item in std::mem::take(&mut node.items) {
        match item {
            Item::Run(mut r) => {
                narrow_spaces(&mut r, fonts);
                right_to_left(&mut r, right, fonts);
                push(node, r);
            }
            Item::Node(mut n) => {
                shaped(&mut n, right, fonts);
                match given(&n) {
                    Some(r) => push(node, r),
                    None => node.items.push(Item::Node(n)),
                }
            }
            i => node.items.push(i),
        }
    }
}

/// Adds run `r` to `node`; the marks at its start, where TeX sets them
/// apart, to the run before.
fn push(node: &mut Node, r: Run) {
    if r.taken
        && r.x1 - r.x0 < 0.05 * r.size
        && r.text.chars().next().is_some_and(is_mark)
        && let Some(Item::Run(last)) = node.items.last_mut()
        && last.taken
        && last.font == r.font
        && last.color == r.color
        && (last.y - r.y).abs() < 0.6 * r.size
        && !last.eol
    {
        for (c, code) in r.text.chars().zip(&r.codes) {
            last.text.push(c);
            last.char_x.push(last.x1);
            last.codes.push(*code);
            if !last.page_x.is_empty() {
                last.page_x.push(r.x0);
            }
        }
        last.eol = r.eol;
        last.hyphen = r.hyphen;
        last.join = r.join;
        return;
    }
    node.items.push(Item::Run(r));
}

/// The run of a sequence with `ActualText`, if it is only text.
fn given(n: &Node) -> Option<Run> {
    let text = n.mark.prop("ActualText")?;
    if !n.role.is_empty() || text.trim().is_empty() {
        return None;
    }
    let runs: Option<Vec<&Run>> = n
        .items
        .iter()
        .map(|i| match i {
            Item::Run(r) if r.taken => Some(r),
            _ => None,
        })
        .collect();
    let runs = runs?;
    let (first, last) = (runs.first()?, runs.last()?);
    // (The baseline is that of the widest glyph, not of a mark.)
    let main = runs
        .iter()
        .max_by(|a, b| (a.x1 - a.x0).total_cmp(&(b.x1 - b.x0)))?;
    let x0 = runs.iter().map(|r| r.x0).fold(first.x0, f64::min);
    let x1 = runs.iter().map(|r| r.x1).fold(first.x1, f64::max);
    let count = text.chars().count();
    let at = |i: usize| x0 + (x1 - x0) * i as f64 / count as f64;
    Some(Run {
        text: text.to_owned(),
        char_x: (0..count).map(at).collect(),
        // Glyphs that stand for several characters: none has a glyph of
        // its own.
        codes: vec![u32::MAX; count],
        page_x: if main.page_x.is_empty() {
            Vec::new()
        } else {
            vec![(x0 + x1) / 2.0; count]
        },
        x0,
        x1,
        eol: last.eol,
        hyphen: last.hyphen,
        join: last.join,
        ..(*main).clone()
    })
}

/// Puts spaces in run `r` where TeX shrank them to less than what
/// `retex-svg` takes for one: glyphs nearly as far apart as the words of
/// the run are. (Letters that are spaced out are less so than words.)
fn narrow_spaces(r: &mut Run, fonts: &mut Fonts) {
    let chars: Vec<char> = r.text.chars().collect();
    let n = chars.len();
    if !r.taken
        || !chars.contains(&' ')
        || r.char_x.len() != n
        || r.codes.len() != n
        || !r.page_x.is_empty()
        || chars.iter().any(|c| is_rtl(*c) || is_mark(*c))
    {
        return;
    }
    let face = fonts.get(&r.font);
    // The space after the glyph that ends before character `i`.
    let gap = |i: usize| {
        let before = (0..i).rev().find(|&k| r.codes[k] != u32::MAX)?;
        // (A ligature's characters share its glyph.)
        let first = (0..=before)
            .rev()
            .take_while(|&k| r.codes[k] == r.codes[before] && chars[k] != ' ')
            .take(if chars[before].is_alphabetic() { 1 } else { 0 })
            .last()?;
        let width = face.advance(r.codes[before])? * r.size;
        Some((r.char_x[i] - r.char_x[first] - width) / r.size)
    };
    let mut spaces: Vec<f64> = (1..n)
        .filter(|&i| r.codes[i - 1] == u32::MAX && r.codes[i] != u32::MAX)
        .filter_map(gap)
        .collect();
    spaces.sort_by(f64::total_cmp);
    let Some(&usual) = spaces.get(spaces.len() / 2) else {
        return;
    };
    let least = (0.7 * usual).max(0.1);
    if least >= SPACE {
        return;
    }
    // The advances are those of the glyphs if most letters touch: the codes
    // of a font with an encoding of its own are not its glyphs.
    let (mut close, mut pairs) = (0, 0);
    for i in (1..n).filter(|&i| chars[i - 1..=i].iter().all(|c| c.is_alphabetic())) {
        pairs += 1;
        close += usize::from(gap(i).is_none_or(|g| g.abs() < 0.06));
    }
    if close * 10 < pairs * 9 {
        return;
    }
    let apart: Vec<usize> = (1..n)
        .filter(|&i| {
            chars[i].is_alphanumeric()
                && chars[i - 1].is_alphanumeric()
                && r.codes[i] != u32::MAX
                && r.codes[i - 1] != u32::MAX
                && gap(i).is_some_and(|g| g > least)
        })
        .collect();
    for i in apart.into_iter().rev() {
        let at = r.text.char_indices().nth(i).map_or(r.text.len(), |c| c.0);
        r.text.insert(at, ' ');
        r.char_x.insert(i, r.char_x[i]);
        r.codes.insert(i, u32::MAX);
    }
}

/// A glyph of a run: the characters it shows, its left and right edges.
struct Glyph {
    chars: std::ops::Range<usize>,
    x0: f64,
    x1: f64,
}

/// Puts the characters of run `r`, if from right to left, from left to
/// right in the space it takes, with spaces where its words are apart (the
/// moves to the left hide them); `right`: it is in a paragraph that runs so.
fn right_to_left(r: &mut Run, right: bool, fonts: &mut Fonts) {
    if !r.taken || !(r.text.chars().any(is_rtl) || right && goes_left(&r.char_x)) {
        return;
    }
    let chars: Vec<char> = r.text.chars().collect();
    let n = chars.len();
    if r.char_x.len() != n || r.codes.len() != n {
        return;
    }
    let face = fonts.get(&r.font);
    // The characters of a ligature have one code, and places in its width.
    let mut glyphs: Vec<Glyph> = Vec::new();
    for (i, &x) in r.char_x.iter().enumerate() {
        if let Some(g) = glyphs.last_mut()
            && r.codes[g.chars.start] == r.codes[i]
            && r.codes[i] != u32::MAX
            && x > g.x0
            && x < g.x1 - 0.01
        {
            g.chars.end = i + 1;
            continue;
        }
        let width = if r.codes[i] == u32::MAX || is_mark(chars[i]) {
            0.0
        } else {
            // (Without the font file: up to the glyph before.)
            face.advance(r.codes[i]).map_or_else(
                || {
                    let before = glyphs.last().map_or(r.size * 0.5, |g| g.x0 - x);
                    before.clamp(0.0, r.size)
                },
                |w| w * r.size,
            )
        };
        glyphs.push(Glyph {
            chars: i..i + 1,
            x0: x,
            x1: x + width,
        });
    }
    // Parts from left to right (numbers, words of other scripts): glyphs
    // that follow each other to the right. The others are alone; marks go
    // with what they are after.
    let em = r.size;
    let mut parts: Vec<(Vec<usize>, f64, f64)> = Vec::new();
    let mut last = f64::NEG_INFINITY;
    for (k, g) in glyphs.iter().enumerate() {
        let mark = is_mark(chars[g.chars.start]) || r.codes[g.chars.start] == u32::MAX;
        if let Some(p) = parts.last_mut()
            && (mark || g.x0 > last - 0.3 * em && !is_rtl(chars[g.chars.start]))
        {
            p.0.push(k);
            if !mark {
                p.2 = p.2.max(g.x1);
                last = g.x1;
            }
            continue;
        }
        parts.push((vec![k], g.x0, g.x1));
        last = g.x1;
    }
    let lo = parts.iter().map(|p| p.1).fold(f64::MAX, f64::min);
    let hi = parts.iter().map(|p| p.2).fold(f64::MIN, f64::max);
    let mut text = String::new();
    let (mut char_x, mut codes, mut page_x) = (Vec::new(), Vec::new(), Vec::new());
    let mut before: Option<f64> = None;
    for (members, x0, x1) in &parts {
        let start = lo + hi - x1;
        if before.is_some_and(|b| b - x1 > SPACE * em) && !text.ends_with(' ') {
            text.push(' ');
            char_x.push(lo + hi - before.unwrap_or(*x1));
            codes.push(u32::MAX);
            page_x.push(*x1);
        }
        before = Some(*x0);
        for &k in members {
            let g = &glyphs[k];
            let count = g.chars.len() as f64;
            for (j, i) in g.chars.clone().enumerate() {
                let at = (g.x1 - g.x0) * j as f64 / count;
                let x = (start + g.x0 - x0 + at).clamp(lo, hi);
                let mut add = |c: char| {
                    text.push(c);
                    char_x.push(x);
                    codes.push(r.codes[i]);
                    page_x.push((g.x0 + g.x1) / 2.0);
                };
                match letters(chars[i]) {
                    Some(s) => s.chars().for_each(&mut add),
                    None => add(chars[i]),
                }
            }
        }
    }
    r.text = text;
    r.char_x = char_x;
    r.codes = codes;
    r.page_x = page_x;
    r.x0 = lo;
    r.x1 = hi;
    r.rtl = true;
}

/// What takes a place in a line: a run, or a sequence or an image, which
/// is moved as a whole.
#[derive(Clone, Copy)]
struct Leaf {
    x0: f64,
    x1: f64,
    y: f64,
    em: f64,
    rtl: bool,
}

/// The items of a line that are lines of their own.
fn apart(n: &Node) -> bool {
    matches!(n.role.as_str(), "p" | "fn" | "float" | "table" | "box")
}

/// Mirrors the paragraphs of `node` that are set from right to left, in
/// `block` (their own width without one, in a table or a box), and the
/// right-to-left words of others.
fn place(node: &mut Node, block: Option<[f64; 4]>) {
    let right = node.role == "p" && from_right(node);
    let mut leaves = Vec::new();
    for i in &node.items {
        collect(i, &mut leaves);
    }
    // The parts from left to right: what follows each other to the right.
    let mut parts: Vec<(std::ops::Range<usize>, Leaf)> = Vec::new();
    for (k, l) in leaves.iter().enumerate() {
        if let Some((range, p)) = parts.last_mut()
            // (In a right-to-left paragraph, words of another script with
            // right-to-left ones among them.)
            && (right || !l.rtl && !p.rtl)
            && (l.y - p.y).abs() < 0.6 * l.em.max(p.em)
            && l.x0 > p.x1 - 0.3 * l.em
        {
            range.end = k + 1;
            p.x1 = p.x1.max(l.x1);
            p.em = p.em.max(l.em);
            continue;
        }
        parts.push((k..k + 1, *l));
    }
    let mut moves = vec![0.0; leaves.len()];
    let mirror = |parts: &[(std::ops::Range<usize>, Leaf)], sum: f64, moves: &mut [f64]| {
        for (range, p) in parts {
            moves[range.clone()].fill(sum - p.x0 - p.x1);
        }
    };
    if right {
        let width = node.num("W").unwrap_or(0.0);
        let sum = match block {
            Some(b) => 2.0 * b[0] + b[2],
            None => 2.0 * node.start.0 - width,
        };
        mirror(&parts, sum, &mut moves);
        node.start.0 = sum - node.start.0;
        node.end.0 = sum - node.end.0;
    } else {
        // Each group of parts that goes to the left and has right-to-left
        // text, in its space.
        let mut k = 0;
        while k < parts.len() {
            let mut end = k + 1;
            while end < parts.len()
                && (parts[end].1.y - parts[k].1.y).abs() < 0.6 * parts[k].1.em
                && parts[end].1.x1 < parts[end - 1].1.x0 + 0.3 * parts[k].1.em
            {
                end += 1;
            }
            let group = &parts[k..end];
            if group.len() > 1 && group.iter().any(|p| p.1.rtl) {
                let lo = group.iter().map(|p| p.1.x0).fold(f64::MAX, f64::min);
                let hi = group.iter().map(|p| p.1.x1).fold(f64::MIN, f64::max);
                mirror(group, lo + hi, &mut moves);
            }
            k = end;
        }
    }
    let mut moves = moves.into_iter();
    for i in &mut node.items {
        apply(i, &mut moves, right);
    }
    each_apart(node, &mut |n| {
        let inside = matches!(n.role.as_str(), "table" | "box") || node_in_line(right, n);
        place(n, block.filter(|_| !inside));
    });
}

/// Whether `n` is a paragraph (a box of text) in a line.
fn node_in_line(paragraph: bool, n: &Node) -> bool {
    paragraph && n.role == "p"
}

/// Calls `f` on the sequences in `node` that are lines of their own.
fn each_apart(node: &mut Node, f: &mut dyn FnMut(&mut Node)) {
    for i in &mut node.items {
        if let Item::Node(n) = i {
            if apart(n) {
                f(n);
            } else {
                each_apart(n, f);
            }
        }
    }
}

fn collect(item: &Item, out: &mut Vec<Leaf>) {
    match item {
        Item::Run(r) => out.push(Leaf {
            x0: r.x0,
            x1: r.x1,
            y: r.y,
            em: r.size,
            rtl: r.rtl,
        }),
        Item::Image(p) => out.push(Leaf {
            x0: p.x,
            x1: p.x + p.width,
            y: p.y + p.height,
            em: 10.0,
            rtl: false,
        }),
        Item::Node(n) if apart(n) => {}
        Item::Node(n) if CAPTURED.contains(&n.role.as_str()) => {
            let runs = n.runs();
            let ends = [n.start.0, n.end.0];
            let x = |f: fn(&Run) -> f64| runs.iter().map(move |r| f(r));
            out.push(Leaf {
                x0: x(|r| r.x0).chain(ends).fold(f64::MAX, f64::min),
                x1: x(|r| r.x1).chain(ends).fold(f64::MIN, f64::max),
                y: n.start.1,
                em: runs.first().map_or(10.0, |r| r.size),
                rtl: runs.iter().any(|r| r.rtl),
            });
        }
        Item::Node(n) => n.items.iter().for_each(|i| collect(i, out)),
    }
}

/// Moves the leaves of `item` by the next of `moves`; `right`: in a
/// right-to-left paragraph, whose text without letters is so too.
fn apply(item: &mut Item, moves: &mut dyn Iterator<Item = f64>, right: bool) {
    match item {
        Item::Run(r) => {
            let by = moves.next().unwrap_or(0.0);
            shift(r, by);
            r.rtl |= right && !r.text.chars().any(char::is_alphabetic);
        }
        Item::Image(p) => p.x += moves.next().unwrap_or(0.0),
        Item::Node(n) if apart(n) => {}
        Item::Node(n) if CAPTURED.contains(&n.role.as_str()) => {
            let by = moves.next().unwrap_or(0.0);
            move_all(n, by);
        }
        Item::Node(n) => n.items.iter_mut().for_each(|i| apply(i, moves, right)),
    }
}

/// Moves run `r` by `by`; the boxes of links are where it was.
fn shift(r: &mut Run, by: f64) {
    if by.abs() < 1e-9 {
        return;
    }
    if r.page_x.is_empty() {
        let next = r.char_x.iter().skip(1).copied().chain([r.x1]);
        r.page_x = r
            .char_x
            .iter()
            .zip(next)
            .map(|(a, b)| (a + b) / 2.0)
            .collect();
    }
    r.char_x.iter_mut().for_each(|x| *x += by);
    r.x0 += by;
    r.x1 += by;
}

fn move_all(n: &mut Node, by: f64) {
    n.start.0 += by;
    n.end.0 += by;
    for i in &mut n.items {
        match i {
            Item::Run(r) => shift(r, by),
            Item::Image(p) => p.x += by,
            Item::Node(n) => move_all(n, by),
        }
    }
}
