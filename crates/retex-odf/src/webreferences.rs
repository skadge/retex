//! References to pages (`\pageref`) in HTML, EPUB and Markdown, whose text
//! has no pages: `see p. 12` is `see here`, a link, and the page after another
//! reference to the same place (`note 3, p. 12`) or after a word that says
//! where it is (`above, p. 12`) goes. What is known of the words is in
//! `pagewords`; in any other sentence the number stays, a link as before.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use retex_flow::{Field, Flow, Inline, Referred, Target, TextId, each_line};

use crate::inlines::push;
use crate::pagewords::{FOLLOWING, PageWords};

/// What HTML, EPUB and Markdown make of references to pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageReferences {
    /// The number of the page in the PDF, a link.
    Keep,
    /// A link without the number, where the words around it allow it.
    Replace,
}

/// In a line's characters: a page's number, another reference to a place,
/// and any other element.
const PAGE: char = '\u{1}';
const REFERENCE: char = '\u{2}';
const OTHER: char = '\0';

/// Replaces the references to pages in `flow`, if its language is one
/// whose words are known.
pub fn replace_pages(flow: &mut Flow) {
    let language = flow.metadata.language.as_deref();
    let Some(words) = language.and_then(PageWords::of) else {
        return;
    };
    // The line of each place: a heading, say, has its label's and that of
    // hyperref, and references go to one or the other.
    let mut places = HashMap::new();
    let mut n = 0;
    each_line(&mut flow.blocks, &mut |line| {
        n += 1;
        for i in line.iter() {
            if let Inline::Anchor(name) = i {
                places.insert(name.clone(), n);
            }
        }
    });
    each_line(&mut flow.blocks, &mut |line| {
        replace_in(line, words, &places);
    });
}

/// Replaces the pages in `line`; `places`: the number of each place's line.
fn replace_in(line: &mut Vec<Inline>, words: &PageWords, places: &HashMap<String, usize>) {
    if !line.iter().any(|i| is_page(i) || is_worded(i, words)) {
        return;
    }
    let mut units = Vec::new();
    for i in std::mem::take(line) {
        match i {
            Inline::Text(t, s) => {
                units.extend(t.chars().map(|c| Inline::Text(c.to_string(), s)));
            }
            i => units.push(i),
        }
    }
    let edits = Reader::new(&units, words, places).edits();
    for (k, i) in units.into_iter().enumerate() {
        if edits.cut.contains(&k) {
            continue;
        }
        let Some((to, text)) = edits.links.get(&k) else {
            push(
                line,
                match (edits.styles.get(&k), i) {
                    (Some(&s), Inline::Text(t, _)) => Inline::Text(t, s),
                    (_, i) => i,
                },
            );
            continue;
        };
        // (The characters of a word that becomes a link are one link.)
        let style = style_of(&i);
        if let Some(Inline::Link(before, l)) = line.last_mut()
            && before == to
            && edits.links.contains_key(&k.wrapping_sub(1))
        {
            push(l, Inline::Text(text.clone(), style));
        } else {
            let text = vec![Inline::Text(text.clone(), style)];
            line.push(Inline::Link(to.clone(), text));
        }
    }
}

/// Whether `i` is a page's number.
fn is_page(i: &Inline) -> bool {
    let page = |i: &Inline| {
        let Inline::Field(Field::Reference { what, .. }, _) = i else {
            return false;
        };
        matches!(what, Referred::Page | Referred::NotePage)
    };
    matches!(i, Inline::Link(Target::Anchor(_), l) if !l.is_empty() && l.iter().all(page))
}

/// Whether `i` is a link of a page's word and number (`page 7`, of
/// hyperref's `\autopageref`).
fn is_worded(i: &Inline, words: &PageWords) -> bool {
    let Inline::Link(Target::Anchor(_), l) = i else {
        return false;
    };
    fn add(text: &mut String, l: &[Inline]) {
        for i in l {
            match i {
                Inline::Text(t, _) => text.push_str(t),
                Inline::Link(_, l) | Inline::Field(_, l) => add(text, l),
                _ => text.push(OTHER),
            }
        }
    }
    let mut text = String::new();
    add(&mut text, l);
    let Some((word, number)) = text.trim().rsplit_once(char::is_whitespace) else {
        return false;
    };
    let word = word.trim().to_lowercase();
    words.page.contains(&word.as_str()) && number.chars().all(|c| c.is_ascii_digit())
}

/// The style of the first text in `i`.
fn style_of(i: &Inline) -> TextId {
    fn first(l: &[Inline]) -> Option<TextId> {
        l.iter().find_map(|i| match i {
            Inline::Text(_, s) => Some(*s),
            Inline::Link(_, l) | Inline::Field(_, l) => first(l),
            _ => None,
        })
    }
    first(std::slice::from_ref(i)).unwrap_or_default()
}

