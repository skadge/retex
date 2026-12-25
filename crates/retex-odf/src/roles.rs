//! The styles of the roles of a text document's paragraphs and runs, for
//! the writers of formats with named styles (ODT, DOCX).
//!
//! In a [`Flow`](retex_flow::Flow) each paragraph and each run has TeX's
//! measured formatting in full. Each paragraph has the named style of its
//! role in the format (`Text body`, `Heading 1`, `List 1`, ...), and that
//! style the formatting that most of the role's paragraphs share: the
//! alignment, margins, first-line indent, space above, line height and tab
//! stops, and the font, size, weight, shape and colour of most of their
//! text (by characters). What a paragraph or a run has of its own is what
//! differs from its style.
//!
//! Lengths that differ from the role's by less than a tolerance (see
//! [`tolerance`]) are the role's: TeX's spaces stretch, and the document
//! is not meant to reproduce them to a fraction of a point.

use std::collections::{BTreeMap, HashMap};

use retex_flow::{Flow, Inline, ParaStyle, TabStop, TextStyle};

use crate::styles::thousandth;

/// A property that a role's style can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Above,
    Left,
    Right,
    Indent,
    Align,
    Line,
    Tabs,
    Font,
    Size,
    Color,
    Weight,
    Slant,
}

/// The properties of paragraphs.
pub const PARA: [Key; 7] = [
    Key::Above,
    Key::Left,
    Key::Right,
    Key::Indent,
    Key::Align,
    Key::Line,
    Key::Tabs,
];

/// The value of a property.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// A length in points.
    Length(f64),
    /// An alignment, a font, a colour, a weight (`normal`, `bold`) or a
    /// shape (`normal`, `italic`).
    Word(String),
    /// The distance of the baselines in points, at least or exactly, or
    /// the font's own.
    Line(Option<(f64, bool)>),
    Tabs(Vec<TabStop>),
}

impl Value {
    pub fn length(&self) -> Option<f64> {
        match self {
            Value::Length(v) => Some(*v),
            _ => None,
        }
    }

    pub fn word(&self) -> &str {
        match self {
            Value::Word(w) => w,
            _ => "",
        }
    }
}

fn word(w: &str) -> Value {
    Value::Word(w.to_owned())
}

/// Some properties and their values.
pub type Props = BTreeMap<Key, Value>;

/// The value of property `k` where no style gives it, if one can be
/// written (`None`: whatever the reader's default is does not matter).
fn default_of(k: Key) -> Option<Value> {
    Some(match k {
        Key::Above | Key::Left | Key::Right | Key::Indent => Value::Length(0.0),
        Key::Align => word("start"),
        Key::Line => Value::Line(None),
        Key::Tabs => Value::Tabs(Vec::new()),
        Key::Weight | Key::Slant => word("normal"),
        Key::Font | Key::Size | Key::Color => return None,
    })
}

/// The tolerance within which another value of property `k` is the same as
/// length `v`.
fn tolerance(k: Key, v: f64) -> f64 {
    match k {
        // Spaces above: TeX's glue stretches and shrinks.
        Key::Above => (0.35 * v.abs()).max(1.5),
        Key::Line => 0.3,
        Key::Size => 0.05,
        _ => 0.6,
    }
}

/// Whether two values of property `k` are the same: lengths within its
/// tolerance, tab stops to the point.
fn same(k: Key, a: &Value, b: &Value) -> bool {
    let near = |x: f64, y: f64| (x - y).abs() <= tolerance(k, x) + 1e-9;
    match (a, b) {
        (Value::Length(x), Value::Length(y)) => near(*x, *y),
        (Value::Line(Some((x, a))), Value::Line(Some((y, b)))) => a == b && near(*x, *y),
        (Value::Tabs(a), Value::Tabs(b)) => {
            a.len() == b.len()
                && a.iter().zip(b).all(|(a, b)| {
                    (a.kind, a.leader, a.solid) == (b.kind, b.leader, b.solid)
                        && a.position.round() == b.position.round()
                })
        }
        _ => a == b,
    }
}

