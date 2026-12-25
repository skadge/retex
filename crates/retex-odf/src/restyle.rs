//! Named styles for the roles of a text document's paragraphs and runs.
//!
//! `build.rs` builds the document with an automatic style for each
//! paragraph and each run, which carries TeX's measured formatting in
//! full. This pass gives each paragraph the named style of its role
//! (`Text body`, `First line indent`, `Heading 1`, `List 1`,
//! `Quotations`, `Table Contents`, `Figure`, `Contents 1`, ...) and
//! moves into that style the formatting that most of the role's
//! paragraphs share: the alignment, margins, first-line indent, space
//! above, line height and tab stops, and the font, size, weight, style
//! and colour of most of their text (by characters). The body text's
//! font is that of `Standard`, from which the others derive. A run
//! whose formatting differs from its paragraph's by the italic shape,
//! the bold weight or a typewriter font has the character style
//! `Emphasis`, `Strong Emphasis` or `Source Text`. What remains in
//! automatic styles are the real deviations of a paragraph or a run
//! from its style (a centred paragraph, `\small` text, a coloured run, a
//! page break), and only the properties that differ.
//!
//! Lengths that differ from the role's by less than a tolerance (see
//! [`tolerance`]) are the role's: TeX's spaces stretch, and the document
//! is not meant to reproduce them to a fraction of a point.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use roxmltree::{Document, Node};

use crate::styles::escape;

const TEXT: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
const STYLE: &str = "urn:oasis:names:tc:opendocument:xmlns:style:1.0";
const OFFICE: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
const TABLE: &str = "urn:oasis:names:tc:opendocument:xmlns:table:1.0";
const XLINK: &str = "http://www.w3.org/1999/xlink";

/// A paragraph style of the document: its name, display name (if the
/// name has encoded spaces), parent, class and next style, and its
/// fixed properties (beyond those the document's paragraphs give it).
struct Common {
    name: &'static str,
    display: Option<&'static str>,
    parent: Option<&'static str>,
    class: &'static str,
    next: Option<&'static str>,
    outline: Option<usize>,
    fixed: &'static str,
}

const fn common(
    name: &'static str,
    display: Option<&'static str>,
    parent: Option<&'static str>,
    class: &'static str,
) -> Common {
    Common {
        name,
        display,
        parent,
        class,
        next: None,
        outline: None,
        fixed: "",
    }
}

/// The paragraph styles of the roles, with the names LibreOffice gives
/// its own (ODF names, `_20_` for a space), parents first.
fn tree() -> Vec<Common> {
    let mut t = vec![
        common("Standard", None, None, "text"),
        Common {
            next: Some("Text_20_body"),
            fixed: "<style:paragraph-properties fo:keep-with-next=\"always\"/>",
            ..common("Heading", None, Some("Standard"), "text")
        },
        common("Text_20_body", Some("Text body"), Some("Standard"), "text"),
        common(
            "First_20_line_20_indent",
            Some("First line indent"),
            Some("Text_20_body"),
            "text",
        ),
        common("Quotations", None, Some("Text_20_body"), "html"),
        common("Equation", None, Some("Text_20_body"), "text"),
        common("List", None, Some("Text_20_body"), "list"),
        common(
            "Preformatted_20_Text",
            Some("Preformatted Text"),
            Some("Standard"),
            "html",
        ),
        Common {
            next: Some("Text_20_body"),
            ..common("Title", None, Some("Heading"), "chapter")
        },
        Common {
            next: Some("Text_20_body"),
            ..common("Subtitle", None, Some("Heading"), "chapter")
        },
        common("Author", None, Some("Standard"), "chapter"),
        common("Date", None, Some("Standard"), "chapter"),
        common(
            "Abstract_20_Heading",
            Some("Abstract Heading"),
            Some("Heading"),
            "text",
        ),
        common("Abstract", None, Some("Text_20_body"), "text"),
        common("Footnote", None, Some("Standard"), "extra"),
        common("Caption", None, Some("Standard"), "extra"),
        common("Figure", None, Some("Caption"), "extra"),
        common("Table", None, Some("Caption"), "extra"),
        common(
            "Table_20_Contents",
            Some("Table Contents"),
            Some("Text_20_body"),
            "extra",
        ),
        common(
            "Table_20_Heading",
            Some("Table Heading"),
            Some("Table_20_Contents"),
            "extra",
        ),
        common("Index", None, Some("Standard"), "index"),
        common(
            "Contents_20_Heading",
            Some("Contents Heading"),
            Some("Heading"),
            "index",
        ),
        common(
            "Figure_20_Index_20_Heading",
            Some("Figure Index Heading"),
            Some("Heading"),
            "index",
        ),
        common(
            "Figure_20_Index_20_1",
            Some("Figure Index 1"),
            Some("Index"),
            "index",
        ),
        common(
            "Table_20_Index_20_Heading",
            Some("Table Index Heading"),
            Some("Heading"),
            "index",
        ),
        common(
            "Table_20_Index_20_1",
            Some("Table Index 1"),
            Some("Index"),
            "index",
        ),
    ];
    for (level, (name, display)) in HEADINGS.iter().zip(HEADING_NAMES).enumerate() {
        t.push(Common {
            next: Some("Text_20_body"),
            outline: Some(level + 1),
            ..common(name, Some(display), Some("Heading"), "text")
        });
    }
    for (name, display) in CONTENTS.iter().zip(CONTENTS_NAMES) {
        t.push(common(name, Some(display), Some("Index"), "index"));
    }
    for (name, display) in LISTS.iter().zip(LIST_NAMES) {
        t.push(common(name, Some(display), Some("List"), "list"));
    }
    for (name, display) in NUMBERINGS.iter().zip(NUMBERING_NAMES) {
        t.push(common(name, Some(display), Some("List"), "list"));
    }
    t
}

