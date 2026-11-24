//! Running heads and feet of the text document: the text TeX put above
//! and below the text block (the standard classes' `headings`,
//! `myheadings` and `plain` page styles, fancyhdr's, titleps's) as the
//! headers and footers of master pages.
//!
//! The text of each page's head (or foot) line is cut into parts where
//! wide spaces separate it, each at the left, the centre or the right of
//! the text block; a part that is a page number is the page number field,
//! a part that is the text of a heading in effect on the page (a chapter's
//! title in `\leftmark`, a section's in `\rightmark`) chapter fields. The
//! parts that most pages have are a master page's: their text, or, when
//! the text changes from page to page and is no heading's, their page
//! number only.
//!
//! The pages are in groups of a master page each: those of each page
//! number format (`\frontmatter`'s roman numbers), the pages that start a
//! chapter (`\thispagestyle{plain}`), the first page where it differs.
//! Where TeX's page numbers restart (`\mainmatter`), the paragraph that
//! starts the page restarts Writer's.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use crate::collect::Run;
use crate::para::Styles;
use crate::styles::{StyleSet, escape, pt, text_content, text_props};

/// A run of text above or below a page's text block, or a picture (see
/// [`HeadPicture`]).
pub struct Outside<'a> {
    pub page: usize,
    pub head: bool,
    pub run: Cow<'a, Run>,
    pub picture: Option<HeadPicture>,
    /// The page's text block.
    pub block: [f64; 4],
}

/// A picture in a head or foot (fancyhdr's `\includegraphics`): its
/// file in the package (name, media type, and its data if not added
/// yet), its box, and its alternative text. Its run's text is a marker
/// ([`picture_run`]), the same for the same picture on all pages;
/// the run's baseline is the picture's bottom.
#[derive(Clone)]
pub struct HeadPicture {
    pub name: String,
    pub mime: &'static str,
    pub data: Option<Vec<u8>>,
    pub b: [f64; 4],
    pub alt: String,
}

/// The characters around a picture's marker.
const PIC_START: char = '\u{E000}';
const PIC_END: char = '\u{E001}';

/// The run of picture `p` in a head or foot: its marker (`key`: what
/// tells it from other pictures) as text, its bottom its baseline, its
/// size that of text, so that the spaces around it are measured as
/// text's.
pub fn picture_run(p: &HeadPicture, key: &str) -> Run {
    Run {
        text: format!("{PIC_START}{key}{PIC_END}"),
        char_x: Vec::new(),
        codes: Vec::new(),
        x0: p.b[0],
        x1: p.b[2],
        y: p.b[3],
        size: 10.0,
        font: String::new(),
        color: [0.0; 3],
        taken: true,
        eol: false,
        hyphen: false,
        small_caps: false,
    }
}

/// A heading of the document, for the chapter fields of running heads.
pub struct Heading {
    /// The page it is on, its outline level.
    pub page: usize,
    pub level: usize,
    /// Its text (without the label of the outline numbering), what a
    /// field of its name shows.
    pub name: String,
    /// Its title: its text without the number at its start (`1.1`).
    pub title: String,
    /// The label that the outline numbering shows (`Chapter 1`), and its
    /// number.
    pub label: Option<(String, String)>,
}

/// A paragraph that starts a page: its page, and whether the page is a
/// right-hand one (after `\cleardoublepage`'s empty pages).
pub struct Start {
    pub page: usize,
    pub right: bool,
}

/// What the running heads and feet are made of.
pub struct Pages<'a> {
    pub outside: &'a [Outside<'a>],
    /// The number of pages, their size and text block (of the first).
    pub count: usize,
    pub size: (f64, f64),
    pub block: [f64; 4],
    /// Whether the even pages' margins are the odd pages' mirrored (a
    /// two-sided document whose inner and outer margins differ).
    pub mirrored: bool,
    pub headings: &'a [Heading],
    /// The pages that start a chapter.
    pub openers: &'a HashSet<usize>,
    /// The paragraphs that start pages, in order.
    pub starts: &'a [Start],
}

/// Whether text is a page number (arabic or roman).
pub fn is_page_number(t: &str) -> bool {
    let t = t.trim();
    !t.is_empty()
        && t.len() <= 6
        && (t.chars().all(|c| c.is_ascii_digit()) || t.chars().all(|c| "ivxlcdm".contains(c)))
}

/// A page number's format (`1` or `i`) and value.
fn number_value(t: &str) -> Option<(char, u32)> {
    let t = t.trim();
    if !is_page_number(t) {
        return None;
    }
    if t.chars().all(|c| c.is_ascii_digit()) {
        return Some(('1', t.parse().ok()?));
    }
    let digit = |c: char| match c {
        'i' => 1,
        'v' => 5,
        'x' => 10,
        'l' => 50,
        'c' => 100,
        'd' => 500,
        _ => 1000,
    };
    let d: Vec<i64> = t.chars().map(digit).collect();
    let mut v = 0;
    for (k, &x) in d.iter().enumerate() {
        if d.get(k + 1).is_some_and(|&n| n > x) {
            v -= x;
        } else {
            v += x;
        }
    }
    (v > 0).then_some(('i', v as u32))
}

/// Where a part of a head or foot line is.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
enum Place {
    Left,
    Centre,
    Right,
}

