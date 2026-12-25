//! The numbering of Word's lists (`word/numbering.xml`).

use std::fmt::Write as _;

use retex_flow::{Label, ListLevel, NumberFormat};

use crate::docx::W;
use crate::opc::XML_HEAD;
use crate::opc::units::twips;
use crate::styles::escape;

/// What gives the id of the picture bullet of a file, at a size.
type PicBullet<'a> = &'a mut dyn FnMut(&str, (f64, f64)) -> Option<usize>;

/// The definitions of a document's lists.
#[derive(Default)]
pub struct Numbering {
    /// The abstract definitions so far, one a list.
    abstracts: String,
    /// The lists (`w:num`): the abstract definition of each, and the level
    /// and the number that it starts at after a jump.
    lists: Vec<(usize, Option<(usize, u32)>)>,
}

impl Numbering {
    /// Adds a list with `levels`: an abstract definition and a list of its
    /// own, so that it counts from its own start. `pic_bullet` gives the
    /// ids of the picture bullets.
    pub fn list(&mut self, levels: &[ListLevel], pic_bullet: PicBullet) -> usize {
        let id = self.lists.len() + 1;
        self.lists.push((id, None));
        let _ = write!(
            self.abstracts,
            "<w:abstractNum w:abstractNumId=\"{id}\"><w:multiLevelType w:val=\"multilevel\"/>"
        );
        for level in 0..9 {
            let (left, hanging) = level_indent(levels.get(level), level);
            let mut pic = None;
            let (start, fmt, text) = match levels.get(level).map(|l| &l.label) {
                Some(Label::Number {
                    format,
                    prefix,
                    suffix,
                    start,
                }) => (
                    *start,
                    match format {
                        NumberFormat::LowerAlpha => "lowerLetter",
                        NumberFormat::UpperAlpha => "upperLetter",
                        NumberFormat::LowerRoman => "lowerRoman",
                        NumberFormat::UpperRoman => "upperRoman",
                        NumberFormat::Arabic => "decimal",
                    },
                    format!("{prefix}%{}{suffix}", level + 1),
                ),
                Some(Label::Bullet(c)) => (1, "bullet", c.clone()),
                Some(Label::Image(file, size)) => {
                    pic = pic_bullet(file, *size);
                    (1, "bullet", "\u{2022}".to_owned())
                }
                None => (1, "bullet", "\u{2022}".to_owned()),
            };
            let pic = pic.map_or(String::new(), |id| {
                format!("<w:lvlPicBulletId w:val=\"{id}\"/>")
            });
            // CT_Lvl: start, numFmt, lvlText, lvlPicBulletId, lvlJc, pPr,
            // in this order.
            let _ = write!(
                self.abstracts,
                "<w:lvl w:ilvl=\"{level}\"><w:start w:val=\"{start}\"/><w:numFmt w:val=\"{fmt}\"/>\
                 <w:lvlText w:val=\"{}\"/>{pic}<w:lvlJc w:val=\"left\"/>\
                 <w:pPr><w:ind w:left=\"{}\" w:hanging=\"{}\"/></w:pPr></w:lvl>",
                escape(&text),
                twips(left),
                twips(hanging)
            );
        }
        self.abstracts.push_str("</w:abstractNum>");
        id
    }

    /// The list that continues list `num` with `value` at `level`.
    pub fn restarted(&mut self, num: usize, level: usize, value: u32) -> usize {
        self.lists
            .push((self.lists[num - 1].0, Some((level, value))));
        self.lists.len()
    }

    /// The part, with the picture bullets `pics`: none without lists.
    pub fn xml(&self, pics: &str) -> Option<String> {
        if self.lists.is_empty() {
            return None;
        }
        // CT_Numbering: the abstract definitions, then the lists.
        let ns = if pics.is_empty() {
            W.to_owned()
        } else {
            format!(
                "{W} xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\""
            )
        };
        let mut n = format!("{XML_HEAD}<w:numbering {ns}>{pics}{}", self.abstracts);
        for (id, (of, start)) in (1..).zip(&self.lists) {
            let start = start.map_or(String::new(), |(level, v)| {
                format!(
                    "<w:lvlOverride w:ilvl=\"{level}\"><w:startOverride w:val=\"{v}\"/></w:lvlOverride>"
                )
            });
            let _ = write!(
                n,
                "<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"{of}\"/>{start}</w:num>"
            );
        }
        n.push_str("</w:numbering>\n");
        Some(n)
    }
}

/// A list level's left margin and the hanging width of its labels.
pub fn level_indent(at: Option<&ListLevel>, level: usize) -> (f64, f64) {
    match at {
        Some(i) if i.width > 0.0 || i.before > 0.0 => {
            let label = if i.width > 0.0 { i.width } else { 18.0 };
            (i.before + label, label)
        }
        _ => (18.0 * (level as f64 + 1.0), 18.0),
    }
}
