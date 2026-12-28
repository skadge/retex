//! The rules of a [`Flow`] that relate its parts (`docs/design/flow.md`,
//! *Validity*).

use std::collections::{BTreeSet, HashSet};

use crate::model::*;

impl Flow {
    /// The violations of the model's rules: indices, names and anchors
    /// that do not exist, elements where they may not be, lengths that are
    /// no numbers, characters that XML forbids.
    pub fn check(&self) -> Vec<String> {
        let mut c = Check {
            flow: self,
            anchors: HashSet::new(),
            targets: BTreeSet::new(),
            names: HashSet::new(),
            repeated: BTreeSet::new(),
            levels: BTreeSet::new(),
            place: Place::default(),
            errors: Vec::new(),
        };
        c.tables();
        c.blocks(&self.blocks);
        for m in &self.masters {
            c.master(m);
        }
        c.outline();
        c.errors
    }
}

/// What a block or an element of a line is in.
#[derive(Clone, Copy, Default)]
struct Place {
    note: bool,
    link: bool,
    columns: bool,
    contents: bool,
    /// In the head or foot of a master page.
    head: bool,
}

struct Check<'a> {
    flow: &'a Flow,
    anchors: HashSet<&'a str>,
    /// The anchors that links go to, those of the heads and feet too.
    targets: BTreeSet<&'a str>,
    /// The names of numbers and notes, and those that references repeat.
    names: HashSet<&'a str>,
    repeated: BTreeSet<&'a str>,
    levels: BTreeSet<usize>,
    place: Place,
    errors: Vec<String>,
}

impl<'a> Check<'a> {
    fn error(&mut self, e: String) {
        // (A damaged document repeats its errors.)
        if self.errors.len() < 100 && !self.errors.contains(&e) {
            self.errors.push(e);
        }
    }

    fn length(&mut self, what: &str, v: f64) {
        if !v.is_finite() {
            self.error(format!("{what} is {v}"));
        }
    }

    fn size(&mut self, what: &str, v: f64) {
        if !(v.is_finite() && v >= 0.0) {
            self.error(format!("{what} is {v}"));
        }
    }

    fn color(&mut self, what: &str, c: Option<&str>) {
        let digit = |c: char| matches!(c, '0'..='9' | 'a'..='f');
        if let Some(c) = c
            && !c
                .strip_prefix('#')
                .is_some_and(|c| c.len() == 6 && c.chars().all(digit))
        {
            self.error(format!("{what} has the colour {c}"));
        }
    }

    fn text(&mut self, what: &str, t: &str) {
        // XML 1.0's production `Char`.
        let bad = |c: char| matches!(c, '\0'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}');
        if let Some(c) = t.chars().find(|c| bad(*c)) {
            self.error(format!("{what} has the character U+{:04X}", c as u32));
        }
    }

    fn resource(&mut self, what: &str, name: &str) {
        if !self.flow.resources.contains_key(name) {
            self.error(format!("{what} {name} is not in the resources"));
        }
    }

    /// The metadata, the page, the styles, the fonts and the resources.
    fn tables(&mut self) {
        let f = self.flow;
        let m = &f.metadata;
        let texts = [&m.title, &m.date, &m.language, &m.subject, &m.identifier];
        for t in texts
            .into_iter()
            .flatten()
            .chain(&m.authors)
            .chain(&m.keywords)
        {
            self.text("the metadata", t);
        }
        for (what, v) in [
            ("the page's width", f.page.width),
            ("the page's height", f.page.height),
            ("the text's width", f.page.text_width),
        ] {
            self.size(what, v);
        }
        for v in [f.page.text_left, f.page.margin_top, f.page.margin_bottom] {
            self.length("a margin of the page", v);
        }
        for (k, s) in f.text_styles.iter().enumerate() {
            let what = format!("text style {k}");
            self.size(&what, s.size.unwrap_or(0.0));
            self.length(&what, s.raise);
            self.color(&what, s.color.as_deref());
            if let Some(b) = &s.border {
                self.size(&what, b.width);
                self.size(&what, b.padding);
                self.color(&what, Some(&b.color));
                self.color(&what, b.background.as_deref());
            }
            if let Some(family) = &s.family
                && !f.fonts.iter().any(|f| f.family == *family)
            {
                self.error(format!("{what} has the font {family}, not in the fonts"));
            }
        }
        for (k, s) in f.para_styles.iter().enumerate() {
            let what = format!("paragraph style {k}");
            for v in [s.margin_top, s.margin_left, s.margin_right, s.indent] {
                self.length(&what, v);
            }
            self.size(&what, s.line.map_or(0.0, Line::value));
            for t in &s.tabs {
                self.length(&what, t.position);
            }
            if let Some(d) = s.drop {
                self.length(&what, d.distance);
                if d.lines == 0 || d.characters == 0 {
                    self.error(format!("{what} has an empty drop cap"));
                }
            }
        }
        for (k, s) in f.list_styles.iter().enumerate() {
            let what = format!("list style {k}");
            if s.levels.is_empty() {
                self.error(format!("{what} has no level"));
            }
            for l in &s.levels {
                self.size(&what, l.before);
                self.size(&what, l.width);
                match &l.label {
                    Label::Number { prefix, suffix, .. } => {
                        self.text(&what, prefix);
                        self.text(&what, suffix);
                    }
                    Label::Bullet(t) => self.text(&what, t),
                    Label::Image(name, (w, h)) => {
                        self.resource("the label", name);
                        self.size(&what, *w);
                        self.size(&what, *h);
                    }
                }
                if let Some(t) = &l.text {
                    self.size(&what, t.scale);
                    self.color(&what, Some(&t.color));
                }
            }
        }
        for font in &f.fonts {
            if let Some(name) = &font.resource {
                self.resource("the font", name);
            }
        }
        let mut names = HashSet::new();
        for name in f.resources.keys() {
            if !resource_name(name) {
                self.error(format!("{name:?} is no name for a resource"));
            }
            if !names.insert(name.to_ascii_lowercase()) {
                self.error(format!("two resources are named {name} but for case"));
            }
        }
        if let Some(s) = f.notes.style {
            self.text_style(s);
        }
    }

