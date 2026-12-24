//! The bleed check, on the rendered page: art that reaches the trim and
//! stops before the end of the bleed.
//!
//! An object that crosses the trim may be one of many that together
//! reach far into the bleed (a drawing of thousands of small glyphs), and
//! what is under it may cover the bleed instead; so the check looks at
//! what prints, not at the objects. Along each edge of the TrimBox, the
//! page is rendered in a strip from just inside the trim to the end of
//! the bleed, at [`DPI`], and thresholded to ink or paper ([`INK_LEVEL`]).
//! At each position along the edge, art that has ink just inside the
//! trim (within [`INSIDE`]) and none near the outer end of the bleed (the
//! band from [`NEED_BAND`] before it to [`NEED_SLACK`] before it, and
//! within [`NEAR`] along the edge) stops short. The bleed needed is the page's, up to [`crate::check::BLEED`],
//! or that when the page has none; beyond the CropBox there is paper.
//! Paper inside and ink outside is harmless. Runs shorter than
//! [`MIN_RUN`] are ignored, and runs less than [`MERGE_GAP`] apart are
//! reported as one.

use std::sync::atomic::{AtomicUsize, Ordering};

use retex_pdf_reader::PdfFile;
use retex_pdf_reader::matrix::{self, Matrix};

use crate::boxes::{MM, Rect};
use crate::check::{BLEED, Finding, Kind};
use crate::render::Drawn;

/// The resolution of the strips rendered, in pixels per inch (a pixel is
/// 0.25 mm).
pub const DPI: f64 = 100.0;
/// A pixel prints when one of its channels is below this, of 255 (about
/// a 3% tint of one ink); lighter pixels, white objects and the lightest
/// parts of images among them, are taken as paper, since a sliver of
/// paper beside so light a tint does not show.
pub const INK_LEVEL: u8 = 247;
/// How far inside the trim the ink that reaches the edge is looked for.
pub const INSIDE: f64 = 0.5 * MM;
/// The band near the outer end of the bleed that is to have ink: from
/// this before the end ...
pub const NEED_BAND: f64 = 0.75 * MM;
/// ... to this before it.
pub const NEED_SLACK: f64 = 0.25 * MM;
/// The outer band counts as having ink at a position when it has ink
/// this close to it along the edge: a light spot in a photograph, or a
/// gap between the pieces of a drawing, is not paper beyond the trim.
pub const NEAR: f64 = 0.5 * MM;
/// Runs shorter than this along an edge are ignored: the edges of small
/// objects that cross the trim in a drawing that reaches the bleed.
pub const MIN_RUN: f64 = 1.0 * MM;
/// Runs closer than this are reported as one.
pub const MERGE_GAP: f64 = 2.0 * MM;
/// Within this, a page box is at the trim (points).
const TOL: f64 = 0.5;

/// The edges of the TrimBox, in page space.
#[derive(Clone, Copy)]
enum Side {
    Left,
    Bottom,
    Right,
    Top,
}

impl Side {
    /// The point at `s` along the edge, `d` beyond it (negative: inside).
    fn point(self, t: &Rect, s: f64, d: f64) -> (f64, f64) {
        match self {
            Side::Left => (t[0] - d, s),
            Side::Right => (t[2] + d, s),
            Side::Bottom => (s, t[1] - d),
            Side::Top => (s, t[3] + d),
        }
    }

    /// The extent of the edge along it.
    fn span(self, t: &Rect) -> (f64, f64) {
        match self {
            Side::Left | Side::Right => (t[1], t[3]),
            Side::Bottom | Side::Top => (t[0], t[2]),
        }
    }

    /// How far `b` goes beyond the edge.
    fn room(self, t: &Rect, b: &Rect) -> f64 {
        match self {
            Side::Left => t[0] - b[0],
            Side::Bottom => t[1] - b[1],
            Side::Right => b[2] - t[2],
            Side::Top => b[3] - t[3],
        }
    }
}

/// A place along an edge where art stops short.
struct Run {
    /// The edge as the page is seen: "top", "right", "bottom", "left".
    edge: &'static str,
    /// Whether the edge is the left or right one.
    vertical: bool,
    /// Where it starts and ends along the edge, on the canvas (points).
    from: f64,
    to: f64,
    /// A point just inside the trim at its middle, on the page.
    mid: (f64, f64),
}

impl Run {
    fn len(&self) -> f64 {
        self.to - self.from
    }
}

fn apply(m: &Matrix, (x, y): (f64, f64)) -> (f64, f64) {
    matrix::apply(*m, x, y)
}

