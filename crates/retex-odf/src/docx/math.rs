//! The formulas of a DOCX, as Office Math (`retex_flow::math` has their
//! structure and its markup).

use std::fmt::Write as _;

use super::Docx;
use crate::formulas::text_size;
use retex_flow::math::Node;
use retex_flow::{Align, Formula, Inline, ParaStyle, TextStyle};

/// The font of the formulas, which Word has.
const MATH_FONT: &str = "Cambria Math";

/// `l` with the cells of a row of `align`, which are formulas of their own
/// with a space between them, as one formula; `None` without such a row.
pub fn joined_rows(l: &[Inline]) -> Option<Vec<Inline>> {
    let cell = |i: &Inline| matches!(i, Inline::Formula(f) if f.math.display && !f.block);
    if l.iter().filter(|i| cell(i)).count() < 2 {
        return None;
    }
    let mut out: Vec<Inline> = Vec::new();
    for i in l {
        if let Inline::Formula(f) = i
            && cell(i)
        {
            let at = out
                .iter()
                .rposition(|i| !matches!(i, Inline::Text(t, _) if t.trim().is_empty()));
            if let Some(at) = at
                && cell(&out[at])
            {
                out.truncate(at + 1);
                if let Some(Inline::Formula(row)) = out.last_mut() {
                    let first = std::mem::replace(&mut row.math.root, Node::Row(Vec::new()));
                    row.math.root = Node::Row(
                        [first, f.math.root.clone()]
                            .into_iter()
                            .flat_map(parts)
                            .collect(),
                    );
                    row.shown.extend(f.shown.iter().cloned());
                }
                continue;
            }
        }
        out.push(i.clone());
    }
    Some(out)
}

/// The parts of a row.
fn parts(n: Node) -> Vec<Node> {
    match n {
        Node::Row(l) => l,
        n => vec![n],
    }
}

/// The displayed formula that is all of `l`, but for anchors and spaces.
pub fn alone(l: &[Inline]) -> Option<&Formula> {
    let mut formulas = l.iter().filter(|i| match i {
        Inline::Anchor(_) | Inline::Page(_) => false,
        Inline::Text(t, _) => !t.trim().is_empty(),
        _ => true,
    });
    match (formulas.next(), formulas.next()) {
        (Some(Inline::Formula(f)), None) if f.block || f.math.display => Some(f),
        _ => None,
    }
}

impl Docx<'_> {
    /// A formula in a line, with the spaces at its ends.
    pub fn formula(&mut self, out: &mut String, f: &Formula, line: &[Inline]) {
        const SPACE: &str = "<w:r><w:t xml:space=\"preserve\"> </w:t></w:r>";
        let space =
            |i: Option<&Inline>| matches!(i, Some(Inline::Text(t, _)) if t.trim().is_empty());
        if space(f.shown.first()) {
            out.push_str(SPACE);
        }
        let math = self.math(f, line);
        out.push_str(&math);
        for i in &f.shown {
            if matches!(i, Inline::Note(_) | Inline::Anchor(_)) {
                self.inlines(out, std::slice::from_ref(i));
            }
        }
        if space(f.shown.last()) {
            out.push_str(SPACE);
        }
    }

    /// Formula `f` of `line`, in the size and the colour that its paragraph
    /// does not have. Word sets formulas in fonts for mathematics only.
    fn math(&self, f: &Formula, line: &[Inline]) -> String {
        let style = TextStyle {
            size: Some(text_size(f, line, &self.flow.text_styles)),
            color: f.color.clone(),
            ..TextStyle::default()
        };
        let own = self.styles.rpr(self.style, &style, true, false);
        let own = own
            .trim_start_matches("<w:rPr>")
            .trim_end_matches("</w:rPr>");
        format!(
            "<m:oMath>{}</m:oMath>",
            f.math.omml(&format!(
                "<w:rFonts w:ascii=\"{MATH_FONT}\" w:hAnsi=\"{MATH_FONT}\"/>{own}"
            ))
        )
    }

    /// A paragraph of displayed formula `f` alone, but for anchors: Word
    /// sets it in display style.
    pub fn math_paragraph(&mut self, out: &mut String, st: &ParaStyle, l: &[Inline], f: &Formula) {
        let side = match st.align {
            Align::Center => "center",
            Align::End => "right",
            _ => "left",
        };
        let math = self.math(f, l);
        let _ = write!(
            out,
            "<m:oMathPara><m:oMathParaPr><m:jc m:val=\"{side}\"/></m:oMathParaPr>{math}</m:oMathPara>"
        );
        for i in l.iter().chain(&f.shown) {
            if matches!(i, Inline::Note(_) | Inline::Anchor(_)) {
                self.inlines(out, std::slice::from_ref(i));
            }
        }
    }
}
