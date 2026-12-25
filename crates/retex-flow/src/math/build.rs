//! The tree of a transcribed math list.

use super::encodings::{HOOK_LEFT, HOOK_RIGHT, MAPS, NOT, unicode};
use super::transcript::{Glyph, Raw};
use super::{Atom, Class, Node, Side, Variant};

/// LuaTeX's subtypes of noads.
mod noad {
    pub const ORD: u8 = 0;
    pub const OP: u8 = 1;
    pub const OP_LIMITS: u8 = 2;
    pub const OP_NO_LIMITS: u8 = 3;
    pub const BIN: u8 = 4;
    pub const REL: u8 = 5;
    pub const OPEN: u8 = 6;
    pub const CLOSE: u8 = 7;
    pub const PUNCT: u8 = 8;
    pub const INNER: u8 = 9;
    pub const UNDER: u8 = 10;
    pub const OVER: u8 = 11;
    pub const VCENTER: u8 = 12;
}

/// The formula of `list`; `None` if a part of it is not understood, if it
/// holds no symbol, or if all of it is a script without a base (`m$^2$`,
/// a footnote's mark), which says nothing as a formula.
pub fn formula(list: &[Raw]) -> Option<Node> {
    let root = row(list)?;
    if !holds_atom(&root) {
        return None;
    }
    if let Node::Script { base, .. } = &root
        && base.is_empty()
    {
        return None;
    }
    Some(root)
}

fn holds_atom(n: &Node) -> bool {
    match n {
        Node::Atom(_) => true,
        Node::Row(l) => l.iter().any(holds_atom),
        Node::Script { base, sub, sup, .. } => {
            holds_atom(base) || [sub, sup].into_iter().flatten().any(|n| holds_atom(n))
        }
        Node::Fraction { num, denom, .. } => holds_atom(num) || holds_atom(denom),
        Node::Root { radicand, .. } => holds_atom(radicand),
        Node::Accent { base, .. } => holds_atom(base),
        Node::Fence { content, .. } => holds_atom(content),
        Node::Table { rows, .. } => rows.iter().flatten().any(holds_atom),
        Node::Text(_) | Node::Space(_) => false,
    }
}

fn atom(class: Class, text: impl Into<String>, variant: Variant) -> Node {
    Node::Atom(Atom {
        class,
        text: text.into(),
        variant,
    })
}

/// The node of `list`: its only part, or a row. Empty groups (`{}`)
/// are left out.
fn row(list: &[Raw]) -> Option<Node> {
    let mut parts = parts(list)?;
    Some(if parts.len() == 1 {
        parts.remove(0)
    } else {
        Node::Row(parts)
    })
}

fn boxed(list: &[Raw]) -> Option<Box<Node>> {
    row(list).map(Box::new)
}

/// A script, if there is one.
fn script(list: &[Raw]) -> Option<Option<Box<Node>>> {
    if list.is_empty() {
        return Some(None);
    }
    let n = boxed(list)?;
    Some((!n.is_empty()).then_some(n))
}