/// The art that stops short of the bleed on `pages` (numbers from 1,
/// with the boxes of [`page`]) of the PDF `pdf`. The pages are converted,
/// rendered and judged in parallel, on up to four threads, each reading
/// the file on its own (it is read through caches that are not shared
/// between threads), or on this one where threads cannot be started.
pub(crate) fn pages(pdf: &[u8], pages: &[(u32, (Rect, Rect, Rect))]) -> Vec<Finding> {
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .clamp(1, 4)
        .min(pages.len());
    let next = AtomicUsize::new(0);
    let work = || {
        let mut found = Vec::new();
        let Ok(file) = PdfFile::parse(pdf) else {
            return found;
        };
        while let Some(&(n, (crop, trim, bleed))) = pages.get(next.fetch_add(1, Ordering::Relaxed))
        {
            let drawn = retex_svg::convert_page(&file, n).and_then(|(p, _)| Drawn::svg(&p).ok());
            if let Some(d) = drawn {
                found.extend(page(&d, n, crop, trim, bleed));
            }
        }
        found
    };
    let mut out: Vec<Finding> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .filter_map(|_| std::thread::Builder::new().spawn_scoped(s, work).ok())
            .collect();
        // Where no thread starts (WebAssembly has none), the pages are
        // judged on this one.
        let mut found = if workers.is_empty() {
            work()
        } else {
            Vec::new()
        };
        found.extend(
            workers
                .into_iter()
                .flat_map(|w| w.join().unwrap_or_default()),
        );
        found
    });
    out.sort_by_key(|f| f.page);
    out
}

