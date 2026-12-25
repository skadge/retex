//! The document for a format whose paragraphs hold all of a box: its rules,
//! its background and the space beside it (ODF's and Word's paragraph
//! borders).

use std::collections::HashMap;

use retex_flow::{
    Block, Flow, Frame, Group, GroupKind, Heading, Inline, List, Para, ParaId, ParaStyle,
};

use crate::styles::thousandth;

/// The frame of a box as one of its paragraphs draws it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParaFrame {
    /// The thickness and the colour of the rules (top, bottom, left,
    /// right).
    pub rules: [Option<(f64, String)>; 4],
    /// The space between them and the text: above for the box's first
    /// paragraph, below for its last.
    pub padding: [f64; 4],
    pub background: Option<String>,
    /// Whether it ends the box.
    pub last: bool,
}

impl ParaFrame {
    /// The frame `f` around a paragraph (`title`: of its title; `first`,
    /// `last`: whether it starts or ends the box).
    fn new(f: &Frame, title: bool, first: bool, last: bool) -> ParaFrame {
        let (pad, background) = if title {
            (f.title_padding, &f.title_background)
        } else {
            (f.padding, &f.background)
        };
        let color = f.rule_color.as_deref().unwrap_or("#000000");
        ParaFrame {
            rules: f.rules.map(|w| (w > 0.0).then(|| (w, color.to_owned()))),
            padding: [
                if first || title { pad[0] } else { 0.0 },
                if last || title { pad[1] } else { 0.0 },
                pad[2],
                pad[3],
            ],
            background: background.clone(),
            last,
        }
    }
}

/// The frames of the paragraphs of boxes, by their styles.
pub type Frames = HashMap<ParaId, ParaFrame>;

/// `flow` without its groups but columns and tables of contents: the
/// paragraphs of its boxes have styles of their own, whose margins include
/// the box's, and frames.
pub fn flat(mut flow: Flow) -> (Flow, Frames) {
    let mut f = Flat {
        styles: std::mem::take(&mut flow.para_styles),
        frames: Frames::new(),
        made: HashMap::new(),
        boxes: 0,
    };
    flow.blocks = f.blocks(std::mem::take(&mut flow.blocks), (0.0, 0.0));
    flow.para_styles = f.styles;
    (flow, f.frames)
}

/// A paragraph of a box: its style, the box, whether it is of the title,
/// the first, the last.
type Boxed = (ParaId, usize, bool, bool, bool);

struct Flat {
    styles: Vec<ParaStyle>,
    frames: Frames,
    /// The styles made for the paragraphs of boxes.
    made: HashMap<Boxed, ParaId>,
    /// The boxes so far.
    boxes: usize,
}

impl Flat {
    /// `blocks` flat, `outer` from the column's edges.
    fn blocks(&mut self, blocks: Vec<Block>, outer: (f64, f64)) -> Vec<Block> {
        let mut out = Vec::with_capacity(blocks.len());
        for b in blocks {
            match b {
                Block::Group(Group { kind, blocks }) => match kind {
                    GroupKind::Columns { .. } | GroupKind::Contents(_) => {
                        let blocks = self.blocks(blocks, outer);
                        out.push(Block::Group(Group { kind, blocks }));
                    }
                    GroupKind::Box(frame) => out.extend(self.boxed(&frame, blocks, outer)),
                    GroupKind::Float(_)
                    | GroupKind::BoxTitle
                    | GroupKind::Abstract
                    | GroupKind::Quotation
                    | GroupKind::Code => out.extend(self.blocks(blocks, outer)),
                },
                mut b => {
                    self.inner(&mut b, outer);
                    out.push(b);
                }
            }
        }
        out
    }