/// The parts of a list, letters of names and digits of numbers joined.
fn parts(list: &[Raw]) -> Option<Vec<Node>> {
    // `\left … \right`: the whole of a list.
    if let [
        Raw::Fence {
            kind: 1,
            delimiter: open,
        },
        inner @ ..,
        Raw::Fence {
            kind: 3,
            delimiter: close,
        },
    ] = list
    {
        return Some(vec![Node::Fence {
            open: delimiter(open)?,
            close: delimiter(close)?,
            content: boxed(inner)?,
        }]);
    }
    if let Some(root) = plain_root(list) {
        return Some(vec![root]);
    }
    if let Some(dots) = raised_dots(list).or_else(|| dots(list)) {
        return Some(vec![atom(Class::Symbol, dots, Variant::Upright)]);
    }
    let mut out = Vec::new();
    for r in list {
        match r {
            // (A character in a field: the nucleus' alone.)
            Raw::Char(g) => out.push(symbol(noad::ORD, g)?),
            Raw::Noad { kind, fields } => out.push(noad(*kind, fields)?),
            Raw::Fraction { rule, fields } => {
                let [num, denom, left, right] = fields;
                let f = Node::Fraction {
                    num: boxed(num)?,
                    denom: boxed(denom)?,
                    rule: *rule,
                };
                let (open, close) = (delimiter(left)?, delimiter(right)?);
                out.push(if open.is_empty() && close.is_empty() {
                    f
                } else {
                    Node::Fence {
                        open,
                        close,
                        content: Box::new(f),
                    }
                });
            }
            Raw::Radical { kind, fields } => {
                let [nucleus, sub, sup, _, degree] = fields;
                // The others are delimiters above and below.
                if !matches!(kind, 0..=2) {
                    return None;
                }
                let root = Node::Root {
                    radicand: boxed(nucleus)?,
                    degree: script(degree)?,
                };
                out.push(scripts(root, sub, sup, false)?);
            }
            Raw::Accent(fields) => out.push(accent(fields)?),
            Raw::Fence { kind: 2, delimiter } => {
                out.push(atom(
                    Class::Symbol,
                    self::delimiter(delimiter)?,
                    Variant::Upright,
                ));
            }
            Raw::Fence { .. } | Raw::Unknown | Raw::Blank => return None,
            Raw::Space(w) => out.push(Node::Space(*w as f64 / 1000.0)),
            Raw::Box(l) => out.push(text_box(l)?),
            Raw::Formula(_, l) => out.push(row(l)?),
            Raw::Table(rows) => out.push(table(rows)?),
            Raw::Overlay(rows) => out.push(overlay(rows)?),
            Raw::Row(_) | Raw::Cell(..) => return None,
            Raw::Raised(_) => {}
        }
    }
    out.retain(|n| !matches!(n, Node::Row(l) if l.is_empty()));
    Some(joined(enclosed(compose(out)?)))
}

/// `\ddots`: three periods in boxes, each raised less (or more) than the
/// one before.
fn raised_dots(list: &[Raw]) -> Option<char> {
    let mut heights = Vec::new();
    for r in list {
        match r {
            Raw::Space(_) => {}
            Raw::Noad { fields, .. } => match fields {
                [n, sub, sup] if sub.is_empty() && sup.is_empty() => match n.as_slice() {
                    [Raw::Box(l), Raw::Raised(h)] if matches!(l.as_slice(), [Raw::Char(g)] if unicode(g)?.0 == '.') =>
                    {
                        heights.push(*h);
                    }
                    _ => return None,
                },
                _ => return None,
            },
            _ => return None,
        }
    }
    match heights.as_slice() {
        [a, b, c] if a > b && b > c => Some('⋱'),
        [a, b, c] if a < b && b < c => Some('⋰'),
        _ => None,
    }
}

/// `\ldots` and `\cdots`: three periods or centred dots as punctuation.
fn dots(list: &[Raw]) -> Option<char> {
    let mut found = Vec::new();
    for r in list {
        match r {
            Raw::Noad {
                kind: noad::PUNCT,
                fields: [n, sub, sup],
            } if sub.is_empty() && sup.is_empty() => match n.as_slice() {
                [Raw::Char(g)] => found.push(unicode(g)?.0),
                _ => return None,
            },
            _ => return None,
        }
    }
    match found.as_slice() {
        ['.', '.', '.'] => Some('…'),
        ['⋅', '⋅', '⋅'] => Some('⋯'),
        _ => None,
    }
}

