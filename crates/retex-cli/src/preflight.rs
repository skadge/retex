//! The author checks of a PDF/X (retex-pdfx's `check`), reported as
//! diagnostics with their places in the source: a position on a page is
//! traced to a line through the SyncTeX records of the build (kept in
//! memory when the document did not ask for a SyncTeX file), an image to
//! the `\includegraphics` that read it through the engine's record of
//! images. Findings are grouped: one diagnostic per kind and source line,
//! with the pages and a count.
//!
//! `retex check --pdfx=x-4 FILE.pdf` runs the same checks on any PDF,
//! with its pages as places.

use std::collections::{BTreeMap, BTreeSet};
use std::process::ExitCode;

use retex_engine::diag::{Diagnostic, Severity};
use retex_pdfx::check::{self, Finding, Kind};

/// An image the build placed: its object number in the PDF, the file
/// and the source line that read it.
#[derive(Clone, Debug, Default)]
pub struct ImageSource {
    pub obj: u32,
    pub path: String,
    pub file: Option<String>,
    pub line: Option<u32>,
}

/// What maps the PDF back to the source.
#[derive(Default)]
pub struct Sources {
    /// The SyncTeX records, uncompressed.
    pub synctex: Option<Vec<u8>>,
    /// The images.
    pub images: Vec<ImageSource>,
    /// Per page: how far the PDF/X moved the content (its bleed), and
    /// the height of the page as designed.
    pub pages: Vec<((f64, f64), f64)>,
}

/// A record of a SyncTeX sheet: tag, line, position and, for boxes,
/// width, height and depth (scaled points).
struct Record {
    tag: u32,
    line: u32,
    h: f64,
    v: f64,
    size: Option<(f64, f64, f64)>,
}

/// The SyncTeX records: input files by tag, and sheets by page.
struct Synctex {
    inputs: BTreeMap<u32, String>,
    sheets: BTreeMap<u32, Vec<Record>>,
}

/// Scaled points per PostScript point.
const SP_PER_BP: f64 = 65536.0 * 72.27 / 72.0;

impl Synctex {
    fn parse(data: &[u8]) -> Synctex {
        let text = String::from_utf8_lossy(data);
        let mut inputs = BTreeMap::new();
        let mut sheets: BTreeMap<u32, Vec<Record>> = BTreeMap::new();
        let mut page = None;
        for l in text.lines() {
            if let Some(rest) = l.strip_prefix("Input:") {
                if let Some((tag, name)) = rest.split_once(':')
                    && let Ok(tag) = tag.parse()
                {
                    inputs.insert(tag, name.to_owned());
                }
                continue;
            }
            let Some(c) = l.chars().next() else { continue };
            match c {
                '{' => page = l[1..].parse().ok(),
                '}' => page = None,
                '[' | '(' | 'h' | 'v' | 'x' | 'k' | 'g' | '$' | 'r' => {
                    let Some(p) = page else { continue };
                    let Some(r) = record(&l[1..], matches!(c, '[' | '(' | 'h' | 'v' | 'r')) else {
                        continue;
                    };
                    if r.tag > 0 && r.line > 0 {
                        sheets.entry(p).or_default().push(r);
                    }
                }
                _ => {}
            }
        }
        Synctex { inputs, sheets }
    }

    /// The input file and line of what lies at `at` within `area` (page
    /// coordinates, from the bottom left; the page `height` high).
    fn lookup(
        &self,
        page: u32,
        at: (f64, f64),
        area: [f64; 4],
        height: f64,
    ) -> Option<(String, u32)> {
        let recs = self.sheets.get(&page)?;
        let to_sp = |x: f64, y: f64| (x * SP_PER_BP, (height - y) * SP_PER_BP);
        let (h, v) = to_sp(at.0, at.1);
        let (x0, v1) = to_sp(area[0] - 2.0, area[1] - 2.0);
        let (x1, v0) = to_sp(area[2] + 2.0, area[3] + 2.0);
        let inside = |r: &Record| r.h >= x0 && r.h <= x1 && r.v >= v0 && r.v <= v1;
        let distance = |r: &Record| (r.h - h).abs() + 3.0 * (r.v - v).abs();
        // A point record (glyphs, glue, kerns, rules) in the area, the
        // nearest to its centre; else the smallest box around the point;
        // else the nearest point record within half an inch.
        let best = recs
            .iter()
            .filter(|r| r.size.is_none() && inside(r))
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .or_else(|| {
                recs.iter()
                    .filter(|r| {
                        r.size.is_some_and(|(w, ht, d)| {
                            h >= r.h && h <= r.h + w && v >= r.v - ht && v <= r.v + d
                        })
                    })
                    .min_by(|a, b| {
                        let area = |r: &Record| r.size.map_or(0.0, |(w, h, d)| w * (h + d));
                        area(a).total_cmp(&area(b))
                    })
            })
            .or_else(|| {
                recs.iter()
                    .filter(|r| r.size.is_none() && distance(r) < 36.0 * SP_PER_BP)
                    .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            })?;
        Some((shown(self.inputs.get(&best.tag)?), best.line))
    }
}