    /// Makes the blocks in `b` flat: of a list's items, a table's cells,
    /// the notes of a line.
    fn inner(&mut self, b: &mut Block, outer: (f64, f64)) {
        match b {
            Block::Para(Para { content, .. }) | Block::Heading(Heading { content, .. }) => {
                self.notes(content);
            }
            Block::List(List { items, .. }) => {
                for i in items {
                    i.blocks = self.blocks(std::mem::take(&mut i.blocks), outer);
                }
            }
            Block::Table(t) => {
                for c in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    c.blocks = self.blocks(std::mem::take(&mut c.blocks), (0.0, 0.0));
                }
            }
            Block::Group(_) => {}
        }
    }

    fn notes(&mut self, line: &mut [Inline]) {
        for i in line {
            match i {
                Inline::Note(n) => {
                    n.blocks = self.blocks(std::mem::take(&mut n.blocks), (0.0, 0.0));
                }
                Inline::Link(_, l) | Inline::Field(_, l) => self.notes(l),
                _ => {}
            }
        }
    }

    /// The `blocks` of a box of frame `frame`. A box in it is one of its
    /// own: the paragraphs before and after are boxes too.
    fn boxed(&mut self, frame: &Frame, blocks: Vec<Block>, outer: (f64, f64)) -> Vec<Block> {
        let margin = (outer.0 + frame.margin[0], outer.1 + frame.margin[1]);
        let text = (
            margin.0 + frame.rules[2] + frame.padding[2],
            margin.1 + frame.rules[3] + frame.padding[3],
        );
        let mut out = Vec::new();
        // The blocks since the last box in it, and whether they are the
        // title's.
        let mut run: Vec<(Block, bool)> = Vec::new();
        for b in blocks {
            match b {
                Block::Group(Group {
                    kind: kind @ GroupKind::Box(_),
                    blocks,
                }) => {
                    self.run(frame, margin, std::mem::take(&mut run), &mut out);
                    out.extend(self.blocks(vec![Block::Group(Group { kind, blocks })], text));
                }
                Block::Group(Group {
                    kind: GroupKind::BoxTitle,
                    blocks,
                }) => run.extend(self.blocks(blocks, text).into_iter().map(|b| (b, true))),
                b => run.extend(self.blocks(vec![b], text).into_iter().map(|b| (b, false))),
            }
        }
        self.run(frame, margin, run, &mut out);
        out
    }

    /// Adds the blocks `run` of a box to `out`, in its frame.
    fn run(
        &mut self,
        frame: &Frame,
        margin: (f64, f64),
        mut run: Vec<(Block, bool)>,
        out: &mut Vec<Block>,
    ) {
        /// Calls `f` on the style of each paragraph of `b` (none: a table).
        fn each(b: &mut Block, f: &mut dyn FnMut(Option<&mut ParaId>)) {
            match b {
                Block::Para(Para { style, .. }) | Block::Heading(Heading { style, .. }) => {
                    f(Some(style));
                }
                Block::List(List { items, .. }) => {
                    let blocks = items.iter_mut().flat_map(|i| &mut i.blocks);
                    blocks.for_each(|b| each(b, f));
                }
                Block::Table(_) => f(None),
                Block::Group(g) => g.blocks.iter_mut().for_each(|b| each(b, f)),
            }
        }
        let mut count = 0;
        run.iter_mut()
            .for_each(|(b, _)| each(b, &mut |_| count += 1));
        self.boxes += 1;
        let id = self.boxes;
        let mut k = 0;
        for (mut b, title) in run {
            each(&mut b, &mut |style| {
                k += 1;
                let Some(style) = style else { return };
                // (A paragraph of a box in a list's item has its frame.)
                if self.frames.contains_key(style) {
                    return;
                }
                let (first, last) = (k == 1, k == count);
                let key = (*style, id, title, first, last);
                *style = *self.made.entry(key).or_insert_with(|| {
                    let mut s = self.styles[*style].clone();
                    s.margin_left = thousandth(s.margin_left + margin.0);
                    s.margin_right = thousandth(s.margin_right + margin.1);
                    self.styles.push(s);
                    let made = self.styles.len() - 1;
                    let frame = ParaFrame::new(frame, title, first, last);
                    self.frames.insert(made, frame);
                    made
                });
            });
            out.push(b);
        }
    }
}