/// An alignment. The side of a column is that of its first cell with
/// content.
fn table(rows: &[Raw]) -> Option<Node> {
    let mut out: Vec<Vec<Node>> = Vec::new();
    let mut columns: Vec<Option<Side>> = Vec::new();
    let mut formulas = 0;
    let mut displayed = 0;
    for r in rows {
        let Raw::Row(cells) = r else {
            return None;
        };
        let mut line = Vec::new();
        for (k, c) in cells.iter().enumerate() {
            let Raw::Cell(side, l) = c else {
                return None;
            };
            for r in l {
                if let Raw::Formula(display, _) = r {
                    formulas += 1;
                    displayed += usize::from(*display);
                }
            }
            let n = trimmed(l)?;
            if columns.len() == k {
                columns.push(None);
            }
            if !n.is_empty() {
                columns[k].get_or_insert(*side);
            }
            line.push(n);
        }
        out.push(line);
    }
    // (amsmath's rows end with an empty line: `\\\\` before the end.)
    while out.last().is_some_and(|r| r.iter().all(Node::is_empty)) {
        out.pop();
    }
    let used = out
        .iter()
        .filter_map(|r| r.iter().rposition(|n| !n.is_empty()))
        .max()?;
    columns.truncate(used + 1);
    for r in &mut out {
        r.resize(used + 1, Node::Row(Vec::new()));
    }
    Some(Node::Table {
        columns: columns
            .into_iter()
            .map(|s| s.unwrap_or(Side::Center))
            .collect(),
        rows: out,
        display: formulas > 0 && displayed == formulas,
    })
}

/// Two symbols on each other, if they are together a symbol of Unicode:
/// LaTeX's `\notin` and `\cong`.
fn overlay(rows: &[Raw]) -> Option<Node> {
    let Node::Table { rows, .. } = table(rows)? else {
        return None;
    };
    let mut symbols = Vec::new();
    for r in &rows {
        match r.as_slice() {
            [Node::Atom(a)] => symbols.push(a.text.as_str()),
            _ => return None,
        }
    }
    let c = match symbols.as_slice() {
        ["/", c] => negated(c.chars().next()?)?,
        ["∼", "="] => '≅',
        _ => return None,
    };
    Some(atom(Class::Relation, c, Variant::Upright))
}

/// The content of a cell without the spaces at its ends.
fn trimmed(l: &[Raw]) -> Option<Node> {
    let shown = |r: &Raw| !matches!(r, Raw::Blank);
    let first = l.iter().position(shown).unwrap_or(l.len());
    let last = l.iter().rposition(shown).map_or(first, |k| k + 1);
    let mut n = text_box(&l[first..last])?;
    if let Node::Row(parts) = &mut n {
        while parts.last().is_some_and(Node::is_empty) {
            parts.pop();
        }
        let empty = parts.iter().take_while(|n| n.is_empty()).count();
        parts.drain(..empty);
        if parts.len() == 1 {
            return parts.pop();
        }
    }
    Some(n)
}

/// amsmath's binomials: a fraction without a rule between two
/// delimiters, and spaces that bring them nearer.
fn enclosed(mut l: Vec<Node>) -> Vec<Node> {
    if let [
        Node::Atom(open),
        Node::Space(_),
        Node::Fraction { rule: false, .. },
        Node::Space(_),
        Node::Atom(close),
    ] = l.as_slice()
        && open.class == Class::Opening
        && close.class == Class::Closing
    {
        let (open, close) = (open.text.clone(), close.text.clone());
        return vec![Node::Fence {
            open,
            close,
            content: Box::new(l.swap_remove(2)),
        }];
    }
    l
}

/// The class of the delimiter `d` where TeX does not say it (`\big(`).
fn delimiter_class(d: &str) -> Class {
    if d.contains(['(', '[', '{', '⟨', '⌊', '⌈']) {
        Class::Opening
    } else if d.contains([')', ']', '}', '⟩', '⌋', '⌉']) {
        Class::Closing
    } else {
        Class::Symbol
    }
}

/// Plain TeX's `\root … \of`, which LaTeX's `\sqrt[…]` uses: the degree
/// raised in a box, moved into the root sign after it by -10mu.
fn plain_root(list: &[Raw]) -> Option<Node> {
    let inner = |r: &Raw| -> Option<Node> {
        match r {
            Raw::Noad {
                kind: noad::ORD,
                fields: [n, sub, sup],
            } if sub.is_empty() && sup.is_empty() => match n.as_slice() {
                [Raw::Box(l)] => text_box(l),
                _ => None,
            },
            Raw::Box(l) => text_box(l),
            _ => None,
        }
    };
    let items: Vec<&Raw> = list
        .iter()
        .filter(|r| !matches!(r, Raw::Space(0)))
        .collect();
    let (degree, back, root) = match items.as_slice() {
        [Raw::Space(_), d, Raw::Space(b), r] | [d, Raw::Space(b), r] => (d, b, r),
        _ => return None,
    };
    if *back > -400 {
        return None;
    }
    let Node::Root {
        radicand,
        degree: None,
    } = inner(root)?
    else {
        return None;
    };
    Some(Node::Root {
        radicand,
        degree: Some(Box::new(inner(degree)?)),
    })
}

