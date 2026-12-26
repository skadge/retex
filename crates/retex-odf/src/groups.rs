//! The groups of a document's blocks: floats, the abstract, quotations and
//! code.

use retex_flow::{
    Align, Block, Group, GroupKind, Heading, Inline, List, Para, ParaStyle, Role, TextStyle,
};

/// `blocks` with those that belong together in groups, `styles` the styles
/// of their paragraphs, `texts` those of the text.
pub fn group(blocks: Vec<Block>, styles: &[ParaStyle], texts: &[TextStyle]) -> Vec<Block> {
    let mut blocks = blocks;
    for b in &mut blocks {
        inner(b, styles, texts);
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
    out.into_iter()
        .flat_map(|b| match b {
            Block::Group(g) if g.kind == GroupKind::Code => listings(g.blocks, styles, texts),
            b => vec![b],
        })
        .collect()
}

/// The groups of the lines of code `lines`: a listing each.
fn listings(lines: Vec<Block>, styles: &[ParaStyle], texts: &[TextStyle]) -> Vec<Block> {
    let gaps = blank_lines(&lines, styles, texts);
    let mut out: Vec<Vec<Block>> = Vec::new();
    for (line, gap) in lines.into_iter().zip(gaps) {
        match out.last_mut() {
            Some(l) if gap.is_some() => l.push(line),
            _ => out.push(vec![line]),
        }
    }
    let kind = GroupKind::Code;
    out.into_iter()
        .map(|blocks| {
            Block::Group(Group {
                kind: kind.clone(),
                blocks,
            })
        })
        .collect()
}

/// The blank lines above each of the lines of code `lines`, from the space
/// there; none where it is not that of lines (another listing). The first
/// has no space.
pub fn blank_lines(
    lines: &[Block],
    styles: &[ParaStyle],
    texts: &[TextStyle],
) -> Vec<Option<usize>> {
    // The space above a line, and the size of its text.
    let of = |b: &Block| {
        let Block::Para(p) = b else {
            return (0.0, 0.0);
        };
        let size = p.content.iter().filter_map(|i| match i {
            Inline::Text(_, s) => texts.get(*s)?.size,
            _ => None,
        });
        let space = styles.get(p.style).map_or(0.0, |s| s.margin_top);
        (space, size.fold(0.0, f64::max))
    };
    let lines: Vec<(f64, f64)> = lines.iter().map(of).collect();
    let size = lines.iter().map(|l| l.1).fold(1.0, f64::max);
    // The lines may all be further apart than their size asks for.
    let mut spaces: Vec<f64> = lines.iter().skip(1).map(|l| l.0).collect();
    spaces.sort_by(f64::total_cmp);
    let usual = spaces.get(spaces.len() / 2).copied();
    let usual = usual.filter(|s| *s < 0.7 * size).unwrap_or(0.0);
    let line = 1.2 * size + usual;
    lines
        .iter()
        .enumerate()
        .map(|(k, l)| {
            let extra = if k == 0 {
                0.0
            } else {
                ((l.0 - usual) / line).max(0.0)
            };
            let whole = extra.round();
            ((extra - whole).abs() < 0.15).then_some(whole.clamp(0.0, 20.0) as usize)
        })
        .collect()
}

/// Groups the blocks in `b`: of a list's items, a table's cells, a group,
/// the notes of a line.
fn inner(b: &mut Block, styles: &[ParaStyle], texts: &[TextStyle]) {
    let go = |blocks: &mut Vec<Block>| *blocks = group(std::mem::take(blocks), styles, texts);
    match b {
        Block::Para(Para { content, .. }) | Block::Heading(Heading { content, .. }) => {
            notes(content, styles, texts);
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

fn notes(line: &mut [Inline], styles: &[ParaStyle], texts: &[TextStyle]) {
    for i in line {
        match i {
            Inline::Note(n) => n.blocks = group(std::mem::take(&mut n.blocks), styles, texts),
            Inline::Link(_, l) | Inline::Field(_, l) => notes(l, styles, texts),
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
