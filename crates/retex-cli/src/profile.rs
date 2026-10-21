//! `retex profile`: the report of the engine's profiler
//! ([`retex_engine::profile`]), on standard output, and the samples as
//! collapsed stacks for flame graph tools (`--stacks=FILE`).

use std::collections::HashMap;
use std::fmt::Write as _;
use std::time::Duration;

use retex_engine::profile::{Summary, SummaryFrame, Work};

/// Rows shown in each table.
const ROWS: usize = 12;

/// The owner of time spent with nothing on the input stack.
const NO_INPUT: &str = "no input (format, end of the PDF)";

/// What the report needs besides the summary.
pub struct Context<'a> {
    /// The document, as named on the command line.
    pub document: &'a str,
    /// The owner of the format's macros ("LaTeX kernel").
    pub kernel: &'a str,
}

/// A time in microseconds, readably.
fn time(us: u64) -> String {
    if us >= 100_000 {
        format!("{:.2} s", us as f64 / 1e6)
    } else {
        format!("{:.1} ms", us as f64 / 1e3)
    }
}

/// `part` as a percentage of `whole`.
fn percent(part: u64, whole: u64) -> String {
    format!("{:.0}%", part as f64 * 100.0 / whole.max(1) as f64)
}

fn us(d: Duration) -> u64 {
    d.as_micros() as u64
}

/// The package a frame's time goes to, or `None` for engine work.
fn owner(f: &SummaryFrame, kernel: &str) -> Option<String> {
    match f {
        SummaryFrame::File { package, .. } => Some(
            package
                .clone()
                .unwrap_or_else(|| "your document".to_owned()),
        ),
        SummaryFrame::Macro {
            name,
            defined,
            package,
        } => Some(match (defined, package) {
            (Some(_), Some(p)) => p.clone(),
            (Some(_), None) => "your document".to_owned(),
            // The format's macros.
            (None, _) if name.contains(':') || name.starts_with("__") => "expl3".to_owned(),
            (None, _) => kernel.to_owned(),
        }),
        SummaryFrame::Work(_) => None,
    }
}

/// The tables of the report, computed from a summary.
#[derive(Debug, Default, PartialEq)]
pub struct Tables {
    /// The time of the samples.
    pub total: u64,
    /// (phase, time).
    pub phases: Vec<(String, u64)>,
    /// (page number, time), slowest first.
    pub slow_pages: Vec<(usize, u64)>,
    /// (package, time while its files were read), most first.
    pub loading: Vec<(String, u64)>,
    /// (package, time of its own), most first.
    pub packages: Vec<(String, u64)>,
    /// (work, time of its own), most first; `None` is TeX itself.
    pub work: Vec<(Option<Work>, u64)>,
    /// (macro name, own time, inclusive time, calls), most own time first.
    pub macros: Vec<(String, u64, u64, u64)>,
}

/// Sorts `(key, time)` pairs by time, most first, then by key.
fn sorted<K: Ord>(m: HashMap<K, u64>) -> Vec<(K, u64)> {
    let mut v: Vec<_> = m.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}