/// The separator of the chapter fields in a part's text (see
/// [`chapter_fields`]).
const FIELD: char = '\u{1}';

/// A part of a head or foot line: its text, its first run's style, where
/// it is. The text of a part that shows headings has their chapter fields
/// (between [`FIELD`]s: their display, `N` the number, `P` the number
/// without prefix, `T` the title, and their level), in a case
/// (`fo:text-transform`) other than the headings', and the text the
/// fields show on the page.
struct Piece<'a> {
    text: String,
    run: &'a Run,
    place: Place,
    number: bool,
    case: Option<&'static str>,
    shown: Vec<String>,
}

/// A head or foot line of a page: its parts, its baseline's distance
/// from the text block.
struct PageLine<'a> {
    pieces: Vec<Piece<'a>>,
    dy: f64,
}

impl PageLine<'_> {
    /// What the line is, for comparing pages: the parts' places and texts
    /// (`#` for page numbers); the page numbers only.
    fn key(&self, numbers_only: bool) -> Vec<(Place, String)> {
        self.pieces
            .iter()
            .filter(|p| p.number || !numbers_only)
            .map(|p| {
                let t = match p.case {
                    _ if p.number => "#".into(),
                    Some(c) => format!("{c}{FIELD}{}", p.text),
                    None => p.text.clone(),
                };
                (p.place, t)
            })
            .collect()
    }
}

/// The page's head (or foot) line: the runs on the baseline nearest to
/// the text block, cut into parts at wide spaces.
fn page_line<'a>(runs: &[&'a Outside<'a>], head: bool) -> Option<PageLine<'a>> {
    let block = runs.first()?.block;
    let edge = |o: &Outside| {
        if head {
            block[1] - o.run.y
        } else {
            o.run.y - (block[1] + block[3])
        }
    };
    let dy = runs.iter().map(|o| edge(o)).fold(f64::MAX, f64::min);
    let mut line: Vec<&Run> = runs
        .iter()
        .filter(|o| edge(o) < dy + 0.6 * o.run.size.max(6.0))
        .map(|o| &*o.run)
        .collect();
    line.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    // The parts: (text, first run, x0, x1).
    let mut parts: Vec<(String, &Run, f64, f64)> = Vec::new();
    let mut prev_x1: Option<f64> = None;
    for r in line {
        let chars: Vec<char> = r.text.chars().collect();
        let x_of = |i: usize| -> f64 {
            if r.char_x.len() == chars.len() {
                r.char_x.get(i).copied().unwrap_or(r.x1)
            } else if i == 0 {
                r.x0
            } else {
                r.x1
            }
        };
        let em = r.size.max(1.0);
        let mut start = 0;
        for i in 0..=chars.len() {
            // A wide space in the run ends a part.
            let cut = i == chars.len()
                || (chars[i] == ' ' && i + 1 < chars.len() && x_of(i + 1) - x_of(i) > 1.5 * em);
            if !cut {
                continue;
            }
            let text: String = chars[start..i].iter().collect();
            let (x0, x1) = (x_of(start), x_of(i));
            start = i + 1;
            if text.trim().is_empty() {
                continue;
            }
            match (parts.last_mut(), prev_x1) {
                (Some(p), Some(px)) if x0 - px < 1.5 * em => {
                    if x0 - px > 0.15 * em && !p.0.ends_with(' ') && !text.starts_with(' ') {
                        p.0.push(' ');
                    }
                    p.0.push_str(&text);
                    p.3 = x1;
                }
                _ => parts.push((text, r, x0, x1)),
            }
            prev_x1 = Some(x1);
        }
    }
    let (left, width) = (block[0], block[2]);
    let pieces: Vec<Piece> = parts
        .into_iter()
        .map(|(text, run, x0, x1)| {
            let mid = (x0 + x1) / 2.0;
            let place = if (mid - (left + width / 2.0)).abs() < 10.0 {
                Place::Centre
            } else if (x0 - left).abs() < 3.0 {
                Place::Left
            } else if (x1 - (left + width)).abs() < 3.0 {
                Place::Right
            } else if mid < left + width / 3.0 {
                Place::Left
            } else if mid > left + 2.0 * width / 3.0 {
                Place::Right
            } else {
                Place::Centre
            };
            let text = text.trim().to_owned();
            Piece {
                number: is_page_number(&text),
                text,
                run,
                place,
                case: None,
                shown: Vec::new(),
            }
        })
        .collect();
    (!pieces.is_empty()).then_some(PageLine { pieces, dy })
}

/// Text with its runs of white space one space.
fn normalize(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where `needle` is in `hay` as words (not inside a word), first.
fn find_word(hay: &str, needle: &str) -> Option<usize> {
    word_places(hay, needle).next()
}

/// The places of `needle` in `hay` as words.
fn word_places<'a>(hay: &'a str, needle: &'a str) -> impl Iterator<Item = usize> + 'a {
    hay.match_indices(needle).map(|m| m.0).filter(move |&i| {
        !needle.is_empty()
            && !hay[..i]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric)
            && !hay[i + needle.len()..]
                .chars()
                .next()
                .is_some_and(char::is_alphanumeric)
    })
}