    /// The headings' levels: from 1, without gaps.
    fn outline(&mut self) {
        let levels: Vec<usize> = self.levels.iter().copied().collect();
        let first = levels.iter().zip(1..).find(|(l, k)| **l != *k);
        if let Some((l, k)) = first {
            self.error(format!("a heading has level {l}, and none has level {k}"));
        }
        if levels.last().is_some_and(|l| *l > 10) {
            self.error("a heading has a level above 10".to_owned());
        }
        for name in std::mem::take(&mut self.repeated) {
            if !self.names.contains(name) {
                self.error(format!("a reference repeats {name}, which has no place"));
            }
        }
        let targets = std::mem::take(&mut self.targets);
        for name in targets {
            if !self.anchors.contains(name) {
                self.error(format!("a link goes to {name}, which is no anchor"));
            }
        }
    }

    fn master(&mut self, m: &'a Master) {
        self.length("a margin of a master page", m.margin_top);
        self.length("a margin of a master page", m.margin_bottom);
        if let Some(next) = &m.next {
            self.master_name(next);
        }
        let saved = self.place;
        self.place.head = true;
        for part in [&m.header, &m.footer].into_iter().flatten() {
            self.size("the height of a head or foot", part.height);
            self.length("the space beside a head or foot", part.gap);
            self.blocks(&part.blocks);
            self.blocks(part.left.as_deref().unwrap_or_default());
        }
        self.place = saved;
    }

    fn master_name(&mut self, name: &str) {
        if !self.flow.masters.iter().any(|m| m.name == name) {
            self.error(format!("there is no master page {name}"));
        }
    }

    fn text_style(&mut self, s: TextId) {
        if s >= self.flow.text_styles.len() {
            self.error(format!("there is no text style {s}"));
        }
    }

    fn para(&mut self, s: ParaId, start: Option<&PageStart>) {
        if s >= self.flow.para_styles.len() {
            self.error(format!("there is no paragraph style {s}"));
        }
        if let Some(name) = start.and_then(|p| p.master.as_deref()) {
            self.master_name(name);
        }
    }

    fn blocks(&mut self, blocks: &'a [Block]) {
        for b in blocks {
            match b {
                Block::Para(p) => {
                    self.para(p.style, p.start.as_ref());
                    self.line(&p.content);
                }
                Block::Heading(h) => {
                    self.levels.insert(h.level);
                    self.para(h.style, h.start.as_ref());
                    if let Some(l) = &h.label {
                        self.text("a label", &l.words);
                        self.text("a label", &l.number);
                        self.line(&l.content);
                    }
                    self.line(&h.content);
                }
                Block::List(l) => {
                    let levels = self.flow.list_styles.get(l.style).map(|s| s.levels.len());
                    if levels.is_none_or(|n| l.depth == 0 || l.depth > n) {
                        self.error(format!("list style {} has no level {}", l.style, l.depth));
                    }
                    for i in &l.items {
                        self.blocks(&i.blocks);
                    }
                }
                Block::Table(t) => self.table(t),
                Block::Group(g) => self.group(g),
            }
        }
    }

