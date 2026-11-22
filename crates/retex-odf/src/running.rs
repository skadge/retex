//! Running heads and feet of the text document: the text TeX put above
//! and below the text block (the standard classes' `headings`,
//! `myheadings` and `plain` page styles, fancyhdr's, titleps's) as the
//! header and footer of the master page.
//!
//! The text of each page's head (or foot) line is cut into parts where
//! wide spaces separate it, each at the left, the centre or the right of
//! the text block; a part that is a page number is the page number field.
//! The parts that most pages have are the master page's: their text, or,
//! when the text changes from page to page (a section's title), their
//! page number only.

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::collect::Run;
use crate::para::Styles;
use crate::styles::{StyleSet, escape, pt, text_content, text_props};

/// A run of text above or below a page's text block.
pub struct Outside<'a> {
    pub page: usize,
    pub head: bool,
    pub run: &'a Run,
    /// The page's text block.
    pub block: [f64; 4],
}

/// Whether text is a page number (arabic or roman).
pub fn is_page_number(t: &str) -> bool {
    let t = t.trim();
    !t.is_empty()
        && t.len() <= 6
        && (t.chars().all(|c| c.is_ascii_digit()) || t.chars().all(|c| "ivxlcdm".contains(c)))
}

/// Where a part of a head or foot line is.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
enum Place {
    Left,
    Centre,
    Right,
}

/// A part of a head or foot line: its text, its first run's style, where
/// it is.
struct Piece<'a> {
    text: String,
    run: &'a Run,
    place: Place,
    number: bool,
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
                let t = if p.number { "#".into() } else { p.text.clone() };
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
        .map(|o| o.run)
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
            }
        })
        .collect();
    (!pieces.is_empty()).then_some(PageLine { pieces, dy })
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

