//! The layout of a PDF as `odt-check` sees it: words and lines
//! (`pdftotext -raw -bbox`), text runs with their fonts
//! (`pdftohtml -xml`), pictures (inked regions of the page image outside
//! the words), and the zone of the page each belongs to.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

use regex::Regex;

use super::tolerance as tol;
use crate::raster::Image;
use crate::util::Result;

/// TeX points per PDF point (big point).
const PT_PER_BP: f64 = 72.27 / 72.0;

/// The page geometry of the document, from the lengths TeX reports at
/// `\begin{document}`, in PDF points.
#[derive(Clone, Debug)]
pub struct Geometry {
    /// Left edge of the text block on odd (or all) pages.
    pub left_odd: f64,
    /// Left edge of the text block on even pages of a two-sided document.
    pub left_even: f64,
    /// Top of the text block.
    pub top: f64,
    /// `\textwidth`.
    pub width: f64,
    /// `\textheight`.
    pub height: f64,
    /// `\footskip`.
    pub footskip: f64,
    pub twoside: bool,
}

/// The TeX code run before the document: it writes the page geometry to
/// the log, one length a line.
pub const PRELUDE: &str = "\\AddToHook{begindocument/end}{\
\\typeout{ODTCHECK hoffset=\\the\\hoffset}\
\\typeout{ODTCHECK voffset=\\the\\voffset}\\typeout{ODTCHECK oddsidemargin=\\the\\oddsidemargin}\
\\typeout{ODTCHECK evensidemargin=\\the\\evensidemargin}\\typeout{ODTCHECK topmargin=\\the\\topmargin}\
\\typeout{ODTCHECK headheight=\\the\\headheight}\\typeout{ODTCHECK headsep=\\the\\headsep}\
\\typeout{ODTCHECK textheight=\\the\\textheight}\\typeout{ODTCHECK textwidth=\\the\\textwidth}\
\\typeout{ODTCHECK footskip=\\the\\footskip}\
\\typeout{ODTCHECK twoside=\\csname if@twoside\\endcsname 1\\else 0\\fi}}";

impl Geometry {
    /// Reads the lengths [`PRELUDE`] writes from a log (the last value of
    /// each; lines of the log's echo of the command line that happen to
    /// start alike do not parse and are skipped).
    pub fn from_log(log: &str) -> Option<Geometry> {
        let mut v: HashMap<&str, f64> = HashMap::new();
        for line in log.lines() {
            let Some((k, val)) = line
                .strip_prefix("ODTCHECK ")
                .and_then(|r| r.split_once('='))
            else {
                continue;
            };
            if let Ok(num) = val.trim().trim_end_matches("pt").parse::<f64>() {
                v.insert(k, num);
            }
        }
        let g = |k: &str| v.get(k).copied();
        let bp = |x: f64| x / PT_PER_BP;
        let inch = 72.27;
        Some(Geometry {
            left_odd: bp(inch + g("hoffset")? + g("oddsidemargin")?),
            left_even: bp(inch + g("hoffset")? + g("evensidemargin")?),
            top: bp(inch + g("voffset")? + g("topmargin")? + g("headheight")? + g("headsep")?),
            width: bp(g("textwidth")?),
            height: bp(g("textheight")?),
            footskip: bp(g("footskip")?),

            twoside: g("twoside")? > 0.5,
        })
    }

    /// The left edge of the text block on page `index` (from 0).
    pub fn left(&self, index: usize) -> f64 {
        if self.twoside && index % 2 == 1 {
            self.left_even
        } else {
            self.left_odd
        }
    }

    pub fn bottom(&self) -> f64 {
        self.top + self.height
    }

    /// The zone of a point at height `y` (from the top of the page).
    pub fn zone_of(&self, y: f64) -> Zone {
        let foot = tol::FOOT_MIN.min(tol::FOOT_SKIP_FRACTION * self.footskip);
        if y < self.top - tol::HEAD_SLACK {
            Zone::Head
        } else if y > self.bottom() + foot {
            Zone::Foot
        } else {
            Zone::Body
        }
    }
}

/// Where on the page something is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Zone {
    Head,
    Body,
    Footnotes,
    Foot,
}

impl Zone {
    pub fn name(self) -> &'static str {
        match self {
            Zone::Head => "head",
            Zone::Body => "body",
            Zone::Footnotes => "footnotes",
            Zone::Foot => "foot",
        }
    }
}

