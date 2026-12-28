//! The formulas of the pages whose structure is known.

use retex_flow::math::{Math, is_symbol, letters};
use retex_flow::{Formula, Inline};

use crate::collect::Node;
use crate::store::Store;

/// The formula of sequence `n` on page `page`: its number in
/// [`Store::formulas`], if its structure is known and has the letters
/// that the page shows.
pub fn formula_of(n: &Node, page: usize, store: &mut Store) -> Option<usize> {
    if let Some(k) = store.formula_of.get(&(page, n.id)) {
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
    let number = store.formulas.len();
    let k = read().map(|math| {
        let color = runs.first().map(|r| crate::styles::hex(r.color));
        store.formulas.push(Formula {
            number,
            math,
            block: n.role == "mathd",
            size: runs.iter().map(|r| r.size).fold(0.0, f64::max),
            color: color.filter(|c| {
                c != "#000000" && runs.iter().all(|r| crate::styles::hex(r.color) == *c)
            }),
            shown: Vec::new(),
        });
        number
    });
    store.formula_of.insert((page, n.id), k);
    k
}

/// Formula `k` of the document, shown as `shown`.
pub fn shown_formula(k: usize, shown: Vec<Inline>, store: &Store) -> Inline {
    Inline::Formula(Box::new(Formula {
        shown,
        ..store.formulas[k].clone()
    }))
}