macro_rules! names {
    ($n:ident, $d:ident, $prefix:literal, $display:literal, $($k:literal),*) => {
        const $n: &[&str] = &[$(concat!($prefix, $k)),*];
        const $d: &[&str] = &[$(concat!($display, $k)),*];
    };
}
names!(
    HEADINGS,
    HEADING_NAMES,
    "Heading_20_",
    "Heading ",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "10"
);
names!(
    CONTENTS,
    CONTENTS_NAMES,
    "Contents_20_",
    "Contents ",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "10"
);
names!(
    LISTS, LIST_NAMES, "List_20_", "List ", "1", "2", "3", "4", "5"
);
names!(
    NUMBERINGS,
    NUMBERING_NAMES,
    "Numbering_20_",
    "Numbering ",
    "1",
    "2",
    "3",
    "4",
    "5"
);

/// The paragraph style of the entries of level `level` (1 to 10) of a
/// table of contents.
pub fn contents(level: usize) -> &'static str {
    CONTENTS[level.clamp(1, 10) - 1]
}

/// The character styles: name, display name.
const CHARACTER: &[(&str, Option<&str>)] = &[
    ("Emphasis", None),
    ("Strong_20_Emphasis", Some("Strong Emphasis")),
    ("Source_20_Text", Some("Source Text")),
    ("Internet_20_link", Some("Internet link")),
    ("Visited_20_Internet_20_Link", Some("Visited Internet Link")),
];

/// The common paragraph and character styles, with the properties of
/// `props` (by name: paragraph and text properties, as attributes).
pub fn common_styles(props: &HashMap<String, (Props, Props)>) -> String {
    let mut out = String::new();
    for c in tree() {
        let mut attrs = format!("style:name=\"{}\"", c.name);
        if let Some(d) = c.display {
            let _ = write!(attrs, " style:display-name=\"{d}\"");
        }
        attrs.push_str(" style:family=\"paragraph\"");
        if let Some(p) = c.parent {
            let _ = write!(attrs, " style:parent-style-name=\"{p}\"");
        }
        if let Some(n) = c.next {
            let _ = write!(attrs, " style:next-style-name=\"{n}\"");
        }
        if let Some(l) = c.outline {
            let _ = write!(attrs, " style:default-outline-level=\"{l}\"");
        }
        let _ = write!(attrs, " style:class=\"{}\"", c.class);
        let (pp, tp) = props.get(c.name).cloned().unwrap_or_default();
        let mut pp = pp;
        if c.fixed.contains("keep-with-next") {
            pp.insert("fo:keep-with-next".to_owned(), "always".to_owned());
        }
        let body = properties(&pp, &tp);
        if body.is_empty() {
            let _ = writeln!(out, "<style:style {attrs}/>");
        } else {
            let _ = writeln!(out, "<style:style {attrs}>{body}</style:style>");
        }
    }
    for (name, display) in CHARACTER {
        let mut attrs = format!("style:name=\"{name}\"");
        if let Some(d) = display {
            let _ = write!(attrs, " style:display-name=\"{d}\"");
        }
        let (_, tp) = props.get(*name).cloned().unwrap_or_default();
        let body = properties(&Props::new(), &tp);
        if body.is_empty() {
            let _ = writeln!(out, "<style:style {attrs} style:family=\"text\"/>");
        } else {
            let _ = writeln!(
                out,
                "<style:style {attrs} style:family=\"text\">{body}</style:style>"
            );
        }
    }
    out
}

/// Properties by qualified attribute name. Two keys stand for elements:
/// `~tabs`, the tab stops (`style:tab-stops`, as XML), and `~drop`, a
/// drop cap; `~line` is the line height (`fo:line-height=v` or
/// `style:line-height-at-least=v`).
pub type Props = BTreeMap<String, String>;

/// The paragraph and text properties elements of `pp` and `tp`.
fn properties(pp: &Props, tp: &Props) -> String {
    let mut out = String::new();
    if !pp.is_empty() {
        out.push_str("<style:paragraph-properties");
        let mut children = String::new();
        for (k, v) in pp {
            match k.as_str() {
                "~tabs" | "~drop" | "~other" => children.push_str(v),
                "~line" => {
                    if let Some((a, v)) = v.split_once('=') {
                        let _ = write!(out, " {a}=\"{}\"", escape(v));
                    }
                }
                _ => {
                    let _ = write!(out, " {k}=\"{}\"", escape(v));
                }
            }
        }
        if children.is_empty() {
            out.push_str("/>");
        } else {
            let _ = write!(out, ">{children}</style:paragraph-properties>");
        }
    }
    if !tp.is_empty() {
        out.push_str("<style:text-properties");
        for (k, v) in tp {
            let _ = write!(out, " {k}=\"{}\"", escape(v));
        }
        out.push_str("/>");
    }
    out
}

/// The paragraph properties a role's style can carry.
pub const PARA_KEYS: &[&str] = &[
    "fo:margin-top",
    "fo:margin-bottom",
    "fo:margin-left",
    "fo:margin-right",
    "fo:text-indent",
    "fo:text-align",
    "~line",
    "~tabs",
];

/// The text properties a role's style can carry.
pub const TEXT_KEYS: &[&str] = &[
    "style:font-name",
    "fo:font-size",
    "fo:color",
    "fo:font-weight",
    "fo:font-style",
];

/// The value of property `k` where no style gives it, if one can be
/// written (`None`: whatever the reader's default is does not matter).
pub fn default_of(k: &str) -> Option<&'static str> {
    Some(match k {
        "fo:margin-top" | "fo:margin-bottom" | "fo:margin-left" | "fo:margin-right"
        | "fo:text-indent" => "0pt",
        "fo:text-align" => "start",
        "~line" => "fo:line-height=100%",
        "~tabs" => "<style:tab-stops/>",
        "fo:font-weight" | "fo:font-style" | "fo:font-variant" => "normal",
        "style:text-position" => "0% 100%",
        "style:text-underline-style" => "none",
        _ => return None,
    })
}

/// The tolerance within which two values of property `k` are the same,
/// for lengths (`None`: they must be equal).
fn tolerance(k: &str, v: f64) -> Option<f64> {
    Some(match k {
        // Spaces above: TeX's glue stretches and shrinks.
        "fo:margin-top" | "fo:margin-bottom" => (0.35 * v.abs()).max(1.5),
        "fo:margin-left" | "fo:margin-right" | "fo:text-indent" => 0.6,
        "~line" => 0.3,
        "fo:font-size" => 0.05,
        _ => return None,
    })
}