/// Computes the report's tables.
pub fn tables(s: &Summary, kernel: &str) -> Tables {
    let mut t = Tables {
        total: s.stacks.iter().map(|(_, n)| n).sum(),
        ..Tables::default()
    };
    // Phases, from the marks.
    let total = us(s.total);
    let first = s.first_file.map_or(total, us).min(total);
    let mut phases = vec![("start (format, Lua)".to_owned(), first)];
    let last_page = s.pages.last().map(|&d| us(d));
    let body_start = match s.document {
        Some(d) => {
            let d = us(d).max(first);
            phases.push(("preamble".to_owned(), d - first));
            d
        }
        None => first,
    };
    let body_end = last_page.unwrap_or(total).clamp(body_start, total);
    let pages = s.pages.len();
    phases.push((
        format!(
            "{} ({pages} page{})",
            if s.document.is_some() {
                "document"
            } else {
                "input"
            },
            if pages == 1 { "" } else { "s" }
        ),
        body_end - body_start,
    ));
    phases.push(("end (finishing the PDF)".to_owned(), total - body_end));
    t.phases = phases;
    let mut prev = body_start;
    let mut page_times: Vec<(usize, u64)> = Vec::new();
    for (i, &d) in s.pages.iter().enumerate() {
        let d = us(d);
        page_times.push((i + 1, d.saturating_sub(prev)));
        prev = d;
    }
    page_times.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    page_times.truncate(3);
    if pages > 1 {
        t.slow_pages = page_times;
    }
    // Per stack.
    let mut loading: HashMap<String, u64> = HashMap::new();
    let mut packages: HashMap<String, u64> = HashMap::new();
    let mut work: HashMap<Option<Work>, u64> = HashMap::new();
    let mut own: HashMap<&str, u64> = HashMap::new();
    let mut incl: HashMap<&str, u64> = HashMap::new();
    for (stack, n) in &s.stacks {
        let frames: Vec<&SummaryFrame> = stack.iter().map(|&i| &s.frames[i as usize]).collect();
        // The outermost file of a package.
        if let Some(p) = frames.iter().find_map(|f| match f {
            SummaryFrame::File {
                package: Some(p), ..
            } => Some(p),
            _ => None,
        }) {
            *loading.entry(p.clone()).or_default() += n;
        }
        let who = frames
            .iter()
            .rev()
            .find_map(|f| owner(f, kernel))
            .unwrap_or_else(|| NO_INPUT.to_owned());
        *packages.entry(who).or_default() += n;
        let w = match frames.last() {
            Some(SummaryFrame::Work(w)) => Some(*w),
            _ => None,
        };
        *work.entry(w).or_default() += n;
        // The macro whose time it is: the innermost, unless a file is
        // read above it.
        if let Some(SummaryFrame::Macro { name, .. }) = frames
            .iter()
            .rev()
            .find(|f| !matches!(f, SummaryFrame::Work(_)))
        {
            *own.entry(name).or_default() += n;
        }
        let mut seen: Vec<&str> = Vec::new();
        for f in &frames {
            if let SummaryFrame::Macro { name, .. } = f
                && !seen.contains(&name.as_str())
            {
                seen.push(name);
                *incl.entry(name).or_default() += n;
            }
        }
    }
    t.loading = sorted(loading);
    t.packages = sorted(packages);
    t.work = sorted(work);
    t.macros = sorted(own)
        .into_iter()
        .map(|(name, n)| {
            (
                name.to_owned(),
                n,
                incl.get(name).copied().unwrap_or(n),
                s.calls.get(name).copied().unwrap_or(0),
            )
        })
        .collect();
    t
}

/// The report, as text.
pub fn report(s: &Summary, cx: &Context, color: bool) -> String {
    let t = tables(s, cx.kernel);
    let bold = |x: &str| {
        if color {
            format!("\x1b[1m{x}\x1b[0m")
        } else {
            x.to_owned()
        }
    };
    let total = us(s.total);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "\n{} {}: one pass in {} (sampled every {} ms)",
        bold("profile of"),
        cx.document,
        time(total),
        retex_engine::profile::INTERVAL.as_millis()
    );
    let _ = writeln!(out, "\n{}", bold("Phases"));
    for (name, n) in &t.phases {
        let _ = writeln!(out, "  {:>9} {:>4}  {name}", time(*n), percent(*n, total));
    }
    if !t.slow_pages.is_empty() {
        let pages: Vec<String> = t
            .slow_pages
            .iter()
            .map(|(p, n)| format!("{p} ({})", time(*n)))
            .collect();
        let _ = writeln!(out, "  slowest pages: {}", pages.join(", "));
    }
    let rows = |out: &mut String, title: &str, v: &[(String, u64)]| {
        if v.is_empty() {
            return;
        }
        let _ = writeln!(out, "\n{}", bold(title));
        for (name, n) in v.iter().take(ROWS) {
            let _ = writeln!(out, "  {:>9} {:>4}  {name}", time(*n), percent(*n, t.total));
        }
        if v.len() > ROWS {
            let rest: u64 = v[ROWS..].iter().map(|(_, n)| n).sum();
            let _ = writeln!(
                out,
                "  {:>9} {:>4}  {} more",
                time(rest),
                percent(rest, t.total),
                v.len() - ROWS
            );
        }
    };
    rows(
        &mut out,
        "Reading package files (with the packages they load)",
        &t.loading,
    );
    rows(
        &mut out,
        "Time by package (where the running code was defined)",
        &t.packages,
    );
    let work: Vec<(String, u64)> = t
        .work
        .iter()
        .map(|(w, n)| {
            let name = w.map_or("TeX (macros and typesetting)", Work::label);
            (name.to_owned(), *n)
        })
        .collect();
    rows(&mut out, "Engine work", &work);
    if !t.macros.is_empty() {
        let _ = writeln!(
            out,
            "\n{}\n  {:>9} {:>9} {:>9}",
            bold("Macros (own time, with the macros they call, calls)"),
            "own",
            "with",
            "calls"
        );
        for (name, own, incl, calls) in t.macros.iter().take(ROWS) {
            let _ = writeln!(
                out,
                "  {:>9} {:>9} {:>9}  \\{name}",
                time(*own),
                time(*incl),
                calls
            );
        }
    }
    out
}

