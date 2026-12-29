//! The JSON form of a [`Flow`] (`schema/flow-0.3.schema.json`), which the
//! tests compare and validate.

use std::fmt::{Debug, Write};

use sha2::{Digest, Sha256};

use crate::math::{Node, Side};
use crate::model::*;

/// The version of the schema.
const VERSION: &str = "0.3";

impl Flow {
    /// The document as JSON, its resources without their data. Styles that
    /// do not exist are written as they are referred to.
    pub fn json(&self) -> String {
        let resources = self.resources.iter().map(|(name, r)| {
            let digest = Sha256::digest(&r.data);
            let hex = digest.iter().fold(String::new(), |mut s, b| {
                let _ = write!(s, "{b:02x}");
                s
            });
            let r = object([
                ("media_type", text(r.media_type)),
                ("size", int(r.data.len())),
                ("sha256", text(&hex)),
            ]);
            (name.clone(), r)
        });
        let m = &self.metadata;
        let p = &self.page;
        let root = object([
            ("flow", text(VERSION)),
            (
                "metadata",
                object([
                    ("title", optional(&m.title)),
                    ("authors", array(&m.authors, |a| text(a))),
                    ("date", optional(&m.date)),
                    ("language", optional(&m.language)),
                    ("subject", optional(&m.subject)),
                    ("keywords", array(&m.keywords, |k| text(k))),
                    ("identifier", optional(&m.identifier)),
                ]),
            ),
            (
                "page",
                object([
                    ("width", number(p.width)),
                    ("height", number(p.height)),
                    ("text_left", number(p.text_left)),
                    ("text_width", number(p.text_width)),
                    ("margin_top", number(p.margin_top)),
                    ("margin_bottom", number(p.margin_bottom)),
                    ("mirrored", Json::Bool(p.mirrored)),
                ]),
            ),
            ("blocks", array(&self.blocks, block)),
            ("masters", array(&self.masters, master)),
            (
                "notes",
                object([
                    ("style", self.notes.style.map_or(Json::Absent, int)),
                    ("suffix", optional(&self.notes.suffix)),
                ]),
            ),
            ("text_styles", array(&self.text_styles, text_style)),
            ("para_styles", array(&self.para_styles, para_style)),
            (
                "list_styles",
                array(&self.list_styles, |s| {
                    object([("levels", array(&s.levels, list_level))])
                }),
            ),
            ("fonts", array(&self.fonts, font)),
            ("resources", Json::Object(resources.collect())),
            ("warnings", array(&self.warnings, |w| text(w))),
        ]);
        let mut out = String::new();
        root.write(&mut out, 0);
        out.push('\n');
        out
    }
}

/// A JSON value.
enum Json {
    /// No value: the member of an object is left out.
    Absent,
    Bool(bool),
    Number(f64),
    Text(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    /// Writes the value, its blocks and styles a line each, `depth` deep.
    fn write(&self, out: &mut String, depth: usize) {
        match self {
            Json::Absent => out.push_str("null"),
            Json::Bool(b) => {
                let _ = write!(out, "{b}");
            }
            // (Neither NaN nor an infinity is a number in JSON; the shortest
            // decimal form is not in scientific notation.)
            Json::Number(v) => {
                let _ = write!(out, "{}", if v.is_finite() { *v + 0.0 } else { 0.0 });
            }
            Json::Text(t) => string(out, t),
            Json::Array(l) => {
                let members = l.iter().map(|v| (None, v));
                Json::members(out, ['[', ']'], members, depth);
            }
            Json::Object(l) => {
                let there = l.iter().filter(|(_, v)| !matches!(v, Json::Absent));
                let members = there.map(|(k, v)| (Some(k.as_str()), v));
                Json::members(out, ['{', '}'], members, depth);
            }
        }
    }

    fn members<'a>(
        out: &mut String,
        ends: [char; 2],
        members: impl Iterator<Item = (Option<&'a str>, &'a Json)>,
        depth: usize,
    ) {
        out.push(ends[0]);
        // The document's parts and their elements are on lines of their own.
        let lines = depth < 2;
        let mut first = true;
        for (name, value) in members {
            if !first {
                out.push(',');
            }
            first = false;
            if lines {
                let _ = write!(out, "\n{}", "  ".repeat(depth + 1));
            }
            if let Some(name) = name {
                string(out, name);
                out.push(':');
            }
            value.write(out, depth + 1);
        }
        if lines && !first {
            let _ = write!(out, "\n{}", "  ".repeat(depth));
        }
        out.push(ends[1]);
    }
}