/// A record's fields after its letter: `tag,line:h,v[:w,h,d]`.
fn record(s: &str, sized: bool) -> Option<Record> {
    let mut parts = s.split(':');
    let (tag, line) = parts.next()?.split_once(',')?;
    let (h, v) = parts.next()?.split_once(',')?;
    let size = if sized {
        let mut d = parts.next()?.split(',').map(|x| x.parse::<f64>().ok());
        Some((d.next()??, d.next()??, d.next()??))
    } else {
        None
    };
    Some(Record {
        tag: tag.parse().ok()?,
        line: line.parse().ok()?,
        h: h.parse().ok()?,
        v: v.parse().ok()?,
        size,
    })
}

/// A file name of SyncTeX's `Input:` lines as messages show it: relative
/// to the current directory.
fn shown(name: &str) -> String {
    let cwd = std::env::current_dir()
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_default();
    let rel = name
        .strip_prefix(&cwd)
        .and_then(|r| r.strip_prefix(['/', '\\']))
        .unwrap_or(name);
    rel.strip_prefix("./").unwrap_or(rel).to_owned()
}

/// The pages of a diagnostic: `page 3`, `pages 1-3`, `pages 1, 4 and 7`.
fn pages_text(pages: &[u32]) -> String {
    match pages {
        [p] => format!("page {p}"),
        [a, .., b] if pages.windows(2).all(|w| w[1] == w[0] + 1) => format!("pages {a}–{b}"),
        _ => {
            let list: Vec<String> = pages.iter().map(u32::to_string).collect();
            let (last, init) = list.split_last().unwrap_or((&list[0], &[]));
            format!("pages {} and {last}", init.join(", "))
        }
    }
}

/// `n thing`/`n things`.
fn plural(n: usize, s: &str) -> String {
    format!("{n} {s}{}", if n == 1 { "" } else { "s" })
}

fn mm(points: f64) -> String {
    let s = format!("{:.1}", points / retex_pdfx::MM);
    s.trim_end_matches(".0").to_owned()
}

fn pt(points: f64) -> String {
    let s = format!("{points:.1}");
    s.trim_end_matches(".0").to_owned()
}

/// A size or width below `limit`, with as many decimals as it takes to
/// show that it is below (TeX's 8 pt is 7.97 bp).
fn below(points: f64, limit: f64) -> String {
    let s = pt(points);
    if points < limit && s.parse::<f64>().is_ok_and(|v| v >= limit) {
        format!("{points:.2}")
    } else {
        s
    }
}

