//! The styles of the DOCX writer: Word's built-in styles for the roles
//! of the paragraphs and runs, with the formatting most of each role's
//! paragraphs and runs have, and what a paragraph or a run has of its
//! own against its style (see `restyle.rs` for the ODT, whose roles and
//! tolerances these are).
//!
//! The roles' style ids and names are those Word gives its built-in
//! styles (ECMA-376 Part 1, 17.7.4.17, and Word's own lists): `BodyText`
//! (`Body Text`), `BodyTextFirstIndent`, `Quote`, `ListBullet` and
//! `ListNumber` (2 to 5 for deeper levels), `Caption` (`caption`),
//! `TOC1` to `TOC9` (`toc 1`), `TOCHeading`, `TableofFigures`,
//! `FootnoteText`, `HTMLPreformatted`, the headings, `Title`,
//! `Subtitle`; character styles `Emphasis`, `Strong`, `HTMLCode`,
//! `Hyperlink`, `FootnoteReference`. `Author`, `Date`, `Abstract`,
//! `AbstractHeading`, `Equation` and `TableContents` are styles of their
//! own.

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::flow::{ParaStyle, TabKind, TextStyle};
use crate::opc::units::{color, half_points, twips};
use crate::restyle::{self, Props, default_of, mode, same};
use crate::styles::{escape, pt};

/// A style of `styles.xml`: id, name, type (`paragraph`, `character`),
/// the style it is based on, the next paragraph's, whether it is the
/// document's own, Word's priority in its gallery (0: none), whether it
/// is in the gallery (`w:qFormat`), whether its paragraphs are kept
/// with the next, and its outline level (`w:outlineLvl`).
struct WStyle {
    id: &'static str,
    name: &'static str,
    character: bool,
    based: Option<&'static str>,
    next: Option<&'static str>,
    custom: bool,
    priority: u32,
    gallery: bool,
    keep: bool,
    fixed: &'static str,
    /// Fixed run properties (a note reference's raise).
    fixed_rpr: &'static str,
}

const fn para(id: &'static str, name: &'static str, based: Option<&'static str>) -> WStyle {
    WStyle {
        id,
        name,
        character: false,
        based,
        next: None,
        custom: false,
        priority: 0,
        gallery: false,
        keep: false,
        fixed: "",
        fixed_rpr: "",
    }
}

const fn own(id: &'static str, name: &'static str, based: &'static str) -> WStyle {
    WStyle {
        custom: true,
        gallery: true,
        ..para(id, name, Some(based))
    }
}

const fn character(id: &'static str, name: &'static str, priority: u32) -> WStyle {
    WStyle {
        character: true,
        priority,
        gallery: true,
        ..para(id, name, Some("DefaultParagraphFont"))
    }
}

const HEADINGS: [&str; 9] = [
    "Heading1", "Heading2", "Heading3", "Heading4", "Heading5", "Heading6", "Heading7", "Heading8",
    "Heading9",
];
const HEADING_NAMES: [&str; 9] = [
    "heading 1",
    "heading 2",
    "heading 3",
    "heading 4",
    "heading 5",
    "heading 6",
    "heading 7",
    "heading 8",
    "heading 9",
];
const FIXED_HEADINGS: [&str; 9] = [
    "<w:outlineLvl w:val=\"0\"/>",
    "<w:outlineLvl w:val=\"1\"/>",
    "<w:outlineLvl w:val=\"2\"/>",
    "<w:outlineLvl w:val=\"3\"/>",
    "<w:outlineLvl w:val=\"4\"/>",
    "<w:outlineLvl w:val=\"5\"/>",
    "<w:outlineLvl w:val=\"6\"/>",
    "<w:outlineLvl w:val=\"7\"/>",
    "<w:outlineLvl w:val=\"8\"/>",
];
const TOCS: [&str; 9] = [
    "TOC1", "TOC2", "TOC3", "TOC4", "TOC5", "TOC6", "TOC7", "TOC8", "TOC9",
];
const TOC_NAMES: [&str; 9] = [
    "toc 1", "toc 2", "toc 3", "toc 4", "toc 5", "toc 6", "toc 7", "toc 8", "toc 9",
];
const BULLETS: [&str; 5] = [
    "ListBullet",
    "ListBullet2",
    "ListBullet3",
    "ListBullet4",
    "ListBullet5",
];
const BULLET_NAMES: [&str; 5] = [
    "List Bullet",
    "List Bullet 2",
    "List Bullet 3",
    "List Bullet 4",
    "List Bullet 5",
];
const NUMBERS: [&str; 5] = [
    "ListNumber",
    "ListNumber2",
    "ListNumber3",
    "ListNumber4",
    "ListNumber5",
];
const NUMBER_NAMES: [&str; 5] = [
    "List Number",
    "List Number 2",
    "List Number 3",
    "List Number 4",
    "List Number 5",
];

