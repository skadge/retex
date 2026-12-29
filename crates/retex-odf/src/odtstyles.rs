//! The named styles of the ODT writer: those of the roles of the
//! paragraphs and runs, with the names LibreOffice gives its own, and the
//! formatting [`Roles`] finds for them.

use std::fmt::Write as _;

use retex_flow::{ContentsKind, Label, Leader, ListStyle, NumberFormat, Role, TabKind, TabStop};

use crate::roles::{Key, Props, Roles, Value};
use crate::styles::{escape, pt};

/// A paragraph style of the document: its name, display name (if the
/// name has encoded spaces), parent, class and next style (its other
/// properties are those the document's paragraphs give it).
struct Common {
    name: &'static str,
    display: Option<&'static str>,
    parent: Option<&'static str>,
    class: &'static str,
    next: Option<&'static str>,
    outline: Option<usize>,
    /// Whether its paragraphs are kept with the next.
    keep: bool,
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
        keep: false,
    }
}

/// The paragraph styles of the roles, with the names LibreOffice gives
/// its own (ODF names, `_20_` for a space), parents first.
fn tree() -> Vec<Common> {
    let mut t = vec![
        common("Standard", None, None, "text"),
        Common {
            next: Some("Text_20_body"),
            keep: true,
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
        common("Endnote", None, Some("Standard"), "extra"),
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

/// The paragraph styles and what each derives from, parents first.
pub fn parents() -> Vec<(&'static str, Option<&'static str>)> {
    tree().iter().map(|c| (c.name, c.parent)).collect()
}

/// The common paragraph and character styles, with the properties that
/// `roles` gives them.
pub fn common_styles(roles: &Roles) -> String {
    let mut out = String::new();
    let mut write = |attrs: &str, body: &str| {
        let _ = if body.is_empty() {
            writeln!(out, "<style:style {attrs}/>")
        } else {
            writeln!(out, "<style:style {attrs}>{body}</style:style>")
        };
    };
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
        let (para, text) = roles.written(c.name);
        let keep = if c.keep {
            " fo:keep-with-next=\"always\""
        } else {
            ""
        };
        write(&attrs, &(para_xml(&para, keep, "") + &text_xml(&text, "")));
    }
    for (name, display) in CHARACTER {
        let mut attrs = format!("style:name=\"{name}\"");
        if let Some(d) = display {
            let _ = write!(attrs, " style:display-name=\"{d}\"");
        }
        attrs.push_str(" style:family=\"text\"");
        write(&attrs, &text_xml(&roles.written(name).1, ""));
    }
    out
}

/// The paragraph properties `props`, the attributes `attrs` and the
/// elements `children`, as an element; nothing if there are none.
pub fn para_xml(props: &Props, attrs: &str, children: &str) -> String {
    let (mut all, mut tabs) = (String::new(), String::new());
    for (k, v) in props {
        let name = match k {
            Key::Above => "fo:margin-top",
            Key::Left => "fo:margin-left",
            Key::Right => "fo:margin-right",
            Key::Indent => "fo:text-indent",
            Key::Align => "fo:text-align",
            Key::Line if matches!(v, Value::Line(Some((_, true)))) => "style:line-height-at-least",
            Key::Line => "fo:line-height",
            _ => "",
        };
        let _ = match v {
            Value::Length(l) => write!(all, " {name}=\"{}\"", pt(*l)),
            Value::Word(w) => write!(all, " {name}=\"{}\"", escape(w)),
            Value::Line(Some((l, _))) => write!(all, " {name}=\"{}\"", pt(*l)),
            Value::Line(None) => write!(all, " {name}=\"100%\""),
            Value::Tabs(t) => {
                tabs = tabs_xml(t);
                Ok(())
            }
        };
    }
    all.push_str(attrs);
    match (all.is_empty(), tabs.is_empty() && children.is_empty()) {
        (true, true) => String::new(),
        (_, true) => format!("<style:paragraph-properties{all}/>"),
        _ => format!(
            "<style:paragraph-properties{all}>{tabs}{children}</style:paragraph-properties>"
        ),
    }
}

/// The text properties `props` and the attributes `attrs` as an element;
/// nothing if there are none.
pub fn text_xml(props: &Props, attrs: &str) -> String {
    let mut all = String::new();
    for (k, v) in props {
        let name = match k {
            Key::Font => "style:font-name",
            Key::Size => "fo:font-size",
            Key::Color => "fo:color",
            Key::Weight => "fo:font-weight",
            Key::Slant => "fo:font-style",
            _ => continue,
        };
        let _ = match v.length() {
            Some(l) => write!(all, " {name}=\"{}\"", pt(l)),
            None => write!(all, " {name}=\"{}\"", escape(v.word())),
        };
    }
    all.push_str(attrs);
    if all.is_empty() {
        return all;
    }
    format!("<style:text-properties{all}/>")
}

/// Tab stops (none: an empty list, which removes those of the style).
pub fn tabs_xml(tabs: &[TabStop]) -> String {
    if tabs.is_empty() {
        return "<style:tab-stops/>".to_owned();
    }
    let mut out = String::from("<style:tab-stops>");
    for t in tabs {
        let kind = match t.kind {
            TabKind::Left => "",
            TabKind::Center => " style:type=\"center\"",
            TabKind::Right => " style:type=\"right\"",
        };
        let leader = match t.leader {
            Leader::None => "",
            Leader::Dots => " style:leader-style=\"dotted\" style:leader-text=\".\"",
            Leader::Line => " style:leader-style=\"solid\" style:leader-width=\"auto\"",
        };
        let _ = write!(
            out,
            "<style:tab-stop style:position=\"{}\"{kind}{leader}/>",
            pt(t.position)
        );
    }
    out.push_str("</style:tab-stops>");
    out
}

/// Where a paragraph is: in a table's cell, in a list (numbered or not,
/// its depth), in a table of contents, and whether its first line is
/// indented.
#[derive(Clone, Copy, Default)]
pub struct Place {
    pub in_cell: bool,
    pub list: Option<(bool, usize)>,
    pub contents: Option<ContentsKind>,
    pub indented: bool,
}

/// The named style of a paragraph of role `role` at `place`.
pub fn role_style(role: &Role, place: &Place) -> &'static str {
    match role {
        Role::Body | Role::Quotation | Role::Equation if place.in_cell => "Table_20_Contents",
        Role::Body | Role::Quotation | Role::Equation if place.list.is_some() => {
            let (numbered, depth) = place.list.unwrap_or_default();
            let d = depth.clamp(1, 5) - 1;
            if numbered { NUMBERINGS[d] } else { LISTS[d] }
        }
        Role::Equation => "Equation",
        Role::Quotation => "Quotations",
        Role::Body if place.indented => "First_20_line_20_indent",
        Role::Body => "Text_20_body",
        Role::Title => "Title",
        Role::Subtitle => "Subtitle",
        Role::Author => "Author",
        Role::Date => "Date",
        Role::AbstractHeading => "Abstract_20_Heading",
        Role::Abstract => "Abstract",
        Role::Caption(sequence) => match sequence.as_deref() {
            Some("Figure") => "Figure",
            Some("Table") => "Table",
            _ => "Caption",
        },
        Role::Code => "Preformatted_20_Text",
        Role::ContentsEntry(level) => match place.contents {
            Some(ContentsKind::Figures) => "Figure_20_Index_20_1",
            Some(ContentsKind::Tables) => "Table_20_Index_20_1",
            Some(ContentsKind::Other) => "Index",
            Some(ContentsKind::Headings) | None => contents(*level),
        },
        Role::Note => "Footnote",
        Role::Endnote => "Endnote",
        Role::Head => "Header",
        Role::Foot => "Footer",
    }
}

/// The named style of the headings of level `level`.
pub fn heading_style(level: usize) -> &'static str {
    HEADINGS[level.clamp(1, 10) - 1]
}

/// The named list style of a list style's kind (its first level's):
/// `List Bullet` for bullets, `Numbering 123`, `Numbering abc`,
/// `Numbering ABC`, `Numbering ivx`, `Numbering IVX` for numbers; `None`
/// for pictures.
pub fn list_kind(s: &ListStyle) -> Option<&'static str> {
    Some(match &s.levels.first()?.label {
        Label::Bullet(_) => "List_20_Bullet",
        Label::Image(..) => return None,
        Label::Number { format, .. } => match format {
            NumberFormat::LowerAlpha => "Numbering_20_abc",
            NumberFormat::UpperAlpha => "Numbering_20_ABC",
            NumberFormat::LowerRoman => "Numbering_20_ivx",
            NumberFormat::UpperRoman => "Numbering_20_IVX",
            NumberFormat::Arabic => "Numbering_20_123",
        },
    })
}
