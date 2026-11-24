//! The checks of `odt-check`: retex's PDF (the reference, `a`) against
//! LibreOffice's PDF of the ODT or DOCX (`b`).

use std::collections::HashMap;

use super::layout::{Geometry, Layout, Page, Rect, Zone, is_math_family, normalize};
use super::tolerance as tol;

/// The outcome of one check.
#[derive(Clone, Debug)]
pub struct Check {
    pub name: &'static str,
    pub ok: bool,
    /// Not run (no geometry, too many pages, ...): `ok` is true.
    pub skipped: bool,
    /// A difference that is reported but fails nothing (a documented
    /// limitation of the ODT output): `ok` is true.
    pub warn: bool,
    pub detail: String,
}

impl Check {
    fn new(name: &'static str, problems: Vec<String>, notes: Vec<String>) -> Check {
        let ok = problems.is_empty();
        let mut lines = problems;
        lines.extend(notes);
        Check {
            name,
            ok,
            skipped: false,
            warn: false,
            detail: lines.join("\n"),
        }
    }
    pub fn skipped(name: &'static str, why: &str) -> Check {
        Check {
            name,
            ok: true,
            skipped: true,
            warn: false,
            detail: why.to_owned(),
        }
    }
    /// A check that only warns.
    fn advisory(name: &'static str, problems: Vec<String>, notes: Vec<String>) -> Check {
        let mut c = Check::new(name, problems, notes);
        c.warn = !c.ok;
        c.ok = true;
        c
    }
}

/// Whether a page shows geometry's `showframe` (a rule at the top or
/// bottom of the text block, its full width).
fn framed(p: &Page, g: &Geometry) -> bool {
    let at = |y: f64| {
        p.rules
            .iter()
            .any(|r| (r.y - y).abs() < 3.0 && (r.x1 - r.x0) > 0.95 * g.width)
    };
    at(g.top) || at(g.bottom())
}

/// Head and foot rules (`\headrule`, `\footrule`): the ODT output
/// documents them as lost, so a difference only warns.
fn rules(a: &Layout, b: &Layout, g: &Geometry) -> Check {
    if a.pages.first().is_some_and(|p| framed(p, g)) {
        return Check::skipped(
            "rules",
            "frames of the text block (showframe): not compared",
        );
    }
    let mut problems = Vec::new();
    for zone in [Zone::Head, Zone::Foot] {
        let ruled = |l: &Layout| -> Vec<bool> {
            l.pages
                .iter()
                .map(|p| p.rules.iter().any(|r| r.zone == zone))
                .collect()
        };
        let (ra, rb) = (ruled(a), ruled(b));
        let share = |v: &[bool]| v.iter().filter(|&&x| x).count() as f64 / v.len().max(1) as f64;
        let differ = if ra.len() == rb.len() {
            let n = ra.iter().zip(&rb).filter(|(x, y)| x != y).count();
            n as f64 / ra.len().max(1) as f64 > tol::RUNNING_PAGES
        } else {
            (share(&ra) - share(&rb)).abs() > tol::RUNNING_PAGES + 1.0 / ra.len().max(1) as f64
        };
        if differ {
            problems.push(format!(
                "{} rule on {:.0}% of the pages in LibreOffice, {:.0}% in retex's PDF",
                zone.name(),
                100.0 * share(&rb),
                100.0 * share(&ra)
            ));
        }
    }
    Check::advisory("rules", problems, Vec::new())
}

/// Runs the layout checks (all but LibreOffice's conversion).
pub fn compare(a: &Layout, b: &Layout, g: Option<&Geometry>) -> Vec<Check> {
    let mut checks = vec![pages(a, b), text(a, b)];
    match g {
        Some(g) => {
            checks.push(zones(a, b));
            checks.push(horizontal(a, b, g));
            checks.push(vertical(a, b, g));
            checks.push(footnotes(a, b));
            checks.push(rules(a, b, g));
        }
        None => {
            for name in ["zones", "horizontal", "vertical", "footnotes", "rules"] {
                checks.push(Check::skipped(name, "no page geometry in the log"));
            }
        }
    }
    checks
}

fn pages(a: &Layout, b: &Layout) -> Check {
    let (na, nb) = (a.pages.len(), b.pages.len());
    let mut problems = Vec::new();
    if na == 0 {
        problems.push("retex's PDF has no pages".to_owned());
    } else {
        // A one-page document that runs onto a second page is not
        // forgiven: its page is the measure of what a page holds.
        let ratio = if na == 1 {
            nb as f64
        } else {
            effective_pages(b) / effective_pages(a)
        };
        let in_range = ratio >= tol::PAGE_RATIO.0 && ratio <= tol::PAGE_RATIO.1;
        let one_off = na >= 3 && na.abs_diff(nb) <= 1;
        if !in_range && !one_off {
            problems.push(format!(
                "{nb} pages in LibreOffice for {na} in retex's PDF ({:.1} for {:.1}, last pages by their text)",
                effective_pages(b),
                effective_pages(a)
            ));
        }
    }
    if let (Some(pa), Some(pb)) = (a.pages.first(), b.pages.first()) {
        let off = |x: f64, y: f64| (x - y).abs() > tol::PAGE_SIZE * x;
        if off(pa.width, pb.width) || off(pa.height, pb.height) {
            problems.push(format!(
                "page size {:.0}x{:.0}pt in LibreOffice for {:.0}x{:.0}pt",
                pb.width, pb.height, pa.width, pa.height
            ));
        }
    }
    Check::new(
        "pages",
        problems,
        vec![format!("{na} pages, {nb} in LibreOffice")],
    )
}

