//! The formulas of the pages whose structure is known.

use retex_flow::math::{Math, is_symbol, letters};
use retex_flow::{Block, Formula, Inline, PictureKind, TextStyle};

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

/// The size of the text of formula `f` in `line`: that of the largest of
/// its letters, or, where all are those of a fraction in a line, that of
/// the text of the line.
pub fn text_size(f: &Formula, line: &[Inline], styles: &[TextStyle]) -> f64 {
    if f.math.has_full_size() {
        return f.size;
    }
    let around = line.iter().find_map(|i| match i {
        Inline::Text(t, s) if !t.trim().is_empty() => styles.get(*s)?.size,
        _ => None,
    });
    // (TeX's sizes for fractions in 10pt text: 7pt.)
    around.unwrap_or(f.size / 0.7)
}

/// Whether `f` is shown by pictures: one shown as text can be edited as it
/// is.
pub fn has_picture(f: &Formula) -> bool {
    f.shown.iter().any(|i| matches!(i, Inline::Picture(_)))
}

/// Whether one picture shows `f`, which can stand for it until it is
/// edited: not a formula that TeX broke into lines.
pub fn one_picture(f: &Formula) -> bool {
    let mut pictures = 0;
    f.shown.iter().all(|i| match i {
        Inline::Picture(_) => {
            pictures += 1;
            true
        }
        Inline::Text(t, _) => t.trim().is_empty(),
        _ => false,
    }) && pictures == 1
}

/// What tells the user which formulas of the document are pictures and why,
/// if some are.
pub fn pictures_note(blocks: &[Block]) -> Option<String> {
    let mut c = Count::default();
    c.blocks(blocks);
    if c.pictures == 0 {
        return None;
    }
    let (are, they) = match c.pictures {
        1 => ("formula is a picture", "it"),
        _ => ("formulas are pictures", "them"),
    };
    let mut note = format!(
        "{} {are}, which a word processor cannot edit: there is no equivalent for {they}, \
         or none that retex knows",
        c.pictures
    );
    if !c.pages.is_empty() {
        let shown = c.pages.len().min(8);
        note.push_str(&format!(
            " (page{} {}{})",
            if c.pages.len() == 1 { "" } else { "s" },
            c.pages[..shown].join(", "),
            if shown < c.pages.len() { ", ..." } else { "" }
        ));
    }
    Some(note)
}

/// The formulas that are pictures, and the pages they are on.
#[derive(Default)]
struct Count {
    pictures: usize,
    page: Option<String>,
    pages: Vec<String>,
}

impl Count {
    fn blocks(&mut self, blocks: &[Block]) {
        for b in blocks {
            match b {
                Block::Para(p) => self.line(&p.content),
                Block::Heading(h) => self.line(&h.content),
                Block::List(l) => l.items.iter().for_each(|i| self.blocks(&i.blocks)),
                Block::Table(t) => {
                    let cells = t.rows.iter().flat_map(|r| &r.cells);
                    cells.for_each(|c| self.blocks(&c.blocks));
                }
                Block::Group(g) => self.blocks(&g.blocks),
            }
        }
    }

    fn line(&mut self, line: &[Inline]) {
        for i in line {
            match i {
                Inline::Page(p) => self.page = Some(p.clone()),
                Inline::Picture(p) if matches!(p.kind, PictureKind::Formula { .. }) => {
                    self.pictures += 1;
                    if let Some(p) = &self.page
                        && !self.pages.contains(p)
                    {
                        self.pages.push(p.clone());
                    }
                }
                Inline::Link(_, l) | Inline::Field(_, l) => self.line(l),
                Inline::Note(n) => self.blocks(&n.blocks),
                _ => {}
            }
        }
    }
}