/// The value of property `k` that most of `values` share, within the
/// property's tolerance: the first of the largest group, or the median of
/// a group of more than two lengths.
fn mode<'v>(k: Key, values: impl Iterator<Item = Option<&'v Value>>) -> Option<Value> {
    // The different values, in their order, and how often each is there.
    let mut different: Vec<(Option<&Value>, usize)> = Vec::new();
    for v in values {
        match different.iter_mut().find(|d| d.0 == v) {
            Some(d) => d.1 += 1,
            None => different.push((v, 1)),
        }
    }
    let alike = |a: Option<&Value>, b: Option<&Value>| match (a, b) {
        (Some(a), Some(b)) => same(k, a, b),
        (None, None) => true,
        _ => false,
    };
    let mut best: Option<(usize, Option<&Value>)> = None;
    for (v, _) in &different {
        let count = different.iter().filter(|d| alike(*v, d.0));
        let count = count.map(|d| d.1).sum();
        if best.is_none_or(|b| count > b.0) {
            best = Some((count, *v));
        }
    }
    let (count, v) = best?;
    let v = v?;
    if count > 2 && v.length().is_some() {
        let mut group: Vec<(f64, usize)> = different
            .iter()
            .filter(|d| alike(Some(v), d.0))
            .filter_map(|d| Some((d.0?.length()?, d.1)))
            .collect();
        group.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut before = 0;
        for (v, n) in group {
            before += n;
            if before > count / 2 {
                return Some(Value::Length(v));
            }
        }
    }
    Some(v.clone())
}

/// The margins of paragraphs of style `s`: left, right, first line's
/// indent.
pub fn margins(s: &ParaStyle) -> (f64, f64, f64) {
    (s.margin_left, s.margin_right, s.indent)
}

/// The properties of a paragraph of style `s` with the margins `margins`
/// (none: a list's numbering gives them), its tab stops `origin` further
/// right.
pub fn para_props(s: &ParaStyle, margins: Option<(f64, f64, f64)>, origin: f64) -> Props {
    let align = match s.align.as_str() {
        "right" => "end",
        "" | "left" => "start",
        a => a,
    };
    let mut p = Props::from([
        (Key::Align, word(align)),
        (Key::Above, Value::Length(thousandth(s.margin_top))),
    ]);
    if let Some((left, right, indent)) = margins {
        for (k, v) in [
            (Key::Left, left),
            (Key::Right, right),
            (Key::Indent, indent),
        ] {
            p.insert(k, Value::Length(thousandth(v)));
        }
    }
    if let Some(l) = s.line.filter(|l| *l > 0.0) {
        p.insert(
            Key::Line,
            Value::Line(Some((thousandth(l), s.line_at_least))),
        );
    }
    if !s.tabs.is_empty() {
        let tabs = s.tabs.iter().map(|t| TabStop {
            position: thousandth(origin + t.position),
            ..*t
        });
        p.insert(Key::Tabs, Value::Tabs(tabs.collect()));
    }
    p
}

/// The properties of text of style `s` (none if it is the text around it).
pub fn text_props(s: &TextStyle) -> Props {
    let Some(family) = &s.family else {
        return Props::new();
    };
    let mut p = Props::from([
        (Key::Font, word(family)),
        (
            Key::Color,
            word(&s.color.as_deref().unwrap_or("#000000").to_ascii_lowercase()),
        ),
        (Key::Weight, word(if s.bold { "bold" } else { "normal" })),
        (Key::Slant, word(if s.italic { "italic" } else { "normal" })),
    ]);
    if let Some(z) = s.size {
        p.insert(Key::Size, Value::Length(thousandth(z)));
    }
    p
}

/// The runs of content `line` (in links, fields and formulas too): their
/// text properties and characters, spaces left out.
pub fn runs(line: &[Inline], flow: &Flow, out: &mut Vec<(Props, usize)>) {
    for i in line {
        match i {
            Inline::Text(t, s) => {
                let n = t.chars().filter(|c| !c.is_whitespace()).count();
                if n > 0
                    && let Some(s) = flow.text_styles.get(*s)
                {
                    out.push((text_props(s), n));
                }
            }
            Inline::Link(_, l) | Inline::Field(_, l) => runs(l, flow, out),
            Inline::Formula(f) => runs(&f.shown, flow, out),
            _ => {}
        }
    }
}