/// A length in points, of a value `12pt`, `1.5in`, ...
pub fn length(v: &str) -> Option<f64> {
    let v = v.trim();
    let split = v.find(|c: char| c.is_ascii_alphabetic() || c == '%')?;
    let (n, unit) = v.split_at(split);
    let n: f64 = n.parse().ok()?;
    Some(match unit {
        "pt" => n,
        "in" => n * 72.0,
        "cm" => n * 72.0 / 2.54,
        "mm" => n * 72.0 / 25.4,
        _ => return None,
    })
}

/// The tab stops' XML with positions to the point: two lists of tab
/// stops whose positions differ by less than that are the same.
fn tabs_key(xml: &str) -> String {
    let mut out = String::new();
    let mut rest = xml;
    while let Some(i) = rest.find("style:position=\"") {
        out.push_str(&rest[..i + 16]);
        rest = &rest[i + 16..];
        let end = rest.find('"').unwrap_or(rest.len());
        let p = length(&rest[..end]).unwrap_or(0.0);
        let _ = write!(out, "{}", p.round());
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Whether two values of property `k` are the same.
pub fn same(k: &str, a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    if k == "~tabs" {
        return tabs_key(a) == tabs_key(b);
    }
    let (a, b) = if k == "~line" {
        match (a.split_once('='), b.split_once('=')) {
            (Some((ka, va)), Some((kb, vb))) if ka == kb => (va, vb),
            _ => return false,
        }
    } else {
        (a, b)
    };
    match (length(a), length(b)) {
        (Some(x), Some(y)) => tolerance(k, x).is_some_and(|t| (x - y).abs() <= t + 1e-9),
        _ => false,
    }
}

/// The value most of `values` (with their weights) share, within the
/// property's tolerance: the median of the largest group.
pub fn mode(k: &str, values: &[(Option<&str>, f64)]) -> Option<String> {
    let mut best: Option<(f64, Option<&str>)> = None;
    for (v, _) in values {
        let weight: f64 = values
            .iter()
            .filter(|(w, _)| match (v, w) {
                (Some(a), Some(b)) => same(k, a, b),
                (None, None) => true,
                _ => false,
            })
            .map(|(_, n)| n)
            .sum();
        if best.is_none_or(|(b, _)| weight > b + 1e-9) {
            best = Some((weight, *v));
        }
    }
    let (_, v) = best?;
    let v = v?;
    // The median of the group's lengths.
    let mut group: Vec<&str> = values
        .iter()
        .filter_map(|(w, _)| w.filter(|w| same(k, v, w)))
        .collect();
    if group.iter().all(|g| length(g).is_some()) && group.len() > 2 {
        group.sort_by(|a, b| {
            length(a)
                .unwrap_or(0.0)
                .total_cmp(&length(b).unwrap_or(0.0))
        });
        return Some(group[group.len() / 2].to_owned());
    }
    Some(v.to_owned())
}

/// An automatic style of the content.
#[derive(Clone, Default)]
struct Auto {
    family: String,
    parent: Option<String>,
    master: Option<String>,
    list: Option<String>,
    pp: Props,
    tp: Props,
}

/// The qualified name of an attribute (its prefix as the document
/// declares it).
fn qname(n: Node, a: &roxmltree::Attribute) -> String {
    match a.namespace().and_then(|ns| n.lookup_prefix(ns)) {
        Some(p) => format!("{p}:{}", a.name()),
        None => a.name().to_owned(),
    }
}

fn attrs_of(n: Node) -> Props {
    n.attributes()
        .map(|a| (qname(n, &a), a.value().to_owned()))
        .collect()
}

fn auto_of(n: Node, src: &str) -> Auto {
    let mut a = Auto {
        family: n.attribute((STYLE, "family")).unwrap_or("").to_owned(),
        parent: n.attribute((STYLE, "parent-style-name")).map(str::to_owned),
        master: n.attribute((STYLE, "master-page-name")).map(str::to_owned),
        list: n.attribute((STYLE, "list-style-name")).map(str::to_owned),
        ..Auto::default()
    };
    for c in n.children().filter(|c| c.is_element()) {
        match c.tag_name().name() {
            "paragraph-properties" => {
                a.pp = attrs_of(c);
                for k in ["fo:line-height", "style:line-height-at-least"] {
                    if let Some(v) = a.pp.remove(k) {
                        a.pp.insert("~line".to_owned(), format!("{k}={v}"));
                    }
                }
                for e in c.children().filter(|e| e.is_element()) {
                    let key = match e.tag_name().name() {
                        "tab-stops" => "~tabs",
                        "drop-cap" => "~drop",
                        _ => "~other",
                    };
                    a.pp.entry(key.to_owned())
                        .or_default()
                        .push_str(&src[e.range()]);
                }
            }
            "text-properties" => a.tp = attrs_of(c),
            _ => {}
        }
    }
    a
}

/// A paragraph of the content: its style, role and runs.
struct Para<'a, 'i> {
    node: Node<'a, 'i>,
    /// Its automatic style, if one.
    auto: Option<Auto>,
    role: &'static str,
    runs: Vec<Run<'a, 'i>>,
}

/// A run of text: a span (its node and style) or text outside spans.
struct Run<'a, 'i> {
    span: Option<Node<'a, 'i>>,
    style: Option<String>,
    chars: usize,
}

/// The runs of paragraph `p`: its spans and the text outside them, not
/// those of notes or frames in it.
fn runs<'a, 'i>(p: Node<'a, 'i>, out: &mut Vec<Run<'a, 'i>>) {
    for c in p.children() {
        if c.is_text() {
            let n = c
                .text()
                .unwrap_or("")
                .chars()
                .filter(|c| !c.is_whitespace())
                .count();
            if n > 0 {
                out.push(Run {
                    span: None,
                    style: None,
                    chars: n,
                });
            }
            continue;
        }
        if !c.is_element() {
            continue;
        }
        match (c.tag_name().namespace(), c.tag_name().name()) {
            (Some(TEXT), "span") => {
                let n: usize = c
                    .descendants()
                    .filter(|d| d.is_text())
                    .map(|d| d.text().unwrap_or("").chars().count())
                    .sum();
                out.push(Run {
                    span: Some(c),
                    style: c.attribute((TEXT, "style-name")).map(str::to_owned),
                    chars: n.max(1),
                });
            }
            (Some(TEXT), "a") => runs(c, out),
            _ => {}
        }
    }
}

/// Whether `n` lies in an element `name` of namespace `ns`, up to the
/// paragraph or note that holds it.
fn within(n: Node, ns: &str, name: &str) -> bool {
    n.ancestors().skip(1).any(|a| a.has_tag_name((ns, name)))
}

/// The lists `p` is in (up to the note that holds it): the outermost
/// one's style and the depth.
fn list_of(p: Node) -> (Option<String>, usize) {
    let mut depth = 0;
    let mut style = None;
    for a in p.ancestors().skip(1) {
        if a.has_tag_name((TEXT, "note-body")) || a.has_tag_name((TABLE, "table-cell")) {
            break;
        }
        if a.has_tag_name((TEXT, "list")) {
            depth += 1;
            if let Some(s) = a.attribute((TEXT, "style-name")) {
                style = Some(s.to_owned());
            }
        }
    }
    (style, depth)
}

/// The role of a paragraph of `parent`'s style (as built), from where it
/// is and its properties: the body's paragraphs are `Text body`,
/// `First line indent` (indented), `Quotations` (margins at both sides),
/// `Equation` (a displayed formula and its number),
/// a list's `List N` or `Numbering N`, a table's `Table Contents`;
/// captions are `Figure` or `Table` by their sequence.
fn role_of(p: Node, parent: &str, pp: &Props, lists: &HashMap<String, Vec<bool>>) -> &'static str {
    let num = |k: &str| pp.get(k).and_then(|v| length(v)).unwrap_or(0.0);
    let (style, depth) = list_of(p);
    let list = (depth > 0).then(|| {
        let numbered = style
            .and_then(|s| lists.get(&s))
            .and_then(|l| l.get(depth - 1).or(l.last()).copied())
            .unwrap_or(false);
        (numbered, depth)
    });
    role(&Place {
        parent,
        in_cell: within(p, TABLE, "table-cell"),
        list,
        margin_left: num("fo:margin-left"),
        margin_right: num("fo:margin-right"),
        indent: num("fo:text-indent"),
        center_tab: pp
            .get("~tabs")
            .is_some_and(|t| t.contains("style:type=\"center\"")),
        sequence: p
            .descendants()
            .find(|d| d.has_tag_name((TEXT, "sequence")))
            .and_then(|d| d.attribute((TEXT, "name"))),
    })
}

/// What decides a paragraph's role: the common style its style derives
/// from as built (`Standard` for the body's paragraphs), whether it is
/// in a table's cell, in a list (numbered or not, its depth), its
/// margins and first-line indent, whether it has a centred tab stop (a
/// displayed formula and its number), the sequence of its number (a
/// caption's).
pub struct Place<'s> {
    pub parent: &'s str,
    pub in_cell: bool,
    pub list: Option<(bool, usize)>,
    pub margin_left: f64,
    pub margin_right: f64,
    pub indent: f64,
    pub center_tab: bool,
    pub sequence: Option<&'s str>,
}