/// Text `t` of a head's part as the chapter fields of heading `h` (its
/// title, after its label or number), if it shows them, ignoring case:
/// the text with the fields (see [`Piece`]), what they show, the case.
/// A number in the heading's text is in its name's field, with or without
/// the head's (`1.1.` for `1.1`, as book's `\sectionmark` has it).
fn heading_fields(t: &str, h: &Heading) -> Option<(String, Vec<String>, Option<&'static str>)> {
    let lower = t.to_lowercase();
    let title = normalize(&h.title);
    let title_l = title.to_lowercase();
    // (Lengths that change with the case: no comparison.)
    if lower.len() != t.len()
        || title_l.len() != title.len()
        || title.chars().filter(|c| c.is_alphanumeric()).count() < 2
    {
        return None;
    }
    // (Its last place: after a label that has the same words.)
    let at = word_places(&lower, &title_l).last()?;
    let shown_title = &t[at..at + title.len()];
    let case = if shown_title == title {
        None
    } else if shown_title == title.to_uppercase() {
        Some("uppercase")
    } else if shown_title == title_l {
        Some("lowercase")
    } else {
        None
    };
    let (mut text, mut shown) = (String::new(), Vec::new());
    let field = |text: &mut String, kind: char| {
        let _ = write!(text, "{FIELD}{kind}{}{FIELD}", h.level);
    };
    let lower = &lower[..at];
    let mut before = &t[..at];
    if let Some((label, number)) = &h.label {
        // The label or the number of the outline numbering before the
        // title.
        let found = find_word(lower, &normalize(label).to_lowercase())
            .map(|i| (i, normalize(label), 'N'))
            .or_else(|| find_word(lower, number).map(|i| (i, number.clone(), 'P')));
        if let Some((i, s, kind)) = found {
            text.push_str(&before[..i]);
            field(&mut text, kind);
            shown.push(s.clone());
            before = &before[i + s.len()..];
        }
    } else if let Some(number) = normalize(&h.name)
        .strip_suffix(&title)
        .map(str::trim)
        .filter(|n| !n.is_empty())
    {
        // The number of the heading's text just before the title (with
        // punctuation): in the name's field.
        if let Some(i) = find_word(lower, &number.to_lowercase())
            && lower[i + number.len()..]
                .chars()
                .all(|c| c.is_whitespace() || c.is_ascii_punctuation())
        {
            before = &before[..i];
        }
    }
    text.push_str(before);
    field(&mut text, 'T');
    shown.push(normalize(&h.name));
    text.push_str(&t[at + title.len()..]);
    Some((text, shown, case))
}

/// The parts of `line` (on page `page`) that show the text of a heading
/// in effect on the page (on it, or the last before it, of each level):
/// their chapter fields.
fn chapter_fields(line: &mut PageLine, page: usize, headings: &[Heading]) {
    let mut levels: Vec<usize> = headings.iter().map(|h| h.level).collect();
    levels.sort_unstable();
    levels.dedup();
    for p in line.pieces.iter_mut().filter(|p| !p.number) {
        let t = normalize(&p.text);
        let found = levels.iter().find_map(|&l| {
            let before = headings.iter().rfind(|h| h.level == l && h.page < page);
            let on = headings.iter().filter(|h| h.level == l && h.page == page);
            before
                .into_iter()
                .chain(on)
                .find_map(|h| heading_fields(&t, h))
        });
        if let Some((text, shown, case)) = found {
            (p.text, p.shown, p.case) = (text, shown, case);
        }
    }
}

/// What a header or footer shows: the key of the lines (see
/// [`PageLine::key`]) and whether it is their page numbers only.
type Choice = (Vec<(Place, String)>, bool);

/// The parts that the `count` pages that `on` accepts have in `lines`:
/// their text, if more than half of the pages have it, at least
/// `min_text` of them, and no page has another text (a section's title
/// that changes), else their page number, if at least half of the pages
/// have it.
fn choose(
    lines: &[(usize, PageLine)],
    on: &dyn Fn(usize) -> bool,
    count: usize,
    min_text: usize,
) -> Option<Choice> {
    [false, true].into_iter().find_map(|numbers_only| {
        let mut counts: HashMap<Vec<(Place, String)>, usize> = HashMap::new();
        for (_, l) in lines.iter().filter(|(p, _)| on(*p)) {
            let k = l.key(numbers_only);
            if !k.is_empty() {
                *counts.entry(k).or_default() += 1;
            }
        }
        let texts = counts
            .keys()
            .filter(|k| k.iter().any(|(_, t)| t != "#"))
            .count();
        if !numbers_only && texts > 1 {
            return None;
        }
        let (key, n) = counts
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))?;
        let enough = if numbers_only {
            n * 2 >= count
        } else {
            n * 2 > count && n >= min_text
        };
        enough.then_some((key, numbers_only))
    })
}

/// The automatic styles of the headers' and footers' paragraphs and
/// spans (in the styles' file).
struct AutoStyles {
    para: StyleSet,
    text: StyleSet,
}

/// The graphic style of the pictures in heads and feet.
const PIC_STYLE: &str = "MGr1";