/// The art that stops short of the bleed on page `number` (from 1),
/// drawn as `d`, with its boxes `crop`, `trim` and `bleed` (page space, the
/// bleed the trim if the page has none): one finding for the page, with
/// the edges and the places in its detail. `None` if there is none.
fn page(d: &Drawn, number: u32, crop: Rect, trim: Rect, bleed: Rect) -> Option<Finding> {
    let flip = d.flip;
    let scale = DPI / 72.0;
    let step = 72.0 / DPI;
    let inside =
        |p: (f64, f64)| p.0 >= crop[0] && p.0 <= crop[2] && p.1 >= crop[1] && p.1 <= crop[3];
    // The trim on the canvas, to name the edges and places as the page
    // is seen (rotated, y down).
    let mut canvas_trim = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    let mut runs: Vec<Run> = Vec::new();
    for side in [Side::Left, Side::Bottom, Side::Right, Side::Top] {
        let room = side.room(&trim, &bleed);
        let need = if room > TOL { room.min(BLEED) } else { BLEED };
        let (a0, a1) = side.span(&trim);
        let n = ((a1 - a0) / step).floor() as usize;
        if n == 0 {
            continue;
        }
        // The strip on the page, from INSIDE inside the trim to the end
        // of what is needed; rendered where it is on the canvas.
        let mut part = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for (s, dd) in [(a0, -INSIDE), (a1, -INSIDE), (a0, need), (a1, need)] {
            let (x, y) = apply(&flip, side.point(&trim, s, dd));
            part = [
                part[0].min(x),
                part[1].min(y),
                part[2].max(x),
                part[3].max(y),
            ];
        }
        let part = [
            part[0].max(0.0),
            part[1].max(0.0),
            part[2].min(d.width),
            part[3].min(d.height),
        ];
        let Some(pixmap) = d.render(part, scale) else {
            continue;
        };
        let (pw, ph) = (pixmap.width() as i64, pixmap.height() as i64);
        let data = pixmap.data();
        let ink = |p: (f64, f64)| {
            if !inside(p) {
                return false;
            }
            let (x, y) = apply(&flip, p);
            let i = ((x - part[0]) * scale).floor() as i64;
            let j = ((y - part[1]) * scale).floor() as i64;
            if i < 0 || j < 0 || i >= pw || j >= ph {
                return false;
            }
            let k = ((j * pw + i) * 4) as usize;
            data[k..k + 3].iter().any(|&c| c < INK_LEVEL)
        };
        // The distances looked at, inside and outside, a pixel apart.
        let inner: Vec<f64> = samples(-INSIDE, 0.0, step);
        let outer: Vec<f64> = samples(need - NEED_BAND, need - NEED_SLACK, step);
        let at = |i: usize| a0 + (i as f64 + 0.5) * step;
        let outer_ink: Vec<bool> = (0..n)
            .map(|i| outer.iter().any(|&dd| ink(side.point(&trim, at(i), dd))))
            .collect();
        let near = (NEAR / step).round() as usize;
        let short: Vec<bool> = (0..n)
            .map(|i| {
                inner.iter().any(|&dd| ink(side.point(&trim, at(i), dd)))
                    && !outer_ink[i.saturating_sub(near)..(i + near + 1).min(n)]
                        .iter()
                        .any(|&b| b)
            })
            .collect();
        // Runs, the short ones dropped, the close ones merged.
        let mut found: Vec<(usize, usize)> = Vec::new();
        let mut i = 0;
        while i < n {
            if !short[i] {
                i += 1;
                continue;
            }
            let start = i;
            while i < n && short[i] {
                i += 1;
            }
            if (i - start) as f64 * step < MIN_RUN {
                continue;
            }
            match found.last_mut() {
                Some(last) if (start - last.1) as f64 * step < MERGE_GAP => last.1 = i,
                _ => found.push((start, i)),
            }
        }
        for (i0, i1) in found {
            let s0 = a0 + i0 as f64 * step;
            let s1 = if i1 == n { a1 } else { a0 + i1 as f64 * step };
            let p0 = apply(&flip, side.point(&trim, s0, 0.0));
            let p1 = apply(&flip, side.point(&trim, s1, 0.0));
            let mid = side.point(&trim, (s0 + s1) / 2.0, -INSIDE / 2.0);
            // The edge as seen: the outward direction on the canvas.
            let o = apply(&flip, side.point(&trim, (s0 + s1) / 2.0, 1.0));
            let m = apply(&flip, side.point(&trim, (s0 + s1) / 2.0, 0.0));
            let (dx, dy) = (o.0 - m.0, o.1 - m.1);
            let (name, vertical) = if dx.abs() > dy.abs() {
                (if dx < 0.0 { "left" } else { "right" }, true)
            } else {
                (if dy < 0.0 { "top" } else { "bottom" }, false)
            };
            let (c0, c1) = if vertical { (p0.1, p1.1) } else { (p0.0, p1.0) };
            runs.push(Run {
                edge: name,
                vertical,
                from: c0.min(c1),
                to: c0.max(c1),
                mid,
            });
        }
    }
    for (x, y) in [(trim[0], trim[1]), (trim[2], trim[3])] {
        let (x, y) = apply(&flip, (x, y));
        canvas_trim = [
            canvas_trim[0].min(x),
            canvas_trim[1].min(y),
            canvas_trim[2].max(x),
            canvas_trim[3].max(y),
        ];
    }
    if runs.is_empty() {
        return None;
    }
    // By edge as seen: top, right, bottom, left.
    let order = |n: &str| {
        ["top", "right", "bottom", "left"]
            .iter()
            .position(|e| *e == n)
    };
    runs.sort_by(|a, b| {
        order(a.edge)
            .cmp(&order(b.edge))
            .then(a.from.total_cmp(&b.from))
    });
    let total: f64 = runs.iter().map(Run::len).sum();
    let longest = runs
        .iter()
        .max_by(|a, b| a.len().total_cmp(&b.len()))
        .map(|r| r.mid)
        .unwrap_or_default();
    // Per edge: "40 mm of the right edge (120 to 160 mm from the top)",
    // or "the whole right edge (297 mm)"; "all four edges" when each is
    // whole.
    let mut parts = Vec::new();
    let mut whole = 0;
    let mut k = 0;
    while k < runs.len() {
        let name = runs[k].edge;
        let vertical = runs[k].vertical;
        let (origin, length) = if vertical {
            (canvas_trim[1], canvas_trim[3] - canvas_trim[1])
        } else {
            (canvas_trim[0], canvas_trim[2] - canvas_trim[0])
        };
        let mut j = k;
        let mut len = 0.0;
        let mut places = Vec::new();
        while j < runs.len() && runs[j].edge == name {
            len += runs[j].len();
            places.push(format!(
                "{} to {}",
                mm(runs[j].from - origin),
                mm(runs[j].to - origin)
            ));
            j += 1;
        }
        if len > length - MIN_RUN {
            whole += 1;
            parts.push(format!("the whole {name} edge ({} mm)", mm(length)));
        } else {
            parts.push(format!(
                "{} mm of the {name} edge ({} mm from the {})",
                mm(len),
                join(&places),
                if vertical { "top" } else { "left" }
            ));
        }
        k = j;
    }
    let detail = if whole == 4 {
        "all four edges".to_owned()
    } else {
        parts.join("; ")
    };
    let half = 2.0 * MM;
    Some(Finding {
        kind: Kind::NoBleed,
        page: number,
        count: runs.len(),
        value: total,
        at: longest,
        area: [
            longest.0 - half,
            longest.1 - half,
            longest.0 + half,
            longest.1 + half,
        ],
        image: None,
        detail: Some(detail),
    })
}

/// The points from `a` to `b`, `step` apart, at the middle of each step
/// (at least one).
fn samples(a: f64, b: f64, step: f64) -> Vec<f64> {
    let n = ((b - a) / step).round().max(1.0) as usize;
    let step = (b - a) / n as f64;
    (0..n).map(|i| a + (i as f64 + 0.5) * step).collect()
}

/// `points` in millimetres, to the millimetre.
fn mm(points: f64) -> String {
    format!("{:.0}", (points / MM).max(0.0))
}

/// "a, b and c".
fn join(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}