/// The page count with the last page counted by how full it is: its
/// text against the mean of the other pages (a page with a picture is
/// full), so that a few lines that run over do not make a page.
fn effective_pages(l: &Layout) -> f64 {
    let n = l.pages.len();
    if n <= 1 {
        return n as f64;
    }
    let last = &l.pages[n - 1];
    let mean = l.pages[..n - 1].iter().map(Page::chars).sum::<usize>() as f64 / (n - 1) as f64;
    let fill = if !last.figures.is_empty() || mean == 0.0 {
        1.0
    } else {
        (last.chars() as f64 / mean).min(1.0)
    };
    (n - 1) as f64 + fill
}

/// The words compared as text: the counted words outside heads and
/// feet, in reading order. With `other` (a layout of as many pages),
/// words where `other` has a picture are left out too: text that the
/// other side draws as a picture (a framed box as one drawing) is not
/// missing from the page.
fn tokens<'a>(l: &'a Layout, other: Option<&Layout>) -> Vec<&'a str> {
    let mut out = Vec::new();
    for (pi, p) in l.pages.iter().enumerate() {
        for w in &p.words {
            if !(w.counts() && matches!(w.zone, Zone::Body | Zone::Footnotes)) {
                continue;
            }
            let (cx, cy) = (w.rect.cx(), w.rect.cy());
            let in_other = other.is_some_and(|o| {
                o.pages[pi]
                    .figures
                    .iter()
                    .any(|f| cx > f.rect.x0 && cx < f.rect.x1 && cy > f.rect.y0 && cy < f.rect.y1)
            });
            if !in_other {
                out.push(w.norm.as_str());
            }
        }
    }
    out
}

/// The result of aligning two word sequences.
#[derive(Debug, Default, PartialEq)]
pub struct TextDiff {
    /// Characters of `a`.
    pub total: usize,
    pub missing: usize,
    pub extra: usize,
    pub moved: usize,
    pub missing_words: Vec<String>,
    pub extra_words: Vec<String>,
}

/// Aligns two sequences of normalised words: a shortest edit script,
/// then each run of differences compared by its characters (words split
/// or joined differently), then the words left over on both sides
/// matched regardless of order (text that moved).
pub fn text_diff(a: &[&str], b: &[&str]) -> TextDiff {
    let total = a.iter().map(|w| w.chars().count()).sum();
    let mut d = TextDiff {
        total,
        ..TextDiff::default()
    };
    let ops = match myers(a, b, 4000) {
        Some(ops) => ops,
        // Too different to align: every word left over.
        None => {
            let mut ops: Vec<Op> = (0..a.len()).map(Op::Del).collect();
            ops.extend((0..b.len()).map(Op::Ins));
            ops
        }
    };
    let mut left_a: Vec<&str> = Vec::new();
    let mut left_b: Vec<&str> = Vec::new();
    let mut k = 0;
    while k < ops.len() {
        if matches!(ops[k], Op::Eq) {
            k += 1;
            continue;
        }
        let (mut da, mut ib) = (Vec::new(), Vec::new());
        while k < ops.len() && !matches!(ops[k], Op::Eq) {
            match ops[k] {
                Op::Del(i) => da.push(a[i]),
                Op::Ins(j) => ib.push(b[j]),
                Op::Eq => {}
            }
            k += 1;
        }
        let (ca, cb): (String, String) = (da.concat(), ib.concat());
        if !da.is_empty() && !ib.is_empty() && ca.len() + cb.len() <= 600 {
            let (la, lb) = (ca.chars().count(), cb.chars().count());
            let common = lcs_len(&ca, &cb);
            if common * 5 >= la.max(lb) * 4 {
                d.missing += la - common;
                d.extra += lb - common;
                continue;
            }
        }
        left_a.extend(da);
        left_b.extend(ib);
    }
    let mut pool: HashMap<&str, i64> = HashMap::new();
    for w in &left_b {
        *pool.entry(w).or_default() += 1;
    }
    for w in left_a {
        match pool.get_mut(w) {
            Some(n) if *n > 0 => {
                *n -= 1;
                d.moved += w.chars().count();
            }
            _ => {
                d.missing += w.chars().count();
                d.missing_words.push(w.to_owned());
            }
        }
    }
    for w in left_b {
        if let Some(n) = pool.get_mut(w)
            && *n > 0
        {
            *n -= 1;
            d.extra += w.chars().count();
            d.extra_words.push(w.to_owned());
        }
    }
    d
}