/// Text `s` of a part of a head or foot with the pictures of its markers
/// (see [`HeadPicture`]): pictures anchored as characters, on the
/// baseline. A picture's file is added to the package the first time.
fn with_pictures(
    s: &str,
    pictures: &mut HashMap<String, HeadPicture>,
    styles: &mut Styles,
) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find(PIC_START)
        && let Some(j) = rest[i..].find(PIC_END)
    {
        out.push_str(&text_content(&rest[..i]));
        let end = i + j + PIC_END.len_utf8();
        if let Some(p) = pictures.get_mut(&rest[i..end]) {
            if let Some(data) = p.data.take() {
                styles.files.push((p.name.clone(), p.mime, data));
            }
            let title = if p.alt.is_empty() {
                String::new()
            } else {
                format!("<svg:title>{}</svg:title>", escape(&p.alt))
            };
            let _ = write!(
                out,
                "<draw:frame draw:style-name=\"{PIC_STYLE}\" text:anchor-type=\"as-char\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\" draw:z-index=\"0\"><draw:image xlink:href=\"{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" draw:mime-type=\"{}\"/>{title}</draw:frame>",
                pt(p.b[1] - p.b[3]),
                pt(p.b[2] - p.b[0]),
                pt(p.b[3] - p.b[1]),
                escape(&p.name),
                p.mime
            );
        }
        rest = &rest[end..];
    }
    out.push_str(&text_content(rest));
    out
}

/// The paragraph of a header or footer: the parts of `line` (its page
/// numbers only, or all), in the common style `parent` whose text has
/// properties `base`; `pictures`: the pictures by marker.
#[allow(clippy::too_many_arguments)]
fn paragraph(
    line: &PageLine,
    numbers_only: bool,
    parent: &str,
    base: &str,
    width: f64,
    styles: &mut Styles,
    auto: &mut AutoStyles,
    pictures: &mut HashMap<String, HeadPicture>,
) -> String {
    let mut pieces: Vec<&Piece> = line
        .pieces
        .iter()
        .filter(|p| p.number || !numbers_only)
        .collect();
    pieces.sort_by_key(|p| p.place);
    // One part: aligned where it is; more: tabs to the centre and the
    // right edge.
    let props = match pieces.as_slice() {
        [p] => format!(
            "<style:paragraph-properties fo:text-align=\"{}\"/>",
            match p.place {
                Place::Left => "start",
                Place::Centre => "center",
                Place::Right => "end",
            }
        ),
        _ => format!(
            "<style:paragraph-properties fo:text-align=\"start\"><style:tab-stops><style:tab-stop style:position=\"{}\" style:type=\"center\"/><style:tab-stop style:position=\"{}\" style:type=\"right\"/></style:tab-stops></style:paragraph-properties>",
            pt(width / 2.0),
            pt(width)
        ),
    };
    let name = auto.para.get_child_on(parent, None, props);
    let mut content = String::new();
    let mut at = match pieces.as_slice() {
        [p] => p.place,
        _ => Place::Left,
    };
    for p in &pieces {
        while at < p.place {
            content.push_str("<text:tab/>");
            at = if at == Place::Left {
                Place::Centre
            } else {
                Place::Right
            };
        }
        let r = p.run;
        // A picture, alone: no span.
        if r.font.is_empty() && !p.number {
            content.push_str(&with_pictures(&p.text, pictures, styles));
            continue;
        }
        let face = styles.fonts.get(&r.font);
        let mut props = text_props(face, r.size, r.color, 0.0, r.small_caps);
        let body = if p.number {
            format!(
                "<text:page-number text:select-page=\"current\">{}</text:page-number>",
                escape(&p.text)
            )
        } else {
            // Text, and chapter fields between FIELDs.
            let mut body = String::new();
            let mut shown = p.shown.iter();
            for (k, s) in p.text.split(FIELD).enumerate() {
                if k % 2 == 0 {
                    body.push_str(&with_pictures(s, pictures, styles));
                    continue;
                }
                let display = match s.chars().next() {
                    Some('N') => "number",
                    Some('P') => "plain-number",
                    _ => "name",
                };
                let _ = write!(
                    body,
                    "<text:chapter text:display=\"{display}\" text:outline-level=\"{}\">{}</text:chapter>",
                    &s[1..],
                    escape(shown.next().map_or("", |s| s.as_str()))
                );
            }
            body
        };
        if let Some(case) = p.case {
            props.truncate(props.len() - 2);
            let _ = write!(props, " fo:text-transform=\"{case}\"/>");
        }
        if props == base {
            content.push_str(&body);
        } else {
            let style = auto.text.get(props);
            let _ = write!(
                content,
                "<text:span text:style-name=\"{style}\">{body}</text:span>"
            );
        }
    }
    format!("<text:p text:style-name=\"{name}\">{content}</text:p>")
}

/// A header or footer of a master page: what it shows on the right-hand
/// pages (all, if not on the left) and on the left-hand pages, its XML,
/// its height above and below the baseline, and its baseline's distance
/// from the text block.
struct Element {
    right: Choice,
    left: Option<Choice>,
    xml: String,
    ascent: f64,
    descent: f64,
    dy: f64,
}

impl Element {
    /// Whether it shows what a page (odd or not) has as `line`.
    fn fits(this: Option<&Element>, line: Option<&PageLine>, odd: bool) -> bool {
        match (this, line) {
            (None, l) => l.is_none(),
            (Some(e), l) => {
                let c = match &e.left {
                    Some(left) if !odd => left,
                    _ => &e.right,
                };
                l.is_some_and(|l| l.key(c.1) == c.0)
            }
        }
    }
}