/// The styles, those a style is based on first.
fn tree() -> Vec<WStyle> {
    let mut t = vec![
        WStyle {
            gallery: true,
            ..para("Normal", "Normal", None)
        },
        WStyle {
            priority: 99,
            gallery: true,
            next: Some("BodyText"),
            ..para("BodyText", "Body Text", Some("Normal"))
        },
        WStyle {
            priority: 99,
            ..para(
                "BodyTextFirstIndent",
                "Body Text First Indent",
                Some("BodyText"),
            )
        },
        WStyle {
            priority: 29,
            gallery: true,
            next: Some("Normal"),
            ..para("Quote", "Quote", Some("Normal"))
        },
        own("Equation", "Equation", "BodyText"),
        own("TableContents", "Table Contents", "Normal"),
        WStyle {
            priority: 99,
            ..para("HTMLPreformatted", "HTML Preformatted", Some("Normal"))
        },
        WStyle {
            priority: 10,
            gallery: true,
            next: Some("BodyText"),
            ..para("Title", "Title", Some("Normal"))
        },
        WStyle {
            priority: 11,
            gallery: true,
            next: Some("BodyText"),
            ..para("Subtitle", "Subtitle", Some("Normal"))
        },
        own("Author", "Author", "Normal"),
        own("Date", "Date", "Normal"),
        own("AbstractHeading", "Abstract Heading", "Normal"),
        own("Abstract", "Abstract", "BodyText"),
        WStyle {
            priority: 35,
            gallery: true,
            ..para("Caption", "caption", Some("Normal"))
        },
        WStyle {
            priority: 99,
            ..para("Header", "header", Some("Normal"))
        },
        WStyle {
            priority: 99,
            ..para("Footer", "footer", Some("Normal"))
        },
        WStyle {
            priority: 99,
            ..para("FootnoteText", "footnote text", Some("Normal"))
        },
        WStyle {
            priority: 99,
            next: Some("Normal"),
            ..para("TableofFigures", "table of figures", Some("Normal"))
        },
    ];
    for k in 0..9 {
        t.push(WStyle {
            priority: 9,
            gallery: true,
            next: Some("BodyText"),
            keep: true,
            fixed: FIXED_HEADINGS[k],
            ..para(HEADINGS[k], HEADING_NAMES[k], Some("Normal"))
        });
    }
    // The heading of a table of contents: Heading 1's look, out of the
    // outline (Word's own has level 9).
    t.push(WStyle {
        priority: 39,
        gallery: true,
        next: Some("Normal"),
        fixed: "<w:outlineLvl w:val=\"9\"/>",
        ..para("TOCHeading", "TOC Heading", Some("Heading1"))
    });
    for k in 0..9 {
        t.push(WStyle {
            priority: 39,
            next: Some("Normal"),
            ..para(TOCS[k], TOC_NAMES[k], Some("Normal"))
        });
    }
    for k in 0..5 {
        t.push(WStyle {
            priority: 99,
            ..para(BULLETS[k], BULLET_NAMES[k], Some("Normal"))
        });
        t.push(WStyle {
            priority: 99,
            ..para(NUMBERS[k], NUMBER_NAMES[k], Some("Normal"))
        });
    }
    t.extend([
        character("Emphasis", "Emphasis", 20),
        character("Strong", "Strong", 22),
        WStyle {
            gallery: false,
            ..character("HTMLCode", "HTML Code", 99)
        },
        WStyle {
            gallery: false,
            ..character("Hyperlink", "Hyperlink", 99)
        },
        WStyle {
            gallery: false,
            fixed_rpr: "<w:vertAlign w:val=\"superscript\"/>",
            ..character("FootnoteReference", "footnote reference", 99)
        },
    ]);
    t
}

/// The style of a heading of `level` (1 for the top).
pub fn heading(level: usize) -> &'static str {
    HEADINGS[level.clamp(1, 9) - 1]
}