fn text(a: &Layout, b: &Layout) -> Check {
    let ta = tokens(a, None);
    let tb = tokens(b, None);
    let mut d = text_diff(&ta, &tb);
    // Missing words where LibreOffice has a picture are drawn, not lost.
    let mut pictured = 0;
    if a.pages.len() == b.pages.len() {
        let all = tokens(a, None);
        let outside = tokens(a, Some(b));
        let mut under: HashMap<&str, i64> = HashMap::new();
        for w in all {
            *under.entry(w).or_default() += 1;
        }
        for w in outside {
            *under.entry(w).or_default() -= 1;
        }
        d.missing_words.retain(|w| match under.get_mut(w.as_str()) {
            Some(n) if *n > 0 => {
                *n -= 1;
                pictured += w.chars().count();
                false
            }
            _ => true,
        });
        d.missing -= pictured.min(d.missing);
    }
    let total = d.total.max(1);
    let limit = |frac: f64| (frac * total as f64).max(tol::TEXT_SLACK_CHARS as f64) as usize;
    let pct = |n: usize| 100.0 * n as f64 / total as f64;
    let sample = |v: &[String]| {
        let mut s: Vec<&str> = v.iter().map(String::as_str).take(12).collect();
        if v.len() > 12 {
            s.push("...");
        }
        s.join(" ")
    };
    let mut problems = Vec::new();
    if d.missing > limit(tol::TEXT_MISSING) {
        problems.push(format!(
            "missing in LibreOffice: {:.1}% of the text ({})",
            pct(d.missing),
            sample(&d.missing_words)
        ));
    }
    if d.extra > limit(tol::TEXT_EXTRA) {
        problems.push(format!(
            "only in LibreOffice: {:.1}% ({})",
            pct(d.extra),
            sample(&d.extra_words)
        ));
    }
    if d.moved > limit(tol::TEXT_MOVED) {
        problems.push(format!("out of order: {:.1}% of the text", pct(d.moved)));
    }
    let note = format!(
        "{} characters; missing {:.1}%, extra {:.1}%, moved {:.1}%; {} characters drawn as pictures in LibreOffice",
        d.total,
        pct(d.missing),
        pct(d.extra),
        pct(d.moved),
        pictured
    );
    Check::new("text", problems, vec![note])
}

/// Running head and foot words of a page: page numbers become `#`
/// (arabic) or `#i` (roman).
fn running_words(p: &Page, zone: Zone) -> Vec<String> {
    p.words
        .iter()
        .filter(|w| w.zone == zone && !w.in_figure)
        .filter_map(|w| {
            let t = w.text.trim_matches(|c: char| !c.is_alphanumeric());
            if t.is_empty() {
                None
            } else if t.chars().all(|c| c.is_ascii_digit() || c == '.') {
                Some("#".to_owned())
            } else if t.len() <= 6 && t.chars().all(|c| "ivxlcdm".contains(c)) {
                Some("#i".to_owned())
            } else if t.len() <= 6 && t.chars().all(|c| "IVXLCDM".contains(c)) && t.len() > 1 {
                Some("#I".to_owned())
            } else {
                Some(normalize(t))
            }
        })
        .filter(|s| !s.is_empty())
        .collect()
}

fn zones(a: &Layout, b: &Layout) -> Check {
    let mut problems = Vec::new();
    let mut notes = Vec::new();
    for zone in [Zone::Head, Zone::Foot] {
        let words = |l: &Layout| -> Vec<Vec<String>> {
            l.pages.iter().map(|p| running_words(p, zone)).collect()
        };
        let (wa, wb) = (words(a), words(b));
        let share = |w: &[Vec<String>]| {
            w.iter().filter(|p| !p.is_empty()).count() as f64 / w.len().max(1) as f64
        };
        let (sa, sb) = (share(&wa), share(&wb));
        // Per page when the pages correspond, else the shares.
        let differ = if wa.len() == wb.len() {
            let n = wa
                .iter()
                .zip(&wb)
                .filter(|(x, y)| x.is_empty() != y.is_empty())
                .count();
            n as f64 / wa.len().max(1) as f64 > tol::RUNNING_PAGES
        } else {
            (sa - sb).abs() > tol::RUNNING_PAGES + 1.0 / wa.len().max(1) as f64
        };
        if differ {
            problems.push(format!(
                "{}: text on {:.0}% of the pages in LibreOffice, {:.0}% in retex's PDF",
                zone.name(),
                100.0 * sb,
                100.0 * sa
            ));
        }
        let set = |w: &[Vec<String>]| -> std::collections::BTreeSet<String> {
            w.iter()
                .flatten()
                .filter(|s| !s.starts_with('#'))
                .cloned()
                .collect()
        };
        let (xa, xb) = (set(&wa), set(&wb));
        if !xa.is_empty() || !xb.is_empty() {
            let inter = xa.intersection(&xb).count() as f64;
            let union = xa.union(&xb).count() as f64;
            if inter / union < tol::RUNNING_WORDS {
                let only_a: Vec<&str> = xa.difference(&xb).map(String::as_str).take(8).collect();
                let only_b: Vec<&str> = xb.difference(&xa).map(String::as_str).take(8).collect();
                problems.push(format!(
                    "{} words differ: retex only [{}], LibreOffice only [{}]",
                    zone.name(),
                    only_a.join(" "),
                    only_b.join(" ")
                ));
            }
        }
        // Page numbers: where they are and how they are written.
        let numbers = |w: &[Vec<String>], kind: &str| {
            w.iter().filter(|p| p.iter().any(|s| s == kind)).count() as f64 / w.len().max(1) as f64
        };
        for kind in ["#", "#i"] {
            let (na, nb) = (numbers(&wa, kind), numbers(&wb, kind));
            if (na - nb).abs() > tol::RUNNING_PAGES + 1.0 / wa.len().max(1) as f64 {
                problems.push(format!(
                    "{} page numbers ({}): on {:.0}% of the pages in LibreOffice, {:.0}% in retex's PDF",
                    zone.name(),
                    if kind == "#" { "arabic" } else { "roman" },
                    100.0 * nb,
                    100.0 * na
                ));
            }
        }
    }
    // Footnote text in the footnote area.
    let fn_words = |l: &Layout| -> HashMap<String, i64> {
        let mut m = HashMap::new();
        for w in l.pages.iter().flat_map(|p| &p.words) {
            if w.zone == Zone::Footnotes && w.counts() {
                *m.entry(w.norm.clone()).or_default() += 1;
            }
        }
        m
    };
    let (fa, fb) = (fn_words(a), fn_words(b));
    let common: i64 = fa
        .iter()
        .map(|(k, n)| (*n).min(*fb.get(k).unwrap_or(&0)))
        .sum();
    let (na, nb): (i64, i64) = (fa.values().sum(), fb.values().sum());
    if na > 0 && (common as f64) < tol::FOOTNOTE_RECALL * na as f64 {
        problems.push(format!(
            "footnotes: {} of {} words of retex's footnote area are in LibreOffice's",
            common, na
        ));
    }
    if nb > 0 && (common as f64) < tol::FOOTNOTE_RECALL * nb as f64 && nb - common > 2 {
        problems.push(format!(
            "footnotes: {} words in LibreOffice's footnote area are not in retex's",
            nb - common
        ));
    }
    // Pictures: each of retex's in the same zone in LibreOffice.
    let pairs = match_figures(a, b);
    let fa_count: usize = a.pages.iter().map(|p| p.figures.len()).sum();
    let fb_count: usize = b.pages.iter().map(|p| p.figures.len()).sum();
    // Pictures that touch are one region, and may be two on the other
    // side: what is missing is measured by area.
    let area = |l: &Layout| -> f64 { l.pages.iter().flat_map(|p| &p.figures).map(|f| f.ink).sum() };
    let (area_a, area_b) = (area(a), area(b));
    if area_a > 0.0 && area_b < tol::FIGURE_AREA * area_a {
        problems.push(format!(
            "pictures: {:.0}% of the area of retex's in LibreOffice's PDF ({fa_count} pictures, {fb_count} in LibreOffice)",
            100.0 * area_b / area_a + 0.0
        ));
    }
    let mut moved: HashMap<(Zone, Zone), usize> = HashMap::new();
    for &((pa, ia), (pb, ib)) in &pairs {
        let (za, zb) = (a.pages[pa].figures[ia].zone, b.pages[pb].figures[ib].zone);
        if za != zb {
            *moved.entry((za, zb)).or_default() += 1;
        }
    }
    let mut moved: Vec<_> = moved.into_iter().collect();
    moved.sort_by_key(|((x, y), _)| (x.name(), y.name()));
    for ((za, zb), n) in moved {
        problems.push(format!(
            "pictures: {n} in the {} in retex's PDF, in the {} in LibreOffice",
            za.name(),
            zb.name()
        ));
    }
    notes.push(format!(
        "{} footnote-area words ({} in LibreOffice), {} pictures ({} in LibreOffice)",
        na, nb, fa_count, fb_count
    ));
    Check::new("zones", problems, notes)
}