/// The named style of a paragraph's role (see [`Place`]).
pub fn role(p: &Place) -> &'static str {
    match p.parent {
        "Standard" => {
            if p.in_cell {
                return "Table_20_Contents";
            }
            if let Some((numbered, depth)) = p.list.filter(|l| l.1 > 0) {
                let d = depth.min(5) - 1;
                return if numbered { NUMBERINGS[d] } else { LISTS[d] };
            }
            if p.center_tab {
                "Equation"
            } else if p.margin_left > 1.0 && p.margin_right > 1.0 {
                "Quotations"
            } else if p.indent > 0.5 {
                "First_20_line_20_indent"
            } else {
                "Text_20_body"
            }
        }
        "Caption" => match p.sequence {
            Some("Figure") => "Figure",
            Some("Table") => "Table",
            _ => "Caption",
        },
        other => tree()
            .into_iter()
            .find(|c| c.name == other)
            .map_or("Text_20_body", |c| c.name),
    }
}

/// Whether a font's name is a typewriter font's.
pub fn mono(name: &str) -> bool {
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

/// A change to the content: the bytes of `range` replaced.
struct Edit {
    range: std::ops::Range<usize>,
    with: String,
}

/// The document's content and styles with named styles for its roles
/// (see the module's documentation). `styles` holds the marker
/// [`COMMON`] where the common paragraph and character styles go.
pub fn apply(content: &str, styles: &str) -> (String, String) {
    let Ok(doc) = Document::parse(content) else {
        return (
            content.to_owned(),
            styles.replace(COMMON, &common_styles(&HashMap::new())),
        );
    };
    let root = doc.root_element();
    let Some(autos_node) = root
        .children()
        .find(|c| c.has_tag_name((OFFICE, "automatic-styles")))
    else {
        return (
            content.to_owned(),
            styles.replace(COMMON, &common_styles(&HashMap::new())),
        );
    };
    let mut autos: HashMap<String, Auto> = HashMap::new();
    // Each list style: whether each level is numbered.
    let mut lists: HashMap<String, Vec<bool>> = HashMap::new();
    // The other automatic styles (their name, whether a list style, and
    // XML), kept as they are but for the list styles that become named.
    let mut others: Vec<(String, bool, &str)> = Vec::new();
    for s in autos_node.children().filter(|c| c.is_element()) {
        let name = s.attribute((STYLE, "name")).unwrap_or("").to_owned();
        if s.has_tag_name((TEXT, "list-style")) {
            lists.insert(
                name.clone(),
                s.children()
                    .filter(|l| l.is_element())
                    .map(|l| l.tag_name().name() == "list-level-style-number")
                    .collect(),
            );
        }
        let family = s.attribute((STYLE, "family")).unwrap_or("");
        if s.has_tag_name((STYLE, "style")) && (family == "paragraph" || family == "text") {
            autos.insert(name, auto_of(s, content));
        } else {
            others.push((
                name,
                s.has_tag_name((TEXT, "list-style")),
                &content[s.range()],
            ));
        }
    }
    let Some(body) = root.children().find(|c| c.has_tag_name((OFFICE, "body"))) else {
        return (
            content.to_owned(),
            styles.replace(COMMON, &common_styles(&HashMap::new())),
        );
    };
    let mut paras: Vec<Para> = Vec::new();
    for p in body
        .descendants()
        .filter(|n| n.has_tag_name((TEXT, "p")) || n.has_tag_name((TEXT, "h")))
    {
        let name = p.attribute((TEXT, "style-name")).unwrap_or("Standard");
        let auto = autos.get(name).filter(|a| a.family == "paragraph").cloned();
        let parent = match &auto {
            Some(a) => a.parent.clone().unwrap_or_else(|| "Standard".to_owned()),
            None => name.to_owned(),
        };
        let pp = auto.as_ref().map(|a| a.pp.clone()).unwrap_or_default();
        let role = role_of(p, &parent, &pp, &lists);
        let mut rs = Vec::new();
        runs(p, &mut rs);
        paras.push(Para {
            node: p,
            auto,
            role,
            runs: rs,
        });
    }
    // A centred paragraph just before the abstract's: its heading.
    for k in 1..paras.len() {
        let pp = paras[k - 1].auto.as_ref().map(|a| &a.pp);
        if paras[k].role == "Abstract"
            && paras[k - 1].role == "Text_20_body"
            && pp.and_then(|p| p.get("fo:text-align")).map(String::as_str) == Some("center")
        {
            paras[k - 1].role = "Abstract_20_Heading";
        }
    }

    // The text properties of a run as built: its span's, over its
    // paragraph's.
    let run_tp = |p: &Para, r: &Run| -> Props {
        let mut tp = p.auto.as_ref().map(|a| a.tp.clone()).unwrap_or_default();
        if let Some(s) = r.style.as_ref().and_then(|s| autos.get(s)) {
            tp.extend(s.tp.clone());
        }
        tp
    };

    // Each role's properties: those most of its paragraphs have.
    let mut roles: Vec<&'static str> = paras.iter().map(|p| p.role).collect();
    roles.sort_unstable();
    roles.dedup();
    let mut props: HashMap<String, (Props, Props)> = HashMap::new();
    for &role in &roles {
        let members: Vec<&Para> = paras.iter().filter(|p| p.role == role).collect();
        let mut pp = Props::new();
        for k in PARA_KEYS {
            let values: Vec<(Option<&str>, f64)> = members
                .iter()
                .map(|p| {
                    (
                        p.auto
                            .as_ref()
                            .and_then(|a| a.pp.get(*k))
                            .map(String::as_str),
                        1.0,
                    )
                })
                .collect();
            if let Some(v) = mode(k, &values) {
                pp.insert((*k).to_owned(), v);
            }
        }
        props.insert(role.to_owned(), (pp, text_mode(&members, &run_tp)));
    }
    // The body's font is Standard's.
    let body_roles = ["Text_20_body", "First_20_line_20_indent"];
    let body_paras: Vec<&Para> = paras
        .iter()
        .filter(|p| body_roles.contains(&p.role))
        .collect();
    let standard_tp = if body_paras.is_empty() {
        text_mode(&paras.iter().collect::<Vec<_>>(), &run_tp)
    } else {
        text_mode(&body_paras, &run_tp)
    };
    props.insert("Standard".to_owned(), (Props::new(), standard_tp));

    // The character styles: the typewriter font most runs that differ
    // from their paragraph's by their font have.
    let tree = tree();
    let parent_of: HashMap<&str, &str> = tree
        .iter()
        .filter_map(|c| Some((c.name, c.parent?)))
        .collect();
    // Written styles: each one's properties less what it inherits.
    let mut written: HashMap<String, (Props, Props)> = HashMap::new();
    let resolve = |written: &HashMap<String, (Props, Props)>, style: &str, para: bool, k: &str| {
        let mut s = Some(style);
        while let Some(name) = s {
            if let Some((pp, tp)) = written.get(name) {
                let v = if para { pp.get(k) } else { tp.get(k) };
                if let Some(v) = v {
                    return Some(v.clone());
                }
            }
            s = parent_of.get(name).copied();
        }
        None
    };
    for c in &tree {
        let Some((pp, tp)) = props.get(c.name) else {
            continue;
        };
        let inherited = |para: bool, k: &str| c.parent.and_then(|p| resolve(&written, p, para, k));
        let mut wpp = Props::new();
        for (k, v) in pp {
            match inherited(true, k) {
                Some(i) if same(k, &i, v) => {}
                None if default_of(k).is_some_and(|d| same(k, d, v)) => {}
                _ => {
                    wpp.insert(k.clone(), v.clone());
                }
            }
        }
        // What the role does not have that its parent has: the default.
        for k in PARA_KEYS {
            if !pp.contains_key(*k)
                && inherited(true, k).is_some()
                && let Some(d) = default_of(k)
            {
                wpp.insert((*k).to_owned(), d.to_owned());
            }
        }
        let mut wtp = Props::new();
        for (k, v) in tp {
            match inherited(false, k) {
                Some(i) if same(k, &i, v) => {}
                None if default_of(k).is_some_and(|d| d == v) => {}
                _ => {
                    wtp.insert(k.clone(), v.clone());
                }
            }
        }
        written.insert(c.name.to_owned(), (wpp, wtp));
    }

    // The new automatic styles of the paragraphs and of the runs.
    let mut para_styles: Vec<(String, String)> = Vec::new();
    let mut para_keys: HashMap<String, String> = HashMap::new();
    let mut text_styles: Vec<(String, String)> = Vec::new();
    let mut text_keys: HashMap<String, String> = HashMap::new();
    let mut edits: Vec<Edit> = Vec::new();
    // The deviations of each run first, for the typewriter font of
    // `Source Text`.
    let mut deviations: Vec<Vec<Props>> = Vec::new();
    let mut new_para: Vec<(Props, Props, Option<String>, Option<String>)> = Vec::new();
    for p in &paras {
        let a = p.auto.clone().unwrap_or_default();
        // The paragraph's properties against its role's.
        let mut pp = Props::new();
        for (k, v) in &a.pp {
            if PARA_KEYS.contains(&k.as_str()) {
                continue;
            }
            pp.insert(k.clone(), v.clone());
        }
        for k in PARA_KEYS {
            let had = a.pp.get(*k);
            let role = resolve(&written, p.role, true, k);
            match (had, role) {
                (Some(h), Some(r)) if same(k, h, &r) => {}
                (Some(h), None) if default_of(k).is_some_and(|d| same(k, h, d)) => {}
                (Some(h), _) => {
                    pp.insert((*k).to_owned(), h.clone());
                }
                (None, Some(r)) => {
                    if let Some(d) = default_of(k)
                        && !same(k, d, &r)
                    {
                        pp.insert((*k).to_owned(), d.to_owned());
                    }
                }
                (None, None) => {}
            }
        }
        // Its text properties (a header's), against its role's.
        let mut tp = Props::new();
        for (k, v) in &a.tp {
            match resolve(&written, p.role, false, k) {
                Some(r) if same(k, v, &r) => {}
                _ => {
                    tp.insert(k.clone(), v.clone());
                }
            }
        }
        // Each run's properties against the paragraph's.
        let mut devs = Vec::new();
        for r in &p.runs {
            let orig = run_tp(p, r);
            let mut d = Props::new();
            for (k, v) in &orig {
                let base = tp
                    .get(k)
                    .cloned()
                    .or_else(|| resolve(&written, p.role, false, k));
                match base {
                    Some(b) if same(k, v, &b) => {}
                    None if default_of(k).is_some_and(|x| same(k, x, v)) => {}
                    _ => {
                        d.insert(k.clone(), v.clone());
                    }
                }
            }
            // What the role's text has that the run's does not.
            for k in TEXT_KEYS {
                if !orig.contains_key(*k)
                    && !tp.contains_key(*k)
                    && resolve(&written, p.role, false, k).is_some()
                    && let Some(x) = default_of(k)
                    && r.span.is_some()
                {
                    d.insert((*k).to_owned(), x.to_owned());
                }
            }
            devs.push(d);
        }
        deviations.push(devs);
        new_para.push((pp, tp, a.master.clone(), a.list.clone()));
    }
    // Source Text's font: the typewriter font of most characters of the
    // runs whose font differs.
    let mut mono_chars: HashMap<String, usize> = HashMap::new();
    for (p, devs) in paras.iter().zip(&deviations) {
        for (r, d) in p.runs.iter().zip(devs) {
            if let Some(f) = d.get("style:font-name").filter(|f| mono(f)) {
                *mono_chars.entry(f.clone()).or_default() += r.chars;
            }
        }
    }
    let source = mono_chars
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
        .map(|(f, _)| f);
    let mut characters: Vec<(&str, Props)> = vec![
        (
            "Emphasis",
            Props::from([("fo:font-style".to_owned(), "italic".to_owned())]),
        ),
        (
            "Strong_20_Emphasis",
            Props::from([("fo:font-weight".to_owned(), "bold".to_owned())]),
        ),
    ];
    if let Some(f) = &source {
        characters.push((
            "Source_20_Text",
            Props::from([("style:font-name".to_owned(), f.clone())]),
        ));
    }
    for (name, tp) in &characters {
        written.insert((*name).to_owned(), (Props::new(), tp.clone()));
    }

    for ((p, devs), (pp, tp, master, list)) in paras.iter().zip(&deviations).zip(new_para) {
        // The paragraph's style.
        let style = if pp.is_empty() && tp.is_empty() && master.is_none() && list.is_none() {
            p.role.to_owned()
        } else {
            let mut attrs = format!(
                " style:family=\"paragraph\" style:parent-style-name=\"{}\"",
                p.role
            );
            if let Some(m) = &master {
                let _ = write!(attrs, " style:master-page-name=\"{}\"", escape(m));
            }
            if let Some(l) = &list {
                let _ = write!(attrs, " style:list-style-name=\"{}\"", escape(l));
            }
            let body = properties(&pp, &tp);
            let key = format!("{attrs}|{body}");
            let n = para_keys.len() + 1;
            para_keys
                .entry(key)
                .or_insert_with(|| {
                    let name = format!("P{n}");
                    para_styles.push((
                        name.clone(),
                        format!("<style:style style:name=\"{name}\"{attrs}>{body}</style:style>"),
                    ));
                    name
                })
                .clone()
        };
        let old = p.node.attribute_node((TEXT, "style-name"));
        match old {
            Some(a) => edits.push(Edit {
                range: a.range_value(),
                with: escape(&style),
            }),
            None => {
                // An element without a style: the attribute after its name.
                let start = p.node.range().start + 1 + qname_len(p.node);
                edits.push(Edit {
                    range: start..start,
                    with: format!(" text:style-name=\"{}\"", escape(&style)),
                });
            }
        }
        // The runs' styles.
        for (r, d) in p.runs.iter().zip(devs) {
            let Some(span) = r.span else { continue };
            // The character style that covers most of the difference.
            let chosen = characters
                .iter()
                .filter(|(_, c)| c.iter().all(|(k, v)| d.get(k) == Some(v)))
                .max_by_key(|(_, c)| c.len());
            let mut rest = d.clone();
            if let Some((_, c)) = chosen {
                for k in c.keys() {
                    rest.remove(k);
                }
            }
            let name = match (chosen, rest.is_empty()) {
                (None, true) => None,
                (Some((c, _)), true) => Some((*c).to_owned()),
                (c, false) => {
                    let mut attrs = " style:family=\"text\"".to_owned();
                    if let Some((c, _)) = c {
                        let _ = write!(attrs, " style:parent-style-name=\"{c}\"");
                    }
                    let body = properties(&Props::new(), &rest);
                    let key = format!("{attrs}|{body}");
                    let n = text_keys.len() + 1;
                    Some(
                        text_keys
                            .entry(key)
                            .or_insert_with(|| {
                                let name = format!("T{n}");
                                text_styles.push((name.clone(), format!("<style:style style:name=\"{name}\"{attrs}>{body}</style:style>")));
                                name
                            })
                            .clone(),
                    )
                }
            };
            match name {
                Some(n) => {
                    if let Some(a) = span.attribute_node((TEXT, "style-name")) {
                        edits.push(Edit {
                            range: a.range_value(),
                            with: escape(&n),
                        });
                    }
                }
                None => unwrap(span, &mut edits),
            }
        }
    }
    // Links to URLs: Internet link.
    for a in body.descendants().filter(|n| n.has_tag_name((TEXT, "a"))) {
        let external = a
            .attribute((XLINK, "href"))
            .is_some_and(|h| !h.starts_with('#'));
        if external && a.attribute((TEXT, "style-name")).is_none() {
            let start = a.range().start + 1 + qname_len(a);
            edits.push(Edit {
                range: start..start,
                with: " text:style-name=\"Internet_20_link\" text:visited-style-name=\"Visited_20_Internet_20_Link\"".to_owned(),
            });
        }
    }

    // The list style most lists of a kind (bullets, numbers of a format)
    // have is a named one, `List Bullet`, `Numbering 123`, ...
    let mut uses: HashMap<String, usize> = HashMap::new();
    for l in body
        .descendants()
        .filter(|n| n.has_tag_name((TEXT, "list")))
    {
        if let Some(s) = l.attribute((TEXT, "style-name")) {
            *uses.entry(s.to_owned()).or_default() += 1;
        }
    }
    let mut named_lists: HashMap<String, &'static str> = HashMap::new();
    for (name, is_list, xml) in &others {
        let Some(kind) = is_list.then(|| list_kind(xml)).flatten() else {
            continue;
        };
        let n = uses.get(name).copied().unwrap_or(0);
        let best = others
            .iter()
            .filter(|o| o.1 && list_kind(o.2) == Some(kind))
            .max_by(|a, b| {
                let (ua, ub) = (
                    uses.get(&a.0).copied().unwrap_or(0),
                    uses.get(&b.0).copied().unwrap_or(0),
                );
                // The first of those used most.
                ua.cmp(&ub)
                    .then(b.0.len().cmp(&a.0.len()))
                    .then(b.0.cmp(&a.0))
            });
        if n > 0 && best.is_some_and(|b| b.0 == *name) {
            named_lists.insert(name.clone(), kind);
        }
    }
    let mut kept = String::new();
    let mut list_styles = String::new();
    for (name, _, xml) in &others {
        match named_lists.get(name) {
            Some(kind) => {
                let display = kind.replace("_20_", " ");
                let open = format!("<text:list-style style:name=\"{name}\"");
                list_styles.push_str(&xml.replacen(
                    &open,
                    &format!(
                        "<text:list-style style:name=\"{kind}\" style:display-name=\"{display}\""
                    ),
                    1,
                ));
                list_styles.push('\n');
            }
            None => {
                kept.push_str(xml);
                kept.push('\n');
            }
        }
    }
    for l in body
        .descendants()
        .filter(|n| n.has_tag_name((TEXT, "list")))
    {
        if let Some(a) = l.attribute_node((TEXT, "style-name"))
            && let Some(kind) = named_lists.get(a.value())
        {
            edits.push(Edit {
                range: a.range_value(),
                with: (*kind).to_owned(),
            });
        }
    }
    // The automatic styles again: the others as they were, then the
    // paragraphs' and the runs'.
    let mut autos_xml = String::from("\n");
    autos_xml.push_str(&kept);
    for (_, x) in text_styles.iter().chain(&para_styles) {
        autos_xml.push_str(x);
        autos_xml.push('\n');
    }
    let inner = match (autos_node.first_child(), autos_node.last_child()) {
        (Some(f), Some(l)) => f.range().start..l.range().end,
        _ => {
            let r = autos_node.range();
            r.end..r.end
        }
    };
    edits.push(Edit {
        range: inner,
        with: autos_xml,
    });
    edits.sort_by(|a, b| {
        b.range
            .start
            .cmp(&a.range.start)
            .then(b.range.end.cmp(&a.range.end))
    });
    let mut out = content.to_owned();
    let mut last = usize::MAX;
    for e in edits {
        // Edits never overlap; one that would is left out.
        if e.range.end > last {
            continue;
        }
        out.replace_range(e.range.clone(), &e.with);
        last = e.range.start;
    }
    let mut common: HashMap<String, (Props, Props)> = written;
    // Fixed properties are written by `common_styles` itself.
    for c in &tree {
        if let Some(e) = common.get_mut(c.name) {
            e.0.remove("fo:keep-with-next");
        }
    }
    let mut named = common_styles(&common);
    named.push_str(&list_styles);
    (out, styles.replace(COMMON, &named))
}

/// The named list style of a list style's kind (from its first level's
/// XML): `List Bullet` for bullets, `Numbering 123`, `Numbering abc`,
/// `Numbering ABC`, `Numbering ivx`, `Numbering IVX` for numbers;
/// `None` for pictures.
fn list_kind(xml: &str) -> Option<&'static str> {
    let first = xml.find("<text:list-level-style-")?;
    let level = &xml[first..];
    if level.starts_with("<text:list-level-style-bullet") {
        return Some("List_20_Bullet");
    }
    if !level.starts_with("<text:list-level-style-number") {
        return None;
    }
    let format = level
        .split("style:num-format=\"")
        .nth(1)
        .and_then(|r| r.split('"').next())
        .unwrap_or("1");
    Some(match format {
        "a" => "Numbering_20_abc",
        "A" => "Numbering_20_ABC",
        "i" => "Numbering_20_ivx",
        "I" => "Numbering_20_IVX",
        _ => "Numbering_20_123",
    })
}