/// The message and help of a finding (of `count` objects), about image
/// file `image` if it is one.
fn describe(kind: Kind, value: f64, count: usize, image: Option<&str>) -> (String, &'static str) {
    let img = |what: &str| match (image, count) {
        (Some(f), 1) => format!("{what} {f}"),
        (Some(f), n) => format!("{} (the worst: {f})", plural(n, what)),
        (None, 1) => format!(
            "{} {what}",
            if what.starts_with("one") { "a" } else { "an" }
        ),
        (None, n) => plural(n, what),
    };
    let ppi = value.round();
    match kind {
        Kind::LowResolution => (
            format!(
                "{} {} at {ppi} ppi, below {} ppi",
                img("image"),
                if count == 1 { "prints" } else { "print" },
                check::MIN_PPI
            ),
            "print needs about 300 ppi at the printed size: a larger picture, or a smaller one",
        ),
        Kind::ModerateResolution => (
            format!(
                "{} {} at {ppi} ppi, below {} ppi",
                img("image"),
                if count == 1 { "prints" } else { "print" },
                check::LOW_PPI
            ),
            "fine detail may print soft below about 225 ppi; print needs about 300 ppi at the \
             printed size",
        ),
        Kind::LowResolutionBitmap => (
            format!(
                "{} {} at {ppi} ppi, below {} ppi",
                img("one-bit image"),
                if count == 1 { "prints" } else { "print" },
                check::MIN_BITMAP_PPI
            ),
            "line art needs 550 ppi or more at the printed size; a grayscale picture needs less",
        ),
        Kind::HighResolution => (
            format!(
                "{} has {ppi} ppi at its printed size, far more than a press prints",
                img("image")
            ),
            "the file is larger and slower to print than needed",
        ),
        Kind::InkCoverage => {
            let what = match (image, count) {
                (Some(f), _) => format!("image {f}"),
                (None, 1) => "a colour".to_owned(),
                (None, n) => plural(n, "object"),
            };
            (
                format!(
                    "{what} with {:.0}% total ink, above {:.0}%",
                    value * 100.0,
                    check::MAX_INK * 100.0
                ),
                "dark colours with that much ink dry poorly: black with less of the other inks",
            )
        }
        Kind::RichBlackText => (
            format!(
                "{} of {} pt in rich black (black with other inks)",
                if count == 1 {
                    "text".to_owned()
                } else {
                    plural(count, "text")
                },
                below(value, check::RICH_BLACK_TEXT)
            ),
            "inks misregister: small text is printed in black ink alone, \\color[cmyk]{0,0,0,1}",
        ),
        Kind::SmallWhiteText => (
            format!(
                "white text of {} pt{}",
                below(value, check::WHITE_TEXT),
                if count > 1 {
                    format!(" ({count} texts)")
                } else {
                    String::new()
                }
            ),
            "reversed out of the inks, thin strokes fill in: 8 bp or larger (TeX's 8 pt is 7.97 bp), \
             or a bolder weight",
        ),
        Kind::SmallTextInks => (
            format!(
                "{} of {} pt in more than one ink",
                if count == 1 {
                    "text".to_owned()
                } else {
                    plural(count, "text")
                },
                below(value, check::SMALL_TEXT_INKS)
            ),
            "the inks of a mixture misregister on small text: one ink (black, or a pure \
             cyan, magenta or yellow), or 8 bp or larger",
        ),
        Kind::BlackTextKnockout => (
            format!(
                "{} of {} pt in black {}",
                if count == 1 {
                    "text".to_owned()
                } else {
                    plural(count, "text")
                },
                below(value, check::BLACK_TEXT),
                if count == 1 {
                    "knocks out the inks under it"
                } else {
                    "knock out the inks under them"
                }
            ),
            "black text under 12 pt is set to overprint (overprint mode 1), as retex's PDF/X \
             does unless --no-black-overprint, so that misregistration leaves no white edge",
        ),
        Kind::BlackLineKnockout => (
            format!(
                "{} {} pt in black {} the inks under {}",
                if count == 1 {
                    "a line of".to_owned()
                } else {
                    format!("{} down to", plural(count, "line"))
                },
                below(value, check::BLACK_LINE),
                if count == 1 {
                    "knocks out"
                } else {
                    "knock out"
                },
                if count == 1 { "it" } else { "them" }
            ),
            "black lines under 2 pt are set to overprint (overprint mode 1), as retex's PDF/X \
             does unless --no-black-overprint, so that misregistration leaves no white edge",
        ),
        Kind::WhiteOverprint => (
            format!(
                "{} set to overprint: it disappears on press",
                if count == 1 {
                    "a white object".to_owned()
                } else {
                    plural(count, "white object")
                }
            ),
            "remove the overprint (OP and op in the graphics state)",
        ),
        Kind::Hairline => (
            match (count, value <= 0.0) {
                (1, true) => "a line of width 0, the thinnest the device draws".to_owned(),
                (1, false) => format!(
                    "a line of {} pt, thinner than {} pt",
                    pt(value),
                    check::HAIRLINE
                ),
                (n, true) => format!(
                    "{} thinner than {} pt, one of width 0 (the thinnest the device draws)",
                    plural(n, "line"),
                    check::HAIRLINE
                ),
                (n, false) => format!(
                    "{} thinner than {} pt, down to {} pt",
                    plural(n, "line"),
                    check::HAIRLINE,
                    pt(value)
                ),
            },
            "lines thinner than 0.25 pt may break up or vanish on press",
        ),
        Kind::Registration => (
            format!(
                "registration colour (all inks at 100%) in {}",
                if count == 1 {
                    "an object".to_owned()
                } else {
                    plural(count, "object")
                }
            ),
            "registration colour is for printer's marks; text and rules are printed in black",
        ),
        Kind::NearTrim => (
            format!(
                "{} {} mm from the trim, inside the {} mm safety margin",
                if count == 1 {
                    "content".to_owned()
                } else {
                    plural(count, "object")
                },
                mm(value.max(0.0)),
                mm(check::SAFETY)
            ),
            "the cut varies by a millimetre or so: text and important content stay 3 mm or more \
             inside the page",
        ),
        Kind::NoBleed => (
            format!(
                "art at the edge of the page stops short of the {} mm bleed along {} mm",
                mm(check::BLEED),
                mm(value)
            ),
            "art that touches the edge extends 3 mm beyond it, with --bleed=3mm: the paper is cut \
             after printing",
        ),
        Kind::BitmapFont => (
            String::new(),
            "use an outline font: Latin Modern (\\usepackage{lmodern}) or cm-super",
        ),
    }
}