fn noad(kind: u8, [nucleus, sub, sup]: &[Vec<Raw>; 3]) -> Option<Node> {
    let base = match (nucleus.as_slice(), kind) {
        (l, noad::OVER | noad::UNDER) => Node::Accent {
            base: boxed(l)?,
            mark: if kind == noad::OVER { '¯' } else { '_' },
            below: kind == noad::UNDER,
        },
        ([Raw::Char(g)], _) => symbol(kind, g)?,
        (l, _) => classed(kind, row(l)?),
    };
    scripts(base, sub, sup, matches!(kind, noad::OP_LIMITS))
}

fn scripts(base: Node, sub: &[Raw], sup: &[Raw], limits: bool) -> Option<Node> {
    let (sub, sup) = (script(sub)?, script(sup)?);
    Some(if sub.is_none() && sup.is_none() {
        base
    } else {
        Node::Script {
            base: Box::new(base),
            sub,
            sup,
            limits,
        }
    })
}

/// The class of an atom of a noad of subtype `kind`.
fn class_of(kind: u8, c: char) -> Class {
    match kind {
        noad::OP | noad::OP_LIMITS | noad::OP_NO_LIMITS => Class::Operator,
        noad::BIN => Class::Binary,
        noad::REL => Class::Relation,
        noad::OPEN => Class::Opening,
        noad::CLOSE => Class::Closing,
        noad::PUNCT => Class::Punctuation,
        _ if c.is_ascii_digit() => Class::Number,
        _ if c.is_alphabetic() || "∞∅∂∇ℏ℧∀∃∄⊤⊥♭♮♯♠♡♢♣".contains(c) => {
            Class::Identifier
        }
        _ => Class::Symbol,
    }
}

fn symbol(kind: u8, g: &Glyph) -> Option<Node> {
    let (c, variant) = unicode(g)?;
    Some(atom(class_of(kind, c), c, variant))
}

/// Node `n`, the content of a noad of subtype `kind`: the class is that
/// of the noad where it is one symbol (`\mathbin{…}`) or a function's
/// name (`\mathop{…}`).
fn classed(kind: u8, n: Node) -> Node {
    let plain = matches!(kind, noad::ORD | noad::INNER | noad::VCENTER);
    match n {
        // `\big(`: a delimiter without content in a box.
        Node::Fence {
            open,
            close,
            content,
        } if content.is_empty() && (open.is_empty() || close.is_empty()) => {
            let text = open + &close;
            let class = if plain {
                delimiter_class(&text)
            } else {
                class_of(kind, ' ')
            };
            atom(class, text, Variant::Upright)
        }
        n if plain => n,
        Node::Atom(a) => {
            let class = class_of(kind, ' ');
            Node::Atom(Atom { class, ..a })
        }
        // An operator's name with spaces or a kern around it.
        Node::Row(mut l) => {
            let spaces = |n: &Node| matches!(n, Node::Space(_));
            if l.iter().filter(|n| !spaces(n)).count() == 1 {
                l.retain(|n| !spaces(n));
                return classed(kind, l.remove(0));
            }
            // `lim sup`: one name.
            let words = matches!(kind, noad::OP | noad::OP_LIMITS | noad::OP_NO_LIMITS)
                && l.iter().all(|n| match n {
                    Node::Atom(a) => a.class == Class::Identifier && a.variant == Variant::Upright,
                    n => spaces(n),
                });
            if words && !l.is_empty() {
                let text: Vec<&str> = l
                    .iter()
                    .filter_map(|n| match n {
                        Node::Atom(a) => Some(a.text.as_str()),
                        _ => None,
                    })
                    .collect();
                return atom(Class::Operator, text.join(" "), Variant::Upright);
            }
            Node::Row(l)
        }
        n => n,
    }
}

