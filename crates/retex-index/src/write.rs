//! Writing the `.ind` file: items, groups and page lists.
//!
//! Entries with the same key make an item. Its page numbers are merged:
//! duplicates dropped, runs of consecutive pages with the same
//! encapsulator abbreviated (three or more as a range, `1--3`; two as a
//! list, `1, 2`), explicit ranges (`|(` to `|)`) formed, and every run
//! written inside its encapsulator (`\textbf{1--3}`). Lines are wrapped
//! before a page number that would reach `line_max`.

use crate::Severity;
use crate::log::Log;
use crate::page::Page;
use crate::scan::{Entry, Range};
use crate::sort::{Class, Order, compare_entries, compare_pages};
use crate::style::Style;

/// The options of the output.
pub struct WriteOptions<'a> {
    /// `-r`: no implicit ranges.
    pub no_ranges: bool,
    /// `-p`: the starting page, if set.
    pub start_page: Option<&'a [u8]>,
    /// The order of keys (for the groups and the items).
    pub order: Order,
    /// The names of the input files, for the warnings.
    pub inputs: &'a [String],
    /// The name of the output file, for the warnings.
    pub output: &'a str,
}

/// The `.ind` file being written.
struct Out {
    data: Vec<u8>,
    /// Bytes since the last line end (or what counts as such).
    col: i64,
    /// Lines written, as makeindex counts them: the line ends of some
    /// strings only (observed: not those of the delimiters, the
    /// encapsulators, the suffixes and the group headings).
    counted: usize,
}

impl Out {
    /// Writes a string whose line ends do not count (nor end the line for
    /// the wrapping: observed).
    fn put(&mut self, s: &[u8]) {
        self.data.extend_from_slice(s);
        self.col += s.len() as i64;
    }

    /// Writes a string whose line ends count.
    fn put_counted(&mut self, s: &[u8]) {
        self.data.extend_from_slice(s);
        self.counted += s.iter().filter(|&&c| c == b'\n').count();
        match s.iter().rposition(|&c| c == b'\n') {
            Some(p) => self.col = (s.len() - p - 1) as i64,
            None => self.col += s.len() as i64,
        }
    }

    /// The lines written, as makeindex counts them.
    fn lines(&self) -> usize {
        self.counted
    }

    /// The line being written (1-based).
    fn line(&self) -> usize {
        self.lines() + 1
    }
}

/// The group of a level-0 sort key, for the group skips and headings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Group {
    Symbols,
    Numbers,
    Letter(u8),
}

fn group(key: &[u8]) -> Group {
    match crate::sort::class(key) {
        Class::Punct | Class::DigitSymbol => Group::Symbols,
        Class::Number(_) => Group::Numbers,
        Class::String => Group::Letter(key.first().map_or(0, u8::to_ascii_lowercase)),
    }
}

/// A run of page numbers written as one: a page, a pair or a range.
struct Run {
    encap: Option<Vec<u8>>,
    first: Page,
    last: Page,
    /// Formed by `|(` and `|)`.
    explicit: bool,
    /// The line of the `|(` entry while the range is open.
    open: Option<(usize, u32)>,
    /// The page of the last entry while the range is open (a second `|(`
    /// included, which does not extend the range).
    prev: Page,
}

/// Whether `b` follows `a` (same fields but the last, one more).
fn follows(a: &Page, b: &Page) -> bool {
    a.fields.len() == b.fields.len()
        && a.kinds == b.kinds
        && a.fields[..a.fields.len() - 1] == b.fields[..b.fields.len() - 1]
        && a.fields.last().map(|f| f.1.wrapping_add(1)) == b.fields.last().map(|f| f.1)
}