/// What the headers and footers are built with.
struct Builder<'s, 'f> {
    styles: &'s mut Styles<'f>,
    auto: AutoStyles,
    /// The common paragraph styles (`Header`, `Footer`), and the text
    /// properties of each (the first element's).
    common: String,
    base: [Option<String>; 2],
    width: f64,
    /// The pictures of heads and feet, by marker.
    pictures: HashMap<String, HeadPicture>,
}

impl Builder<'_, '_> {
    /// The header (`head`) or footer of the pages that `on` accepts (of
    /// the document's `pages`, `odd` telling the right-hand ones): the
    /// parts of their lines that most have. Where the odd and the even
    /// pages differ (two-sided documents), the even pages' are the left
    /// pages'.
    fn element(
        &mut self,
        lines: &[(usize, PageLine)],
        on: &dyn Fn(usize) -> bool,
        odd: &dyn Fn(usize) -> bool,
        pages: usize,
        head: bool,
    ) -> Option<Element> {
        let (odds, evens) = (1..=pages).filter(|&p| on(p)).fold((0, 0), |(o, e), p| {
            if odd(p) { (o + 1, e) } else { (o, e + 1) }
        });
        let count = odds + evens;
        let all = choose(lines, on, count, count.min(2));
        let right = choose(lines, &|p| on(p) && odd(p), odds, odds.min(2));
        let left = choose(lines, &|p| on(p) && !odd(p), evens, evens.min(2));
        // (The same on all pages: one, whatever the pages' parity.)
        let same = all.as_ref().is_some_and(|(key, numbers)| {
            lines
                .iter()
                .filter(|(p, _)| on(*p))
                .all(|(_, l)| l.key(*numbers) == *key)
        });
        let (right, left) = match (right, left, all) {
            (Some(o), Some(e), _) if o != e && !same => (o, Some(e)),
            // No right-hand page with a line (a chapter's first pages
            // are not in the group): the left pages' for them.
            (None, Some(e), Some(a)) if a != e && !same => (a, Some(e)),
            (None, Some(e), _) => (e, None),
            (_, _, a) => (a?, None),
        };
        // The lines of the pages that show a choice, and one of them.
        let matching = |c: &Choice, parity: Option<bool>| -> Vec<&PageLine> {
            lines
                .iter()
                .filter(|(p, l)| on(*p) && parity.is_none_or(|k| odd(*p) == k) && l.key(c.1) == c.0)
                .map(|(_, l)| l)
                .collect()
        };
        let mut rights = matching(&right, left.as_ref().map(|_| true));
        if rights.is_empty() {
            rights = matching(&right, None);
        }
        let line = *rights.get(rights.len() / 2)?;
        let mut dys: Vec<f64> = rights.iter().map(|l| l.dy).collect();
        dys.sort_by(f64::total_cmp);
        let dy = dys[dys.len() / 2];
        // (Text's, not a picture's.)
        let text = |p: &&Piece| !p.run.font.is_empty();
        let first = line
            .pieces
            .iter()
            .filter(text)
            .find(|p| p.number || !right.1)
            .or_else(|| line.pieces.iter().find(text))
            .map_or(line.pieces[0].run, |p| p.run);
        let size = line
            .pieces
            .iter()
            .filter(text)
            .map(|p| p.run.size)
            .fold(first.size, f64::max);
        // The height of the line: its text's, or its pictures' above the
        // baseline.
        let ascent = line
            .pieces
            .iter()
            .filter(|p| p.number || !right.1)
            .flat_map(|p| p.text.split(PIC_START).skip(1))
            .filter_map(|m| {
                let m = format!("{PIC_START}{}{PIC_END}", m.split(PIC_END).next()?);
                self.pictures.get(&m).map(|p| p.b[3] - p.b[1])
            })
            .fold(0.9 * size, f64::max);
        let (name, element) = if head {
            ("Header", "header")
        } else {
            ("Footer", "footer")
        };
        let base = match &self.base[usize::from(!head)] {
            Some(b) => b.clone(),
            None => {
                let base = if first.font.is_empty() {
                    String::new()
                } else {
                    let face = self.styles.fonts.get(&first.font);
                    text_props(face, first.size, first.color, 0.0, first.small_caps)
                };
                let _ = writeln!(
                    self.common,
                    "<style:style style:name=\"{name}\" style:family=\"paragraph\" style:parent-style-name=\"Standard\" style:class=\"extra\">{base}</style:style>"
                );
                self.base[usize::from(!head)] = Some(base.clone());
                base
            }
        };
        let (w, styles, auto, pics) = (
            self.width,
            &mut *self.styles,
            &mut self.auto,
            &mut self.pictures,
        );
        let mut xml = format!(
            "<style:{element}>{}</style:{element}>",
            paragraph(line, right.1, name, &base, w, styles, auto, pics)
        );
        if let Some(left) = &left {
            let lefts = matching(left, Some(false));
            let _ = write!(
                xml,
                "<style:{element}-left>{}</style:{element}-left>",
                paragraph(
                    lefts[lefts.len() / 2],
                    left.1,
                    name,
                    &base,
                    w,
                    styles,
                    auto,
                    pics
                )
            );
        }
        Some(Element {
            right,
            left,
            xml,
            ascent,
            descent: 0.3 * size,
            dy,
        })
    }
}