/// A finding with its place in the source.
struct Placed {
    finding: Finding,
    file: Option<String>,
    line: Option<u32>,
    image: Option<String>,
}

/// A finding of the print checks, placed: for the JSON records and the
/// library (`retex::PrintCheck`).
#[derive(Clone, Debug)]
pub struct PrintFinding {
    pub kind: Kind,
    pub severity: Severity,
    /// From 1.
    pub page: u32,
    /// The worst object's box: left, top, width and height in PDF points
    /// from the page's top left corner, on the page as designed (without
    /// the bleed).
    pub area: (f64, f64, f64, f64),
    pub count: usize,
    pub value: f64,
    pub detail: Option<String>,
    pub file: Option<String>,
    pub line: Option<u32>,
    /// The image file, for images.
    pub image: Option<String>,
}

/// The name of check `kind` in records and the library
/// (`low-resolution`).
pub fn kind_id(kind: Kind) -> &'static str {
    match kind {
        Kind::LowResolution => "low-resolution",
        Kind::ModerateResolution => "moderate-resolution",
        Kind::LowResolutionBitmap => "low-resolution-bitmap",
        Kind::HighResolution => "high-resolution",
        Kind::InkCoverage => "ink-coverage",
        Kind::RichBlackText => "rich-black-text",
        Kind::SmallWhiteText => "small-white-text",
        Kind::SmallTextInks => "small-text-inks",
        Kind::WhiteOverprint => "white-overprint",
        Kind::BlackTextKnockout => "black-text-knockout",
        Kind::BlackLineKnockout => "black-line-knockout",
        Kind::Hairline => "hairline",
        Kind::Registration => "registration",
        Kind::NearTrim => "near-trim",
        Kind::NoBleed => "no-bleed",
        Kind::BitmapFont => "bitmap-font",
    }
}

/// The limit check `kind` compares a finding's value with, in the value's
/// unit (pixels per inch, total ink as a fraction, points).
pub fn limit(kind: Kind) -> Option<f64> {
    use retex_pdfx::check as c;
    Some(match kind {
        Kind::LowResolution => c::MIN_PPI,
        Kind::ModerateResolution => c::LOW_PPI,
        Kind::LowResolutionBitmap => c::MIN_BITMAP_PPI,
        Kind::HighResolution => c::MAX_PPI,
        Kind::InkCoverage => c::MAX_INK,
        Kind::RichBlackText => c::RICH_BLACK_TEXT,
        Kind::SmallWhiteText => c::WHITE_TEXT,
        Kind::SmallTextInks => c::SMALL_TEXT_INKS,
        Kind::BlackTextKnockout => c::BLACK_TEXT,
        Kind::BlackLineKnockout => c::BLACK_LINE,
        Kind::Hairline => c::HAIRLINE,
        Kind::NearTrim => c::SAFETY,
        Kind::NoBleed => c::BLEED,
        Kind::WhiteOverprint | Kind::Registration | Kind::BitmapFont => return None,
    })
}