/// Why an open range starting at `first`, whose last entry was at
/// `prev`, cannot go on to `b`, if it cannot. Observed: field by field,
/// the types are checked against the previous entry, the values (but the
/// last field's) against the start of the range; then the numbers of
/// fields.
fn range_break(first: &Page, prev: &Page, b: &Page) -> Option<&'static str> {
    const TYPES: &str = "Illegal range formation: starting & ending pages are of different types.";
    const CHAPTERS: &str =
        "Illegal range formation: starting & ending pages cross chap/sec breaks.";
    let n = first.fields.len().min(b.fields.len());
    for k in 0..n {
        if prev.kinds.get(k) != Some(&b.kinds[k]) {
            return Some(TYPES);
        }
        if k + 1 < n && first.fields[k].1 != b.fields[k].1 {
            return Some(CHAPTERS);
        }
    }
    (first.fields.len() != b.fields.len()).then_some(CHAPTERS)
}

/// Writes the index of the sorted `entries`; returns the file.
pub fn write(entries: &[Entry], style: &Style, opts: &WriteOptions, log: &mut Log) -> Vec<u8> {
    let mut w = Writer {
        out: Out {
            data: Vec::new(),
            col: 0,
            counted: 0,
        },
        style,
        opts,
        warnings: 0,
        written: 0,
    };
    log.both(format!("Generating output file {}...", opts.output).as_bytes());
    w.out.put_counted(&style.preamble);
    if let Some(p) = opts.start_page {
        w.out.put(&style.setpage_prefix);
        w.out.put(p);
        w.out.put(&style.setpage_suffix);
        // Observed: the default lines count as two, others by the line
        // ends of the suffix.
        let d = Style::default();
        w.out.counted += if style.setpage_prefix == d.setpage_prefix
            && style.setpage_suffix == d.setpage_suffix
        {
            2
        } else {
            style.setpage_suffix.iter().filter(|&&c| c == b'\n').count()
        };
    }
    let mut pending_t = 0i64;
    // Duplicates go first: entries that compare equal, keys included, with
    // page numbers of the same types, are one, even when written
    // differently (`0` and `00`, pages `a` and `ab`).
    let mut kept: Vec<&Entry> = Vec::with_capacity(entries.len());
    for e in entries {
        if let Some(p) = kept.last()
            && p.range == e.range
            && p.page.kinds == e.page.kinds
            && compare_entries(p, e, opts.order) == 0
        {
            continue;
        }
        kept.push(e);
    }
    let entries = kept;
    let mut prev: Option<&Entry> = None;
    let mut prev_group = None;
    // The last level written and the number of its entries (0 when
    // written without pages, as the parent of a subitem).
    let mut last_level: Option<(usize, usize)> = None;
    let mut i = 0;
    while i < entries.len() {
        let e = entries[i];
        let mut j = i + 1;
        while j < entries.len() && entries[j].levels == e.levels {
            j += 1;
        }
        let item = &entries[i..j];
        // The first level that differs from the previous item.
        let from = match prev {
            None => 0,
            Some(p) => (0..e.levels.len())
                .find(|&l| p.levels.get(l) != Some(&e.levels[l]))
                .unwrap_or(e.levels.len() - 1),
        };
        if from == 0 {
            let g = group(&e.levels[0].sort);
            if prev_group != Some(g) {
                if prev_group.is_some() {
                    w.out.put_counted(&style.group_skip);
                    pending_t = 0;
                }
                if style.headings_flag != 0 {
                    w.heading(g);
                    pending_t = 0;
                }
                prev_group = Some(g);
            }
        }
        let depth = e.levels.len() - 1;
        for l in from..=depth {
            let item_str = match (l, last_level) {
                (0, _) => &style.item[0],
                // Observed: `item_01` (`item_12`) follows an item of one
                // entry only; after more, `item_1` (`item_2`).
                (l, Some((pl, 0))) if pl == l - 1 => &style.item_x[l - 1],
                (l, Some((pl, 1))) if pl == l - 1 => &style.item_after[l - 1],
                (l, _) => &style.item[l],
            };
            // Observed: the line then counts as the item string less one
            // (its line end), plus the terminator of a page list just
            // before.
            w.out.put_counted(item_str);
            w.out.col = pending_t + item_str.len() as i64 - 1;
            pending_t = 0;
            w.out.put(e.levels[l].text());
            if l == depth {
                w.out.put(&style.delim[l]);
                w.pages(item, log);
                w.out.put(&style.delim_t);
                pending_t = style.delim_t.len() as i64;
            }
            last_level = Some((l, if l == depth { item.len() } else { 0 }));
        }
        prev = Some(e);
        i = j;
    }
    w.out.put_counted(&style.postamble);
    let lines = w.out.lines();
    let warnings = w.warnings;
    log.both(
        format!(
            "done ({lines} lines written, {warnings} warning{}).\n",
            if warnings == 1 { "" } else { "s" }
        )
        .as_bytes(),
    );
    w.out.data
}