/// A paragraph of the document: its style (the name of its role's in the
/// format), its properties and its runs', with their characters.
#[derive(Clone, Debug)]
pub struct Seen {
    pub style: &'static str,
    pub para: Props,
    pub runs: Vec<(Props, usize)>,
}

/// The properties most of the characters of `members`' runs have (one
/// combination of them).
pub fn text_mode<'s>(members: impl Iterator<Item = &'s Seen>) -> Props {
    let mut weights: Vec<(&Props, usize)> = Vec::new();
    for (r, n) in members.flat_map(|p| &p.runs).filter(|r| !r.0.is_empty()) {
        let alike = |k: &Props| {
            k.len() == r.len()
                && k.iter()
                    .all(|(a, v)| r.get(a).is_some_and(|w| same(*a, v, w)))
        };
        match weights.iter_mut().find(|w| alike(w.0)) {
            Some(w) => w.1 += n,
            None => weights.push((r, *n)),
        }
    }
    let best = weights.into_iter().max_by_key(|w| w.1);
    best.map(|w| w.0.clone()).unwrap_or_default()
}

/// The typewriter font of most of the characters of `runs`, if one: that
/// of code.
pub fn typewriter<'p>(runs: impl Iterator<Item = (&'p Props, usize)>) -> Option<String> {
    let mut chars: BTreeMap<&str, usize> = BTreeMap::new();
    for (p, n) in runs {
        if let Some(f) = p.get(&Key::Font).map(Value::word).filter(|f| mono(f)) {
            *chars.entry(f).or_default() += n;
        }
    }
    // (The first name of those with as many.)
    let best = chars.into_iter().rev().max_by_key(|c| c.1);
    best.map(|(f, _)| f.to_owned())
}

/// Whether a font's name is a typewriter font's.
fn mono(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [
        "mono",
        "typewriter",
        "courier",
        "consol",
        "inconsolata",
        "cmtt",
        "code",
    ]
    .iter()
    .any(|m| n.contains(m))
}

/// The styles of the roles.
#[derive(Default)]
pub struct Roles {
    /// The style each style derives from.
    parents: HashMap<&'static str, &'static str>,
    /// Each style's properties, of paragraphs and of text, without those
    /// it inherits.
    written: HashMap<&'static str, (Props, Props)>,
    /// The text's properties where no style gives them.
    defaults: Props,
}