/// A picture: (page, index).
type FigRef = (usize, usize);

/// Pairs retex's pictures with LibreOffice's, in reading order: each
/// with the next one of a similar size (looking a few ahead), on the
/// same page when both PDFs have as many pages.
pub fn match_figures(a: &Layout, b: &Layout) -> Vec<(FigRef, FigRef)> {
    let list = |l: &Layout| -> Vec<FigRef> {
        let mut v = Vec::new();
        for (pi, p) in l.pages.iter().enumerate() {
            let mut idx: Vec<usize> = (0..p.figures.len()).collect();
            idx.sort_by(|&x, &y| {
                let (rx, ry) = (p.figures[x].rect, p.figures[y].rect);
                (rx.y0 + rx.x0 * 1e-3).total_cmp(&(ry.y0 + ry.x0 * 1e-3))
            });
            v.extend(idx.into_iter().map(|i| (pi, i)));
        }
        v
    };
    let (la, lb) = (list(a), list(b));
    let same_pages = a.pages.len() == b.pages.len();
    let similar = |x: &Rect, y: &Rect| {
        let r = |p: f64, q: f64| p.max(q) / p.min(q).max(1e-6);
        r(x.width(), y.width()) <= tol::FIGURE_SIZE_RATIO
            && r(x.height(), y.height()) <= tol::FIGURE_SIZE_RATIO
    };
    let mut out = Vec::new();
    let mut next = 0;
    for &(pa, ia) in &la {
        let ra = a.pages[pa].figures[ia].rect;
        // The nearest of the next few of a similar size (pictures that
        // touch are one region on one side and may not be on the other).
        let found = (next..lb.len().min(next + 4))
            .filter(|&k| {
                let (pb, ib) = lb[k];
                (!same_pages || pa == pb) && similar(&ra, &b.pages[pb].figures[ib].rect)
            })
            .min_by(|&k, &l| {
                let d = |k: usize| {
                    let r = b.pages[lb[k].0].figures[lb[k].1].rect;
                    (r.cx() - ra.cx()).abs() + (r.cy() - ra.cy()).abs()
                };
                d(k).total_cmp(&d(l))
            });
        if let Some(k) = found {
            out.push(((pa, ia), lb[k]));
            next = k + 1;
        }
    }
    out
}

/// A line for placement checks: its text (normalised, without spaces),
/// page and rectangle.
struct PLine {
    key: String,
    page: usize,
    rect: Rect,
    /// Space above it (to the previous line of the page), in points.
    gap: f64,
}

