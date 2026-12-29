//! The styles of the DOCX writer: Word's built-in styles for the roles
//! of the paragraphs and runs, with the formatting most of each role's
//! paragraphs and runs have, and what a paragraph or a run has of its
//! own against its style (see `roles.rs`; the ODT writer has the same
//! roles, in `odtstyles.rs`).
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

use std::fmt::Write as _;

use crate::opc::units::{color, half_points, twips};
use crate::roles::{Key, Props, Roles, Seen, Value, text_props, typewriter};
use crate::styles::escape;
use retex_flow::{Case, Leader, TabKind, TabStop, TextStyle};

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
            ..para("EndnoteText", "endnote text", Some("Normal"))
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
        WStyle {
            gallery: false,
            fixed_rpr: "<w:vertAlign w:val=\"superscript\"/>",
            ..character("EndnoteReference", "endnote reference", 99)
        },
    ]);
    t
}

/// The style of a heading of `level` (1 for the top).
pub fn heading(level: usize) -> &'static str {
    HEADINGS[level.clamp(1, 9) - 1]
}

/// The Word style of a role of the ODT (see [`crate::odtstyles::role_style`]).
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
        "Endnote" => "EndnoteText",
        "Header" => "Header",
        "Footer" => "Footer",
        "Contents_20_Heading" => "TOCHeading",
        "Figure_20_Index_20_1" | "Table_20_Index_20_1" | "Index" => "TableofFigures",
        _ => "Normal",
    }
}

/// The styles of the document.
#[derive(Default)]
pub struct WordStyles {
    pub roles: Roles,
    /// The typewriter font of `HTML Code`.
    source: Option<String>,
}

impl WordStyles {
    /// The styles of the paragraphs `seen`, the text's main family and
    /// size the document's defaults.
    pub fn new(seen: &[Seen], family: Option<&str>, size: f64) -> WordStyles {
        let word = |w: &str| Value::Word(w.to_owned());
        let mut defaults = Props::from([
            (Key::Size, Value::Length(crate::styles::thousandth(size))),
            (Key::Color, word("#000000")),
        ]);
        if let Some(f) = family {
            defaults.insert(Key::Font, word(f));
        }
        let tree: Vec<_> = tree().iter().map(|s| (s.id, s.based)).collect();
        let mut roles = Roles::new(&tree, seen, &[], defaults);
        let runs = seen.iter().flat_map(|p| &p.runs);
        let source = typewriter(runs.map(|r| (&r.0, r.1)));
        if let Some(f) = &source {
            roles.set_text("HTMLCode", Props::from([(Key::Font, word(f))]));
        }
        roles.set_text("Emphasis", Props::from([(Key::Slant, word("italic"))]));
        roles.set_text("Strong", Props::from([(Key::Weight, word("bold"))]));
        WordStyles { roles, source }
    }

    /// The `w:pPr` content of a paragraph of style `style` whose own
    /// properties are `own` (from [`Roles::para_own`]), but for the
    /// style itself, in the schema's order from `w:tabs` (CT_PPrBase:
    /// tabs, spacing, ind, jc): the tab stops and the rest.
    pub fn ppr(&self, style: &str, own: &Props) -> (String, String) {
        let mut tabs = String::new();
        if let Some(Value::Tabs(t)) = own.get(&Key::Tabs) {
            // The style's tab stops cleared, then the paragraph's.
            if let Some(Value::Tabs(old)) = self.roles.resolve(Some(style), Key::Tabs) {
                for t in old {
                    let _ = write!(
                        tabs,
                        "<w:tab w:val=\"clear\" w:pos=\"{}\"/>",
                        twips(t.position)
                    );
                }
            }
            tabs.push_str(&tab_stops(t));
        }
        (tabs_element(tabs), spacing_ind_jc(own))
    }

