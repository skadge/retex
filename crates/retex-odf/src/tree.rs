//! The blocks of the document as they are met, put in the lists, tables of
//! contents, boxes and columns that hold them.

use retex_flow::{
    Block, ContentsKind, Frame, Group, GroupKind, Item, Label, List, ListId, ListStyle,
};

use crate::collect::Run;
use crate::para::item_value;
use crate::store::Set;

/// The boxes that a paragraph is in, the outermost first.
#[derive(Default)]
pub struct InBoxes {
    /// Those that draw something: their index and frame.
    pub drawn: Vec<(usize, Frame)>,
    /// The margins of the paragraph besides its own, from those that do
    /// not.
    pub margin: (f64, f64),
    /// Whether it is in the title of the innermost.
    pub title: bool,
}

/// A box being filled: its index, its frame, its title's blocks, whether
/// what follows is the title's, its blocks.
struct OpenBox {
    id: usize,
    frame: Frame,
    title: Vec<Block>,
    in_title: bool,
    blocks: Vec<Block>,
}

/// The blocks being put in lists, tables of contents, boxes and columns.
#[derive(Default)]
pub struct Tree {
    done: Vec<Block>,
    /// The columns open: their number, the space between them, their
    /// blocks.
    columns: Option<(usize, f64, Vec<Block>)>,
    /// Whether columns are of equal height (`multicols`).
    pub balanced: bool,
    /// The boxes open, the outermost first.
    boxes: Vec<OpenBox>,
    /// The table of contents open.
    pub contents: Option<(ContentsKind, Vec<Block>)>,
    /// The list (see [`list_levels`]) and its levels open, the outermost
    /// first.
    segment: Option<usize>,
    lists: Vec<List>,
}

impl Tree {
    pub fn push(&mut self, b: Block) {
        let to = if let Some(i) = self.lists.last_mut().and_then(|l| l.items.last_mut()) {
            &mut i.blocks
        } else if let Some((_, blocks)) = &mut self.contents {
            blocks
        } else if let Some(b) = self.boxes.last_mut() {
            if b.in_title {
                &mut b.title
            } else {
                &mut b.blocks
            }
        } else if let Some((_, _, blocks)) = &mut self.columns {
            blocks
        } else {
            &mut self.done
        };
        to.push(b);
    }

    /// Closes lists until `depth` are open.
    pub fn close_lists(&mut self, depth: usize) {
        while self.lists.len() > depth
            && let Some(l) = self.lists.pop()
        {
            self.push(Block::List(l));
        }
    }

    /// Opens and closes lists for a paragraph of list `segment`, of style
    /// `style`, at depth `depth` (0: outside lists), a new item if it is
    /// `labelled` (`value`: the number of its label).
    pub fn list(
        &mut self,
        segment: usize,
        style: ListId,
        depth: usize,
        labelled: bool,
        value: Option<u32>,
    ) {
        if self.segment != Some(segment) {
            self.close_lists(0);
            self.segment = Some(segment);
        }
        self.close_lists(depth);
        // A label of another kind: another list, in the same item.
        if labelled
            && self
                .lists
                .get(depth.wrapping_sub(1))
                .is_some_and(|l| l.style != style)
        {
            self.close_lists(depth - 1);
        }
        if self.lists.len() == depth
            && labelled
            && let Some(l) = self.lists.last_mut()
        {
            l.items.push(Item {
                value,
                ..Item::default()
            });
        }
        while self.lists.len() < depth {
            self.lists.push(List {
                style,
                depth: self.lists.len() + 1,
                items: vec![Item::default()],
            });
            if self.lists.len() == depth
                && let Some(i) = self.lists.last_mut().and_then(|l| l.items.last_mut())
            {
                i.value = value;
            }
        }
    }

    /// The style of the list at depth `depth` of list `segment`, of style
    /// `style`, that an item labelled as `level` is in: the list's open
    /// there, or that of the list around it, unless they label their items
    /// otherwise (an `itemize` after an `enumerate` at the same depth).
    pub fn item_style(
        &self,
        segment: usize,
        style: ListId,
        depth: usize,
        (label, level): (&[&Run], retex_flow::ListLevel),
        lists: &mut Set<ListStyle>,
    ) -> ListId {
        let open = |d: usize| {
            let same = self.segment == Some(segment);
            self.lists.get(d).filter(|_| same).map(|l| l.style)
        };
        let around = depth.checked_sub(2).and_then(open).unwrap_or(style);
        for s in open(depth - 1).into_iter().chain([around]) {
            let Some(l) = lists.items.get(s).and_then(|s| s.levels.get(depth - 1)) else {
                continue;
            };
            let same = match (&l.label, &level.label) {
                (Label::Number { .. }, _) => item_value(label, l).is_some(),
                (Label::Image(..), Label::Image(..)) => true,
                (a, b) => a == b,
            };
            if same {
                return s;
            }
        }
        let mut own = lists.items.get(around).cloned().unwrap_or_default();
        match own.levels.get_mut(depth - 1) {
            Some(l) => *l = level,
            None => return around,
        }
        lists.get(own)
    }

    pub fn close_contents(&mut self) {
        self.close_lists(0);
        if let Some((kind, blocks)) = self.contents.take() {
            let kind = GroupKind::Contents(kind);
            self.push(Block::Group(Group { kind, blocks }));
        }
    }

    /// Goes on in the boxes `to`.
    pub fn boxes(&mut self, to: &InBoxes) {
        let open = self.boxes.iter().map(|b| b.id);
        let same = open.zip(&to.drawn).take_while(|(a, b)| *a == b.0).count();
        let title = |b: &OpenBox| b.in_title;
        if same == self.boxes.len()
            && same == to.drawn.len()
            && self.boxes.last().is_none_or(|b| title(b) == to.title)
        {
            return;
        }
        self.close_contents();
        while self.boxes.len() > same
            && let Some(mut b) = self.boxes.pop()
        {
            if !b.title.is_empty() {
                let title = Block::Group(Group {
                    kind: GroupKind::BoxTitle,
                    blocks: b.title,
                });
                b.blocks.insert(0, title);
            }
            self.push(Block::Group(Group {
                kind: GroupKind::Box(b.frame),
                blocks: b.blocks,
            }));
        }
        for (id, frame) in to.drawn.iter().skip(same) {
            self.boxes.push(OpenBox {
                id: *id,
                frame: frame.clone(),
                title: Vec::new(),
                in_title: false,
                blocks: Vec::new(),
            });
        }
        if let Some(b) = self.boxes.last_mut() {
            b.in_title = to.title;
        }
    }

    /// Goes on in `count` columns, `gap` apart.
    pub fn columns(&mut self, count: usize, gap: f64) {
        if self.columns.as_ref().map_or(1, |c| c.0) == count {
            return;
        }
        self.boxes(&InBoxes::default());
        self.close_contents();
        if let Some((count, gap, blocks)) = self.columns.take() {
            let kind = GroupKind::Columns {
                count,
                gap,
                balanced: self.balanced,
            };
            self.push(Block::Group(Group { kind, blocks }));
        }
        if count > 1 {
            self.columns = Some((count, gap, Vec::new()));
        }
    }

    pub fn finish(mut self) -> Vec<Block> {
        self.boxes(&InBoxes::default());
        self.close_contents();
        self.columns(1, 0.0);
        self.done
    }
}