    fn table(&mut self, t: &'a Table) {
        for w in t.columns.iter().chain([&t.above, &t.below]) {
            self.size("a length of a table", *w);
        }
        if let Position::Left(v) = t.position {
            self.length("the margin of a table", v);
        }
        if t.header_rows > t.rows.len() {
            self.error("a table has more header rows than rows".to_owned());
        }
        // For each column, the rows below that a cell above covers.
        let mut covered = vec![0; t.columns.len()];
        for (k, row) in t.rows.iter().enumerate() {
            self.size("the height of a row", row.height.unwrap_or(0.0));
            let mut free = (0..covered.len()).filter(|c| covered[*c] == 0);
            let mut cells = Vec::new();
            let mut fits = true;
            for c in &row.cells {
                for _ in 0..c.columns.max(1) {
                    match free.next() {
                        Some(column) => cells.push((column, c.rows)),
                        None => fits = false,
                    }
                }
                fits &= c.columns > 0 && c.rows > 0 && c.rows <= t.rows.len() - k;
            }
            fits &= free.next().is_none();
            if !fits {
                self.error(format!(
                    "the cells of row {k} of a table do not fill its {} columns",
                    t.columns.len()
                ));
            }
            covered
                .iter_mut()
                .for_each(|n| *n = usize::saturating_sub(*n, 1));
            for (column, rows) in cells {
                covered[column] = rows.saturating_sub(1);
            }
            for c in &row.cells {
                self.size("the padding of a cell", c.padding.0);
                self.size("the padding of a cell", c.padding.1);
                self.color("a cell", c.background.as_deref());
                for r in c.rules {
                    if let Rule::Single(w) = r {
                        self.size("a rule of a cell", w);
                    }
                }
                self.blocks(&c.blocks);
            }
        }
    }

    fn group(&mut self, g: &'a Group) {
        let saved = self.place;
        match &g.kind {
            GroupKind::Columns { count, gap, .. } => {
                self.size("the space between columns", *gap);
                if *count < 2 {
                    self.error(format!("a group has {count} columns"));
                }
                if self.place.columns {
                    self.error("columns are in columns".to_owned());
                }
                self.place.columns = true;
            }
            GroupKind::Box(f) => {
                let sides = [&f.rules, &f.padding, &f.title_padding];
                for v in sides.into_iter().flatten().chain(&f.margin) {
                    self.size("a length of a box", *v);
                }
                for c in [&f.rule_color, &f.background, &f.title_background] {
                    self.color("a box", c.as_deref());
                }
            }
            GroupKind::Contents(_) => {
                if self.place.contents {
                    self.error("a table of contents is in another".to_owned());
                }
                self.place.contents = true;
            }
            GroupKind::Float(_)
            | GroupKind::BoxTitle
            | GroupKind::Abstract
            | GroupKind::Quotation
            | GroupKind::Code => {}
        }
        // (The title of a box is first in it.)
        let titles = g.blocks.iter().enumerate().filter(|(k, b)| {
            matches!(b, Block::Group(t) if t.kind == GroupKind::BoxTitle)
                && !(*k == 0 && matches!(g.kind, GroupKind::Box(_)))
        });
        if titles.count() > 0 {
            self.error("the title of a box is not first in a box".to_owned());
        }
        self.blocks(&g.blocks);
        self.place = saved;
    }

