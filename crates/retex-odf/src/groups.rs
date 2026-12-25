//! The groups of a document's blocks: floats, the abstract, quotations and
//! code.

use retex_flow::{Align, Block, Group, GroupKind, Heading, Inline, List, Para, ParaStyle, Role};

/// `blocks` with those that belong together in groups, `styles` the styles
/// of their paragraphs.
pub fn group(blocks: Vec<Block>, styles: &[ParaStyle]) -> Vec<Block> {
    let mut blocks = blocks;
    for b in &mut blocks {
        inner(b, styles);
    }
    abstract_heading(&mut blocks, styles);
    let mut out = Vec::with_capacity(blocks.len());
    let mut rest = blocks.into_iter().peekable();
    while let Some(b) = rest.next() {
        // A float: blocks kept together, with a caption.
        let mut run = vec![b];
        while run.last().is_some_and(|b| keep(b, styles))
            && let Some(next) = rest.next()
        {
            run.push(next);
        }
        let sequence = run.iter().find_map(caption);
        if run.len() > 1
            && let Some(sequence) = sequence
        {
            let kind = sequence.map_or("float".to_owned(), str::to_lowercase);
            out.push(Block::Group(Group {
                kind: GroupKind::Float(kind),
                blocks: run,
            }));
            continue;
        }
        for b in run {
            // Consecutive paragraphs of these roles.
            let Some(kind) = kind_of(&b) else {
                out.push(b);
                continue;
            };
            match out.last_mut() {
                Some(Block::Group(g)) if g.kind == kind => g.blocks.push(b),
                _ => out.push(Block::Group(Group {
                    kind,
                    blocks: vec![b],
                })),
            }
        }
    }
    out
}

/// Groups the blocks in `b`: of a list's items, a table's cells, a group,
/// the notes of a line.
fn inner(b: &mut Block, styles: &[ParaStyle]) {
    let go = |blocks: &mut Vec<Block>| *blocks = group(std::mem::take(blocks), styles);
    match b {
        Block::Para(Para { content, .. }) | Block::Heading(Heading { content, .. }) => {
            notes(content, styles);
        }
        Block::List(List { items, .. }) => items.iter_mut().for_each(|i| go(&mut i.blocks)),
        Block::Table(t) => {
            let cells = t.rows.iter_mut().flat_map(|r| &mut r.cells);
            cells.for_each(|c| go(&mut c.blocks));
        }
        // (A table of contents has its heading and entries only.)
        Block::Group(g) if matches!(g.kind, GroupKind::Contents(_)) => {}
        Block::Group(g) => go(&mut g.blocks),
    }
}

fn notes(line: &mut [Inline], styles: &[ParaStyle]) {
    for i in line {
        match i {
            Inline::Note(n) => n.blocks = group(std::mem::take(&mut n.blocks), styles),
            Inline::Link(_, l) | Inline::Field(_, l) => notes(l, styles),
            _ => {}
        }
    }
}

/// The role of the abstract's heading: a centred paragraph just before the
/// abstract's.
fn abstract_heading(blocks: &mut [Block], styles: &[ParaStyle]) {
    for k in 1..blocks.len() {
        let (before, after) = blocks.split_at_mut(k);
        if let (Some(Block::Para(p)), Some(Block::Para(next))) = (before.last_mut(), after.first())
            && p.role == Role::Body
            && next.role == Role::Abstract
            && styles[p.style].align == Align::Center
        {
            p.role = Role::AbstractHeading;
        }
    }
}

/// Whether a block is kept with the next (a float's part).
fn keep(b: &Block, styles: &[ParaStyle]) -> bool {
    match b {
        Block::Para(Para { style, .. }) | Block::Heading(Heading { style, .. }) => {
            styles[*style].keep
        }
        Block::Table(t) => t.keep,
        Block::Group(Group {
            kind: GroupKind::Box(_),
            blocks,
        }) => blocks.last().is_some_and(|b| keep(b, styles)),
        Block::List(_) | Block::Group(_) => false,
    }
}

/// The sequence of a caption, if `b` is one.
fn caption(b: &Block) -> Option<Option<&str>> {
    match b {
        Block::Para(Para {
            role: Role::Caption(s),
            ..
        }) => Some(s.as_deref()),
        _ => None,
    }
}

/// The group that a paragraph is in for its role.
fn kind_of(b: &Block) -> Option<GroupKind> {
    let Block::Para(p) = b else { return None };
    match p.role {
        Role::AbstractHeading | Role::Abstract => Some(GroupKind::Abstract),
        Role::Quotation => Some(GroupKind::Quotation),
        Role::Code => Some(GroupKind::Code),
        _ => None,
    }
}