/// The rows of a page: lines on one baseline joined when less than
/// `join` apart and one of them is narrow (a heading's number and its
/// title, a contents line and its page number; not two columns), each
/// as its line indices from the left; top to bottom.
fn rows(p: &Page, join: f64) -> Vec<Vec<usize>> {
    let mut idx: Vec<usize> = (0..p.lines.len())
        .filter(|&i| !p.lines[i].words.is_empty())
        .collect();
    idx.sort_by(|&x, &y| p.lines[x].rect.cy().total_cmp(&p.lines[y].rect.cy()));
    let mut bands: Vec<Vec<usize>> = Vec::new();
    for i in idx {
        let cy = p.lines[i].rect.cy();
        match bands.last_mut() {
            Some(b) if (p.lines[b[0]].rect.cy() - cy).abs() < 2.0 => b.push(i),
            _ => bands.push(vec![i]),
        }
    }
    let mut out = Vec::new();
    for mut band in bands {
        band.sort_by(|&x, &y| p.lines[x].rect.x0.total_cmp(&p.lines[y].rect.x0));
        let mut row = vec![band[0]];
        for &i in &band[1..] {
            let prev = p.lines[*row.last().expect("row")].rect;
            let narrow = prev.width().min(p.lines[i].rect.width()) < 4.0 * join / 3.0;
            if p.lines[i].rect.x0 - prev.x1 < join && narrow {
                row.push(i);
            } else {
                out.push(std::mem::replace(&mut row, vec![i]));
            }
        }
        out.push(row);
    }
    out
}

fn placement_lines(l: &Layout) -> Vec<PLine> {
    let join = 3.0 * l.text_size.max(1.0);
    let mut out = Vec::new();
    for (pi, p) in l.pages.iter().enumerate() {
        let mut prev_bottom: Option<f64> = None;
        for row in rows(p, join) {
            let mut rect = p.lines[row[0]].rect;
            for &li in &row[1..] {
                let r = p.lines[li].rect;
                rect.x0 = rect.x0.min(r.x0);
                rect.x1 = rect.x1.max(r.x1);
                rect.y0 = rect.y0.min(r.y0);
                rect.y1 = rect.y1.max(r.y1);
            }
            let words: Vec<_> = row
                .iter()
                .flat_map(|&li| p.lines[li].words.clone())
                .map(|w| &p.words[w])
                .collect();
            let gap = prev_bottom.map_or(f64::INFINITY, |b| rect.y0 - b);
            prev_bottom = Some(prev_bottom.map_or(rect.y1, |b| b.max(rect.y1)));
            if words
                .iter()
                .any(|w| w.math || w.in_figure || w.zone != Zone::Body)
            {
                continue;
            }
            let key: String = words.iter().map(|w| w.norm.as_str()).collect();
            if key.chars().count() < 2 {
                continue;
            }
            out.push(PLine {
                key,
                page: pi,
                rect,
                gap,
            });
        }
    }
    out
}

/// The measure of each page: the width of its full lines (a column's in
/// two-column text), when at least six lines share it (within 3%), else
/// the text width.
fn measures(lines: &[PLine], pages: usize, g: &Geometry) -> Vec<f64> {
    (0..pages)
        .map(|p| {
            let mut hist: HashMap<i64, usize> = HashMap::new();
            for l in lines.iter().filter(|l| l.page == p) {
                if l.rect.width() >= 0.3 * g.width {
                    *hist
                        .entry((l.rect.width() / 2.0).round() as i64)
                        .or_default() += 1;
                }
            }
            hist.into_iter()
                .filter(|&(_, n)| n >= 6)
                .max_by_key(|&(w, n)| (n, w))
                .map_or(g.width, |(w, _)| (2.0 * w as f64).min(g.width))
        })
        .collect()
}

/// The columns of the pages set in several (a measure under
/// [`MULTI_COLUMN`] of the text width): the left edges of their full
/// lines; empty for pages of one column.
fn columns(lines: &[PLine], measures: &[f64], g: &Geometry) -> Vec<Vec<f64>> {
    (0..measures.len())
        .map(|p| {
            if measures[p] >= MULTI_COLUMN * g.width {
                return Vec::new();
            }
            let mut hist: HashMap<i64, usize> = HashMap::new();
            for l in lines.iter().filter(|l| l.page == p) {
                if l.rect.width() >= tol::SHORT_LINE * measures[p] {
                    *hist.entry((l.rect.x0 / 2.0).round() as i64).or_default() += 1;
                }
            }
            let mut v: Vec<f64> = hist
                .into_iter()
                .filter(|&(_, n)| n >= 3)
                .map(|(x, _)| 2.0 * x as f64)
                .collect();
            v.sort_by(f64::total_cmp);
            v
        })
        .collect()
}

/// A page is set in several columns when its measure is under this
/// fraction of the text width.
const MULTI_COLUMN: f64 = 0.7;

/// The column of a rectangle (the last whose left edge it starts at or
/// after) and that column's left edge, on a page of several columns.
fn column_of(cols: &[f64], r: &Rect) -> Option<(usize, f64)> {
    let first = *cols.first()?;
    Some(
        cols.iter()
            .enumerate()
            .rev()
            .find(|&(_, &c)| c <= r.x0 + 2.0)
            .map_or((0, first), |(i, &c)| (i, c)),
    )
}