    /// The `w:rPr` of a run of text style `s` in a paragraph of style
    /// `style`: a character style for what differs by the italic shape,
    /// the bold weight or the typewriter font (`direct`: the run's own,
    /// unicode-math's letters, which are no emphasis), and the
    /// properties that differ; `link`: in a link to a URL.
    pub fn rpr(&self, style: &str, s: &TextStyle, direct: bool, link: bool) -> String {
        let differing = self.roles.text_own(style, &text_props(s));
        let differs = |k: Key| differing.contains_key(&k);
        let mut family = differs(Key::Font);
        let mut bold = differs(Key::Weight);
        let mut italic = differs(Key::Slant);
        let size = differs(Key::Size);
        let colour = differs(Key::Color);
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
        // position, sz, szCs, u, bdr, rtl, in this order; bCs and iCs (for
        // right-to-left text) after b and i.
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
            if s.rtl && s.bold {
                p.push_str("<w:bCs/>");
            }
        }
        if italic {
            p.push_str(if s.italic {
                "<w:i/>"
            } else {
                "<w:i w:val=\"0\"/>"
            });
            if s.rtl && s.italic {
                p.push_str("<w:iCs/>");
            }
        }
        if s.case == Some(Case::Upper) {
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
        if let Some(b) = &s.border {
            if b.width > 0.0 {
                let _ = write!(
                    p,
                    "<w:bdr w:val=\"single\" w:sz=\"{}\" w:space=\"{}\" w:color=\"{}\"/>",
                    ((b.width * 8.0).round() as i64).clamp(2, 96),
                    (b.padding.round() as i64).clamp(0, 31),
                    color(&b.color)
                );
            }
            if let Some(back) = &b.background {
                let back = color(back);
                let _ = write!(
                    p,
                    "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{back}\"/>"
                );
            }
        }
        if s.rtl {
            p.push_str("<w:rtl/>");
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
            let (pp, tp) = self.roles.written(w.id);
            let tabs = match pp.get(&Key::Tabs) {
                Some(Value::Tabs(t)) => tabs_element(tab_stops(t)),
                _ => String::new(),
            };
            let rest = spacing_ind_jc(&pp);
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
}

/// Tab stops as `w:tab` elements.
fn tab_stops(tabs: &[TabStop]) -> String {
    let mut out = String::new();
    for t in tabs {
        let kind = match t.kind {
            TabKind::Left => "left",
            TabKind::Center => "center",
            TabKind::Right => "right",
        };
        let leader = match t.leader {
            Leader::Line => " w:leader=\"underscore\"",
            Leader::Dots => " w:leader=\"dot\"",
            Leader::None => "",
        };
        let _ = write!(
            out,
            "<w:tab w:val=\"{kind}\"{leader} w:pos=\"{}\"/>",
            twips(t.position)
        );
    }
    out
}

/// `w:tabs` of the tab stops `tabs`; nothing without them.
fn tabs_element(tabs: String) -> String {
    if tabs.is_empty() {
        return tabs;
    }
    format!("<w:tabs>{tabs}</w:tabs>")
}

/// `w:spacing`, `w:ind` and `w:jc` of the properties `props`.
fn spacing_ind_jc(props: &Props) -> String {
    let mut out = String::new();
    let len = |k: Key| props.get(&k).and_then(Value::length);
    let mut spacing = String::new();
    if let Some(v) = len(Key::Above) {
        let _ = write!(spacing, " w:before=\"{}\"", twips(v));
    }
    match props.get(&Key::Line) {
        Some(Value::Line(Some((v, at_least)))) => {
            let rule = if *at_least { "atLeast" } else { "exact" };
            let _ = write!(spacing, " w:line=\"{}\" w:lineRule=\"{rule}\"", twips(*v));
        }
        Some(_) => spacing.push_str(" w:line=\"240\" w:lineRule=\"auto\""),
        None => {}
    }
    if !spacing.is_empty() {
        let _ = write!(out, "<w:spacing{spacing}/>");
    }
    let mut ind = String::new();
    if let Some(v) = len(Key::Left) {
        let _ = write!(ind, " w:left=\"{}\"", twips(v));
    }
    if let Some(v) = len(Key::Right) {
        let _ = write!(ind, " w:right=\"{}\"", twips(v));
    }
    if let Some(v) = len(Key::Indent) {
        let _ = if v < 0.0 {
            write!(ind, " w:hanging=\"{}\"", twips(-v))
        } else {
            write!(ind, " w:firstLine=\"{}\"", twips(v))
        };
    }
    if !ind.is_empty() {
        let _ = write!(out, "<w:ind{ind}/>");
    }
    if let Some(a) = props.get(&Key::Align) {
        let _ = write!(out, "<w:jc w:val=\"{}\"/>", jc(a.word()));
    }
    out
}

/// A style's run properties (EG_RPrBase's order: rFonts, b, i, color,
/// sz, szCs).
fn style_rpr(tp: &Props) -> String {
    let mut p = String::new();
    let word = |k: Key| tp.get(&k).map(Value::word);
    if let Some(f) = word(Key::Font) {
        let f = escape(f);
        let _ = write!(
            p,
            "<w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\" w:cs=\"{f}\"/>"
        );
    }
    match word(Key::Weight) {
        Some("bold") => p.push_str("<w:b/>"),
        Some(_) => p.push_str("<w:b w:val=\"0\"/>"),
        None => {}
    }
    match word(Key::Slant) {
        Some("italic") => p.push_str("<w:i/>"),
        Some(_) => p.push_str("<w:i w:val=\"0\"/>"),
        None => {}
    }
    if let Some(c) = word(Key::Color) {
        let _ = write!(p, "<w:color w:val=\"{}\"/>", color(c));
    }
    if let Some(z) = tp.get(&Key::Size).and_then(Value::length) {
        let hp = half_points(z).max(2);
        let _ = write!(p, "<w:sz w:val=\"{hp}\"/><w:szCs w:val=\"{hp}\"/>");
    }
    p
}

/// `w:jc`'s value of an alignment.
fn jc(align: &str) -> &'static str {
    match align {
        "center" => "center",
        "end" => "right",
        "justify" => "both",
        _ => "left",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roles::{margins, para_props};
    use retex_flow::{Align, Line, ParaStyle};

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
            align: Align::Justify,
            indent,
            line: Some(Line::Exactly(12.0)),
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
                para: para_props(&body(15.0), Some(margins(&body(15.0))), 0.0),
                runs: vec![
                    (text_props(&text("LM Roman 10", false)), 100),
                    (text_props(&text("LM Mono 10", false)), 5),
                ],
            },
            Seen {
                style: "BodyText",
                para: para_props(&body(0.0), Some(margins(&body(0.0))), 0.0),
                runs: vec![(text_props(&text("LM Roman 10", false)), 50)],
            },
        ];
        let roles = WordStyles::new(&seen, Some("LM Roman 10"), 10.0);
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
        let own = roles.roles.para_own(
            "BodyTextFirstIndent",
            &para_props(&body(15.0), Some(margins(&body(15.0))), 0.0),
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