/// The Word style of a role of the ODT (see [`restyle::role`]).
pub fn word_style(role: &str) -> &'static str {
    let numbered = |prefix: &str, ids: &[&'static str]| {
        role.strip_prefix(prefix)
            .and_then(|l| l.parse::<usize>().ok())
            .map(|l| ids[l.clamp(1, ids.len()) - 1])
    };
    if let Some(s) = numbered("Heading_20_", &HEADINGS)
        .or_else(|| numbered("Contents_20_", &TOCS))
        .or_else(|| numbered("List_20_", &BULLETS))
        .or_else(|| numbered("Numbering_20_", &NUMBERS))
    {
        return s;
    }
    match role {
        "Text_20_body" => "BodyText",
        "First_20_line_20_indent" => "BodyTextFirstIndent",
        "Quotations" => "Quote",
        "Equation" => "Equation",
        "Table_20_Contents" => "TableContents",
        "Preformatted_20_Text" => "HTMLPreformatted",
        "Title" => "Title",
        "Subtitle" => "Subtitle",
        "Author" => "Author",
        "Date" => "Date",
        "Abstract" => "Abstract",
        "Abstract_20_Heading" => "AbstractHeading",
        "Caption" | "Figure" | "Table" => "Caption",
        "Footnote" => "FootnoteText",
        "Header" => "Header",
        "Footer" => "Footer",
        "Contents_20_Heading" => "TOCHeading",
        "Figure_20_Index_20_1" | "Table_20_Index_20_1" | "Index" => "TableofFigures",
        _ => "Normal",
    }
}

/// A paragraph's properties as the roles compare them (the keys of
/// [`restyle::PARA_KEYS`]): its alignment, space above, left and right
/// margins and first-line indent (`margins`: `None` for a list item,
/// whose numbering has them), line height and tab stops (from the
/// page's margin, as Word measures them).
pub fn para_props(st: &ParaStyle, margins: Option<(f64, f64, f64)>, tab_origin: f64) -> Props {
    let mut p = Props::new();
    let align = match st.align.as_str() {
        "center" => "center",
        "end" | "right" => "end",
        "justify" => "justify",
        _ => "start",
    };
    p.insert("fo:text-align".to_owned(), align.to_owned());
    p.insert("fo:margin-top".to_owned(), pt(st.margin_top.max(0.0)));
    if let Some((left, right, indent)) = margins {
        p.insert("fo:margin-left".to_owned(), pt(left));
        p.insert("fo:margin-right".to_owned(), pt(right));
        p.insert("fo:text-indent".to_owned(), pt(indent));
    }
    if let Some(l) = st.line.filter(|l| *l > 0.0) {
        let k = if st.line_at_least {
            "style:line-height-at-least"
        } else {
            "fo:line-height"
        };
        p.insert("~line".to_owned(), format!("{k}={}", pt(l)));
    }
    if !st.tabs.is_empty() {
        let mut t = String::new();
        for s in &st.tabs {
            let kind = match s.kind {
                TabKind::Left => "left",
                TabKind::Center => "center",
                TabKind::Right => "right",
            };
            let leader = match (s.leader, s.solid) {
                (true, true) => "underscore",
                (true, false) => "dot",
                _ => "none",
            };
            let _ = write!(
                t,
                "<style:tab-stop style:position=\"{}\" kind=\"{kind}\" leader=\"{leader}\"/>",
                pt(tab_origin + s.position)
            );
        }
        p.insert("~tabs".to_owned(), t);
    }
    p
}

/// A run's properties as the roles compare them (the keys of
/// [`restyle::TEXT_KEYS`]).
pub fn text_props(s: &TextStyle) -> Props {
    let mut p = Props::new();
    if let Some(f) = &s.family {
        p.insert("style:font-name".to_owned(), f.clone());
    }
    if let Some(z) = s.size {
        p.insert("fo:font-size".to_owned(), pt(z));
    }
    p.insert(
        "fo:color".to_owned(),
        format!("#{}", color(s.color.as_deref().unwrap_or("#000000"))).to_ascii_lowercase(),
    );
    p.insert(
        "fo:font-weight".to_owned(),
        if s.bold { "bold" } else { "normal" }.to_owned(),
    );
    p.insert(
        "fo:font-style".to_owned(),
        if s.italic { "italic" } else { "normal" }.to_owned(),
    );
    p
}

/// A paragraph seen in the first pass: its style, its properties and its
/// runs' (with their characters).
pub struct Seen {
    pub style: &'static str,
    pub para: Props,
    pub runs: Vec<(Props, usize)>,
}

/// The roles' styles: the properties of each (as written in
/// `styles.xml`, less what it inherits), what each resolves to, and the
/// typewriter font of `HTML Code`.
#[derive(Default)]
pub struct Roles {
    written: HashMap<&'static str, (Props, Props)>,
    /// The document's defaults: the main font and size.
    defaults: Props,
    pub source: Option<String>,
}