/// Pairs lines with the same text, in order; a text found more than
/// once on either side is paired occurrence by occurrence.
fn match_lines<'a>(a: &'a [PLine], b: &'a [PLine]) -> Vec<(&'a PLine, &'a PLine)> {
    let mut by_key: HashMap<&str, Vec<&PLine>> = HashMap::new();
    for l in b {
        by_key.entry(&l.key).or_default().push(l);
    }
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let mut out = Vec::new();
    for l in a {
        let n = seen.entry(&l.key).or_default();
        if let Some(m) = by_key.get(l.key.as_str()).and_then(|v| v.get(*n)) {
            out.push((l, *m));
        }
        *n += 1;
    }
    // Lines whose text occurs a different number of times are ambiguous.
    let count_a = |k: &str| a.iter().filter(|l| l.key == k).count();
    out.retain(|(x, _)| count_a(&x.key) == by_key.get(x.key.as_str()).map_or(0, Vec::len));
    out
}

/// The smallest of the differences of the left edges, centres and right
/// edges, as a fraction of `width`.
fn h_offset(x: &Rect, y: &Rect, lx: f64, ly: f64, width: f64) -> f64 {
    let (ax0, ax1, bx0, bx1) = (x.x0 - lx, x.x1 - lx, y.x0 - ly, y.x1 - ly);
    let d = (ax0 - bx0)
        .abs()
        .min(((ax0 + ax1) - (bx0 + bx1)).abs() / 2.0)
        .min((ax1 - bx1).abs());
    d / width
}

/// Where the text block is set on odd and even pages, against TeX's
/// geometry: the median shift of [`Page::block_left`] over the pages of
/// each parity (`None` without lines to measure).
fn block_shifts(l: &Layout, g: &Geometry) -> [Option<f64>; 2] {
    let mut out = [None, None];
    for (parity, slot) in out.iter_mut().enumerate() {
        let mut v: Vec<f64> = l
            .pages
            .iter()
            .enumerate()
            .filter(|(i, _)| i % 2 == parity)
            .filter_map(|(i, p)| {
                p.block_left(tol::SHORT_LINE * g.width)
                    .map(|x| x - g.left(i))
            })
            .collect();
        v.sort_by(f64::total_cmp);
        *slot = v.get(v.len() / 2).copied();
    }
    out
}

fn horizontal(a: &Layout, b: &Layout, g: &Geometry) -> Check {
    let mut problems = Vec::new();
    // The text block first; then lines and pictures within it.
    let (sa, sb) = (block_shifts(a, g), block_shifts(b, g));
    for parity in 0..2 {
        if let (Some(x), Some(y)) = (sa[parity], sb[parity])
            && (x - y).abs() > tol::HORIZONTAL * g.width
        {
            problems.push(format!(
                "text block on {} pages {:.0}pt to the {} of retex's",
                if parity == 0 { "odd" } else { "even" },
                (x - y).abs(),
                if y < x { "left" } else { "right" }
            ));
        }
    }
    // A shift known on one side only is not applied (a page of lists
    // or pictures has no justified lines to measure it by).
    let left = |s: &[Option<f64>; 2], i: usize| {
        let p = i % 2;
        g.left(i)
            + if sa[p].is_some() && sb[p].is_some() {
                s[p].unwrap_or(0.0)
            } else {
                0.0
            }
    };
    let (la, lb) = (placement_lines(a), placement_lines(b));
    let (ma, mb) = (
        measures(&la, a.pages.len(), g),
        measures(&lb, b.pages.len(), g),
    );
    let (ca, cb) = (columns(&la, &ma, g), columns(&lb, &mb, g));
    let mut compared = 0;
    for (x, y) in match_lines(&la, &lb) {
        let short = |l: &PLine, m: &[f64]| l.rect.width() < tol::SHORT_LINE * m[l.page];
        if !short(x, &ma) || !short(y, &mb) {
            continue;
        }
        compared += 1;
        // In columns, a line is placed within its column (which column
        // it falls in depends on how the text flows).
        let (lx, ly) = match (
            column_of(&ca[x.page], &x.rect),
            column_of(&cb[y.page], &y.rect),
        ) {
            (Some((_, p)), Some((_, q))) => (p, q),
            _ => (left(&sa, x.page), left(&sb, y.page)),
        };
        let d = h_offset(&x.rect, &y.rect, lx, ly, g.width);
        if d > tol::HORIZONTAL {
            problems.push(format!(
                "line \u{201C}{}\u{201D} (page {}): {:.0}% of the text width away from retex's place",
                abbreviate(&x.key),
                x.page + 1,
                100.0 * d
            ));
        }
    }
    for ((pa, ia), (pb, ib)) in match_figures(a, b) {
        let (x, y) = (a.pages[pa].figures[ia].rect, b.pages[pb].figures[ib].rect);
        compared += 1;
        let d = h_offset(&x, &y, left(&sa, pa), left(&sb, pb), g.width);
        if d > tol::HORIZONTAL {
            problems.push(format!(
                "picture at x={:.0}pt (page {}): {:.0}% of the text width away from retex's place",
                x.x0,
                pa + 1,
                100.0 * d
            ));
        }
    }
    let total = problems.len();
    problems.truncate(8);
    if total > 8 {
        problems.push(format!("... {} more", total - 8));
    }
    Check::new(
        "horizontal",
        problems,
        vec![format!("{compared} lines and pictures compared")],
    )
}