/// The paragraph of a header or footer: the parts of `line` (its page
/// numbers only, or all), in the common style `parent` whose text has
/// properties `base`.
fn paragraph(
    line: &PageLine,
    numbers_only: bool,
    parent: &str,
    base: &str,
    width: f64,
    styles: &mut Styles,
    auto: &mut AutoStyles,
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
        let face = styles.fonts.get(&r.font);
        let props = text_props(face, r.size, r.color, 0.0, r.small_caps);
        let body = if p.number {
            format!(
                "<text:page-number text:select-page=\"current\">{}</text:page-number>",
                escape(&p.text)
            )
        } else {
            text_content(&p.text)
        };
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

/// The master page's header and footer.
pub struct HeadFoot {
    /// The paragraph styles of their text (common styles), the automatic
    /// styles of their paragraphs and spans (in the styles' file), the
    /// properties of the page's layout and master page, and the page's
    /// top and bottom margins.
    pub style: String,
    pub auto: String,
    pub layout: String,
    pub master: String,
    pub top: Option<f64>,
    pub bottom: Option<f64>,
}

/// The header and footer of the master page: the parts of the head and
/// foot lines that most of the `count` pages of height `h` have (text
/// block `block`). Where the odd and the even pages differ (two-sided
/// documents), the even pages' are the left pages' header or footer;
/// where the first page differs (a title page's page style), its own
/// are the first page's.
pub fn heads_and_feet(
    outside: &[Outside],
    count: usize,
    h: f64,
    block: [f64; 4],
    styles: &mut Styles,
) -> HeadFoot {
    let mut out = HeadFoot {
        style: String::new(),
        auto: String::new(),
        layout: String::new(),
        master: String::new(),
        top: None,
        bottom: None,
    };
    let mut auto = AutoStyles {
        para: StyleSet::new("paragraph", "MP"),
        text: StyleSet::new("text", "MT"),
    };
    // The header first (ODF's order of the elements).
    for head in [true, false] {
        let mut by_page: HashMap<usize, Vec<&Outside>> = HashMap::new();
        for o in outside.iter().filter(|o| o.head == head) {
            by_page.entry(o.page).or_default().push(o);
        }
        let mut lines: Vec<(usize, PageLine)> = by_page
            .into_iter()
            .filter_map(|(page, runs)| Some((page, page_line(&runs, head)?)))
            .collect();
        lines.sort_by_key(|l| l.0);
        let all = choose(&lines, &|_| true, count, count.min(2));
        let odd = choose(&lines, &|p| p % 2 == 1, count.div_ceil(2), 2);
        let even = choose(&lines, &|p| p % 2 == 0, count / 2, 2);
        let first_page = lines.iter().find(|(p, _)| *p == 1).map(|(_, l)| l);
        // None (an empty choice) but on the first page: the first page's.
        let (right, left) = match (odd, even) {
            (Some(o), Some(e)) if o != e => (o, Some(e)),
            _ => match all {
                Some(a) => (a, None),
                None if count > 1 && first_page.is_some() => ((Vec::new(), false), None),
                None => continue,
            },
        };
        // The lines of the pages that show a choice, and one of them.
        let matching = |c: &Choice, parity: Option<usize>| -> Vec<&PageLine> {
            lines
                .iter()
                .filter(|(p, l)| parity.is_none_or(|k| p % 2 == k) && l.key(c.1) == c.0)
                .map(|(_, l)| l)
                .collect()
        };
        let rights = match first_page {
            Some(l) if right.0.is_empty() => vec![l],
            _ => matching(&right, left.as_ref().map(|_| 1)),
        };
        let line = rights[rights.len() / 2];
        let mut dys: Vec<f64> = rights.iter().map(|l| l.dy).collect();
        dys.sort_by(f64::total_cmp);
        let dy = dys[dys.len() / 2];
        let first = line
            .pieces
            .iter()
            .find(|p| p.number || !right.1)
            .map_or(line.pieces[0].run, |p| p.run);
        let size = line
            .pieces
            .iter()
            .map(|p| p.run.size)
            .fold(first.size, f64::max);
        let face = styles.fonts.get(&first.font);
        let base = text_props(face, first.size, first.color, 0.0, first.small_caps);
        let (name, element) = if head {
            ("Header", "header")
        } else {
            ("Footer", "footer")
        };
        let main = if right.0.is_empty() {
            format!("<text:p text:style-name=\"{name}\"/>")
        } else {
            paragraph(line, right.1, name, &base, block[2], styles, &mut auto)
        };
        let mut xml = format!("<style:{element}>{main}</style:{element}>");
        if let Some(left) = &left {
            let lefts = matching(left, Some(0));
            let _ = write!(
                xml,
                "<style:{element}-left>{}</style:{element}-left>",
                paragraph(
                    lefts[lefts.len() / 2],
                    left.1,
                    name,
                    &base,
                    block[2],
                    styles,
                    &mut auto
                )
            );
        }
        // The first page's, where it differs (empty if it has none).
        if count > 1 && first_page.is_none_or(|l| l.key(right.1) != right.0) {
            let p = match first_page {
                Some(l) if !l.key(right.1).is_empty() => {
                    paragraph(l, right.1, name, &base, block[2], styles, &mut auto)
                }
                _ => format!("<text:p text:style-name=\"{name}\"/>"),
            };
            let _ = write!(xml, "<style:{element}-first>{p}</style:{element}-first>");
        }
        out.master.push_str(&xml);
        // The head or foot: from its line to the text block; the page's
        // margin beyond it.
        let line_h = 1.2 * size;
        let (space, edge) = if head {
            ((dy - 0.3 * size).max(0.0), block[1] - dy - 0.9 * size)
        } else {
            (
                (dy + 0.3 * size - line_h).max(0.0),
                h - (block[1] + block[3] + dy + 0.3 * size),
            )
        };
        let gap = if head {
            "fo:margin-bottom"
        } else {
            "fo:margin-top"
        };
        let _ = writeln!(
            out.style,
            "<style:style style:name=\"{name}\" style:family=\"paragraph\" style:parent-style-name=\"Standard\" style:class=\"extra\">{base}</style:style>"
        );
        let _ = write!(
            out.layout,
            "<style:{element}-style><style:header-footer-properties fo:min-height=\"{}\" {gap}=\"{}\"/></style:{element}-style>",
            pt(line_h),
            pt(space)
        );
        if head {
            out.top = Some(edge);
        } else {
            out.bottom = Some(edge);
        }
    }
    out.auto = auto.para.xml + &auto.text.xml;
    out
}