/// The print checks of a PDF: the diagnostics, and the checks that found
/// something, with their severity and pages.
#[derive(Default)]
pub struct Checked {
    pub diagnostics: Vec<Diagnostic>,
    /// Each finding, placed.
    pub findings: Vec<PrintFinding>,
    pub kinds: BTreeMap<Kind, (Severity, BTreeSet<u32>)>,
    /// The checks could not run (the PDF could not be read).
    pub failed: bool,
}

/// How serious a finding of `kind` is.
fn severity_of(kind: Kind) -> Severity {
    if matches!(kind, Kind::HighResolution | Kind::ModerateResolution) {
        Severity::Note
    } else {
        Severity::Warning
    }
}

/// The findings of `pdf` as diagnostics, placed with `sources` (`main`
/// is the document's main file, or the PDF for `retex check`), with the
/// checks that found something.
pub fn checked(pdf: &[u8], sources: &Sources, main: &str) -> Checked {
    let Ok(found) = check::check(pdf) else {
        return Checked {
            failed: true,
            ..Checked::default()
        };
    };
    let mut kinds: BTreeMap<Kind, (Severity, BTreeSet<u32>)> = BTreeMap::new();
    for f in &found {
        kinds
            .entry(f.kind)
            .or_insert_with(|| (severity_of(f.kind), BTreeSet::new()))
            .1
            .insert(f.page);
    }
    let sync = sources.synctex.as_deref().map(Synctex::parse);
    let placed: Vec<Placed> = found
        .into_iter()
        .map(|mut f| {
            let (shift, height) = sources
                .pages
                .get(f.page as usize - 1)
                .copied()
                .unwrap_or(((0.0, 0.0), 0.0));
            f.at = (f.at.0 - shift.0, f.at.1 - shift.1);
            f.area = [
                f.area[0] - shift.0,
                f.area[1] - shift.1,
                f.area[2] - shift.0,
                f.area[3] - shift.1,
            ];
            let image = f
                .image
                .and_then(|n| sources.images.iter().find(|i| i.obj == n));
            let (mut file, mut line) = match image {
                Some(i) => (i.file.clone(), i.line),
                None => (None, None),
            };
            if line.is_none()
                && f.kind != Kind::BitmapFont
                && let Some(s) = &sync
                && let Some((fl, l)) = s.lookup(f.page, f.at, f.area, height)
            {
                file = Some(fl);
                line = Some(l);
            }
            Placed {
                image: image.map(|i| i.path.clone()),
                finding: f,
                file,
                line,
            }
        })
        .collect();
    let findings: Vec<PrintFinding> = placed
        .iter()
        .map(|p| {
            let f = &p.finding;
            let height = sources
                .pages
                .get(f.page as usize - 1)
                .map_or(0.0, |(_, h)| *h);
            let [x0, y0, x1, y1] = f.area;
            PrintFinding {
                kind: f.kind,
                severity: severity_of(f.kind),
                page: f.page,
                area: (
                    x0.min(x1),
                    height - y0.max(y1),
                    (x1 - x0).abs(),
                    (y1 - y0).abs(),
                ),
                count: f.count,
                value: f.value,
                detail: f.detail.clone(),
                file: p.file.clone(),
                line: p.line,
                image: p.image.clone(),
            }
        })
        .collect();
    // One diagnostic per kind and place (file and line, or none), with
    // the pages it was found on.
    type Place = (Kind, Option<String>, Option<u32>);
    let mut groups: BTreeMap<Place, Vec<&Placed>> = BTreeMap::new();
    for p in &placed {
        groups
            .entry((p.finding.kind, p.file.clone(), p.line))
            .or_default()
            .push(p);
    }
    let mut out = Vec::new();
    // Five places of a kind at most; the others are counted in the last:
    // the number of places of each kind, and the last one's diagnostic.
    let mut per_kind: BTreeMap<Kind, (usize, usize)> = BTreeMap::new();
    for ((kind, file, line), ps) in groups {
        let n = per_kind.entry(kind).or_default();
        n.0 += 1;
        if n.0 > 5 {
            continue;
        }
        n.1 = out.len();
        let worst = ps
            .iter()
            .copied()
            .reduce(|a, b| {
                let higher = matches!(
                    kind,
                    Kind::InkCoverage | Kind::HighResolution | Kind::NoBleed
                );
                let better = if higher {
                    b.finding.value > a.finding.value
                } else {
                    b.finding.value < a.finding.value
                };
                if better { b } else { a }
            })
            .expect("a group has findings");
        let count: usize = ps.iter().map(|p| p.finding.count).sum();
        let mut pages: Vec<u32> = ps.iter().map(|p| p.finding.page).collect();
        pages.sort_unstable();
        pages.dedup();
        let (mut message, help) = if kind == Kind::BitmapFont {
            let names: Vec<String> = ps
                .iter()
                .filter_map(|p| p.finding.detail.clone())
                .filter(|n| !n.is_empty())
                .collect();
            let fonts = if count == 1 {
                "a bitmap font (Type 3)".to_owned()
            } else {
                format!("{count} bitmap fonts (Type 3)")
            };
            let names = if names.is_empty() {
                String::new()
            } else {
                format!(", {}", names.join(", "))
            };
            (
                format!("{fonts}{names}: the glyphs print as one-bit images"),
                describe(kind, 0.0, count, None).1,
            )
        } else if kind == Kind::NoBleed
            && let Some(places) = &worst.finding.detail
        {
            // The edges and places of the page with the longest, named
            // when the source line is found on several pages.
            let page = if pages.len() > 1 {
                format!(" (page {})", worst.finding.page)
            } else {
                String::new()
            };
            (
                format!(
                    "art at the edge of the page stops short of the {} mm bleed along {places}{page}",
                    mm(check::BLEED)
                ),
                describe(kind, 0.0, count, None).1,
            )
        } else {
            describe(kind, worst.finding.value, count, worst.image.as_deref())
        };
        message = format!("{}: {message}", pages_text(&pages));
        let mut d = Diagnostic::new(severity_of(kind), message);
        d.origin = Some("print".to_owned());
        if matches!(
            kind,
            Kind::SmallWhiteText
                | Kind::RichBlackText
                | Kind::SmallTextInks
                | Kind::BlackTextKnockout
        ) && let Some(drawn) = &worst.finding.detail
        {
            d.notes.push(format!(
                "the PDF sets this text at {} pt in a font whose glyphs are drawn larger, at \
                 {drawn} pt (a CFF font of 2048 units per em, as LuaTeX embeds it); printers' \
                 preflight reads the size as set",
                pt(worst.finding.value)
            ));
        }
        d.help.push(help.to_owned());
        match (&file, line) {
            (Some(f), Some(l)) => {
                d.source = source_line(f, l);
                d.file = Some(f.clone());
                d.line = Some(l);
            }
            _ => d.file = Some(main.to_owned()),
        }
        out.push(d);
    }
    for (n, last) in per_kind.into_values() {
        if n > 5 {
            out[last].notes.push(format!("and {} more places", n - 5));
        }
    }
    Checked {
        diagnostics: out,
        findings,
        kinds,
        failed: false,
    }
}