fn vertical(a: &Layout, b: &Layout, g: &Geometry) -> Check {
    if a.pages.len() > tol::VERTICAL_PAGES || a.pages.len() != b.pages.len() {
        return Check::skipped(
            "vertical",
            &format!(
                "{} and {} pages (only for documents of at most {} pages on both sides)",
                a.pages.len(),
                b.pages.len(),
                tol::VERTICAL_PAGES
            ),
        );
    }
    let mut problems = Vec::new();
    let (la, lb) = (placement_lines(a), placement_lines(b));
    let set_off = tol::VERTICAL_GAP * a.text_size.max(1.0);
    let mut compared = 0;
    let (ma, mb) = (
        measures(&la, a.pages.len(), g),
        measures(&lb, b.pages.len(), g),
    );
    let (ca, cb) = (columns(&la, &ma, g), columns(&lb, &mb, g));
    for (x, y) in match_lines(&la, &lb) {
        if x.page != y.page || x.gap < set_off {
            continue;
        }
        // Text that flows into another column is not out of place.
        if let (Some((i, _)), Some((j, _))) = (
            column_of(&ca[x.page], &x.rect),
            column_of(&cb[y.page], &y.rect),
        ) && i != j
        {
            continue;
        }
        compared += 1;
        let d = (x.rect.cy() - y.rect.cy()).abs() / g.height;
        if d > tol::VERTICAL {
            problems.push(format!(
                "line \u{201C}{}\u{201D} (page {}): {:.0}% of the text height {} retex's place",
                abbreviate(&x.key),
                x.page + 1,
                100.0 * d,
                if y.rect.cy() < x.rect.cy() {
                    "above"
                } else {
                    "below"
                }
            ));
        }
    }
    for ((pa, ia), (pb, ib)) in match_figures(a, b) {
        let (x, y) = (a.pages[pa].figures[ia].rect, b.pages[pb].figures[ib].rect);
        if pa != pb {
            continue;
        }
        compared += 1;
        let d = (x.cy() - y.cy()).abs() / g.height;
        if d > tol::VERTICAL {
            problems.push(format!(
                "picture at y={:.0}pt (page {}): {:.0}% of the text height {} retex's place",
                x.y0,
                pa + 1,
                100.0 * d,
                if y.cy() < x.cy() { "above" } else { "below" }
            ));
        }
    }
    problems.truncate(8);
    Check::new(
        "vertical",
        problems,
        vec![format!("{compared} lines and pictures compared")],
    )
}

fn abbreviate(s: &str) -> String {
    let mut out: String = s.chars().take(24).collect();
    if s.chars().count() > 24 {
        out.push('\u{2026}');
    }
    out
}

/// A footnote's mark: raised (`^1`) or on the line (`1.`).
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub raised: bool,
    pub text: String,
}

fn is_mark_text(t: &str) -> bool {
    let core = t.trim_end_matches(['.', ')']);
    !core.is_empty()
        && core.chars().count() <= 4
        && core.chars().all(|c| {
            c.is_ascii_digit()
                || "*\u{2020}\u{2021}\u{00A7}\u{00B6}\u{2016}".contains(c)
                || c.is_ascii_lowercase()
        })
        && (core.chars().any(|c| !c.is_ascii_lowercase()) || core.len() == 1)
}

/// The marks that start footnotes, in order: for each line of the
/// footnote area, the first text run on it, if it is a mark.
pub fn footnote_marks(l: &Layout) -> Vec<Mark> {
    let mut out = Vec::new();
    for p in &l.pages {
        for line in &p.lines {
            let words = line.words.clone();
            if words.clone().all(|w| p.words[w].zone != Zone::Footnotes) {
                continue;
            }
            let (y0, y1) = (line.rect.y0, line.rect.y1);
            let size = |r: &super::layout::Run| r.size;
            let mut runs: Vec<&super::layout::Run> = p
                .runs
                .iter()
                .filter(|r| {
                    r.rect.cy() > y0 - 1.0
                        && r.rect.cy() < y1 + 1.0
                        && r.rect.x1 > line.rect.x0 - 3.0 * l.text_size
                        && r.rect.x0 < line.rect.x1
                        && !r.text.trim().is_empty()
                })
                .collect();
            runs.sort_by(|x, y| x.rect.x0.total_cmp(&y.rect.x0));
            let Some(first) = runs.first() else { continue };
            let base = runs.iter().map(|r| size(r)).fold(0.0, f64::max);
            let head = first.text.split_whitespace().next().unwrap_or("");
            if size(first) < 0.8 * base && is_mark_text(head) && runs.len() > 1 {
                out.push(Mark {
                    raised: true,
                    text: head.to_owned(),
                });
            } else if is_mark_text(head)
                && head.chars().any(|c| !c.is_ascii_lowercase())
                && (first.text.split_whitespace().count() > 1 || runs.len() > 1)
            {
                out.push(Mark {
                    raised: false,
                    text: head.to_owned(),
                });
            }
        }
    }
    out
}

/// Raised marks in the text (outside mathematics): footnote references.
fn text_marks(l: &Layout) -> usize {
    let mut n = 0;
    for p in &l.pages {
        for r in &p.runs {
            let t = r.text.trim();
            if is_math_family(&r.family) || t.is_empty() || !is_mark_text(t) || t.contains('.') {
                continue;
            }
            if l.pages.is_empty() {
                continue;
            }
            // Raised and smaller than the words beside it, in the body.
            let beside = p.runs.iter().any(|o| {
                o.size > 1.25 * r.size
                    && !is_math_family(&o.family)
                    && (o.rect.x1 - r.rect.x0).abs() < 2.0
                    && o.rect.y0 < r.rect.cy()
                    && o.rect.y1 > r.rect.cy()
                    && r.rect.cy() < o.rect.cy()
            });
            let in_body = p
                .words
                .iter()
                .any(|w| w.zone == Zone::Body && w.rect.intersection(&r.rect) > 0.0);
            if beside && in_body {
                n += 1;
            }
        }
    }
    n
}