/// A delimiter: nothing for TeX's null delimiter.
fn delimiter(l: &[Raw]) -> Option<String> {
    match l {
        [] => Some(String::new()),
        [Raw::Char(g)] => unicode(g).map(|c| c.0.to_string()),
        _ => None,
    }
}

fn accent([nucleus, sub, sup, top, bottom, overlay]: &[Vec<Raw>; 6]) -> Option<Node> {
    if !overlay.is_empty() {
        return None;
    }
    let mut n = row(nucleus)?;
    for (l, below) in [(top, false), (bottom, true)] {
        let mark = match l.as_slice() {
            [] => continue,
            [Raw::Char(g)] => spacing(unicode(g)?.0)?,
            _ => return None,
        };
        // amsmath's accents on accents: they are on a space, and what they
        // belong to follows them.
        if n.is_empty() {
            return None;
        }
        n = Node::Accent {
            base: Box::new(n),
            mark,
            below,
        };
    }
    scripts(n, sub, sup, false)
}

/// The accent `c` as a character that takes space.
fn spacing(c: char) -> Option<char> {
    Some(match c {
        '\u{300}' => '`',
        '\u{301}' => '´',
        '\u{302}' | '^' => '^',
        '\u{303}' | '~' => '~',
        '\u{304}' | '\u{305}' | '¯' => '¯',
        '\u{306}' => '˘',
        '\u{307}' => '˙',
        '\u{308}' => '¨',
        '\u{30a}' => '˚',
        '\u{30b}' => '˝',
        '\u{30c}' => 'ˇ',
        '\u{20d7}' => '→',
        '\u{20d6}' => '←',
        '\u{20e1}' => '↔',
        '\u{332}' => '_',
        '\u{20db}' => '⃛',
        _ if (c as u32) < 0x300 => c,
        _ => return None,
    })
}

/// A box in a formula: its text, and the formulas in it.
fn text_box(l: &[Raw]) -> Option<Node> {
    let mut out: Vec<Node> = Vec::new();
    let mut text = String::new();
    let flush = |text: &mut String, out: &mut Vec<Node>| {
        if !text.is_empty() {
            out.push(Node::Text(std::mem::take(text)));
        }
    };
    for r in l {
        match r {
            Raw::Char(g) => {
                let (c, _) = unicode(g)?;
                text.push(c);
            }
            Raw::Blank => {
                if !text.ends_with(' ') {
                    text.push(' ');
                }
            }
            // A box in the box: its text goes on.
            Raw::Box(inner) => match text_box(inner)? {
                Node::Text(t) => text.push_str(&t),
                n if n.is_empty() => {}
                n => {
                    flush(&mut text, &mut out);
                    out.push(n);
                }
            },
            Raw::Table(_) | Raw::Overlay(_) | Raw::Formula(..) => {
                let n = match r {
                    Raw::Overlay(rows) => overlay(rows)?,
                    Raw::Table(rows) => table(rows)?,
                    Raw::Formula(_, f) => row(f)?,
                    _ => return None,
                };
                if !n.is_empty() {
                    flush(&mut text, &mut out);
                    out.push(n);
                }
            }
            Raw::Space(_) | Raw::Raised(_) => {}
            _ => return None,
        }
    }
    flush(&mut text, &mut out);
    Some(if out.len() == 1 {
        out.remove(0)
    } else {
        Node::Row(out)
    })
}