struct Writer<'a> {
    out: Out,
    style: &'a Style,
    opts: &'a WriteOptions<'a>,
    warnings: usize,
    /// Entries written, for the progress dots.
    written: usize,
}

impl Writer<'_> {
    fn heading(&mut self, g: Group) {
        let s = self.style;
        let pos = s.headings_flag > 0;
        self.out.put_counted(&s.heading_prefix);
        match g {
            Group::Symbols => self.out.put(if pos {
                &s.symhead_positive
            } else {
                &s.symhead_negative
            }),
            Group::Numbers => self.out.put(if pos {
                &s.numhead_positive
            } else {
                &s.numhead_negative
            }),
            Group::Letter(c) => {
                let c = if pos {
                    c.to_ascii_uppercase()
                } else {
                    c.to_ascii_lowercase()
                };
                self.out.put(&[c]);
            }
        }
        self.out.put_counted(&s.heading_suffix);
    }

    fn warn(&mut self, log: &mut Log, e: &Entry, msg: &str) {
        let input = &self.opts.inputs[e.file];
        log.error_block(
            format!(
                "## Warning (input = {input}, line = {}; output = {}, line = {}):\n   -- {msg}\n",
                e.line,
                self.opts.output,
                self.out.line()
            )
            .as_bytes(),
        );
        log.diagnostic(
            Severity::Warning,
            msg.trim_end_matches('.').to_owned(),
            input,
            e.line,
        );
        self.warnings += 1;
    }

    /// The page list of an item.
    fn pages(&mut self, item: &[&Entry], log: &mut Log) {
        let mut first_unit = true;
        let mut cur: Option<Run> = None;
        for &e in item {
            self.page(e, &mut cur, &mut first_unit, log);
            self.written += 1;
            log.tick(self.written);
        }
        if let Some(run) = cur.take() {
            if let Some((file, line)) = run.open {
                let opener = Entry {
                    file,
                    line,
                    ..item[0].clone()
                };
                self.warn(log, &opener, "Unmatched range opening operator (.");
            }
            self.emit(run, &mut first_unit);
        }
    }

    /// One entry of an item's page list, in the run being formed.
    fn page(&mut self, e: &Entry, cur: &mut Option<Run>, first_unit: &mut bool, log: &mut Log) {
        self.page_in_run(e, cur, first_unit, log);
        if let Some(r) = cur.as_mut() {
            r.prev = e.page.clone();
        }
    }

    fn page_in_run(
        &mut self,
        e: &Entry,
        cur: &mut Option<Run>,
        first_unit: &mut bool,
        log: &mut Log,
    ) {
        let new_run = |e: &Entry| Run {
            encap: e.encap.clone(),
            first: e.page.clone(),
            last: e.page.clone(),
            explicit: false,
            open: None,
            prev: e.page.clone(),
        };
        let encap_name = |e: &Entry| {
            String::from_utf8_lossy(e.encap.as_deref().unwrap_or_default()).into_owned()
        };
        if let Some(run) = cur.as_mut().filter(|r| r.open.is_some()) {
            // A second opening is ignored.
            if e.range == Range::Open {
                self.warn(log, e, "Extra range opening operator (.");
                return;
            }
            // A page of another type or chapter than the last one ends the
            // range so far;
            // the range goes on from this page (closed if it closes it).
            // (Observed: what is written is written before the warning.)
            if let Some(why) = range_break(&run.first, &run.prev, &e.page) {
                let mut old = cur.take().expect("open run");
                let opened = old.open.take();
                self.emit(old, first_unit);
                self.warn(log, e, why);
                let mut next = new_run(e);
                if e.range != Range::Close {
                    next.explicit = opened.is_some();
                    next.open = opened;
                }
                *cur = Some(next);
                return;
            }
            match e.range {
                Range::Open => {}
                Range::Close => {
                    if e.encap.is_some() && e.encap != run.encap {
                        let msg = format!(
                            "Range closing operator has an inconsistent encapsulator {}.",
                            encap_name(e)
                        );
                        self.warn(log, e, &msg);
                    }
                    let run = cur.as_mut().expect("open run");
                    run.last = e.page.clone();
                    run.open = None;
                    run.explicit = true;
                }
                Range::None => {
                    if e.encap.is_some() && e.encap != run.encap {
                        let msg = format!(
                            "Inconsistent page encapsulator {} within range.",
                            encap_name(e)
                        );
                        self.emit(new_run(e), first_unit);
                        self.warn(log, e, &msg);
                    }
                    // Observed: the range reaches the page either way.
                    cur.as_mut().expect("open run").last = e.page.clone();
                }
            }
            return;
        }
        let conflict = cur
            .as_ref()
            .is_some_and(|r| compare_pages(&r.last, &e.page) == 0 && r.encap != e.encap);
        let joins = cur.as_ref().is_some_and(|r| {
            r.encap == e.encap
                && (compare_pages(&r.last, &e.page) == 0
                    || (!self.opts.no_ranges && follows(&r.last, &e.page)))
        });
        if !joins && let Some(r) = cur.take() {
            self.emit(r, first_unit);
        }
        if conflict {
            self.warn(
                log,
                e,
                "Conflicting entries: multiple encaps for the same page under same key.",
            );
        }
        if e.range == Range::Close {
            self.warn(log, e, "Unmatched range closing operator ).");
        }
        if joins {
            let r = cur.as_mut().expect("run");
            r.last = e.page.clone();
            // Observed: a range opened on a run already formed does not
            // make it a range by itself (`1, 2` stays so).
            if e.range == Range::Open {
                r.open = Some((e.file, e.line));
            }
        } else {
            let mut r = new_run(e);
            if e.range == Range::Open {
                r.open = Some((e.file, e.line));
                r.explicit = true;
            }
            *cur = Some(r);
        }
    }

    /// Writes a run (with the delimiter before it and a line break if it
    /// would reach `line_max`).
    fn emit(&mut self, run: Run, first_unit: &mut bool) {
        let s = self.style;
        if !*first_unit {
            self.out.put(&s.delim_n);
        }
        *first_unit = false;
        let mut body = run.first.text.clone();
        if compare_pages(&run.first, &run.last) != 0 {
            // On the scale of the comparison (observed: a range across
            // types has no suffix).
            let (a, b) = (
                run.first.fields.last().map_or(0, |f| f.0),
                run.last.fields.last().map_or(0, |f| f.0),
            );
            let span = i64::from(b) - i64::from(a) + 1;
            if span == 2 && !s.suffix_2p.is_empty() {
                body.extend_from_slice(&s.suffix_2p);
            } else if span == 2 && !run.explicit {
                body.extend_from_slice(&s.delim_n);
                body.extend_from_slice(&run.last.text);
            } else if span == 3 && !s.suffix_3p.is_empty() {
                body.extend_from_slice(&s.suffix_3p);
            } else if span >= 3 && !s.suffix_mp.is_empty() {
                body.extend_from_slice(&s.suffix_mp);
            } else {
                body.extend_from_slice(&s.delim_r);
                body.extend_from_slice(&run.last.text);
            }
        }
        let text = match &run.encap {
            Some(enc) => [
                &s.encap_prefix[..],
                enc,
                &s.encap_infix,
                &body,
                &s.encap_suffix,
            ]
            .concat(),
            None => body,
        };
        if self.out.col + text.len() as i64 >= i64::from(s.line_max) {
            self.out.put_counted(b"\n");
            self.out.put(&s.indent_space);
            // Observed: the line then counts as indent_length plus the
            // indentation's bytes, less one.
            self.out.col = i64::from(s.indent_length) + s.indent_space.len() as i64 - 1;
        }
        self.out.put(&text);
    }
}