/// The samples as collapsed stacks: one line per stack, the frames from
/// the outermost separated by `;`, then the microseconds.
pub fn collapsed_stacks(s: &Summary) -> String {
    let label = |f: &SummaryFrame| match f {
        SummaryFrame::File { name, .. } => std::path::Path::new(name)
            .file_name()
            .map_or_else(|| name.clone(), |n| n.to_string_lossy().into_owned()),
        SummaryFrame::Macro { name, .. } => format!("\\{name}"),
        SummaryFrame::Work(w) => format!("[{}]", w.label()),
    };
    let mut out = String::new();
    for (stack, n) in &s.stacks {
        let frames: Vec<String> = if stack.is_empty() {
            vec!["(no input)".to_owned()]
        } else {
            stack
                .iter()
                // The separators may not appear in a frame.
                .map(|&i| label(&s.frames[i as usize]).replace([';', ' '], "_"))
                .collect()
        };
        let _ = writeln!(out, "{} {n}", frames.join(";"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary() -> Summary {
        let file = |name: &str, package: Option<&str>| SummaryFrame::File {
            name: name.to_owned(),
            package: package.map(str::to_owned),
        };
        let mac = |name: &str, defined: Option<&str>, package: Option<&str>| SummaryFrame::Macro {
            name: name.to_owned(),
            defined: defined.map(|d| (d.to_owned(), 1)),
            package: package.map(str::to_owned),
        };
        let ms = Duration::from_millis;
        Summary {
            total: ms(100),
            first_file: Some(ms(10)),
            document: Some(ms(50)),
            pages: vec![ms(60), ms(90)],
            frames: vec![
                file("doc.tex", None),                                       // 0
                file("tikz.sty", Some("tikz")),                              // 1
                file("pgfcore.code.tex", Some("tikz")),                      // 2
                mac("usepackage", None, None),                               // 3
                mac("pgfmathparse", Some("pgfmath.code.tex"), Some("tikz")), // 4
                mac("mycmd", Some("doc.tex"), None),                         // 5
                SummaryFrame::Work(Work::Lua),                               // 6
                mac("tl_set:Nn", None, None),                                // 7
            ],
            stacks: vec![
                (vec![], 10_000),
                (vec![0, 3, 1, 2], 30_000),
                (vec![0, 3, 1, 4], 10_000),
                (vec![0, 5, 4], 20_000),
                (vec![0, 5, 6], 20_000),
                (vec![0, 7], 10_000),
            ],
            calls: [("pgfmathparse".to_owned(), 7), ("mycmd".to_owned(), 2)]
                .into_iter()
                .collect(),
        }
    }

    #[test]
    fn tables_of_a_profile() {
        let t = tables(&summary(), "LaTeX kernel");
        assert_eq!(t.total, 100_000);
        assert_eq!(
            t.phases,
            vec![
                ("start (format, Lua)".to_owned(), 10_000),
                ("preamble".to_owned(), 40_000),
                ("document (2 pages)".to_owned(), 40_000),
                ("end (finishing the PDF)".to_owned(), 10_000),
            ]
        );
        assert_eq!(t.slow_pages, vec![(2, 30_000), (1, 10_000)]);
        assert_eq!(t.loading, vec![("tikz".to_owned(), 40_000)]);
        assert_eq!(
            t.packages,
            vec![
                ("tikz".to_owned(), 60_000),
                ("your document".to_owned(), 20_000),
                ("expl3".to_owned(), 10_000),
                (NO_INPUT.to_owned(), 10_000),
            ]
        );
        assert_eq!(t.work, vec![(None, 80_000), (Some(Work::Lua), 20_000)]);
        assert_eq!(
            t.macros,
            vec![
                ("pgfmathparse".to_owned(), 30_000, 30_000, 7),
                ("mycmd".to_owned(), 20_000, 40_000, 2),
                ("tl_set:Nn".to_owned(), 10_000, 10_000, 0),
            ]
        );
    }

    #[test]
    fn report_and_stacks() {
        let s = summary();
        let r = report(
            &s,
            &Context {
                document: "doc.tex",
                kernel: "LaTeX kernel",
            },
            false,
        );
        assert!(r.contains("profile of doc.tex: one pass in 0.10 s"), "{r}");
        assert!(r.contains("slowest pages: 2 (30.0 ms), 1 (10.0 ms)"), "{r}");
        assert!(r.contains("   60.0 ms  60%  tikz\n"), "{r}");
        assert!(r.contains("\\pgfmathparse"), "{r}");
        let c = collapsed_stacks(&s);
        assert!(c.starts_with("(no input) 10000\n"), "{c}");
        assert!(c.contains("doc.tex;\\mycmd;[Lua] 20000\n"), "{c}");
        assert!(c.contains("doc.tex;\\usepackage;tikz.sty;pgfcore.code.tex 30000\n"));
    }
}
