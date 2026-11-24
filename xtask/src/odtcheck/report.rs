//! The HTML report of `odt-check`: one section a document, worst first,
//! with the verdicts of the checks and the pages side by side.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{DocResult, Expect};
use crate::util::Result;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The status shown for a document.
fn status(r: &DocResult) -> (&'static str, &'static str) {
    match (&r.expect, r.passed()) {
        (Expect::Pass | Expect::Rank, true) => ("pass", "pass"),
        (Expect::Pass, false) => ("FAIL", "fail"),
        (Expect::Rank, false) => ("fail", "fail"),
        (Expect::Fail(_), false) => ("expected failure", "xfail"),
        (Expect::Fail(_), true) => ("newly passing", "xpass"),
    }
}

/// Worst first: unexpected failures, failures (expected ones too), by
/// the number of failed checks, then by score.
fn rank(r: &DocResult) -> (u8, isize, i64) {
    let class = match (&r.expect, r.passed()) {
        (Expect::Pass, false) => 0,
        (_, false) => 1,
        (Expect::Fail(_), true) => 2,
        _ => 3,
    };
    (
        class,
        -(r.failed_checks().len() as isize),
        (r.score * 1000.0) as i64,
    )
}

const STYLE: &str = "
body { font: 14px/1.4 system-ui, sans-serif; margin: 16px; background: #fafafa; color: #222; }
h1 { font-size: 20px; }
table.sum { border-collapse: collapse; margin-bottom: 24px; }
table.sum td, table.sum th { padding: 2px 8px; border-bottom: 1px solid #ddd; text-align: left; }
section { background: #fff; border: 1px solid #ddd; padding: 12px; margin: 16px 0; }
.badge { padding: 1px 6px; border-radius: 3px; font-weight: 600; }
.pass { background: #d8f0d8; } .fail { background: #f6c8c8; }
.xfail { background: #f3e3b5; } .xpass { background: #c8dcf6; }
table.checks td { padding: 1px 8px; vertical-align: top; }
td.detail { white-space: pre-wrap; font-family: ui-monospace, monospace; font-size: 12px; }
.pages { display: flex; flex-wrap: wrap; gap: 12px; margin-top: 8px; }
.pair { display: flex; gap: 2px; border: 1px solid #ccc; padding: 2px; }
.pair img { width: 230px; border: 1px solid #eee; background: #fff; }
.pair figcaption { font-size: 11px; color: #666; }
";

pub fn write(
    dir: &Path,
    results: &[DocResult],
    format: &str,
    elapsed: Duration,
) -> Result<PathBuf> {
    let mut order: Vec<&DocResult> = results.iter().collect();
    order.sort_by_key(|r| rank(r));
    let mut h = String::new();
    let failing = results.iter().filter(|r| !r.passed()).count();
    let _ = write!(
        h,
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>odt-check report</title>\
         <style>{STYLE}</style></head><body><h1>odt-check: retex's PDF against LibreOffice's PDF of the {}</h1>\
         <p>{} documents, {} failing, {:.0} s. Checks and tolerances: xtask/src/odtcheck/tolerance.rs. \
         The score is the similarity of the blurred page images (100% for identical layouts).</p>\
         <table class=\"sum\"><tr><th>document</th><th>status</th><th>failed checks</th><th>score</th><th>pages</th><th>time</th></tr>",
        format.to_uppercase(),
        results.len(),
        failing,
        elapsed.as_secs_f64()
    );
    for (k, r) in order.iter().enumerate() {
        let (label, class) = status(r);
        let _ = write!(
            h,
            "<tr><td><a href=\"#d{k}\">{}</a></td><td><span class=\"badge {class}\">{label}</span></td>\
             <td>{}</td><td>{:.0}%</td><td>{} / {}</td><td>{:.0} s</td></tr>",
            esc(&r.name),
            r.failed_checks().join(", "),
            100.0 * r.score,
            r.pages.0,
            r.pages.1,
            r.elapsed.as_secs_f64()
        );
    }
    h.push_str("</table>");
    for (k, r) in order.iter().enumerate() {
        let (label, class) = status(r);
        let _ = write!(
            h,
            "<section id=\"d{k}\"><h2>{} <span class=\"badge {class}\">{label}</span></h2>",
            esc(&r.name)
        );
        if let Expect::Fail(reason) = &r.expect {
            let _ = write!(h, "<p>Expected to fail: {}</p>", esc(reason));
        }
        let _ = write!(
            h,
            "<p>score {:.0}%, {} pages in retex's PDF, {} in LibreOffice's. \
             <a href=\"{d}/retex.pdf\">retex.pdf</a> \
             <a href=\"{d}/libreoffice.pdf\">libreoffice.pdf</a> \
             <a href=\"{d}/document.{format}\">document.{format}</a></p><table class=\"checks\">",
            100.0 * r.score,
            r.pages.0,
            r.pages.1,
            d = esc(&r.dir)
        );
        for c in &r.checks {
            let (v, cl) = if c.skipped {
                ("skipped", "")
            } else if c.warn {
                ("warning", "xfail")
            } else if c.ok {
                ("ok", "pass")
            } else {
                ("FAIL", "fail")
            };
            let _ = write!(
                h,
                "<tr><td>{}</td><td><span class=\"badge {cl}\">{v}</span></td><td class=\"detail\">{}</td></tr>",
                c.name,
                esc(&c.detail)
            );
        }
        h.push_str("</table><div class=\"pages\">");
        let n = r.thumbs.0.len().max(r.thumbs.1.len()).min(12);
        for i in 0..n {
            h.push_str("<figure class=\"pair\">");
            for (side, list) in [("retex", &r.thumbs.0), ("LibreOffice", &r.thumbs.1)] {
                match list.get(i) {
                    Some(f) => {
                        let _ = write!(
                            h,
                            "<div><img src=\"{}/{}\" alt=\"{side} page {}\"><figcaption>{side} {}</figcaption></div>",
                            esc(&r.dir),
                            esc(f),
                            i + 1,
                            i + 1
                        );
                    }
                    None => {
                        let _ = write!(
                            h,
                            "<div><figcaption>{side}: no page {}</figcaption></div>",
                            i + 1
                        );
                    }
                }
            }
            h.push_str("</figure>");
        }
        h.push_str("</div></section>");
    }
    h.push_str("</body></html>\n");
    let index = dir.join("index.html");
    fs::write(&index, h).map_err(|e| format!("{}: {e}", index.display()))?;
    Ok(index)
}