/// Every check of a PDF/X and its result, for the list at the end of a
/// build or of `retex check`.
pub struct Summary {
    /// The PDF/X file.
    pub file: String,
    pub variant: retex_pdfx::Variant,
    /// The rules of the standard and their problems (none: met); empty
    /// when the file could not be read.
    pub rules: Vec<(retex_pdfx::Rule, Vec<String>)>,
    /// The print checks that found something.
    pub kinds: BTreeMap<Kind, (Severity, BTreeSet<u32>)>,
    /// The print checks could not run.
    pub print_failed: bool,
}

impl Summary {
    /// The summary of `pdf` as a PDF/X of `variant`, with the print
    /// checks `checked` already ran.
    pub fn new(file: &str, pdf: &[u8], variant: retex_pdfx::Variant, checked: &Checked) -> Summary {
        Summary {
            file: file.to_owned(),
            variant,
            rules: retex_pdfx::report(pdf, variant).unwrap_or_default(),
            kinds: checked.kinds.clone(),
            print_failed: checked.failed,
        }
    }

    /// The lines of the list: section (0: the standard, 1: print),
    /// severity (None: passed), check, details.
    fn lines(&self) -> Vec<(usize, Option<Severity>, String, String)> {
        let mut out = Vec::new();
        for (rule, problems) in &self.rules {
            let sev = (!problems.is_empty()).then_some(Severity::Error);
            out.push((
                0,
                sev,
                rule.title(self.variant).to_owned(),
                problems.join("; "),
            ));
        }
        if !self.print_failed {
            for kind in Kind::ALL {
                let (sev, detail) = match self.kinds.get(&kind) {
                    Some((sev, pages)) => {
                        let pages: Vec<u32> = pages.iter().copied().collect();
                        (Some(*sev), pages_text(&pages))
                    }
                    None => (None, String::new()),
                };
                out.push((1, sev, kind.title(), detail));
            }
        }
        out
    }