/// The marker in `styles.xml` where [`apply`] puts the common styles.
pub const COMMON: &str = "<!--retex-common-styles-->";

/// The length of an element's qualified name in the source.
fn qname_len(n: Node) -> usize {
    let name = n.tag_name().name();
    match n.tag_name().namespace().and_then(|ns| n.lookup_prefix(ns)) {
        Some(p) => p.len() + 1 + name.len(),
        None => name.len(),
    }
}

/// Edits that remove the tags of `span`, keeping its content.
fn unwrap(span: Node, edits: &mut Vec<Edit>) {
    let r = span.range();
    match (span.first_child(), span.last_child()) {
        (Some(f), Some(l)) => {
            edits.push(Edit {
                range: l.range().end..r.end,
                with: String::new(),
            });
            edits.push(Edit {
                range: r.start..f.range().start,
                with: String::new(),
            });
        }
        _ => edits.push(Edit {
            range: r,
            with: String::new(),
        }),
    }
}

/// The text properties most of the characters of `members`' runs have
/// (one combination of the role's keys).
fn text_mode(members: &[&Para], run_tp: &dyn Fn(&Para, &Run) -> Props) -> Props {
    let mut weights: Vec<(Props, usize)> = Vec::new();
    for p in members {
        for r in &p.runs {
            let tp = run_tp(p, r);
            let key: Props = tp
                .into_iter()
                .filter(|(k, _)| TEXT_KEYS.contains(&k.as_str()))
                .collect();
            if key.is_empty() {
                continue;
            }
            match weights.iter_mut().find(|(k, _)| {
                k.len() == key.len()
                    && k.iter()
                        .all(|(a, v)| key.get(a).is_some_and(|w| same(a, v, w)))
            }) {
                Some((_, n)) => *n += r.chars,
                None => weights.push((key, r.chars)),
            }
        }
    }
    weights
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .map(|(k, _)| k)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "<office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:xlink=\"http://www.w3.org/1999/xlink\">";

    fn para(name: &str, indent: &str, top: &str) -> String {
        format!(
            "<style:style style:name=\"{name}\" style:family=\"paragraph\" style:parent-style-name=\"Standard\"><style:paragraph-properties fo:margin-top=\"{top}\" fo:margin-left=\"0pt\" fo:text-indent=\"{indent}\" fo:text-align=\"justify\" fo:line-height=\"12pt\"/></style:style>"
        )
    }

    fn text(name: &str, font: &str, style: &str) -> String {
        format!(
            "<style:style style:name=\"{name}\" style:family=\"text\"><style:text-properties style:font-name=\"{font}\" fo:font-size=\"10pt\" fo:font-weight=\"normal\" fo:font-style=\"{style}\"/></style:style>"
        )
    }

    #[test]
    fn roles_get_the_measured_formatting_and_runs_character_styles() {
        let content = format!(
            "{HEAD}<office:automatic-styles>{}{}{}{}{}{}</office:automatic-styles><office:body><office:text>\
             <text:p text:style-name=\"P1\"><text:span text:style-name=\"T1\">First</text:span></text:p>\
             <text:p text:style-name=\"P2\"><text:span text:style-name=\"T1\">Second</text:span><text:span text:style-name=\"T2\"> emph</text:span></text:p>\
             <text:p text:style-name=\"P3\"><text:span text:style-name=\"T1\">Third</text:span><text:span text:style-name=\"T3\">code</text:span></text:p>\
             <text:p text:style-name=\"P4\"><text:span text:style-name=\"T1\">Spaced</text:span></text:p>\
             </office:text></office:body></office:document-content>",
            para("P1", "0pt", "0pt"),
            para("P2", "15pt", "0pt"),
            para("P3", "15.2pt", "0.5pt"),
            para("P4", "15pt", "24pt"),
            text("T1", "LM Roman 10", "normal"),
            text("T2", "LM Roman 10", "italic") + &text("T3", "LM Mono 10", "normal"),
        );
        let (c, s) = apply(&content, COMMON);
        // The first paragraph is Text body, the indented ones First line
        // indent, without automatic styles but for the one spaced apart.
        assert!(
            c.contains("<text:p text:style-name=\"Text_20_body\">First</text:p>"),
            "{c}"
        );
        assert!(c.contains("<text:p text:style-name=\"First_20_line_20_indent\">Second<text:span text:style-name=\"Emphasis\"> emph</text:span></text:p>"), "{c}");
        assert!(
            c.contains("<text:span text:style-name=\"Source_20_Text\">code</text:span>"),
            "{c}"
        );
        assert!(c.contains("style:parent-style-name=\"First_20_line_20_indent\"><style:paragraph-properties fo:margin-top=\"24pt\"/>"), "{c}");
        // The styles: the body's font in Standard, the indent in First
        // line indent, the line height in Text body.
        assert!(s.contains("style:name=\"Standard\" style:family=\"paragraph\" style:class=\"text\"><style:text-properties fo:font-size=\"10pt\" style:font-name=\"LM Roman 10\"/>"), "{s}");
        assert!(s.contains("style:name=\"First_20_line_20_indent\" style:display-name=\"First line indent\" style:family=\"paragraph\" style:parent-style-name=\"Text_20_body\" style:class=\"text\"><style:paragraph-properties fo:text-indent=\"15pt\"/>"), "{s}");
        assert!(s.contains("fo:line-height=\"12pt\""), "{s}");
        assert!(s.contains("style:name=\"Source_20_Text\" style:display-name=\"Source Text\" style:family=\"text\"><style:text-properties style:font-name=\"LM Mono 10\"/>"), "{s}");
    }

    #[test]
    fn modes_within_tolerances() {
        let v = [
            (Some("10pt"), 1.0),
            (Some("10.4pt"), 1.0),
            (Some("3pt"), 1.0),
        ];
        assert!(matches!(
            mode("fo:margin-top", &v).as_deref(),
            Some("10pt" | "10.4pt")
        ));
        let v = [(None, 1.0), (None, 1.0), (Some("3pt"), 1.0)];
        assert_eq!(mode("fo:margin-top", &v), None);
        assert!(same(
            "~tabs",
            "<style:tab-stop style:position=\"343.712pt\"/>",
            "<style:tab-stop style:position=\"343.711pt\"/>"
        ));
        assert!(!same("fo:text-indent", "0pt", "15pt"));
    }
}