fn footnotes(a: &Layout, b: &Layout) -> Check {
    let (ma, mb) = (footnote_marks(a), footnote_marks(b));
    let (ta, tb) = (text_marks(a), text_marks(b));
    let mut problems = Vec::new();
    let show = |m: &[Mark]| {
        m.iter()
            .take(6)
            .map(|m| {
                if m.raised {
                    format!("^{}", m.text)
                } else {
                    m.text.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    if ma.len() > mb.len() {
        problems.push(format!(
            "{} footnotes start with a mark in LibreOffice's footnote area, {} in retex's ({} / {})",
            mb.len(),
            ma.len(),
            show(&mb),
            show(&ma)
        ));
    } else {
        let differ = ma
            .iter()
            .zip(&mb)
            .filter(|(x, y)| x.raised != y.raised || x.text.ends_with('.') != y.text.ends_with('.'))
            .count();
        if differ > 0 {
            problems.push(format!(
                "footnote marks differ: LibreOffice {} for retex's {}",
                show(&mb),
                show(&ma)
            ));
        }
    }
    if tb < ta {
        problems.push(format!(
            "{tb} raised marks in LibreOffice's text, {ta} in retex's"
        ));
    }
    Check::new(
        "footnotes",
        problems,
        vec![format!(
            "marks: retex {} ({} in the text), LibreOffice {} ({} in the text)",
            show(&ma),
            ta,
            show(&mb),
            tb
        )],
    )
}

#[derive(Clone, Copy)]
enum Op {
    Eq,
    Del(usize),
    Ins(usize),
}

/// A shortest edit script between `a` and `b` (Myers' greedy
/// algorithm); `None` when more than `max_d` edits are needed.
fn myers(a: &[&str], b: &[&str], max_d: usize) -> Option<Vec<Op>> {
    let (n, m) = (a.len() as i64, b.len() as i64);
    let max = (n + m) as usize;
    let max_d = max_d.min(max);
    let off = max_d as i64 + 1;
    let mut v = vec![0i64; 2 * max_d + 3];
    let mut trace: Vec<Vec<i64>> = Vec::new();
    let mut found = None;
    for d in 0..=max_d as i64 {
        trace.push(v.clone());
        let mut k = -d;
        while k <= d {
            let idx = (k + off) as usize;
            let mut x = if k == -d || (k != d && v[idx - 1] < v[idx + 1]) {
                v[idx + 1]
            } else {
                v[idx - 1] + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[idx] = x;
            if x >= n && y >= m {
                found = Some(d);
                break;
            }
            k += 2;
        }
        if found.is_some() {
            break;
        }
    }
    let d_end = found?;
    // Backtrack.
    let mut ops = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (1..=d_end).rev() {
        let v = &trace[d as usize];
        let k = x - y;
        let idx = (k + off) as usize;
        let prev_k = if k == -d || (k != d && v[idx - 1] < v[idx + 1]) {
            k + 1
        } else {
            k - 1
        };
        let prev_x = v[(prev_k + off) as usize];
        let prev_y = prev_x - prev_k;
        while x > prev_x && y > prev_y {
            ops.push(Op::Eq);
            x -= 1;
            y -= 1;
        }
        if x == prev_x {
            ops.push(Op::Ins(prev_y as usize));
        } else {
            ops.push(Op::Del(prev_x as usize));
        }
        x = prev_x;
        y = prev_y;
    }
    while x > 0 && y > 0 {
        ops.push(Op::Eq);
        x -= 1;
        y -= 1;
    }
    ops.reverse();
    Some(ops)
}

/// The length of a longest common subsequence of characters.
fn lcs_len(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev = vec![0usize; b.len() + 1];
    let mut cur = vec![0usize; b.len() + 1];
    for ca in &a {
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = if ca == cb {
                prev[j] + 1
            } else {
                cur[j].max(prev[j + 1])
            };
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_of_equal_and_split_words() {
        let d = text_diff(&["foo1", "bar"], &["foo", "1", "bar"]);
        assert_eq!((d.missing, d.extra, d.moved), (0, 0, 0));
        let d = text_diff(&["a", "b", "c"], &["a", "c"]);
        assert_eq!((d.missing, d.extra), (1, 0));
        // A block that moved.
        let d = text_diff(
            &["note", "one", "two", "three", "four", "five"],
            &["one", "two", "three", "four", "five", "note"],
        );
        assert_eq!((d.missing, d.extra, d.moved), (0, 0, 4));
        let d = text_diff(&["x", "y"], &["x", "y", "x", "y"]);
        assert_eq!((d.missing, d.extra), (0, 2));
    }

    #[test]
    fn myers_script() {
        let a = ["a", "b", "c", "a", "b", "b", "a"];
        let b = ["c", "b", "a", "b", "a", "c"];
        let ops = myers(&a, &b, 100).unwrap();
        let edits = ops.iter().filter(|o| !matches!(o, Op::Eq)).count();
        assert_eq!(edits, 5);
        assert!(myers(&a, &b, 2).is_none());
    }

    #[test]
    fn marks() {
        assert!(is_mark_text("1."));
        assert!(is_mark_text("12"));
        assert!(is_mark_text("*"));
        assert!(is_mark_text("a"));
        assert!(!is_mark_text("Bar."));
        assert!(!is_mark_text("abc"));
    }
}