    /// Writes the list: with `all`, every check; otherwise the warnings
    /// and errors only, and nothing when there are none. `fancy`: marks
    /// in Unicode; `color`: in colour.
    pub fn write(&self, out: &mut impl std::io::Write, all: bool, fancy: bool, color: bool) {
        let paint = |code: &str, s: &str| {
            if color {
                format!("\x1b[{code}m{s}\x1b[0m")
            } else {
                s.to_owned()
            }
        };
        let lines = self.lines();
        let count = |want: Option<Severity>| lines.iter().filter(|l| l.1 == want).count();
        let (errors, warnings, notes, passed) = (
            count(Some(Severity::Error)),
            count(Some(Severity::Warning)),
            count(Some(Severity::Note)),
            count(None),
        );
        if !all && errors + warnings == 0 {
            return;
        }
        let mut totals = vec![format!("{passed} passed")];
        if errors > 0 {
            totals.push(paint("1;31", &plural(errors, "error")));
        }
        if warnings > 0 {
            totals.push(paint("1;33", &plural(warnings, "warning")));
        }
        if notes > 0 && all {
            totals.push(paint("1;36", &plural(notes, "note")));
        }
        let _ = writeln!(
            out,
            "{} of {}: {} checks, {}",
            paint("1", &format!("{} checks", self.variant.name())),
            self.file,
            lines.len(),
            totals.join(", ")
        );
        let mut section = None;
        for (sec, sev, title, detail) in &lines {
            let shown = match sev {
                None | Some(Severity::Note) => all,
                _ => true,
            };
            if !shown {
                continue;
            }
            if section != Some(*sec) {
                section = Some(*sec);
                let heading = if *sec == 0 {
                    format!("the standard ({})", self.variant.standard())
                } else {
                    "print".to_owned()
                };
                let _ = writeln!(out, " {}", paint("1", &heading));
            }
            let mark = match (sev, fancy) {
                (None, true) => paint("32", "✓"),
                (Some(Severity::Note), true) => paint("36", "ℹ"),
                (Some(Severity::Warning), true) => paint("33", "⚠"),
                (Some(_), true) => paint("31", "✗"),
                (None, false) => paint("32", "ok  "),
                (Some(Severity::Note), false) => paint("36", "note"),
                (Some(Severity::Warning), false) => paint("33", "warn"),
                (Some(_), false) => paint("31", "fail"),
            };
            let title = if sev.is_none() {
                paint("2", title)
            } else {
                title.clone()
            };
            if detail.is_empty() {
                let _ = writeln!(out, "  {mark} {title}");
            } else {
                let _ = writeln!(out, "  {mark} {title}: {}", paint("2", detail));
            }
        }
        if self.print_failed {
            let _ = writeln!(
                out,
                "  {} the print checks could not read the file",
                paint("31", if fancy { "✗" } else { "fail" })
            );
        }
    }
}

/// Line `line` of `file`, for the excerpt of a diagnostic.
fn source_line(file: &str, line: u32) -> Option<String> {
    let text = std::fs::read(file).ok()?;
    let text = String::from_utf8_lossy(&text);
    text.lines()
        .nth(line.checked_sub(1)? as usize)
        .map(|l| l.trim_end().to_owned())
}

const USAGE: &str = "\
Usage: retex check --pdfx=x-4|x-1a [--verbose] FILE.pdf...
  the checks of retex's PDF/X output, on any PDF: what keeps it from being
  a PDF/X of that variant, and what printers' preflight flags (image
  resolution, total ink, small text, hairlines, overprint, bleed), with a
  list of the checks that warn or fail
  --verbose   the list has every check, the ones passed included
";