/// What to change in the units (characters, other elements) of a line.
#[derive(Default)]
struct Edits {
    cut: HashSet<usize>,
    /// The units that become links, with their texts.
    links: HashMap<usize, (Target, String)>,
    /// The characters that change style.
    styles: HashMap<usize, TextId>,
}

/// A line as characters in lower case, without what does not show (the
/// anchors, the starts of pages).
struct Reader<'a> {
    units: &'a [Inline],
    words: &'a PageWords,
    places: &'a HashMap<String, usize>,
    text: Vec<char>,
    /// The unit of each character.
    at: Vec<usize>,
}

/// Pages one after the other: `p. 1–2, p. 4 and 6 et seq.`
struct Run {
    /// The number of each page, or of the first of a range.
    pages: Vec<usize>,
    /// What goes with them.
    cut: Vec<Range<usize>>,
    end: usize,
    /// The point after them, of an abbreviation, that ends the sentence.
    point: Option<usize>,
}

impl<'a> Reader<'a> {
    fn new(
        units: &'a [Inline],
        words: &'a PageWords,
        places: &'a HashMap<String, usize>,
    ) -> Reader<'a> {
        let (mut text, mut at) = (Vec::new(), Vec::new());
        for (k, i) in units.iter().enumerate() {
            let c = match i {
                Inline::Text(t, _) => match t.chars().next() {
                    Some('\u{2010}' | '\u{2011}') => '-',
                    Some(c) if c.is_whitespace() => ' ',
                    Some(c) if c > OTHER && c > REFERENCE => c.to_lowercase().next().unwrap_or(c),
                    _ => OTHER,
                },
                Inline::Anchor(_) | Inline::Page(_) => continue,
                i if is_page(i) || is_worded(i, words) => PAGE,
                Inline::Link(Target::Anchor(_), _) => REFERENCE,
                _ => OTHER,
            };
            text.push(c);
            at.push(k);
        }
        Reader {
            units,
            words,
            places,
            text,
            at,
        }
    }

    fn edits(&self) -> Edits {
        let mut edits = Edits::default();
        let mut k = 0;
        while k < self.text.len() {
            if self.text[k] != PAGE {
                k += 1;
                continue;
            }
            let run = self.run(k);
            k = run.end;
            self.edit(run, &mut edits);
        }
        edits
    }

    /// The pages from the number at `first`.
    fn run(&self, first: usize) -> Run {
        let mut run = Run {
            pages: vec![first],
            cut: Vec::new(),
            end: first + 1,
            point: None,
        };
        loop {
            self.following(&mut run);
            if let Some(last) = self.range(run.end) {
                run.cut.push(run.end..last + 1);
                run.end = last + 1;
                self.following(&mut run);
            }
            let Some((from, next)) = self.next_page(run.end) else {
                break;
            };
            run.cut.push(from..next);
            run.pages.push(next);
            run.end = next + 1;
        }
        // The point of an abbreviation that also ends the sentence stays.
        if let Some(last) = run.cut.last_mut()
            && last.end == run.end
            && self.text[run.end - 1] == '.'
            && self.ends_sentence(run.end)
        {
            last.end -= 1;
            run.end -= 1;
            run.point = Some(run.end);
        }
        run
    }

    /// Adds `et seq.` to `run`.
    fn following(&self, run: &mut Run) {
        let at = self.spaces(run.end);
        let words = [FOLLOWING, self.words.following];
        if let Some(end) = words.iter().filter_map(|w| self.word(at, w)).max() {
            run.cut.push(run.end..end);
            run.end = end;
        }
    }

    /// The last number of the range whose first ends at `at`.
    fn range(&self, at: usize) -> Option<usize> {
        let at = self.spaces(at);
        let at = match self.text.get(at)? {
            '-' | '–' | '—' => at + 1,
            _ => self.word(at, self.words.to)?,
        };
        self.page(at)
    }

    /// The number after the page that ends at `at` and a comma or an
    /// `and`, and where the words that go with it start.
    fn next_page(&self, at: usize) -> Option<(usize, usize)> {
        let mut from = self.spaces(at);
        let comma = matches!(self.text.get(from), Some(',' | ';'));
        if comma {
            from = self.spaces(from + 1);
        }
        match self.word(from, self.words.and) {
            Some(end) => from = self.spaces(end),
            None if !comma => return None,
            None => {}
        }
        Some((from, self.page(from)?))
    }

    /// The page's number at `at`, after its words if it has some.
    fn page(&self, at: usize) -> Option<usize> {
        let mut at = self.spaces(at);
        if let Some(end) = self.word(at, self.words.lead) {
            at = self.spaces(end);
        }
        if let Some(end) = self.word(at, self.words.page) {
            at = self.spaces(end);
        }
        (self.text.get(at) == Some(&PAGE)).then_some(at)
    }

    /// Whether the sentence ends where `at` is.
    fn ends_sentence(&self, at: usize) -> bool {
        let after = self.spaces(at);
        match self.at.get(after).map(|&k| &self.units[k]) {
            None => true,
            Some(Inline::Text(t, _)) => after > at && t.chars().all(char::is_uppercase),
            Some(_) => false,
        }
    }

    /// Adds what becomes of `run` to `edits`.
    fn edit(&self, run: Run, edits: &mut Edits) {
        let first = run.pages[0];
        let worded = is_worded(&self.units[self.at[first]], self.words);
        let word = self.word_before(first, self.words.page);
        let Some(mut start) = word.or(worded.then_some(first)) else {
            return;
        };
        if let Some(s) = self.word_before(start, self.words.lead) {
            start = s;
        }
        let mut before = self.spaces_before(start);
        let open = before.checked_sub(1).map(|k| self.text[k]);
        let close = self.text.get(run.end);
        let alone = matches!(
            (open, close),
            (Some('('), Some(')')) | (Some('['), Some(']'))
        );
        let mut end = run.end;
        if alone {
            before = self.spaces_before(before - 1);
            end += 1;
        } else if open == Some(',') {
            before = self.spaces_before(before - 1);
        }
        let to = self.target(first);
        let mut point = || {
            if let Some(k) = run.point {
                let style = style_of(&self.units[self.at[first]]);
                edits.styles.insert(self.at[k], style);
            }
        };
        if run.pages.len() == 1 {
            // Another reference to the place, or a word for it.
            let bracket = before > 0 && self.text[before - 1] == ')';
            let other = (before - usize::from(bracket)).checked_sub(1);
            if other.is_some_and(|k| self.text[k] == REFERENCE && self.same(k, first)) {
                point();
                edits.cut.extend(&self.at[before..end]);
                return;
            }
            if let Some(from) = self.word_before(before, self.words.place) {
                point();
                edits.cut.extend(&self.at[before..end]);
                for &k in &self.at[from..before] {
                    if let (Some(to), Inline::Text(t, _)) = (to, &self.units[k]) {
                        edits.links.insert(k, (to.clone(), t.clone()));
                    }
                }
                return;
            }
        }
        if !alone {
            let also = self.word_before(before, self.words.also);
            let before = also.unwrap_or(before);
            if self.word_before(before, self.words.see).is_none() {
                return;
            }
        }
        point();
        edits.cut.extend(&self.at[start..first]);
        for r in run.cut {
            edits.cut.extend(&self.at[r]);
        }
        for p in run.pages {
            if let Some(to) = self.target(p) {
                let here = self.words.here.to_owned();
                edits.links.insert(self.at[p], (to.clone(), here));
            }
        }
    }

    /// Whether the links that characters `a` and `b` stand for go to one
    /// place.
    fn same(&self, a: usize, b: usize) -> bool {
        let line = |k| self.places.get(self.target(k)?.anchor()?);
        self.target(a) == self.target(b) || line(a).is_some() && line(a) == line(b)
    }

    /// Where the link that character `k` stands for goes.
    fn target(&self, k: usize) -> Option<&Target> {
        match &self.units[self.at[k]] {
            Inline::Link(to, _) => Some(to),
            _ => None,
        }
    }

    /// The end of the spaces at `at`.
    fn spaces(&self, at: usize) -> usize {
        at + self.text[at..].iter().take_while(|&&c| c == ' ').count()
    }

    /// The start of the spaces before `at`.
    fn spaces_before(&self, at: usize) -> usize {
        let spaces = self.text[..at].iter().rev().take_while(|&&c| c == ' ');
        at - spaces.count()
    }

    /// The end of the longest of `words` that is at `at`.
    fn word(&self, at: usize, words: &[&str]) -> Option<usize> {
        let ends = words.iter().filter_map(|w| {
            let end = at + w.chars().count();
            let is = self.text.get(at..end)?.iter().copied().eq(w.chars());
            (is && self.boundary(end)).then_some(end)
        });
        ends.max()
    }

    /// The start of the longest of `words` that is before `at` and the
    /// spaces there.
    fn word_before(&self, at: usize, words: &[&str]) -> Option<usize> {
        let end = self.spaces_before(at);
        let starts = words.iter().filter_map(|w| {
            let start = end.checked_sub(w.chars().count())?;
            let is = self.text[start..end].iter().copied().eq(w.chars());
            (is && self.boundary(start)).then_some(start)
        });
        starts.min()
    }

    /// Whether no word goes on from one side of `at` to the other.
    fn boundary(&self, at: usize) -> bool {
        let letter = |k: usize| self.text.get(k).is_some_and(|c| c.is_alphanumeric());
        !(at > 0 && letter(at - 1) && letter(at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line written as `See {a}, <a>`: `{a}` is the page of place `a`,
    /// `<a>` another reference to it, and `|` the start of a page.
    fn line(s: &str) -> Vec<Inline> {
        let mut out = Vec::new();
        let mut rest = s;
        while let Some(k) = rest.find(['{', '<', '|']) {
            out.push(Inline::Text(rest[..k].to_owned(), 0));
            let mark = &rest[k..k + 1];
            rest = &rest[k + 1..];
            if mark == "|" {
                out.push(Inline::Page("2".to_owned()));
                continue;
            }
            let end = rest.find(['}', '>']).unwrap();
            let to = rest[..end].to_owned();
            rest = &rest[end + 1..];
            let mut shown = vec![Inline::Text("7".to_owned(), 0)];
            if mark == "{" {
                let (to, what) = (to.clone(), Referred::Page);
                shown = vec![Inline::Field(Field::Reference { to, what }, shown)];
            }
            out.push(Inline::Link(Target::Anchor(to), shown));
        }
        out.push(Inline::Text(rest.to_owned(), 0));
        out.retain(|i| !matches!(i, Inline::Text(t, _) if t.is_empty()));
        out
    }

    /// `l` with its links as `text→place`.
    fn shown(l: &[Inline]) -> String {
        let one = |i: &Inline| match i {
            Inline::Text(t, _) => t.clone(),
            Inline::Link(to, l) => format!("<{}→{}>", shown(l), &to.href()[1..]),
            Inline::Field(_, l) => shown(l),
            Inline::Page(_) => "|".to_owned(),
            _ => "?".to_owned(),
        };
        l.iter().map(one).collect()
    }

    #[track_caller]
    fn check(language: &str, from: &str, to: &str) {
        let mut l = line(from);
        let places = [("s1".to_owned(), 1), ("s2".to_owned(), 1)].into();
        replace_in(&mut l, PageWords::of(language).unwrap(), &places);
        assert_eq!(shown(&l), to, "{from}");
    }

    #[test]
    fn a_page_is_here() {
        for (from, to) in [
            ("See p.\u{a0}{a}.", "See <here→a>."),
            (
                "(see also pp. {a} and {b})",
                "(see also <here→a> and <here→b>)",
            ),
            ("See p. {a} et seq.", "See <here→a>."),
            ("See p. {a} et seq. Then", "See <here→a>. Then"),
            ("See p. {a} et seq. for more", "See <here→a> for more"),
            ("(see p. {a}ff.)", "(see <here→a>)"),
            ("See p. {a}–{b}.", "See <here→a>."),
            ("See from page {a} to page {b}.", "See <here→a>."),
            (
                "See also pp. {a}–{b}, p. {c} and p. {d}.",
                "See also <here→a>, <here→c> and <here→d>.",
            ),
            (
                "The passage (p. {a}) matters",
                "The passage (<here→a>) matters",
            ),
            ("See p. |{a}.", "See |<here→a>."),
        ] {
            check("en-US", from, to);
        }
        check(
            "fr-FR",
            "Voir aussi à la p. {a} et suiv.",
            "Voir aussi <ici→a>.",
        );
        check(
            "de-DE",
            "s. S. {a} f. und S. {b}",
            "s. <hier→a> und <hier→b>",
        );
        check("es-ES", "Véase la pág. {a} y ss.", "Véase <aquí→a>.");
        check("it-IT", "Si veda a p. {a}.", "Si veda <qui→a>.");
    }

    #[test]
    fn a_page_after_its_place_goes() {
        for (from, to) in [
            ("See note <a>, p. {a}.", "See note <7→a>."),
            ("Section <a> on page {a} says", "Section <7→a> says"),
            ("Equation (<a>) (p. {a}) is", "Equation (<7→a>) is"),
            ("Section <a>, pp. {a}–{b}", "Section <7→a>"),
            ("Section <s1> on page {s2}.", "Section <7→s1>."),
            ("See above, p. {a}.", "See <above→a>."),
            ("the proof below (p. {a})", "the proof <below→a>"),
        ] {
            check("en-GB", from, to);
        }
        check(
            "fr-FR",
            "voir plus haut, p. {a} sqq.",
            "voir <plus haut→a>.",
        );
    }

    #[test]
    fn a_page_in_other_words_stays() {
        for s in [
            "The passage on p. {a} is",
            "See note <a>, p. {b}.",
            "See {a}.",
            "p. {a}",
            "Oversee p. {a}",
            "Notes <a>, p. {a} and {b}",
            "{a}",
        ] {
            let same = shown(&line(s));
            check("en-US", s, &same);
        }
        assert!(PageWords::of("ru-RU").is_none());
    }
}