impl Roles {
    /// The roles of the paragraphs `seen`, the text's main family and
    /// size the document's defaults.
    pub fn new(seen: &[Seen], family: Option<&str>, size: f64) -> Roles {
        let mut defaults = Props::new();
        if let Some(f) = family {
            defaults.insert("style:font-name".to_owned(), f.to_owned());
        }
        defaults.insert("fo:font-size".to_owned(), pt(size));
        defaults.insert("fo:color".to_owned(), "#000000".to_owned());
        let mut roles = Roles {
            written: HashMap::new(),
            defaults,
            source: None,
        };
        let tree = tree();
        for s in &tree {
            let members: Vec<&Seen> = seen.iter().filter(|p| p.style == s.id).collect();
            if members.is_empty() {
                continue;
            }
            let mut pp = Props::new();
            for k in restyle::PARA_KEYS {
                let values: Vec<(Option<&str>, f64)> = members
                    .iter()
                    .map(|p| (p.para.get(*k).map(String::as_str), 1.0))
                    .collect();
                if let Some(v) = mode(k, &values) {
                    pp.insert((*k).to_owned(), v);
                }
            }
            let tp = text_mode(&members);
            let mut wpp = Props::new();
            for (k, v) in &pp {
                match roles.resolve(s.based, true, k) {
                    Some(i) if same(k, &i, v) => {}
                    None if default_of(k).is_some_and(|d| same(k, d, v)) => {}
                    _ => {
                        wpp.insert(k.clone(), v.clone());
                    }
                }
            }
            for k in restyle::PARA_KEYS {
                if !pp.contains_key(*k)
                    && roles.resolve(s.based, true, k).is_some()
                    && let Some(d) = default_of(k)
                {
                    wpp.insert((*k).to_owned(), d.to_owned());
                }
            }
            let mut wtp = Props::new();
            for (k, v) in &tp {
                match roles.resolve(s.based, false, k) {
                    Some(i) if same(k, &i, v) => {}
                    None if default_of(k).is_some_and(|d| d == v) => {}
                    _ => {
                        wtp.insert(k.clone(), v.clone());
                    }
                }
            }
            roles.written.insert(s.id, (wpp, wtp));
        }
        // HTML Code's font: the typewriter font of most characters.
        let mut mono: HashMap<&str, usize> = HashMap::new();
        for p in seen {
            for (r, n) in &p.runs {
                if let Some(f) = r.get("style:font-name").filter(|f| restyle::mono(f)) {
                    *mono.entry(f.as_str()).or_default() += n;
                }
            }
        }
        roles.source = mono
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))
            .map(|(f, _)| f.to_owned());
        if let Some(f) = &roles.source {
            roles.written.insert(
                "HTMLCode",
                (
                    Props::new(),
                    Props::from([("style:font-name".to_owned(), f.clone())]),
                ),
            );
        }
        roles.written.insert(
            "Emphasis",
            (
                Props::new(),
                Props::from([("fo:font-style".to_owned(), "italic".to_owned())]),
            ),
        );
        roles.written.insert(
            "Strong",
            (
                Props::new(),
                Props::from([("fo:font-weight".to_owned(), "bold".to_owned())]),
            ),
        );
        roles
    }

    /// Property `k` of style `style` (and those it is based on), the
    /// document's defaults last.
    fn resolve(&self, style: Option<&str>, para: bool, k: &str) -> Option<String> {
        let tree = tree();
        let mut s = style;
        while let Some(name) = s {
            if let Some((pp, tp)) = self.written.get(name) {
                let v = if para { pp.get(k) } else { tp.get(k) };
                if let Some(v) = v {
                    return Some(v.clone());
                }
            }
            s = tree.iter().find(|t| t.id == name).and_then(|t| t.based);
        }
        if para {
            None
        } else {
            self.defaults.get(k).cloned()
        }
    }

    /// What paragraph `own` (of style `style`) has of its own: the
    /// properties to write, against its style's.
    pub fn para_own(&self, style: &str, own: &Props) -> Props {
        let mut out = Props::new();
        for k in restyle::PARA_KEYS {
            // A list item's margins are its numbering's.
            if own.get(*k).is_none()
                && matches!(*k, "fo:margin-left" | "fo:margin-right" | "fo:text-indent")
            {
                continue;
            }
            let role = self.resolve(Some(style), true, k);
            match (own.get(*k), role) {
                (Some(h), Some(r)) if same(k, h, &r) => {}
                (Some(h), None) if default_of(k).is_some_and(|d| same(k, h, d)) => {}
                (Some(h), _) => {
                    out.insert((*k).to_owned(), h.clone());
                }
                (None, Some(r)) => {
                    if let Some(d) = default_of(k)
                        && !same(k, d, &r)
                    {
                        out.insert((*k).to_owned(), d.to_owned());
                    }
                }
                (None, None) => {}
            }
        }
        out
    }

    /// The text properties of paragraphs of style `style`.
    pub fn base(&self, style: &str) -> Props {
        let mut out = Props::new();
        for k in restyle::TEXT_KEYS {
            if let Some(v) = self.resolve(Some(style), false, k) {
                out.insert((*k).to_owned(), v);
            }
        }
        out
    }

    /// The tab stops of style `style` (from the page's margin).
    fn tabs_of(&self, style: &str) -> Option<String> {
        self.resolve(Some(style), true, "~tabs")
    }

    /// The `w:pPr` content of a paragraph of style `style` whose own
    /// properties are `own` (from [`Roles::para_own`]), but for the
    /// style itself, in the schema's order from `w:tabs` (CT_PPrBase:
    /// tabs, spacing, ind, jc).
    pub fn ppr(&self, style: &str, own: &Props) -> (String, String) {
        let mut tabs = String::new();
        if let Some(t) = own.get("~tabs") {
            tabs.push_str("<w:tabs>");
            // The style's tab stops cleared, then the paragraph's.
            if let Some(st) = self.tabs_of(style) {
                for (_, _, pos) in parse_tabs(&st) {
                    let _ = write!(tabs, "<w:tab w:val=\"clear\" w:pos=\"{}\"/>", twips(pos));
                }
            }
            for (kind, leader, pos) in parse_tabs(t) {
                let leader = if leader == "none" {
                    String::new()
                } else {
                    format!(" w:leader=\"{leader}\"")
                };
                let _ = write!(
                    tabs,
                    "<w:tab w:val=\"{kind}\"{leader} w:pos=\"{}\"/>",
                    twips(pos)
                );
            }
            tabs.push_str("</w:tabs>");
            if tabs == "<w:tabs></w:tabs>" {
                tabs.clear();
            }
        }
        let mut rest = String::new();
        let mut spacing = String::new();
        if let Some(v) = own.get("fo:margin-top").and_then(|v| restyle::length(v)) {
            let _ = write!(spacing, " w:before=\"{}\"", twips(v));
        }
        if let Some(v) = own.get("~line") {
            spacing.push_str(&line_attrs(v));
        }
        if !spacing.is_empty() {
            let _ = write!(rest, "<w:spacing{spacing}/>");
        }
        let mut ind = String::new();
        let len = |k: &str| own.get(k).and_then(|v| restyle::length(v));
        if let Some(v) = len("fo:margin-left") {
            let _ = write!(ind, " w:left=\"{}\"", twips(v));
        }
        if let Some(v) = len("fo:margin-right") {
            let _ = write!(ind, " w:right=\"{}\"", twips(v));
        }
        if let Some(v) = len("fo:text-indent") {
            if v < 0.0 {
                let _ = write!(ind, " w:hanging=\"{}\"", twips(-v));
            } else {
                let _ = write!(ind, " w:firstLine=\"{}\"", twips(v));
            }
        }
        if !ind.is_empty() {
            let _ = write!(rest, "<w:ind{ind}/>");
        }
        if let Some(a) = own.get("fo:text-align") {
            let _ = write!(rest, "<w:jc w:val=\"{}\"/>", jc(a));
        }
        (tabs, rest)
    }

    /// The `w:rPr` of a run of text style `s` in a paragraph of style
    /// `style`: a character style for what differs by the italic shape,
    /// the bold weight or the typewriter font (`direct`: the run's own,
    /// unicode-math's letters, which are no emphasis), and the
    /// properties that differ; `link`: in a link to a URL.
    pub fn rpr(&self, style: &str, s: &TextStyle, direct: bool, link: bool) -> String {
        let base = self.base(style);
        let own = text_props(s);
        let differs = |k: &str| match (own.get(k), base.get(k)) {
            (Some(a), Some(b)) => !same(k, a, b),
            (Some(a), None) => default_of(k).is_none_or(|d| d != a),
            (None, _) => false,
        };
        let mut family = differs("style:font-name");
        let mut bold = differs("fo:font-weight");
        let mut italic = differs("fo:font-style");
        let size = differs("fo:font-size");
        let colour = differs("fo:color");
        let mut char_style = None;
        if family && self.source.is_some() && s.family.as_deref() == self.source.as_deref() {
            char_style = Some("HTMLCode");
            family = false;
        } else if italic && s.italic && !direct {
            char_style = Some("Emphasis");
            italic = false;
        } else if bold && s.bold && !direct {
            char_style = Some("Strong");
            bold = false;
        } else if link {
            char_style = Some("Hyperlink");
        }
        // EG_RPrBase: rStyle, rFonts, b, i, caps, smallCaps, color,
        // position, sz, szCs, u, bdr, in this order.
        let mut p = String::new();
        if let Some(c) = char_style {
            let _ = write!(p, "<w:rStyle w:val=\"{c}\"/>");
        }
        if family && let Some(f) = &s.family {
            let f = escape(f);
            let _ = write!(
                p,
                "<w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\" w:cs=\"{f}\"/>"
            );
        }
        if bold {
            p.push_str(if s.bold {
                "<w:b/>"
            } else {
                "<w:b w:val=\"0\"/>"
            });
        }
        if italic {
            p.push_str(if s.italic {
                "<w:i/>"
            } else {
                "<w:i w:val=\"0\"/>"
            });
        }
        if s.case.as_deref() == Some("uppercase") {
            p.push_str("<w:caps/>");
        }
        if s.small_caps {
            p.push_str("<w:smallCaps/>");
        }
        if colour {
            let c = color(s.color.as_deref().unwrap_or("#000000"));
            let _ = write!(p, "<w:color w:val=\"{c}\"/>");
        }
        if s.raise != 0.0 {
            let z = s.size.unwrap_or(10.0);
            let pos = half_points(s.raise * z);
            if pos != 0 {
                let _ = write!(p, "<w:position w:val=\"{pos}\"/>");
            }
        }
        if size && let Some(z) = s.size {
            let hp = half_points(z).max(2);
            let _ = write!(p, "<w:sz w:val=\"{hp}\"/><w:szCs w:val=\"{hp}\"/>");
        }
        if s.underline {
            p.push_str("<w:u w:val=\"single\"/>");
        }
        if let Some((w, c, space)) = &s.border {
            let _ = write!(
                p,
                "<w:bdr w:val=\"single\" w:sz=\"{}\" w:space=\"{}\" w:color=\"{}\"/>",
                ((w * 8.0).round() as i64).clamp(2, 96),
                (space.round() as i64).clamp(0, 31),
                color(c)
            );
        }
        if p.is_empty() {
            p
        } else {
            format!("<w:rPr>{p}</w:rPr>")
        }
    }

    /// `word/styles.xml`'s styles (after `w:docDefaults`), each with what
    /// its role's paragraphs and runs mostly have.
    pub fn styles(&self) -> String {
        let mut s = String::new();
        for w in tree() {
            let kind = if w.character {
                "character"
            } else {
                "paragraph"
            };
            let default = if w.id == "Normal" {
                " w:default=\"1\""
            } else {
                ""
            };
            let custom = if w.custom { " w:customStyle=\"1\"" } else { "" };
            // CT_Style: name, basedOn, next, uiPriority, semiHidden,
            // unhideWhenUsed, qFormat, pPr, rPr, in this order.
            let _ = write!(
                s,
                "<w:style w:type=\"{kind}\"{default}{custom} w:styleId=\"{}\"><w:name w:val=\"{}\"/>",
                w.id, w.name
            );
            if let Some(b) = w.based {
                let _ = write!(s, "<w:basedOn w:val=\"{b}\"/>");
            }
            if let Some(n) = w.next {
                let _ = write!(s, "<w:next w:val=\"{n}\"/>");
            }
            if w.priority > 0 {
                let _ = write!(s, "<w:uiPriority w:val=\"{}\"/>", w.priority);
            }
            if !w.gallery && w.id != "Normal" {
                s.push_str("<w:unhideWhenUsed/>");
            }
            if w.gallery {
                s.push_str("<w:qFormat/>");
            }
            let (pp, tp) = self.written.get(w.id).cloned().unwrap_or_default();
            let (tabs, rest) = self.style_ppr(&pp);
            // CT_PPrBase: keepNext, tabs, spacing, ind, jc, outlineLvl.
            let keep = if w.keep { "<w:keepNext/>" } else { "" };
            let ppr = format!("{keep}{tabs}{rest}{}", w.fixed);
            if !ppr.is_empty() && !w.character {
                let _ = write!(s, "<w:pPr>{ppr}</w:pPr>");
            }
            // EG_RPrBase: the measured properties, then vertAlign.
            let rpr = style_rpr(&tp) + w.fixed_rpr;
            if !rpr.is_empty() {
                let _ = write!(s, "<w:rPr>{rpr}</w:rPr>");
            }
            s.push_str("</w:style>");
        }
        s
    }

    /// The `w:pPr` content of a style's properties `pp` (tabs, then
    /// spacing, ind and jc), all of them written.
    fn style_ppr(&self, pp: &Props) -> (String, String) {
        let mut tabs = String::new();
        if let Some(t) = pp.get("~tabs") {
            for (kind, leader, pos) in parse_tabs(t) {
                let leader = if leader == "none" {
                    String::new()
                } else {
                    format!(" w:leader=\"{leader}\"")
                };
                let _ = write!(
                    tabs,
                    "<w:tab w:val=\"{kind}\"{leader} w:pos=\"{}\"/>",
                    twips(pos)
                );
            }
            if !tabs.is_empty() {
                tabs = format!("<w:tabs>{tabs}</w:tabs>");
            }
        }
        let mut rest = String::new();
        let mut spacing = String::new();
        if let Some(v) = pp.get("fo:margin-top").and_then(|v| restyle::length(v)) {
            let _ = write!(spacing, " w:before=\"{}\"", twips(v));
        }
        if let Some(v) = pp.get("~line") {
            spacing.push_str(&line_attrs(v));
        }
        if !spacing.is_empty() {
            let _ = write!(rest, "<w:spacing{spacing}/>");
        }
        let mut ind = String::new();
        let len = |k: &str| pp.get(k).and_then(|v| restyle::length(v));
        if let Some(v) = len("fo:margin-left") {
            let _ = write!(ind, " w:left=\"{}\"", twips(v));
        }
        if let Some(v) = len("fo:margin-right") {
            let _ = write!(ind, " w:right=\"{}\"", twips(v));
        }
        if let Some(v) = len("fo:text-indent") {
            if v < 0.0 {
                let _ = write!(ind, " w:hanging=\"{}\"", twips(-v));
            } else {
                let _ = write!(ind, " w:firstLine=\"{}\"", twips(v));
            }
        }
        if !ind.is_empty() {
            let _ = write!(rest, "<w:ind{ind}/>");
        }
        if let Some(a) = pp.get("fo:text-align") {
            let _ = write!(rest, "<w:jc w:val=\"{}\"/>", jc(a));
        }
        (tabs, rest)
    }
}