/// `retex check ARGS`.
pub fn run(args: &[String]) -> ExitCode {
    let mut variant = None;
    let mut files = Vec::new();
    let mut verbose = false;
    for a in args {
        if let Some(v) = a
            .strip_prefix("--pdfx=")
            .or_else(|| a.strip_prefix("-pdfx="))
        {
            match retex_pdfx::Variant::parse(v) {
                Some(v) => variant = Some(v),
                None => {
                    eprintln!("retex check: unknown PDF/X variant '{v}' (x-4 or x-1a)");
                    return ExitCode::from(2);
                }
            }
        } else if a == "--verbose" || a == "-v" {
            verbose = true;
        } else if a == "-h" || a == "--help" {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        } else if a.starts_with('-') {
            eprintln!("retex check: unknown option {a}\n{USAGE}");
            return ExitCode::from(2);
        } else {
            files.push(a.as_str());
        }
    }
    let Some(variant) = variant else {
        eprintln!("retex check: which PDF/X? --pdfx=x-4 or --pdfx=x-1a\n{USAGE}");
        return ExitCode::from(2);
    };
    if files.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let mut errors = 0;
    let mut warnings = 0;
    for f in files {
        let data = match std::fs::read(f) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("retex check: {f}: {e}");
                errors += 1;
                continue;
            }
        };
        let mut found = Vec::new();
        match retex_pdfx::problems(&data, variant) {
            Ok(problems) => {
                for p in problems {
                    let mut d =
                        Diagnostic::new(Severity::Error, format!("not a {}: {p}", variant.name()));
                    d.origin = Some("PDF/X".to_owned());
                    d.file = Some(f.to_owned());
                    found.push(d);
                }
            }
            Err(e) => {
                let mut d = Diagnostic::new(Severity::Error, e.to_string());
                d.file = Some(f.to_owned());
                found.push(d);
            }
        }
        let checked = checked(&data, &Sources::default(), f);
        let summary = Summary::new(f, &data, variant, &checked);
        found.extend(checked.diagnostics);
        for d in &found {
            crate::report::early(d);
            match d.severity {
                Severity::Error => errors += 1,
                Severity::Warning => warnings += 1,
                _ => {}
            }
        }
        let mut out = std::io::stdout().lock();
        summary.write(
            &mut out,
            verbose,
            crate::console::unicode(),
            crate::console::color(),
        );
        if found.is_empty() && !verbose {
            println!("{f}: no problems found for a {}", variant.name());
        }
    }
    let _ = warnings;
    if errors > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(kinds: &[(Kind, Severity, u32)], problems: &[(retex_pdfx::Rule, &str)]) -> Summary {
        let variant = retex_pdfx::Variant::X4;
        let rules = retex_pdfx::Rule::ALL
            .iter()
            .map(|&r| {
                let p = problems
                    .iter()
                    .filter(|(q, _)| *q == r)
                    .map(|(_, s)| (*s).to_owned())
                    .collect();
                (r, p)
            })
            .collect();
        let mut map = BTreeMap::new();
        for &(k, s, page) in kinds {
            map.entry(k)
                .or_insert_with(|| (s, BTreeSet::new()))
                .1
                .insert(page);
        }
        Summary {
            file: "d.pdf".to_owned(),
            variant,
            rules,
            kinds: map,
            print_failed: false,
        }
    }

    fn written(s: &Summary, all: bool) -> String {
        let mut out = Vec::new();
        s.write(&mut out, all, true, false);
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn the_list_of_checks() {
        // Nothing to report: no list, unless every check is asked for.
        let clean = summary(&[(Kind::ModerateResolution, Severity::Note, 2)], &[]);
        assert_eq!(written(&clean, false), "");
        let all = written(&clean, true);
        assert!(all.starts_with("PDF/X-4 checks of d.pdf: 27 checks, 26 passed, 1 note\n"));
        assert!(all.contains(" the standard (ISO 15930-7)\n  ✓ file: "));
        assert!(all.contains("\n  ✓ fonts embedded\n"));
        assert!(all.contains("  ℹ images of 225 ppi or more: page 2\n"));
        assert_eq!(all.lines().filter(|l| l.starts_with("  ✓")).count(), 26);
        // Warnings and errors, and only them.
        let bad = summary(
            &[
                (Kind::LowResolution, Severity::Warning, 1),
                (Kind::LowResolution, Severity::Warning, 3),
                (Kind::ModerateResolution, Severity::Note, 2),
            ],
            &[(retex_pdfx::Rule::Fonts, "a font is not embedded")],
        );
        assert_eq!(
            written(&bad, false),
            "PDF/X-4 checks of d.pdf: 27 checks, 24 passed, 1 error, 1 warning\n \
             the standard (ISO 15930-7)\n  ✗ fonts embedded: a font is not embedded\n \
             print\n  ⚠ images of 150 ppi or more: pages 1 and 3\n"
        );
    }
}