impl Roles {
    /// The styles of the paragraphs `seen`. `tree`: all the styles and
    /// what each derives from, parents first; `given`: the text properties
    /// of styles whose paragraphs do not give them; `defaults`: those of
    /// the document.
    pub fn new(
        tree: &[(&'static str, Option<&'static str>)],
        seen: &[Seen],
        given: &[(&'static str, Props)],
        defaults: Props,
    ) -> Roles {
        let mut roles = Roles {
            parents: tree.iter().filter_map(|(n, p)| Some((*n, (*p)?))).collect(),
            written: HashMap::new(),
            defaults,
        };
        for &(name, parent) in tree {
            let given = given.iter().find(|g| g.0 == name).map(|g| &g.1);
            let members = || seen.iter().filter(|p| p.style == name);
            if members().next().is_none() && given.is_none() {
                continue;
            }
            let mut para = Props::new();
            for k in PARA {
                if let Some(v) = mode(k, members().map(|p| p.para.get(&k))) {
                    para.insert(k, v);
                }
            }
            let text = given.cloned().unwrap_or_else(|| text_mode(members()));
            let inherited = |k: Key| roles.resolve(parent, k);
            let own = |all: Props| -> Props {
                all.into_iter()
                    .filter(|(k, v)| match inherited(*k).or_else(|| default_of(*k)) {
                        Some(i) => !same(*k, &i, v),
                        None => true,
                    })
                    .collect()
            };
            // What the role does not have that its parent has: the default.
            let missing: Vec<_> = PARA
                .into_iter()
                .filter(|k| !para.contains_key(k) && inherited(*k).is_some())
                .filter_map(|k| Some((k, default_of(k)?)))
                .collect();
            let (mut para, text) = (own(para), own(text));
            para.extend(missing);
            roles.written.insert(name, (para, text));
        }
        roles
    }

    /// Gives style `name` the text properties `text`.
    pub fn set_text(&mut self, name: &'static str, text: Props) {
        self.written.insert(name, (Props::new(), text));
    }

    /// The properties of style `name`, of paragraphs and of text, without
    /// those it inherits.
    pub fn written(&self, name: &str) -> (Props, Props) {
        self.written.get(name).cloned().unwrap_or_default()
    }

    /// Property `k` of style `style`: its own, or that of what it derives
    /// from.
    pub fn resolve(&self, style: Option<&str>, k: Key) -> Option<Value> {
        let mut s = style;
        while let Some(name) = s {
            if let Some((para, text)) = self.written.get(name)
                && let Some(v) = para.get(&k).or_else(|| text.get(&k))
            {
                return Some(v.clone());
            }
            s = self.parents.get(name).copied();
        }
        self.defaults.get(&k).cloned()
    }

    /// What a paragraph of style `style` and of properties `all` has of
    /// its own.
    pub fn para_own(&self, style: &str, all: &Props) -> Props {
        let mut own = Props::new();
        for k in PARA {
            let role = self.resolve(Some(style), k).or_else(|| default_of(k));
            let Some(role) = role else { continue };
            match all.get(&k) {
                Some(v) if same(k, v, &role) => {}
                Some(v) => {
                    own.insert(k, v.clone());
                }
                // (A list item's margins are its numbering's.)
                None if matches!(k, Key::Left | Key::Right | Key::Indent) => {}
                None => {
                    if let Some(d) = default_of(k).filter(|d| !same(k, d, &role)) {
                        own.insert(k, d);
                    }
                }
            }
        }
        own
    }

    /// What a run of properties `all` in a paragraph of style `style` has
    /// of its own.
    pub fn text_own(&self, style: &str, all: &Props) -> Props {
        let differs = |(k, v): &(&Key, &Value)| {
            let role = self.resolve(Some(style), **k).or_else(|| default_of(**k));
            role.is_none_or(|r| !same(**k, v, &r))
        };
        let own = all.iter().filter(differs);
        own.map(|(k, v)| (*k, v.clone())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_within_tolerances() {
        let mode = |v: &[Option<f64>]| {
            let v: Vec<_> = v.iter().map(|v| v.map(Value::Length)).collect();
            mode(Key::Above, v.iter().map(Option::as_ref))
        };
        assert_eq!(
            mode(&[Some(10.0), Some(10.4), Some(3.0)]),
            Some(Value::Length(10.0))
        );
        // The median of more than two.
        assert_eq!(
            mode(&[Some(10.0), Some(10.4), Some(10.6), Some(3.0)]),
            Some(Value::Length(10.4))
        );
        assert_eq!(mode(&[None, None, Some(3.0)]), None);
        assert_eq!(mode(&[]), None);
    }

    #[test]
    fn values_that_are_the_same() {
        let tabs = |position| {
            Value::Tabs(vec![TabStop {
                kind: retex_flow::TabKind::Right,
                leader: true,
                solid: false,
                position,
            }])
        };
        assert!(same(Key::Tabs, &tabs(343.712), &tabs(343.711)));
        assert!(!same(Key::Tabs, &tabs(343.712), &tabs(300.0)));
        assert!(!same(
            Key::Indent,
            &Value::Length(0.0),
            &Value::Length(15.0)
        ));
        let line = |at_least| Value::Line(Some((12.0, at_least)));
        assert!(!same(Key::Line, &line(true), &line(false)));
        assert!(!same(Key::Line, &line(false), &Value::Line(None)));
    }
}