/// The symbols that TeX sets in pieces, as one.
fn compose(l: Vec<Node>) -> Option<Vec<Node>> {
    fn single(n: &Node) -> Option<char> {
        match n {
            Node::Atom(a) => {
                let mut c = a.text.chars();
                c.next().filter(|_| c.next().is_none())
            }
            _ => None,
        }
    }
    let relation = |c: char| atom(Class::Relation, c, Variant::Upright);
    let mut out: Vec<Node> = Vec::new();
    for n in l {
        let c = single(&n);
        // The piece before, over a negative space (`\joinrel`).
        let near = out.iter().rposition(|n| !matches!(n, Node::Space(_)));
        let gap: f64 = out[near.map_or(0, |k| k + 1)..]
            .iter()
            .map(|n| if let Node::Space(w) = n { *w } else { 0.0 })
            .sum();
        let joined = gap < 0.0;
        let at = near.filter(|k| joined || k + 1 == out.len());
        let before = at.and_then(|k| single(&out[k]));
        let whole = match (before, c) {
            (Some(NOT), Some(c)) => match negated(c) {
                Some(n) => Some(n),
                None => {
                    let k = at?;
                    out.truncate(k);
                    out.push(atom(Class::Relation, format!("{c}{NOT}"), Variant::Upright));
                    continue;
                }
            },
            (Some(MAPS), Some('→')) => Some('↦'),
            (Some(MAPS), Some('⟶')) => Some('⟼'),
            (Some(HOOK_LEFT), Some('→')) => Some('↪'),
            (Some('←'), Some(HOOK_RIGHT)) => Some('↩'),
            (Some('−'), Some('→')) if joined => Some('⟶'),
            (Some('←'), Some('−')) if joined => Some('⟵'),
            (Some('←'), Some('→')) if joined => Some('⟷'),
            (Some('='), Some('⇒')) if joined => Some('⟹'),
            (Some('⇐'), Some('=')) if joined => Some('⟸'),
            (Some('⇐'), Some('⇒')) if joined => Some('⟺'),
            (Some('|'), Some('=')) if joined => Some('⊨'),
            (Some('▹'), Some('◃')) if joined => Some('⋈'),
            _ => None,
        };
        match (whole, at) {
            (Some(w), Some(k)) => {
                out.truncate(k);
                out.push(relation(w));
            }
            _ => out.push(n),
        }
    }
    // A piece that is alone.
    let piece = |n: &Node| matches!(single(n), Some(NOT | MAPS | HOOK_LEFT | HOOK_RIGHT));
    (!out.iter().any(piece)).then_some(out)
}

/// The negation of relation `c` that Unicode has as a character.
fn negated(c: char) -> Option<char> {
    Some(match c {
        '=' => '≠',
        '∈' => '∉',
        '∋' => '∌',
        '≡' => '≢',
        '∼' => '≁',
        '≃' => '≄',
        '≅' => '≇',
        '≈' => '≉',
        '<' => '≮',
        '>' => '≯',
        '≤' => '≰',
        '≥' => '≱',
        '≺' => '⊀',
        '≻' => '⊁',
        '⊂' => '⊄',
        '⊃' => '⊅',
        '⊆' => '⊈',
        '⊇' => '⊉',
        '∣' | '|' => '∤',
        '∥' => '∦',
        '⊢' => '⊬',
        '→' => '↛',
        '←' => '↚',
        '⇒' => '⇏',
        '⇐' => '⇍',
        '⇔' => '⇎',
        '↔' => '↮',
        _ => return None,
    })
}

/// Digits in a row as numbers, upright letters in a row as names; the
/// scripts of the last one those of all.
fn joined(l: Vec<Node>) -> Vec<Node> {
    /// The atom of `n`, or that of its base.
    fn head(n: &mut Node) -> Option<&mut Atom> {
        match n {
            Node::Atom(a) => Some(a),
            Node::Script { base, .. } => match &mut **base {
                Node::Atom(a) => Some(a),
                _ => None,
            },
            _ => None,
        }
    }
    let name = |a: &Atom| {
        a.class == Class::Identifier
            && matches!(
                a.variant,
                Variant::Upright | Variant::SansSerif | Variant::Monospace
            )
            && a.text.chars().all(|c| c.is_ascii_alphabetic())
    };
    let digits = |a: &Atom| a.class == Class::Number;
    let point = |a: &Atom| a.class == Class::Symbol && a.text == ".";
    let mut out: Vec<Node> = Vec::new();
    for mut n in l {
        if let Some(Node::Atom(prev)) = out.last_mut()
            && let Some(a) = head(&mut n)
            && prev.variant == a.variant
            && ((name(prev) && name(a)) || (digits(prev) && (digits(a) || point(a))))
        {
            a.text.insert_str(0, &prev.text);
            a.class = prev.class;
            out.pop();
        }
        out.push(n);
    }
    out
}
