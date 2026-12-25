//! The formulas of the pages whose structure is known, for the readers of
//! [`crate::flow`].

use retex_flow::Formula;
use retex_flow::math::{Math, is_symbol, letters};

use crate::collect::Node;
use crate::para::Styles;

/// The attribute that tells [`crate::flow`] which of [`crate::build::Built::formulas`]
/// a span or a picture belongs to. Not in the ODT output.
pub const FORMULA: &str = "retex-formula";

/// The formula of sequence `n` on page `page`: its number in
/// [`Styles::formulas`], if its structure is known and has the letters
/// that the page shows.
pub fn formula_of(n: &Node, page: usize, styles: &mut Styles) -> Option<usize> {
    if styles.indexes {
        return None;
    }
    if let Some(k) = styles.formula_of.get(&(page, n.id)) {
        return *k;
    }
    let runs = n.runs();
    let read = || {
        let math = Math::read(n.mark.prop("F")?)?;
        let mut drawn = Vec::new();
        for r in &runs {
            let codes = r.codes.iter().copied().chain(std::iter::repeat(u32::MAX));
            let text: String = r
                .text
                .chars()
                .zip(codes)
                .filter(|&(_, code)| !is_symbol(&r.font, code))
                .map(|(c, _)| c)
                .collect();
            drawn.extend(letters(&text));
        }
        drawn.sort_unstable();
        (drawn == math.letters()).then_some(math)
    };
    let k = read().map(|math| {
        let color = runs.first().map(|r| crate::styles::hex(r.color));
        styles.formulas.push(Formula {
            math,
            block: n.role == "mathd",
            size: runs.iter().map(|r| r.size).fold(0.0, f64::max),
            color: color.filter(|c| {
                c != "#000000" && runs.iter().all(|r| crate::styles::hex(r.color) == *c)
            }),
            shown: Vec::new(),
        });
        styles.formulas.len() - 1
    });
    styles.formula_of.insert((page, n.id), k);
    k
}