    fn line(&mut self, line: &'a [Inline]) {
        for i in line {
            match i {
                Inline::Text(t, s) => {
                    self.text("a text", t);
                    self.text_style(*s);
                }
                Inline::Link(to, l) => {
                    if self.place.link {
                        self.error("a link is in a link".to_owned());
                    }
                    match to {
                        Target::Anchor(name) => {
                            self.targets.insert(name);
                        }
                        Target::Uri(uri) => self.text("a link", uri),
                    }
                    let saved = std::mem::replace(&mut self.place.link, true);
                    self.line(l);
                    self.place.link = saved;
                }
                Inline::Picture(p) => {
                    self.resource("the picture", &p.resource);
                    self.size("the width of a picture", p.width);
                    self.size("the height of a picture", p.height);
                    self.length("the place of a picture", p.above);
                    self.text("the text of a picture", p.text());
                }
                Inline::Note(n) => {
                    if self.place.note {
                        self.error("a note is in a note".to_owned());
                    }
                    self.text("the label of a note", &n.label);
                    self.names.extend(n.name.as_deref());
                    let saved = self.place;
                    self.place.note = true;
                    self.place.link = false;
                    self.blocks(&n.blocks);
                    self.place = saved;
                }
                Inline::Formula(f) => {
                    self.size("the size of a formula", f.size);
                    self.color("a formula", f.color.as_deref());
                    self.line(&f.shown);
                }
                Inline::Anchor(name) => {
                    self.text("an anchor", name);
                    if !self.anchors.insert(name) {
                        self.error(format!("two anchors are named {name}"));
                    }
                }
                Inline::Page(number) => self.text("the number of a page", number),
                Inline::Field(f, value) => {
                    match f {
                        Field::Sequence { .. } => {}
                        Field::Number { name } => {
                            self.names.insert(name);
                        }
                        Field::Reference { to, what } => {
                            if !self.place.link {
                                self.error("a reference is in no link".to_owned());
                            }
                            match what {
                                Referred::Page | Referred::Item => self.targets.insert(to),
                                Referred::Number | Referred::Note | Referred::NotePage => {
                                    self.repeated.insert(to)
                                }
                            };
                        }
                        Field::PageNumber | Field::Chapter { .. } if self.place.head => {}
                        Field::PageNumber | Field::Chapter { .. } => {
                            self.error("a field of the heads is in the text".to_owned());
                        }
                    }
                    self.line(value);
                }
                Inline::Break | Inline::Tab => {}
            }
        }
    }
}

/// Whether `name` is a path that ZIP packages, EPUB and the usual file
/// systems accept.
fn resource_name(name: &str) -> bool {
    let c = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    name.split('/').all(|part| {
        !part.is_empty() && part.chars().all(c) && !part.starts_with('.') && !part.ends_with('.')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document of one paragraph, `content`.
    fn flow(content: Vec<Inline>) -> Flow {
        Flow {
            blocks: vec![Block::Para(Para {
                content,
                ..Para::default()
            })],
            text_styles: vec![TextStyle::default()],
            para_styles: vec![ParaStyle::default()],
            ..Flow::default()
        }
    }

    fn text(t: &str, style: TextId) -> Inline {
        Inline::Text(t.to_owned(), style)
    }

    #[test]
    fn a_valid_document() {
        let link = Inline::Link(Target::new("#a"), vec![text("one", 0)]);
        let flow = flow(vec![link, Inline::Anchor("a".to_owned())]);
        assert_eq!(flow.check(), [""; 0]);
    }

    #[test]
    fn violations_in_a_line() {
        let anchor = || Inline::Anchor("a".to_owned());
        let link = |l| Inline::Link(Target::new("#b"), l);
        let flow = flow(vec![
            text("bell \u{7}", 3),
            anchor(),
            anchor(),
            link(vec![link(vec![])]),
            Inline::Field(Field::PageNumber, vec![]),
        ]);
        assert_eq!(
            flow.check(),
            [
                "a text has the character U+0007",
                "there is no text style 3",
                "two anchors are named a",
                "a link is in a link",
                "a field of the heads is in the text",
                "a link goes to b, which is no anchor",
            ]
        );
    }

    #[test]
    fn cells_and_columns() {
        let cell = |columns, rows| Cell {
            columns,
            rows,
            ..Cell::default()
        };
        let table = |rows: &[&[(usize, usize)]]| Flow {
            blocks: vec![Block::Table(Table {
                columns: vec![10.0; 3],
                rows: rows
                    .iter()
                    .map(|r| Row {
                        height: None,
                        cells: r.iter().map(|c| cell(c.0, c.1)).collect(),
                    })
                    .collect(),
                ..Table::default()
            })],
            ..Flow::default()
        };
        // The second cell covers the last two columns of two rows.
        assert_eq!(table(&[&[(1, 1), (2, 2)], &[(1, 1)]]).check(), [""; 0]);
        for bad in [
            &[&[(1, 1), (2, 2)], &[(2, 1)][..]][..],
            &[&[(1, 1), (1, 1)]],
            &[&[(3, 2)]],
        ] {
            assert_eq!(table(bad).check().len(), 1, "{bad:?}");
        }
    }

    #[test]
    fn levels_of_headings() {
        let headings = |levels: &[usize]| Flow {
            blocks: levels
                .iter()
                .map(|&level| {
                    Block::Heading(Heading {
                        level,
                        ..Heading::default()
                    })
                })
                .collect(),
            para_styles: vec![ParaStyle::default()],
            ..Flow::default()
        };
        assert_eq!(headings(&[2, 1, 2]).check(), [""; 0]);
        assert_eq!(headings(&[1, 3]).check().len(), 1);
        assert_eq!(headings(&[2]).check().len(), 1);
    }
}