/// A rectangle, from the top left corner of the page, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Rect {
    pub fn width(&self) -> f64 {
        self.x1 - self.x0
    }
    pub fn height(&self) -> f64 {
        self.y1 - self.y0
    }
    pub fn cx(&self) -> f64 {
        (self.x0 + self.x1) / 2.0
    }
    pub fn cy(&self) -> f64 {
        (self.y0 + self.y1) / 2.0
    }
    pub fn area(&self) -> f64 {
        self.width().max(0.0) * self.height().max(0.0)
    }
    pub fn intersection(&self, o: &Rect) -> f64 {
        let w = self.x1.min(o.x1) - self.x0.max(o.x0);
        let h = self.y1.min(o.y1) - self.y0.max(o.y0);
        if w > 0.0 && h > 0.0 { w * h } else { 0.0 }
    }
    fn scaled(&self, sx: f64, sy: f64) -> Rect {
        Rect {
            x0: self.x0 * sx,
            y0: self.y0 * sy,
            x1: self.x1 * sx,
            y1: self.y1 * sy,
        }
    }
}

/// A word of `pdftotext`.
#[derive(Clone, Debug)]
pub struct Word {
    pub rect: Rect,
    pub text: String,
    /// [`normalize`]d text, possibly empty.
    pub norm: String,
    /// Set in a mathematics font (by the text runs it overlaps).
    pub math: bool,
    /// Inside a picture.
    pub in_figure: bool,
    pub zone: Zone,
}

impl Word {
    /// Whether the word takes part in the text comparison.
    pub fn counts(&self) -> bool {
        !self.math && !self.in_figure && !self.norm.is_empty()
    }
}

/// A line of `pdftotext`.
#[derive(Clone, Debug)]
pub struct Line {
    pub rect: Rect,
    /// The range of its words in [`Page::words`].
    pub words: std::ops::Range<usize>,
}

/// A text run of `pdftohtml`: text in one font.
#[derive(Clone, Debug)]
pub struct Run {
    pub rect: Rect,
    pub size: f64,
    pub family: String,
    pub text: String,
}

/// A picture: an inked region of the page outside the words.
#[derive(Clone, Debug)]
pub struct Figure {
    pub rect: Rect,
    pub zone: Zone,
    /// The inked area, in square points (pictures that touch are one
    /// region, so they are compared by ink).
    pub ink: f64,
}

/// A horizontal rule (`\headrule`, a table's `\hline`, the footnote
/// rule): a thin run of ink at least a fifth of the page wide.
#[derive(Clone, Debug)]
pub struct Rule {
    pub y: f64,
    pub x0: f64,
    pub x1: f64,
    pub zone: Zone,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub width: f64,
    pub height: f64,
    pub words: Vec<Word>,
    pub lines: Vec<Line>,
    pub runs: Vec<Run>,
    pub figures: Vec<Figure>,
    pub rules: Vec<Rule>,
}

impl Page {
    /// The left edge of the text block as set: the most common left edge
    /// of the body's lines at least `full` wide (justified lines), `None`
    /// on a page with fewer than three such lines.
    pub fn block_left(&self, full: f64) -> Option<f64> {
        let mut hist: HashMap<i64, usize> = HashMap::new();
        for l in &self.lines {
            let ws = &self.words[l.words.clone()];
            if l.rect.width() >= full
                && ws.len() >= 3
                && ws.iter().all(|w| w.zone == Zone::Body && !w.in_figure)
            {
                *hist.entry(l.rect.x0.round() as i64).or_default() += 1;
            }
        }
        hist.into_iter()
            .filter(|&(_, n)| n >= 3)
            .max_by_key(|&(x, n)| (n, -x))
            .map(|(x, _)| x as f64)
    }

    /// The characters of the counted words.
    pub fn chars(&self) -> usize {
        self.words
            .iter()
            .filter(|w| w.counts())
            .map(|w| w.norm.chars().count())
            .sum()
    }
}

/// A PDF's pages.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub pages: Vec<Page>,
    /// The main text size: the most common word height of the body.
    pub text_size: f64,
}

/// Normalises a word for comparison: ligatures expanded, lower case,
/// letters and digits only (quotes, dashes and hyphens dropped).
pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{FB00}' => out.push_str("ff"),
            '\u{FB01}' => out.push_str("fi"),
            '\u{FB02}' => out.push_str("fl"),
            '\u{FB03}' => out.push_str("ffi"),
            '\u{FB04}' => out.push_str("ffl"),
            '\u{FB05}' | '\u{FB06}' => out.push_str("st"),
            '\u{0132}' | '\u{0133}' => out.push_str("ij"),
            '\u{00DF}' => out.push_str("ss"),
            c if c.is_alphanumeric() => out.extend(c.to_lowercase()),
            _ => {}
        }
    }
    out
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

fn attr(re: &Regex, tag: &str) -> HashMap<String, String> {
    re.captures_iter(tag)
        .map(|c| (c[1].to_owned(), c[2].to_owned()))
        .collect()
}

fn num(map: &HashMap<String, String>, key: &str) -> f64 {
    map.get(key).and_then(|v| v.parse().ok()).unwrap_or(0.0)
}