/// A style's run properties (EG_RPrBase's order: rFonts, b, i, color,
/// sz, szCs).
fn style_rpr(tp: &Props) -> String {
    let mut p = String::new();
    if let Some(f) = tp.get("style:font-name") {
        let f = escape(f);
        let _ = write!(
            p,
            "<w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\" w:cs=\"{f}\"/>"
        );
    }
    match tp.get("fo:font-weight").map(String::as_str) {
        Some("bold") => p.push_str("<w:b/>"),
        Some(_) => p.push_str("<w:b w:val=\"0\"/>"),
        None => {}
    }
    match tp.get("fo:font-style").map(String::as_str) {
        Some("italic") => p.push_str("<w:i/>"),
        Some(_) => p.push_str("<w:i w:val=\"0\"/>"),
        None => {}
    }
    if let Some(c) = tp.get("fo:color") {
        let _ = write!(p, "<w:color w:val=\"{}\"/>", color(c));
    }
    if let Some(z) = tp.get("fo:font-size").and_then(|v| restyle::length(v)) {
        let hp = half_points(z).max(2);
        let _ = write!(p, "<w:sz w:val=\"{hp}\"/><w:szCs w:val=\"{hp}\"/>");
    }
    p
}

/// The attributes of `w:spacing` for a line height (`~line`).
fn line_attrs(v: &str) -> String {
    match v.split_once('=') {
        Some(("fo:line-height", h)) if h.ends_with('%') => {
            " w:line=\"240\" w:lineRule=\"auto\"".to_owned()
        }
        Some((k, h)) => {
            let rule = if k == "style:line-height-at-least" {
                "atLeast"
            } else {
                "exact"
            };
            format!(
                " w:line=\"{}\" w:lineRule=\"{rule}\"",
                twips(restyle::length(h).unwrap_or(12.0))
            )
        }
        None => String::new(),
    }
}