/// What a master page is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// The pages of a page number format.
    Main,
    /// The pages that start a chapter.
    Chapter,
    /// The first page.
    First,
}

/// The pages of a master page: their number format, whether the chapter
/// they are in is numbered by the outline numbering (has a label).
type Group = (char, bool);

/// A master page: what it is for, its group of pages, whether it is for
/// right-hand pages, its name, header and footer.
struct Master {
    kind: Kind,
    group: Group,
    right: bool,
    name: String,
    head: Option<usize>,
    foot: Option<usize>,
}

/// The headers and footers of the document.
pub struct HeadFoot {
    /// The common paragraph styles of their text, the automatic styles of
    /// their paragraphs and spans and the page layouts (in the styles'
    /// file), and the master pages.
    pub style: String,
    pub auto: String,
    pub masters: String,
    /// For each paragraph that starts a page (see [`Pages::starts`]), the
    /// master page and page number it starts, if it starts one.
    pub assign: Vec<Option<(String, Option<u32>)>>,
}

/// A master page's style name, of display name `display`.
fn style_name(display: &str) -> String {
    display.replace(' ', "_20_")
}

/// The headers and footers of the master pages, the master pages and
/// what paragraphs start them (see the module's documentation).
pub fn heads_and_feet(doc: &Pages, styles: &mut Styles) -> HeadFoot {
    let count = doc.count.max(1);
    // Each page's head and foot lines, their headings' fields.
    let mut lines: [Vec<(usize, PageLine)>; 2] = [Vec::new(), Vec::new()];
    for (k, head) in [true, false].into_iter().enumerate() {
        let mut by_page: HashMap<usize, Vec<&Outside>> = HashMap::new();
        for o in doc.outside.iter().filter(|o| o.head == head) {
            by_page.entry(o.page).or_default().push(o);
        }
        lines[k] = by_page
            .into_iter()
            .filter_map(|(page, runs)| {
                let mut l = page_line(&runs, head)?;
                chapter_fields(&mut l, page, doc.headings);
                Some((page, l))
            })
            .collect();
        lines[k].sort_by_key(|l| l.0);
    }
    // The pages' numbers: format and value, where shown.
    let mut numbers: HashMap<usize, (char, u32)> = HashMap::new();
    for (p, l) in lines.iter().flatten() {
        if let Some(n) = l
            .pieces
            .iter()
            .find(|p| p.number)
            .and_then(|p| number_value(&p.text))
        {
            numbers.entry(*p).or_insert(n);
        }
    }
    // The format of each page: its number's, or the last page's before
    // (the next page's before the first number).
    let first_format = (1..=count)
        .find_map(|p| numbers.get(&p))
        .map_or('1', |n| n.0);
    let mut format = vec!['1'; count + 1];
    let mut f = first_format;
    for (p, slot) in format.iter_mut().enumerate().skip(1) {
        if let Some(n) = numbers.get(&p) {
            f = n.0;
        }
        *slot = f;
    }
    // Restarts: where a number is not the last one's next (or the page's
    // own, at the first), at the closest page after that one that a
    // paragraph starts.
    let start_pages: Vec<usize> = doc.starts.iter().map(|s| s.page).collect();
    let mut restarts: HashMap<usize, u32> = HashMap::new();
    let mut last: Option<(usize, char, u32)> = None;
    for p in 1..=count {
        let Some(&(f, v)) = numbers.get(&p) else {
            continue;
        };
        let expected = last.map_or(p as i64, |(q, g, w)| {
            if g == f {
                i64::from(w) + (p - q) as i64
            } else {
                -1
            }
        });
        if i64::from(v) != expected {
            let after = last.map_or(0, |l| l.0);
            if let Some(&r) = start_pages.iter().rev().find(|&&s| s > after && s <= p) {
                let value = i64::from(v) - (p - r) as i64;
                if value >= 1 {
                    restarts.insert(r, value as u32);
                }
            }
        }
        last = Some((p, f, v));
    }
    // The parity of each page: of its number (Writer's left and right
    // pages), shown or counted from the last.
    let mut odd = vec![true; count + 1];
    let mut last: Option<(usize, u32)> = None;
    for (p, slot) in odd.iter_mut().enumerate().skip(1) {
        if let Some(&(_, v)) = numbers.get(&p) {
            last = Some((p, v));
        }
        let v = last.map_or(p, |(q, v)| v as usize + (p - q));
        *slot = v % 2 == 1;
    }
    let odd = |p: usize| odd.get(p).copied().unwrap_or(p % 2 == 1);
    let line_of = |k: usize, p: usize| {
        lines[k]
            .binary_search_by_key(&p, |l| l.0)
            .ok()
            .map(|i| &lines[k][i].1)
    };
    let mut b = Builder {
        styles,
        auto: AutoStyles {
            para: StyleSet::new("paragraph", "MP"),
            text: StyleSet::new("text", "MT"),
        },
        common: String::new(),
        base: [None, None],
        width: doc.block[2],
        pictures: HashMap::new(),
    };
    for o in doc.outside {
        if let Some(p) = &o.picture {
            b.pictures
                .entry(o.run.text.clone())
                .or_insert_with(|| p.clone());
        }
    }
    let mut elements: Vec<Element> = Vec::new();
    let element =
        |b: &mut Builder, elements: &mut Vec<Element>, on: &dyn Fn(usize) -> bool, head: bool| {
            let e = b.element(&lines[usize::from(!head)], on, &odd, count, head)?;
            elements.push(e);
            Some(elements.len() - 1)
        };
    // The groups of pages: by format, and by whether their chapter is
    // numbered (the appendices' and unnumbered chapters' heads show
    // their titles only, the numbered chapters' their numbers too).
    let mut group = vec![('1', false); count + 1];
    let mut labelled = false;
    for p in 1..=count {
        if let Some(h) = doc.headings.iter().rfind(|h| h.level == 1 && h.page == p) {
            labelled = h.label.is_some();
        }
        group[p] = (format[p], labelled);
    }
    // The groups, the main one (of most pages) first.
    let mut groups: Vec<Group> = group[1..].to_vec();
    groups.sort_unstable();
    groups.dedup();
    groups.sort_by_key(|g| std::cmp::Reverse(group[1..].iter().filter(|h| *h == g).count()));
    let main_group = groups.first().copied().unwrap_or(('1', false));
    let opener = |p: usize| doc.openers.contains(&p);
    let mut masters: Vec<Master> = Vec::new();
    for &f in &groups {
        // The pages of the group (but those that start chapters).
        let on = |p: usize| group[p] == f && !opener(p);
        let head = element(&mut b, &mut elements, &on, true);
        let foot = element(&mut b, &mut elements, &on, false);
        masters.push(Master {
            kind: Kind::Main,
            group: f,
            right: false,
            name: String::new(),
            head,
            foot,
        });
    }
    let main_of = |masters: &[Master], f: Group| {
        masters
            .iter()
            .position(|m| m.kind == Kind::Main && m.group == f)
            .unwrap_or(0)
    };
    let fits = |elements: &[Element], m: &Master, p: usize| {
        Element::fits(m.head.map(|k| &elements[k]), line_of(0, p), odd(p))
            && Element::fits(m.foot.map(|k| &elements[k]), line_of(1, p), odd(p))
    };
    // The pages that start chapters, if their heads and feet are not
    // their group's.
    for &f in &groups {
        let on = |p: usize| group[p] == f && opener(p);
        let main = main_of(&masters, f);
        if (1..=count).all(|p| !on(p) || fits(&elements, &masters[main], p)) {
            continue;
        }
        let head = element(&mut b, &mut elements, &on, true);
        let foot = element(&mut b, &mut elements, &on, false);
        masters.push(Master {
            kind: Kind::Chapter,
            group: f,
            right: false,
            name: String::new(),
            head,
            foot,
        });
    }
    // The first page, if it differs.
    if count > 1 && !opener(1) && !fits(&elements, &masters[main_of(&masters, group[1])], 1) {
        let head = element(&mut b, &mut elements, &|p| p == 1, true);
        let foot = element(&mut b, &mut elements, &|p| p == 1, false);
        masters.push(Master {
            kind: Kind::First,
            group: group[1],
            right: false,
            name: String::new(),
            head,
            foot,
        });
    }
    let fmt_name = |f: char| match f {
        '1' => "Arabic",
        _ => "Roman",
    };
    // The names: of the format and the kind of chapters where they are
    // not the main group's (`Roman Pages`, `Unnumbered Chapter`).
    for m in &mut masters {
        let (f, labelled) = m.group;
        let mut words = Vec::new();
        if f != main_group.0 {
            words.push(fmt_name(f));
        }
        let both = groups.contains(&(f, !labelled));
        if both && (f != main_group.0 || labelled != main_group.1) {
            words.push(if labelled { "Numbered" } else { "Unnumbered" });
        }
        m.name = match m.kind {
            Kind::Main if words.is_empty() => "Standard".to_owned(),
            Kind::Main => format!("{} Pages", words.join(" ")),
            Kind::Chapter => {
                words.push("Chapter");
                words.join(" ")
            }
            Kind::First => "First Page".to_owned(),
        };
    }
    // The master page of each page; the paragraphs that start pages
    // start theirs where Writer would not (after the last's), or where
    // the numbers restart.
    let desired = |masters: &[Master], p: usize| -> usize {
        let f = group.get(p).copied().unwrap_or(main_group);
        let find = |k: Kind| masters.iter().position(|m| m.kind == k && m.group == f);
        if opener(p)
            && let Some(c) = find(Kind::Chapter)
        {
            return c;
        }
        if p == 1
            && let Some(c) = masters.iter().position(|m| m.kind == Kind::First)
        {
            return c;
        }
        main_of(masters, f)
    };
    let next = |masters: &[Master], m: usize| match masters[m].kind {
        Kind::Main if !masters[m].right => m,
        _ => main_of(masters, masters[m].group),
    };
    let standard = main_of(&masters, main_group);
    let mut used: Vec<bool> = vec![false; masters.len()];
    used[standard] = true;
    let mut assign: Vec<Option<(usize, Option<u32>)>> = vec![None; doc.starts.len()];
    let mut cur: Option<usize> = None;
    let mut last_page = 0;
    for (i, s) in doc.starts.iter().enumerate() {
        if s.page == last_page {
            continue;
        }
        let base = desired(&masters, s.page);
        let want = if s.right {
            match masters.iter().position(|m| {
                m.right && m.kind == masters[base].kind && m.group == masters[base].group
            }) {
                Some(r) => r,
                None => {
                    let m = &masters[base];
                    let name = if base == standard {
                        "Right Page".to_owned()
                    } else {
                        format!("Right {}", m.name)
                    };
                    masters.push(Master {
                        kind: m.kind,
                        group: m.group,
                        right: true,
                        name,
                        head: m.head,
                        foot: m.foot,
                    });
                    used.push(false);
                    masters.len() - 1
                }
            }
        } else {
            base
        };
        let natural = match cur {
            None => standard,
            Some(c) if s.page == last_page + 1 => next(&masters, c),
            Some(c) => next(&masters, next(&masters, c)),
        };
        let restart = restarts.get(&s.page).copied();
        if want != natural || restart.is_some() {
            assign[i] = Some((want, restart));
            used[want] = true;
            let n = next(&masters, want);
            used[n] = true;
        }
        cur = Some(want);
        last_page = s.page;
    }
    // The page layouts (one per distinct one) and the master pages.
    let (w, h) = doc.size;
    let block = doc.block;
    let mut layouts: Vec<String> = Vec::new();
    let mut out = HeadFoot {
        style: String::new(),
        auto: String::new(),
        masters: String::new(),
        assign: assign
            .into_iter()
            .map(|a| a.map(|(m, n)| (style_name(&masters[m].name), n)))
            .collect(),
    };
    let mut order: Vec<usize> = (0..masters.len()).filter(|&m| used[m]).collect();
    order.sort_by_key(|&m| m != standard);
    for m in order {
        let master = &masters[m];
        let (mut top, mut bottom) = (block[1], h - block[1] - block[3]);
        let mut extra = String::new();
        for (k, e) in [master.head, master.foot].into_iter().enumerate() {
            let Some(e) = e.map(|k| &elements[k]) else {
                continue;
            };
            let head = k == 0;
            // The head or foot: from its line to the text block; the
            // page's margin beyond it.
            let line_h = e.ascent + e.descent;
            let (space, edge) = if head {
                ((e.dy - e.descent).max(0.0), block[1] - e.dy - e.ascent)
            } else {
                (
                    (e.dy - e.ascent).max(0.0),
                    h - (block[1] + block[3] + e.dy + e.descent),
                )
            };
            let (element, gap) = if head {
                ("header", "fo:margin-bottom")
            } else {
                ("footer", "fo:margin-top")
            };
            let _ = write!(
                extra,
                "<style:{element}-style><style:header-footer-properties fo:min-height=\"{}\" {gap}=\"{}\"/></style:{element}-style>",
                pt(line_h),
                pt(space)
            );
            if head {
                top = edge;
            } else {
                bottom = edge;
            }
        }
        let props = format!(
            "<style:page-layout-properties fo:page-width=\"{}\" fo:page-height=\"{}\" fo:margin-top=\"{}\" fo:margin-bottom=\"{}\" fo:margin-left=\"{}\" fo:margin-right=\"{}\"{} style:print-orientation=\"{}\"/>{extra}",
            pt(w),
            pt(h),
            pt(top.max(0.0)),
            pt(bottom.max(0.0)),
            pt(block[0].max(0.0)),
            pt((w - block[0] - block[2]).max(0.0)),
            if master.group.0 == '1' {
                String::new()
            } else {
                format!(" style:num-format=\"{}\"", master.group.0)
            },
            if w > h { "landscape" } else { "portrait" },
        );
        // (Mirrored: the left margin is the inner one, the right on even
        // pages.)
        let usage = if master.right {
            " style:page-usage=\"right\""
        } else if doc.mirrored {
            " style:page-usage=\"mirrored\""
        } else {
            ""
        };
        let layout = format!("{usage}>{props}");
        let k = match layouts.iter().position(|l| *l == layout) {
            Some(k) => k,
            None => {
                let _ = writeln!(
                    out.auto,
                    "<style:page-layout style:name=\"pm{}\"{layout}</style:page-layout>",
                    layouts.len() + 1
                );
                layouts.push(layout);
                layouts.len() - 1
            }
        };
        let name = style_name(&master.name);
        let display = if name == master.name {
            String::new()
        } else {
            format!(" style:display-name=\"{}\"", escape(&master.name))
        };
        let n = next(&masters, m);
        let next = if n == m {
            String::new()
        } else {
            format!(
                " style:next-style-name=\"{}\"",
                style_name(&masters[n].name)
            )
        };
        let _ = writeln!(
            out.masters,
            "<style:master-page style:name=\"{name}\"{display} style:page-layout-name=\"pm{}\"{next}>{}{}</style:master-page>",
            k + 1,
            master.head.map_or("", |k| &elements[k].xml),
            master.foot.map_or("", |k| &elements[k].xml),
        );
    }
    out.style = b.common;
    if !b.pictures.is_empty() {
        let _ = writeln!(
            out.auto,
            "<style:style style:name=\"{PIC_STYLE}\" style:family=\"graphic\"><style:graphic-properties style:vertical-pos=\"from-top\" style:vertical-rel=\"baseline\" fo:padding=\"0pt\" fo:border=\"none\" draw:stroke=\"none\" draw:fill=\"none\"/></style:style>"
        );
    }
    out.auto = b.auto.para.xml + &b.auto.text.xml + &out.auto;
    out
}