fn tool_output(cmd: &mut Command) -> Result<String> {
    let out = cmd
        .output()
        .map_err(|e| format!("cannot run {:?}: {e}", cmd.get_program()))?;
    if !out.status.success() {
        return Err(format!(
            "{:?} failed: {}",
            cmd.get_program(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Parses `pdftotext -raw -bbox` output into pages of words and lines.
pub fn parse_bbox(xhtml: &str) -> Vec<Page> {
    let attr_re = Regex::new(r#"([A-Za-z]+)="([^"]*)""#).expect("regex");
    let word_re = Regex::new(r#"<word ([^>]*)>(.*?)</word>"#).expect("regex");
    let mut pages: Vec<Page> = Vec::new();
    for raw in xhtml.lines() {
        let l = raw.trim_start();
        if l.starts_with("<page ") {
            let a = attr(&attr_re, l);
            pages.push(Page {
                width: num(&a, "width"),
                height: num(&a, "height"),
                ..Page::default()
            });
        } else if let Some(c) = word_re.captures(l) {
            let Some(page) = pages.last_mut() else {
                continue;
            };
            let a = attr(&attr_re, &c[1]);
            let text = decode_entities(&c[2]);
            page.words.push(Word {
                rect: Rect {
                    x0: num(&a, "xMin"),
                    y0: num(&a, "yMin"),
                    x1: num(&a, "xMax"),
                    y1: num(&a, "yMax"),
                },
                norm: normalize(&text),
                text,
                math: false,
                in_figure: false,
                zone: Zone::Body,
            });
        }
    }
    for page in &mut pages {
        page.lines = build_lines(&page.words);
        join_hyphenated(page);
    }
    pages
}

/// Lines from words in the order of the content stream
/// (`pdftotext -raw`): a word starts a new line when it is below or
/// above the previous one, back to its left (the next column), or far
/// to its right (`\hfill`: three times the word's height).
fn build_lines(words: &[Word]) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let same = i > 0 && {
            let p = &words[i - 1].rect;
            let r = &w.rect;
            let h = p.height().min(r.height()).max(1.0);
            r.y0 < p.y1 - 0.3 * h && r.y1 > p.y0 + 0.3 * h && r.x0 > p.x0 && r.x0 - p.x1 < 3.0 * h
        };
        match lines.last_mut() {
            Some(l) if same => {
                l.words.end = i + 1;
                l.rect.x0 = l.rect.x0.min(w.rect.x0);
                l.rect.x1 = l.rect.x1.max(w.rect.x1);
                l.rect.y0 = l.rect.y0.min(w.rect.y0);
                l.rect.y1 = l.rect.y1.max(w.rect.y1);
            }
            _ => lines.push(Line {
                rect: w.rect,
                words: i..i + 1,
            }),
        }
    }
    lines
}

/// Joins a word broken at the end of a line (`hyphen-` `ation`) into
/// the first word of the next line of the same block of text.
fn join_hyphenated(page: &mut Page) {
    for li in 0..page.lines.len().saturating_sub(1) {
        let (a, b) = (
            page.lines[li].words.clone(),
            page.lines[li + 1].words.clone(),
        );
        if a.is_empty() || b.is_empty() {
            continue;
        }
        let last = a.end - 1;
        let t = page.words[last].text.trim_end();
        let broken = t.ends_with(['-', '\u{2010}', '\u{00AD}'])
            && t.chars().filter(|c| c.is_alphabetic()).count() >= 2;
        // The next line starts at the left of this one: the same column.
        let next_below = page.lines[li + 1].rect.y0 > page.lines[li].rect.y0
            && page.lines[li + 1].rect.x0 < page.lines[li].rect.x1;
        if broken && next_below {
            let tail = std::mem::take(&mut page.words[b.start].norm);
            page.words[last].norm.push_str(&tail);
        }
    }
}

/// Parses `pdftohtml -xml -zoom 2` output into each page's text runs.
pub fn parse_runs(xml: &str, pages: usize) -> Vec<Vec<Run>> {
    let attr_re = Regex::new(r#"([A-Za-z]+)="([^"]*)""#).expect("regex");
    let tag_re = Regex::new(r"<[^>]*>").expect("regex");
    let mut fonts: HashMap<String, (f64, String)> = HashMap::new();
    let mut out: Vec<Vec<Run>> = Vec::new();
    let zoom = 2.0;
    for raw in xml.lines() {
        let l = raw.trim_start();
        if l.starts_with("<page ") {
            out.push(Vec::new());
        } else if l.starts_with("<fontspec ") {
            let a = attr(&attr_re, l);
            let family = a.get("family").cloned().unwrap_or_default();
            fonts.insert(
                a.get("id").cloned().unwrap_or_default(),
                (num(&a, "size") / zoom, family),
            );
        } else if l.starts_with("<text ") {
            let Some(end) = l.find('>') else { continue };
            let a = attr(&attr_re, &l[..end]);
            let inner = l[end + 1..].trim_end_matches("</text>");
            let text = decode_entities(&tag_re.replace_all(inner, ""));
            let (size, family) = a
                .get("font")
                .and_then(|f| fonts.get(f))
                .cloned()
                .unwrap_or((0.0, String::new()));
            let (top, left) = (num(&a, "top") / zoom, num(&a, "left") / zoom);
            if let Some(page) = out.last_mut() {
                page.push(Run {
                    rect: Rect {
                        x0: left,
                        y0: top,
                        x1: left + num(&a, "width") / zoom,
                        y1: top + num(&a, "height") / zoom,
                    },
                    size,
                    family,
                    text,
                });
            }
        }
    }
    out.resize_with(pages.max(out.len()), Vec::new);
    out
}

/// Whether a font family is a mathematics font.
pub fn is_math_family(family: &str) -> bool {
    let f = family.to_ascii_lowercase();
    let f = f.split_once('+').map_or(f.as_str(), |(_, r)| r);
    f.contains("math")
        || [
            "cmmi", "cmsy", "cmex", "cmbsy", "msam", "msbm", "lmmi", "lmsy", "lmex", "eufm",
            "eurm", "rsfs", "esint", "stmary", "wasy",
        ]
        .iter()
        .any(|p| f.starts_with(p))
}

/// Reads the layout of `pdf`, with its page images at
/// [`tol::RASTER_DPI`] (for the pictures) and the geometry (for the
/// zones); positions are scaled to pages of `page_size` if given.
pub fn read(
    pdf: &Path,
    images: &[Image],
    geometry: Option<&Geometry>,
    page_size: Option<(f64, f64)>,
) -> Result<Layout> {
    let bbox = tool_output(
        Command::new("pdftotext")
            .args(["-raw", "-bbox"])
            .arg(pdf)
            .arg("-"),
    )?;
    let mut pages = parse_bbox(&bbox);
    let xml = tool_output(
        Command::new("pdftohtml")
            .args(["-xml", "-i", "-stdout", "-q", "-zoom", "2", "-fontfullname"])
            .arg(pdf),
    )?;
    let runs = parse_runs(&xml, pages.len());
    for (page, runs) in pages.iter_mut().zip(runs) {
        page.runs = runs;
        mark_math(page);
    }
    for (i, page) in pages.iter_mut().enumerate() {
        if let Some(img) = images.get(i) {
            page.figures = find_figures(page, img);
            page.rules = find_rules(page, img);
        }
        mark_in_figures(page);
    }
    // A page of another size than retex's (LibreOffice's): positions
    // scaled to retex's page, so that they compare with the text block.
    // (TeX's `\paperwidth` need not be the PDF's: without the geometry
    // package, LaTeX's letter paper is set on the engine's A4.)
    if let Some((w, h)) = page_size {
        for page in &mut pages {
            let (sx, sy) = (w / page.width.max(1.0), h / page.height.max(1.0));
            if (sx - 1.0).abs() > 0.005 || (sy - 1.0).abs() > 0.005 {
                scale_page(page, sx, sy);
            }
        }
    }
    let mut layout = Layout {
        pages,
        text_size: 0.0,
    };
    if let Some(g) = geometry {
        assign_zones(&mut layout, g);
    } else {
        layout.text_size = text_size(&layout, None);
    }
    Ok(layout)
}

/// A text dump of a layout, for debugging the checks
/// (`ODTCHECK_DEBUG=1`): the words with their zones and flags, the
/// pictures.
pub fn dump(l: &Layout) -> String {
    use std::fmt::Write as _;
    let mut s = format!("text size {:.2}\n", l.text_size);
    for (i, p) in l.pages.iter().enumerate() {
        let _ = writeln!(s, "page {} ({:.1}x{:.1})", i + 1, p.width, p.height);
        for f in &p.figures {
            let r = f.rect;
            let _ = writeln!(
                s,
                "  figure {:.1},{:.1} {:.1}x{:.1} {}",
                r.x0,
                r.y0,
                r.width(),
                r.height(),
                f.zone.name()
            );
        }
        for r in &p.rules {
            let _ = writeln!(
                s,
                "  rule y={:.1} x={:.1}..{:.1} {}",
                r.y,
                r.x0,
                r.x1,
                r.zone.name()
            );
        }
        for line in &p.lines {
            let _ = write!(s, "  {:6.1} {:6.1} |", line.rect.y0, line.rect.x0);
            for w in &p.words[line.words.clone()] {
                let flag = if w.math {
                    "$"
                } else if w.in_figure {
                    "#"
                } else {
                    ""
                };
                let _ = write!(
                    s,
                    " {}{}[{}{:.1}]",
                    w.text,
                    flag,
                    &w.zone.name()[..2],
                    w.rect.height()
                );
            }
            s.push('\n');
        }
    }
    s
}

/// Scales every position of a page (not its size, which the page check
/// compares).
fn scale_page(page: &mut Page, sx: f64, sy: f64) {
    for w in &mut page.words {
        w.rect = w.rect.scaled(sx, sy);
    }
    for l in &mut page.lines {
        l.rect = l.rect.scaled(sx, sy);
    }
    for r in &mut page.runs {
        r.rect = r.rect.scaled(sx, sy);
    }
    for f in &mut page.figures {
        f.rect = f.rect.scaled(sx, sy);
        f.ink *= sx * sy;
    }
    for r in &mut page.rules {
        r.y *= sy;
        r.x0 *= sx;
        r.x1 *= sx;
    }
}

/// Marks the words set in mathematics fonts: those overlapping a run in
/// such a font, widened by a fraction of its size (so that the digits
/// and operators set in the text font between letters go too).
fn mark_math(page: &mut Page) {
    let math: Vec<Rect> = page
        .runs
        .iter()
        .filter(|r| is_math_family(&r.family))
        .map(|r| {
            let pad = 0.4 * r.size.max(r.rect.height() * 0.6);
            Rect {
                x0: r.rect.x0 - pad,
                y0: r.rect.y0,
                x1: r.rect.x1 + pad,
                y1: r.rect.y1,
            }
        })
        .collect();
    if math.is_empty() {
        return;
    }
    for w in &mut page.words {
        let area = w.rect.area().max(1e-6);
        if math.iter().any(|m| m.intersection(&w.rect) > 0.2 * area) {
            w.math = true;
        }
    }
}

/// Marks the words inside pictures (the labels of a drawing, the text of
/// an example image), unless they fill much of it (text on a coloured
/// background, which is compared as text).
fn mark_in_figures(page: &mut Page) {
    for f in &page.figures {
        let inside: Vec<usize> = (0..page.words.len())
            .filter(|&i| {
                let r = page.words[i].rect;
                r.cx() > f.rect.x0 && r.cx() < f.rect.x1 && r.cy() > f.rect.y0 && r.cy() < f.rect.y1
            })
            .collect();
        let covered: f64 = inside.iter().map(|&i| page.words[i].rect.area()).sum();
        if covered < 0.2 * f.rect.area() {
            for i in inside {
                page.words[i].in_figure = true;
            }
        }
    }
}

/// The main text size: the most common word height (in tenths of a
/// point, weighted by length) among the words of the body; with the
/// geometry, those of the upper three quarters of the text block if
/// there are any (footnotes are at the bottom).
fn text_size(layout: &Layout, g: Option<&Geometry>) -> f64 {
    let upper = |w: &Word| g.is_none_or(|g| w.rect.cy() < g.top + 0.75 * g.height);
    let any = layout
        .pages
        .iter()
        .flat_map(|p| &p.words)
        .any(|w| w.counts() && w.zone == Zone::Body && upper(w));

    let mut hist: HashMap<i64, usize> = HashMap::new();
    for p in &layout.pages {
        for w in &p.words {
            if w.counts() && w.zone == Zone::Body && (!any || upper(w)) {
                *hist
                    .entry((w.rect.height() * 10.0).round() as i64)
                    .or_default() += w.norm.chars().count();
            }
        }
    }
    hist.into_iter()
        .max_by_key(|&(h, n)| (n, -h))
        .map_or(10.0, |(h, _)| h as f64 / 10.0)
}

/// Assigns each word and picture its zone: head and foot by position
/// against the text block, then the footnote area at the bottom of the
/// text block: the lines of smaller text there, set off from the text
/// above.
fn assign_zones(layout: &mut Layout, g: &Geometry) {
    for page in &mut layout.pages {
        for w in &mut page.words {
            w.zone = g.zone_of(w.rect.cy());
        }
        for f in &mut page.figures {
            f.zone = g.zone_of(f.rect.cy());
        }
        for r in &mut page.rules {
            r.zone = g.zone_of(r.y);
        }
    }
    layout.text_size = text_size(layout, Some(g));
    let size = layout.text_size;
    // Without enough text of the main size (a title page) there is no
    // size to tell notes by.
    let main_chars: usize = layout
        .pages
        .iter()
        .flat_map(|p| &p.words)
        .filter(|w| w.counts() && w.zone == Zone::Body && (w.rect.height() - size).abs() < 0.5)
        .map(|w| w.norm.chars().count())
        .sum();
    if main_chars < tol::FOOTNOTE_MIN_TEXT {
        return;
    }
    for page in &mut layout.pages {
        // Rows: lines of the body grouped by vertical overlap, bottom up.
        let mut rows: Vec<(Rect, f64, Vec<usize>)> = Vec::new();
        let mut order: Vec<usize> = (0..page.lines.len())
            .filter(|&li| {
                page.lines[li]
                    .words
                    .clone()
                    .any(|wi| page.words[wi].zone == Zone::Body && !page.words[wi].in_figure)
            })
            .collect();
        order.sort_by(|&a, &b| page.lines[a].rect.cy().total_cmp(&page.lines[b].rect.cy()));
        for li in order {
            let r = page.lines[li].rect;
            let h = page.lines[li]
                .words
                .clone()
                .filter(|&wi| !page.words[wi].math && !page.words[wi].norm.is_empty())
                .map(|wi| page.words[wi].rect.height())
                .fold(0.0, f64::max);
            match rows.last_mut() {
                Some(row) if r.cy() < row.0.y1 && r.cy() > row.0.y0 => {
                    row.0.x0 = row.0.x0.min(r.x0);
                    row.0.x1 = row.0.x1.max(r.x1);
                    row.0.y0 = row.0.y0.min(r.y0);
                    row.0.y1 = row.0.y1.max(r.y1);
                    row.1 = row.1.max(h);
                    row.2.push(li);
                }
                _ => rows.push((r, h, vec![li])),
            }
        }
        // From the bottom: rows of small text (rows of mathematics only
        // count as neither).
        // The notes are one block: a row further than a line above the
        // block ends it.
        let mut first = rows.len();
        while first > 0 {
            let h = rows[first - 1].1;
            let near = first == rows.len()
                || rows[first].0.y0 - rows[first - 1].0.y1 < tol::FOOTNOTE_GAP_MAX * size;
            if (h == 0.0 || h < tol::FOOTNOTE_SIZE * size) && near {
                first -= 1;
            } else {
                break;
            }
        }
        while first < rows.len() && rows[first].1 == 0.0 {
            first += 1;
        }
        if first >= rows.len() {
            continue;
        }
        let bottom = rows.last().map_or(0.0, |r| r.0.y1);
        let at_foot = bottom >= g.bottom() - tol::FOOTNOTE_BOTTOM * g.height;
        let gap_ok =
            first == 0 || rows[first].0.y0 - rows[first - 1].0.y1 >= tol::FOOTNOTE_GAP * size;
        if !(at_foot && gap_ok) {
            continue;
        }
        for row in &rows[first..] {
            for &li in &row.2 {
                for wi in page.lines[li].words.clone() {
                    if page.words[wi].zone == Zone::Body {
                        page.words[wi].zone = Zone::Footnotes;
                    }
                }
            }
        }
    }
}

/// Finds the pictures of a page in its image: inked pixels outside the
/// words, without thin rules, grouped into connected regions.
fn find_figures(page: &Page, img: &Image) -> Vec<Figure> {
    let (w, h) = (img.width as usize, img.height as usize);
    if w == 0 || h == 0 || page.width <= 0.0 {
        return Vec::new();
    }
    let px_per_pt = w as f64 / page.width;
    let mut ink = vec![false; w * h];
    for (i, p) in img.rgb.chunks_exact(3).enumerate() {
        let (r, g, b) = (i32::from(p[0]), i32::from(p[1]), i32::from(p[2]));
        let lum = (299 * r + 587 * g + 114 * b) / 1000;
        let chroma = r.max(g).max(b) - r.min(g).min(b);
        ink[i] = lum < 248 || chroma > 40;
    }
    // Words are not pictures.
    for word in &page.words {
        let r = word.rect.scaled(px_per_pt, px_per_pt);
        let (x0, x1) = (
            r.x0.floor().max(0.0) as usize,
            (r.x1.ceil() as usize).min(w),
        );
        let (y0, y1) = (
            r.y0.floor().max(0.0) as usize,
            (r.y1.ceil() as usize).min(h),
        );
        for y in y0..y1 {
            ink[y * w + x0..y * w + x1.max(x0)].fill(false);
        }
    }
    erase_thin_lines(&mut ink, w, h);
    let min_px = tol::FIGURE_MIN * px_per_pt;
    let mut boxes = components(&ink, w, h);
    merge_boxes(&mut boxes);
    // Ink more than two pixels thick both ways: the strokes of a frame
    // or of a table's rules are not a picture's area.
    let thick: Vec<bool> = (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            ink[i]
                && thickness(&ink, w, h, x, y, true) > 2
                && thickness(&ink, w, h, x, y, false) > 2
        })
        .collect();
    boxes
        .into_iter()
        .filter(|&(x0, y0, x1, y1, _)| {
            let (bw, bh) = ((x1 - x0 + 1) as f64, (y1 - y0 + 1) as f64);
            let solid = (y0..=y1)
                .map(|y| {
                    thick[y * w + x0..=y * w + x1]
                        .iter()
                        .filter(|&&t| t)
                        .count()
                })
                .sum::<usize>();
            bw >= min_px && bh >= min_px && solid as f64 >= tol::FIGURE_DENSITY * bw * bh
        })
        .map(|(x0, y0, x1, y1, n)| Figure {
            ink: n as f64 / (px_per_pt * px_per_pt),
            rect: Rect {
                x0: x0 as f64 / px_per_pt,
                y0: y0 as f64 / px_per_pt,
                x1: (x1 + 1) as f64 / px_per_pt,
                y1: (y1 + 1) as f64 / px_per_pt,
            },
            zone: Zone::Body,
        })
        .collect()
}

/// Finds the horizontal rules of a page: runs of light ink (anti-aliased
/// thin lines included) at most three pixels thick, a fifth of the page
/// wide or more, outside the words and pictures. Adjacent rows of one
/// rule count once.
fn find_rules(page: &Page, img: &Image) -> Vec<Rule> {
    let (w, h) = (img.width as usize, img.height as usize);
    if w == 0 || h == 0 || page.width <= 0.0 {
        return Vec::new();
    }
    let px_per_pt = w as f64 / page.width;
    let mut ink: Vec<bool> = img
        .rgb
        .chunks_exact(3)
        .map(|p| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]) < 3 * 245)
        .collect();
    let blank = |ink: &mut Vec<bool>, r: Rect| {
        let r = r.scaled(px_per_pt, px_per_pt);
        let (x0, x1) = (
            r.x0.floor().max(0.0) as usize,
            (r.x1.ceil() as usize).min(w),
        );
        let (y0, y1) = (
            r.y0.floor().max(0.0) as usize,
            (r.y1.ceil() as usize).min(h),
        );
        for y in y0..y1 {
            ink[y * w + x0..y * w + x1.max(x0)].fill(false);
        }
    };
    for word in &page.words {
        blank(&mut ink, word.rect);
    }
    for f in &page.figures {
        blank(&mut ink, f.rect);
    }
    let long = w / 5;
    let mut out: Vec<Rule> = Vec::new();
    for y in 0..h {
        let mut x = 0;
        while x < w {
            if !ink[y * w + x] {
                x += 1;
                continue;
            }
            let start = x;
            while x < w && ink[y * w + x] && thickness(&ink, w, h, x, y, true) <= 3 {
                x += 1;
            }
            if x - start >= long {
                let (ry, x0, x1) = (
                    (y as f64 + 0.5) / px_per_pt,
                    start as f64 / px_per_pt,
                    x as f64 / px_per_pt,
                );
                let same = out
                    .last()
                    .is_some_and(|r| (ry - r.y).abs() < 3.5 / px_per_pt && x0 < r.x1 && r.x0 < x1);
                if !same {
                    out.push(Rule {
                        y: ry,
                        x0,
                        x1,
                        zone: Zone::Body,
                    });
                }
            }
            if x == start {
                x += 1;
            }
        }
    }
    out
}

/// Removes rules and frame lines: runs of ink at most two pixels thick
/// and at least ten millimetres long.
fn erase_thin_lines(ink: &mut [bool], w: usize, h: usize) {
    let long = (tol::RASTER_DPI as f64 / 2.54).ceil() as usize; // 10 mm
    let mut erase = vec![false; w * h];
    // Horizontal runs of thin ink.
    for y in 0..h {
        let mut x = 0;
        while x < w {
            if !ink[y * w + x] {
                x += 1;
                continue;
            }
            let start = x;
            while x < w && ink[y * w + x] && thickness(ink, w, h, x, y, true) <= 2 {
                x += 1;
            }
            if x - start >= long {
                for xx in start..x {
                    erase[y * w + xx] = true;
                }
            }
            if x == start {
                x += 1;
            }
        }
    }
    for x in 0..w {
        let mut y = 0;
        while y < h {
            if !ink[y * w + x] {
                y += 1;
                continue;
            }
            let start = y;
            while y < h && ink[y * w + x] && thickness(ink, w, h, x, y, false) <= 2 {
                y += 1;
            }
            if y - start >= long {
                for yy in start..y {
                    erase[yy * w + x] = true;
                }
            }
            if y == start {
                y += 1;
            }
        }
    }
    for (i, e) in erase.into_iter().enumerate() {
        if e {
            ink[i] = false;
        }
    }
}

/// The run of ink through (x, y) across the direction of a line:
/// vertical for a horizontal line, capped at four pixels.
fn thickness(ink: &[bool], w: usize, h: usize, x: usize, y: usize, horizontal: bool) -> usize {
    let mut n = 1;
    if horizontal {
        let mut k = y;
        while k > 0 && ink[(k - 1) * w + x] && n < 4 {
            k -= 1;
            n += 1;
        }
        let mut k = y;
        while k + 1 < h && ink[(k + 1) * w + x] && n < 4 {
            k += 1;
            n += 1;
        }
    } else {
        let mut k = x;
        while k > 0 && ink[y * w + k - 1] && n < 4 {
            k -= 1;
            n += 1;
        }
        let mut k = x;
        while k + 1 < w && ink[y * w + k + 1] && n < 4 {
            k += 1;
            n += 1;
        }
    }
    n
}

type PixBox = (usize, usize, usize, usize, usize);

/// Bounding boxes and pixel counts of the 8-connected regions of ink.
fn components(ink: &[bool], w: usize, h: usize) -> Vec<PixBox> {
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for start in 0..w * h {
        if !ink[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut x0, mut y0, mut x1, mut y1, mut n) = (w, h, 0, 0, 0);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            n += 1;
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
            for dy in [-1i64, 0, 1] {
                for dx in [-1i64, 0, 1] {
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                        continue;
                    }
                    let j = ny as usize * w + nx as usize;
                    if ink[j] && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        out.push((x0, y0, x1, y1, n));
    }
    out
}

/// Merges boxes that overlap or touch (within two pixels), adding their
/// pixel counts, until none do.
fn merge_boxes(boxes: &mut Vec<PixBox>) {
    // Small specks (anti-aliased remains of letters) are not merged.
    boxes.retain(|b| b.4 >= 4);
    loop {
        let mut merged = false;
        'outer: for i in 0..boxes.len() {
            for j in i + 1..boxes.len() {
                let (a, b) = (boxes[i], boxes[j]);
                let near = a.0 <= b.2 + 2 && b.0 <= a.2 + 2 && a.1 <= b.3 + 2 && b.1 <= a.3 + 2;
                if near {
                    boxes[i] = (
                        a.0.min(b.0),
                        a.1.min(b.1),
                        a.2.max(b.2),
                        a.3.max(b.3),
                        a.4 + b.4,
                    );
                    boxes.swap_remove(j);
                    merged = true;
                    break 'outer;
                }
            }
        }
        if !merged {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalisation() {
        assert_eq!(normalize("\u{FB01}nd"), "find");
        assert_eq!(normalize("“Well-known”,"), "wellknown");
        assert_eq!(normalize("—"), "");
        assert_eq!(normalize("ABC"), "abc");
    }

    #[test]
    fn geometry_from_log() {
        let log = "ODTCHECK paperwidth=597.50787pt\nODTCHECK paperheight=845.04684pt\n\
                   ODTCHECK hoffset=0.0pt\nODTCHECK voffset=0.0pt\nODTCHECK oddsidemargin=62.0pt\n\
                   ODTCHECK evensidemargin=62.0pt\nODTCHECK topmargin=17.0pt\nODTCHECK headheight=12.0pt\n\
                   ODTCHECK headsep=25.0pt\nODTCHECK textheight=550.0pt\nODTCHECK textwidth=345.0pt\n\
                   ODTCHECK footskip=30.0pt\nODTCHECK twoside=0\n";
        let g = Geometry::from_log(log).unwrap();
        assert!((g.left(0) - 134.27 / PT_PER_BP).abs() < 1e-9);
        assert!(!g.twoside);
        assert_eq!(g.zone_of(10.0), Zone::Head);
        assert_eq!(g.zone_of(g.top + 5.0), Zone::Body);
        assert_eq!(g.zone_of(g.bottom() + 20.0), Zone::Foot);
    }

    #[test]
    fn words_and_hyphens() {
        let x = r#"<page width="100" height="200">
<line xMin="1" yMin="1" xMax="50" yMax="10">
<word xMin="1" yMin="1" xMax="20" yMax="10">hyphen-</word>
</line>
<line xMin="1" yMin="12" xMax="50" yMax="22">
<word xMin="1" yMin="12" xMax="20" yMax="22">ation</word>
<word xMin="22" yMin="12" xMax="30" yMax="22">&amp;</word>
</line>"#;
        let pages = parse_bbox(x);
        assert_eq!(pages.len(), 1);
        let norms: Vec<&str> = pages[0].words.iter().map(|w| w.norm.as_str()).collect();
        assert_eq!(norms, ["hyphenation", "", ""]);
        assert_eq!(pages[0].lines[1].words, 1..3);
    }

    #[test]
    fn math_fonts() {
        assert!(is_math_family("ABCDEF+LMMathItalic10-Regular"));
        assert!(is_math_family("CMMI10"));
        assert!(!is_math_family("ABCDEF+LMRoman10-Regular"));
    }
}