/// `w:jc`'s value of an alignment.
fn jc(align: &str) -> &'static str {
    match align {
        "center" => "center",
        "end" | "right" => "right",
        "justify" => "both",
        _ => "left",
    }
}

/// The tab stops of a `~tabs` property: kind, leader and position.
fn parse_tabs(t: &str) -> Vec<(String, String, f64)> {
    let attr = |s: &str, name: &str| {
        s.split(&format!("{name}=\""))
            .nth(1)
            .and_then(|r| r.split('"').next())
            .map(str::to_owned)
    };
    t.split("<style:tab-stop")
        .skip(1)
        .map(|s| {
            (
                attr(s, "kind").unwrap_or_else(|| "left".to_owned()),
                attr(s, "leader").unwrap_or_else(|| "none".to_owned()),
                attr(s, "style:position")
                    .and_then(|p| restyle::length(&p))
                    .unwrap_or(0.0),
            )
        })
        .collect()
}

/// The text properties most of the characters of `members`' runs have.
fn text_mode(members: &[&Seen]) -> Props {
    let mut weights: Vec<(Props, usize)> = Vec::new();
    for p in members {
        for (r, n) in &p.runs {
            match weights.iter_mut().find(|(k, _)| {
                k.len() == r.len()
                    && k.iter()
                        .all(|(a, v)| r.get(a).is_some_and(|w| same(a, v, w)))
            }) {
                Some((_, m)) => *m += n,
                None => weights.push((r.clone(), *n)),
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

    #[test]
    fn roles_and_their_word_styles() {
        assert_eq!(word_style("Heading_20_3"), "Heading3");
        assert_eq!(word_style("Contents_20_2"), "TOC2");
        assert_eq!(word_style("List_20_2"), "ListBullet2");
        assert_eq!(word_style("Numbering_20_1"), "ListNumber");
        assert_eq!(word_style("First_20_line_20_indent"), "BodyTextFirstIndent");
        assert_eq!(word_style("Figure"), "Caption");
        assert_eq!(word_style("Footnote"), "FootnoteText");
    }

    #[test]
    fn runs_against_their_style() {
        let body = |indent: f64| ParaStyle {
            parent: "Standard".to_owned(),
            align: "justify".to_owned(),
            indent,
            line: Some(12.0),
            ..ParaStyle::default()
        };
        let text = |family: &str, italic: bool| TextStyle {
            family: Some(family.to_owned()),
            size: Some(10.0),
            color: Some("#000000".to_owned()),
            italic,
            ..TextStyle::default()
        };
        let seen = vec![
            Seen {
                style: "BodyTextFirstIndent",
                para: para_props(&body(15.0), Some((0.0, 0.0, 15.0)), 0.0),
                runs: vec![
                    (text_props(&text("LM Roman 10", false)), 100),
                    (text_props(&text("LM Mono 10", false)), 5),
                ],
            },
            Seen {
                style: "BodyText",
                para: para_props(&body(0.0), Some((0.0, 0.0, 0.0)), 0.0),
                runs: vec![(text_props(&text("LM Roman 10", false)), 50)],
            },
        ];
        let roles = Roles::new(&seen, Some("LM Roman 10"), 10.0);
        // Body Text has the alignment and line height, First Indent the
        // indent only.
        let styles = roles.styles();
        assert!(styles.contains("w:styleId=\"BodyText\"><w:name w:val=\"Body Text\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"BodyText\"/><w:uiPriority w:val=\"99\"/><w:qFormat/><w:pPr><w:spacing w:line=\"240\" w:lineRule=\"exact\"/><w:jc w:val=\"both\"/></w:pPr></w:style>"), "{styles}");
        assert!(
            styles.contains("<w:pPr><w:ind w:firstLine=\"300\"/></w:pPr>"),
            "{styles}"
        );
        assert!(styles.contains("w:styleId=\"HTMLCode\"><w:name w:val=\"HTML Code\"/><w:basedOn w:val=\"DefaultParagraphFont\"/><w:uiPriority w:val=\"99\"/><w:unhideWhenUsed/><w:rPr><w:rFonts w:ascii=\"LM Mono 10\""), "{styles}");
        // A paragraph like its style's has nothing of its own; runs in
        // italics are Emphasis, in the typewriter font HTML Code.
        let own = roles.para_own(
            "BodyTextFirstIndent",
            &para_props(&body(15.0), Some((0.0, 0.0, 15.0)), 0.0),
        );
        assert!(own.is_empty(), "{own:?}");
        assert_eq!(
            roles.rpr("BodyText", &text("LM Roman 10", false), false, false),
            ""
        );
        assert_eq!(
            roles.rpr("BodyText", &text("LM Roman 10", true), false, false),
            "<w:rPr><w:rStyle w:val=\"Emphasis\"/></w:rPr>"
        );
        assert_eq!(
            roles.rpr("BodyText", &text("LM Mono 10", false), false, false),
            "<w:rPr><w:rStyle w:val=\"HTMLCode\"/></w:rPr>"
        );
    }
}