fn string(out: &mut String, t: &str) {
    out.push('"');
    for c in t.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\0'..='\u{1f}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn object<const N: usize>(members: [(&str, Json); N]) -> Json {
    Json::Object(members.map(|(k, v)| (k.to_owned(), v)).into())
}

/// The form `name` of a value with several forms, and its fields.
fn form<const N: usize>(name: &str, fields: [(&str, Json); N]) -> Json {
    let mut all = vec![("type".to_owned(), text(name))];
    all.extend(fields.map(|(k, v)| (k.to_owned(), v)));
    Json::Object(all)
}

fn array<T>(l: &[T], f: impl Fn(&T) -> Json) -> Json {
    Json::Array(l.iter().map(f).collect())
}

fn text(t: &str) -> Json {
    Json::Text(t.to_owned())
}

fn optional(t: &Option<String>) -> Json {
    t.as_deref().map_or(Json::Absent, text)
}

fn number(v: f64) -> Json {
    Json::Number(v)
}

fn int(v: usize) -> Json {
    Json::Number(v as f64)
}

/// A value without fields, by its name in Rust: `LowerRoman` is
/// `lower_roman`.
fn snake(v: impl Debug) -> String {
    let mut out = String::new();
    for c in format!("{v:?}").chars() {
        if c.is_ascii_uppercase() && !out.is_empty() {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn word(v: impl Debug) -> Json {
    Json::Text(snake(v))
}

fn block(b: &Block) -> Json {
    match b {
        Block::Para(p) => form(
            "para",
            [
                ("role", role(&p.role)),
                ("style", int(p.style)),
                ("start", start(p.start.as_ref())),
                ("content", array(&p.content, inline)),
            ],
        ),
        Block::Heading(h) => form(
            "heading",
            [
                ("level", int(h.level)),
                ("style", int(h.style)),
                ("start", start(h.start.as_ref())),
                (
                    "label",
                    h.label.as_ref().map_or(Json::Absent, |l| {
                        object([
                            ("words", text(&l.words)),
                            ("number", text(&l.number)),
                            ("content", array(&l.content, inline)),
                        ])
                    }),
                ),
                ("content", array(&h.content, inline)),
            ],
        ),
        Block::List(l) => form(
            "list",
            [
                ("style", int(l.style)),
                ("depth", int(l.depth)),
                (
                    "items",
                    array(&l.items, |i| {
                        object([
                            ("value", i.value.map_or(Json::Absent, |v| int(v as usize))),
                            ("blocks", array(&i.blocks, block)),
                        ])
                    }),
                ),
            ],
        ),
        Block::Table(t) => table(t),
        Block::Group(g) => form(
            "group",
            [
                ("kind", group_kind(&g.kind)),
                ("blocks", array(&g.blocks, block)),
            ],
        ),
    }
}

fn role(r: &Role) -> Json {
    match r {
        Role::Caption(sequence) => form("caption", [("sequence", optional(sequence))]),
        Role::ContentsEntry(level) => form("contents_entry", [("level", int(*level))]),
        r => word(r),
    }
}

fn start(p: Option<&PageStart>) -> Json {
    p.map_or(Json::Absent, |p| {
        object([
            ("right", Json::Bool(p.right)),
            ("master", optional(&p.master)),
            ("number", p.number.map_or(Json::Absent, |n| int(n as usize))),
        ])
    })
}

fn table(t: &Table) -> Json {
    let rule = |r: &Rule| match r {
        Rule::None => form("none", []),
        Rule::Single(w) => form("single", [("width", number(*w))]),
        Rule::Double => form("double", []),
    };
    let cell = |c: &Cell| {
        object([
            ("columns", int(c.columns)),
            ("rows", int(c.rows)),
            ("rules", array(&c.rules, rule)),
            ("background", optional(&c.background)),
            (
                "padding",
                array(&[c.padding.0, c.padding.1], |v| number(*v)),
            ),
            ("align", word(c.align)),
            ("blocks", array(&c.blocks, block)),
        ])
    };
    form(
        "table",
        [
            ("purpose", word(t.purpose)),
            ("columns", array(&t.columns, |v| number(*v))),
            (
                "position",
                match t.position {
                    Position::Centred => form("centred", []),
                    Position::Left(v) => form("left", [("margin", number(v))]),
                },
            ),
            ("above", number(t.above)),
            ("below", number(t.below)),
            ("keep", Json::Bool(t.keep)),
            ("header_rows", int(t.header_rows)),
            (
                "rows",
                array(&t.rows, |r| {
                    object([
                        ("height", r.height.map_or(Json::Absent, number)),
                        ("cells", array(&r.cells, cell)),
                    ])
                }),
            ),
        ],
    )
}

fn group_kind(k: &GroupKind) -> Json {
    match k {
        GroupKind::Columns {
            count,
            gap,
            balanced,
        } => form(
            "columns",
            [
                ("count", int(*count)),
                ("gap", number(*gap)),
                ("balanced", Json::Bool(*balanced)),
            ],
        ),
        GroupKind::Float(kind) => form("float", [("kind", text(kind))]),
        GroupKind::Box(f) => {
            let sides = |s: &[f64]| array(s, |v| number(*v));
            let frame = object([
                ("margin", sides(&f.margin)),
                ("rules", sides(&f.rules)),
                ("padding", sides(&f.padding)),
                ("title_padding", sides(&f.title_padding)),
                ("rule_color", optional(&f.rule_color)),
                ("background", optional(&f.background)),
                ("title_background", optional(&f.title_background)),
            ]);
            form("box", [("frame", frame)])
        }
        GroupKind::Contents(kind) => form("contents", [("kind", word(kind))]),
        k
        @ (GroupKind::BoxTitle | GroupKind::Abstract | GroupKind::Quotation | GroupKind::Code) => {
            form(&snake(k), [])
        }
    }
}

fn inline(i: &Inline) -> Json {
    match i {
        Inline::Text(t, s) => form("text", [("text", text(t)), ("style", int(*s))]),
        Inline::Link(to, l) => {
            let target = match to {
                Target::Uri(uri) => form("uri", [("uri", text(uri))]),
                Target::Anchor(name) => form("anchor", [("name", text(name))]),
            };
            let content = array(l, inline);
            form("link", [("target", target), ("content", content)])
        }
        Inline::Picture(p) => {
            let kind = match p.kind {
                PictureKind::Formula { display } => {
                    form("formula", [("display", Json::Bool(display))])
                }
                kind => form(&snake(kind), []),
            };
            form(
                "picture",
                [
                    ("resource", text(&p.resource)),
                    ("width", number(p.width)),
                    ("height", number(p.height)),
                    ("above", number(p.above)),
                    ("kind", kind),
                    ("alt", optional(&p.alt)),
                ],
            )
        }
        Inline::Formula(f) => form(
            "formula",
            [
                ("math", node(&f.math.root)),
                ("display", Json::Bool(f.math.display)),
                ("block", Json::Bool(f.block)),
                ("size", number(f.size)),
                ("color", optional(&f.color)),
                ("shown", array(&f.shown, inline)),
            ],
        ),
        Inline::Note(n) => form(
            "note",
            [
                ("label", text(&n.label)),
                ("automatic", Json::Bool(n.automatic)),
                ("endnote", Json::Bool(n.endnote)),
                ("name", optional(&n.name)),
                ("blocks", array(&n.blocks, block)),
            ],
        ),
        Inline::Anchor(name) => form("anchor", [("name", text(name))]),
        Inline::Page(n) => form("page", [("number", text(n))]),
        Inline::Field(f, value) => {
            let field = match f {
                Field::Sequence { name, format } => {
                    form("sequence", [("name", text(name)), ("format", word(format))])
                }
                Field::PageNumber => form("page_number", []),
                Field::Chapter { level, part } => {
                    form("chapter", [("level", int(*level)), ("part", word(part))])
                }
                Field::Number { name } => form("number", [("name", text(name))]),
                Field::Reference { to, what } => {
                    form("reference", [("to", text(to)), ("what", word(what))])
                }
            };
            form("field", [("field", field), ("value", array(value, inline))])
        }
        Inline::Tab => form("tab", []),
        Inline::Break => form("break", []),
    }
}

fn node(n: &Node) -> Json {
    let maybe = |n: &Option<Box<Node>>| n.as_deref().map_or(Json::Absent, node);
    match n {
        Node::Row(l) => form("row", [("content", array(l, node))]),
        Node::Atom(a) => form(
            "atom",
            [
                ("class", word(a.class)),
                ("text", text(&a.text)),
                ("variant", word(a.variant)),
            ],
        ),
        Node::Script {
            base,
            sub,
            sup,
            limits,
        } => form(
            "script",
            [
                ("base", node(base)),
                ("sub", maybe(sub)),
                ("sup", maybe(sup)),
                ("limits", Json::Bool(*limits)),
            ],
        ),
        Node::Fraction { num, denom, rule } => form(
            "fraction",
            [
                ("num", node(num)),
                ("denom", node(denom)),
                ("rule", Json::Bool(*rule)),
            ],
        ),
        Node::Root { radicand, degree } => form(
            "root",
            [("radicand", node(radicand)), ("degree", maybe(degree))],
        ),
        Node::Accent { base, mark, below } => form(
            "accent",
            [
                ("base", node(base)),
                ("mark", text(&mark.to_string())),
                ("below", Json::Bool(*below)),
            ],
        ),
        Node::Fence {
            open,
            close,
            content,
        } => form(
            "fence",
            [
                ("open", text(open)),
                ("close", text(close)),
                ("content", node(content)),
            ],
        ),
        Node::Table {
            columns,
            rows,
            display,
        } => form(
            "table",
            [
                (
                    "columns",
                    array(columns, |c| {
                        text(match c {
                            Side::Left => "left",
                            Side::Center => "center",
                            Side::Right => "right",
                        })
                    }),
                ),
                ("rows", array(rows, |r| array(r, node))),
                ("display", Json::Bool(*display)),
            ],
        ),
        Node::Text(t) => form("text", [("text", text(t))]),
        Node::Space(w) => form("space", [("width", number(*w))]),
    }
}

/// A property that few have: absent unless it is `true`.
fn set(value: bool) -> Json {
    if value {
        Json::Bool(true)
    } else {
        Json::Absent
    }
}

fn text_style(s: &TextStyle) -> Json {
    object([
        ("family", optional(&s.family)),
        ("size", s.size.map_or(Json::Absent, number)),
        ("color", optional(&s.color)),
        ("bold", Json::Bool(s.bold)),
        ("italic", Json::Bool(s.italic)),
        ("small_caps", Json::Bool(s.small_caps)),
        ("underline", Json::Bool(s.underline)),
        ("raise", number(s.raise)),
        ("case", s.case.map_or(Json::Absent, word)),
        (
            "border",
            s.border.as_ref().map_or(Json::Absent, |b| {
                object([
                    ("width", number(b.width)),
                    ("color", text(&b.color)),
                    ("padding", number(b.padding)),
                    ("background", optional(&b.background)),
                ])
            }),
        ),
        ("rtl", set(s.rtl)),
    ])
}

fn para_style(s: &ParaStyle) -> Json {
    let tab = |t: &TabStop| {
        object([
            ("kind", word(t.kind)),
            ("position", number(t.position)),
            ("leader", word(t.leader)),
        ])
    };
    let line = s.line.map_or(Json::Absent, |l| {
        let name = match l {
            Line::Exactly(_) => "exactly",
            Line::AtLeast(_) => "at_least",
        };
        form(name, [("value", number(l.value()))])
    });
    let drop = s.drop.map_or(Json::Absent, |d| {
        object([
            ("lines", int(d.lines)),
            ("characters", int(d.characters)),
            ("distance", number(d.distance)),
        ])
    });
    object([
        ("align", word(s.align)),
        ("margin_top", number(s.margin_top)),
        ("margin_left", number(s.margin_left)),
        ("margin_right", number(s.margin_right)),
        ("indent", number(s.indent)),
        ("line", line),
        ("keep", Json::Bool(s.keep)),
        ("tabs", array(&s.tabs, tab)),
        ("drop", drop),
        ("rtl", set(s.rtl)),
    ])
}

fn list_level(l: &ListLevel) -> Json {
    let label = match &l.label {
        Label::Number {
            format,
            prefix,
            suffix,
            start,
        } => form(
            "number",
            [
                ("format", word(format)),
                ("prefix", text(prefix)),
                ("suffix", text(suffix)),
                ("start", int(*start as usize)),
            ],
        ),
        Label::Bullet(t) => form("bullet", [("text", text(t))]),
        Label::Image(name, (w, h)) => form(
            "image",
            [
                ("resource", text(name)),
                ("width", number(*w)),
                ("height", number(*h)),
            ],
        ),
    };
    let t = l.text.as_ref();
    object([
        ("label", label),
        ("before", number(l.before)),
        ("width", number(l.width)),
        ("family", t.map_or(Json::Absent, |t| text(&t.family))),
        ("color", t.map_or(Json::Absent, |t| text(&t.color))),
        ("scale", t.map_or(Json::Absent, |t| number(t.scale))),
    ])
}

fn master(m: &Master) -> Json {
    let part = |p: &Option<HeadFoot>| {
        p.as_ref().map_or(Json::Absent, |p| {
            object([
                ("blocks", array(&p.blocks, block)),
                (
                    "left",
                    p.left.as_ref().map_or(Json::Absent, |l| array(l, block)),
                ),
                ("height", number(p.height)),
                ("gap", number(p.gap)),
            ])
        })
    };
    object([
        ("name", text(&m.name)),
        ("next", optional(&m.next)),
        ("right", Json::Bool(m.right)),
        ("format", word(m.format)),
        ("margin_top", number(m.margin_top)),
        ("margin_bottom", number(m.margin_bottom)),
        ("header", part(&m.header)),
        ("footer", part(&m.footer)),
    ])
}

fn font(f: &Font) -> Json {
    object([
        ("family", text(&f.family)),
        ("bold", Json::Bool(f.bold)),
        ("italic", Json::Bool(f.italic)),
        ("generic", word(f.generic)),
        ("fixed", Json::Bool(f.fixed)),
        ("resource", optional(&f.resource)),
    ])
}
