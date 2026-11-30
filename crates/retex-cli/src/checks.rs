//! Every check of a PDF/X or of an accessible PDF with its result: the
//! list at the end of a build or of `retex check`, the `check` records of
//! `--message-format=json` and the library's [`crate::Check`] come from
//! the same [`Check`]s.
//!
//! A diagnostic belongs to a check by its fact `check` (the check's id),
//! set where the diagnostic is made; findings are never matched by their
//! message.

use retex_engine::diag::{Diagnostic, Severity};

/// The part of the list a check belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// The rules of the PDF/X standard.
    Standard,
    /// What printers' preflight flags (GWG 2022).
    Print,
    /// What screen readers need (PDF/UA).
    Accessibility,
}

impl Section {
    /// The section's name in records.
    pub fn id(self) -> &'static str {
        match self {
            Section::Standard => "standard",
            Section::Print => "print",
            Section::Accessibility => "accessibility",
        }
    }
}

/// The result of a check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Passed,
    Note,
    Warning,
    Error,
    /// The check could not run (the file could not be read, or a check
    /// it depends on failed).
    NotRun,
}

impl Status {
    /// The status's name in records.
    pub fn id(self) -> &'static str {
        match self {
            Status::Passed => "passed",
            Status::Note => "note",
            Status::Warning => "warning",
            Status::Error => "error",
            Status::NotRun => "not-run",
        }
    }

    /// The status of a check whose most serious finding is `worst`.
    pub fn of(worst: Option<Severity>) -> Status {
        match worst {
            None => Status::Passed,
            Some(Severity::Error) => Status::Error,
            Some(Severity::Warning) => Status::Warning,
            Some(Severity::Note) => Status::Note,
        }
    }
}

/// A check and its result.
#[derive(Clone, Debug)]
pub struct Check {
    pub section: Section,
    /// The stable name (`low-resolution`, `language`).
    pub id: &'static str,
    /// The check in words, as the list shows it.
    pub title: String,
    pub status: Status,
    /// Why the check did not run.
    pub reason: Option<String>,
    /// For the list: what it found, in a few words (pages, problems).
    pub detail: String,
    /// The diagnostics of what it found.
    pub findings: Vec<Diagnostic>,
}

/// The fact that names a diagnostic's check.
const FACT: &str = "check";

/// Marks `d` as a finding of check `id`.
pub fn mark(d: &mut Diagnostic, id: &str) {
    d.facts.retain(|(k, _)| k != FACT);
    d.facts.push((FACT.to_owned(), id.to_owned()));
}

/// The check `d` is a finding of.
pub fn of(d: &Diagnostic) -> Option<&str> {
    d.fact(FACT)
}

/// The check `id` with the findings among `all` marked as its, and the
/// status they give it; `not_run` instead when it could not run.
pub fn collect(
    section: Section,
    id: &'static str,
    title: &str,
    all: &[Diagnostic],
    not_run: Option<&str>,
) -> Check {
    if let Some(reason) = not_run {
        return Check {
            section,
            id,
            title: title.to_owned(),
            status: Status::NotRun,
            reason: Some(reason.to_owned()),
            detail: String::new(),
            findings: Vec::new(),
        };
    }
    let findings: Vec<Diagnostic> = all.iter().filter(|d| of(d) == Some(id)).cloned().collect();
    let worst = findings.iter().map(|d| d.severity).min_by_key(|s| match s {
        Severity::Error => 0,
        Severity::Warning => 1,
        Severity::Note => 2,
    });
    let detail = places(&findings);
    Check {
        section,
        id,
        title: title.to_owned(),
        status: Status::of(worst),
        reason: None,
        detail,
        findings,
    }
}

/// The `check` record of `c`: `section`, `check` (its id), `title`, `status`
/// (`passed`, `note`, `warning`, `error`, `not-run`), `reason` (why it did
/// not run, or `null`), `findings` (diagnostic objects).
pub fn emit(c: &Check) {
    let findings: Vec<String> = c
        .findings
        .iter()
        .map(|d| crate::json::diagnostic(d, false, None).finish())
        .collect();
    crate::json::Object::new("check")
        .str("section", c.section.id())
        .str("check", c.id)
        .str("title", &c.title)
        .str("status", c.status.id())
        .opt_str("reason", c.reason.as_deref())
        .raw("findings", &format!("[{}]", findings.join(",")))
        .emit();
}

/// Writes the list of `checks`, headed `heading of file`: with `all`,
/// every check; otherwise the warnings, errors and checks that did not
/// run, and nothing when there are none. `standard` names the standard
/// of the section of its rules. `fancy`: marks in Unicode; `color`: in
/// colour.
#[allow(clippy::too_many_arguments)]
pub fn write(
    out: &mut impl std::io::Write,
    heading: &str,
    file: &str,
    standard: &str,
    checks: &[Check],
    all: bool,
    fancy: bool,
    color: bool,
) {
    let paint = |code: &str, s: &str| {
        if color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_owned()
        }
    };
    let count = |want: Status| checks.iter().filter(|c| c.status == want).count();
    let (errors, warnings, notes, passed, not_run) = (
        count(Status::Error),
        count(Status::Warning),
        count(Status::Note),
        count(Status::Passed),
        count(Status::NotRun),
    );
    if !all && errors + warnings + not_run == 0 {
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
    if not_run > 0 {
        totals.push(paint("1;31", &format!("{not_run} not run")));
    }
    let _ = writeln!(
        out,
        "{} of {}: {}, {}",
        paint("1", heading),
        file,
        plural(checks.len(), "check"),
        totals.join(", ")
    );
    let mut section = None;
    let mut k = 0;
    while k < checks.len() {
        let c = &checks[k];
        // Checks of a section that did not run for the same reason: one
        // line.
        let mut n = 1;
        if c.status == Status::NotRun {
            while checks.get(k + n).is_some_and(|d| {
                d.section == c.section && d.status == Status::NotRun && d.reason == c.reason
            }) {
                n += 1;
            }
        }
        k += n;
        let shown = match c.status {
            Status::Passed | Status::Note => all,
            _ => true,
        };
        if !shown {
            continue;
        }
        if section != Some(c.section) {
            section = Some(c.section);
            let heading = match c.section {
                Section::Standard => format!("the standard ({standard})"),
                Section::Print => "print".to_owned(),
                Section::Accessibility => "accessibility".to_owned(),
            };
            let _ = writeln!(out, " {}", paint("1", &heading));
        }
        let mark = match (c.status, fancy) {
            (Status::Passed, true) => paint("32", "✓"),
            (Status::Note, true) => paint("36", "ℹ"),
            (Status::Warning, true) => paint("33", "⚠"),
            (Status::Error, true) => paint("31", "✗"),
            (Status::NotRun, true) => paint("31", "–"),
            (Status::Passed, false) => paint("32", "ok  "),
            (Status::Note, false) => paint("36", "note"),
            (Status::Warning, false) => paint("33", "warn"),
            (Status::Error, false) => paint("31", "fail"),
            (Status::NotRun, false) => paint("31", "skip"),
        };
        let reason = c.reason.as_deref().unwrap_or("");
        if c.status == Status::NotRun {
            if n > 1 {
                let _ = writeln!(out, "  {mark} {n} checks not run: {reason}");
            } else {
                let _ = writeln!(
                    out,
                    "  {mark} {}: {}",
                    c.title,
                    paint("2", &format!("not run, {reason}"))
                );
            }
            continue;
        }
        let title = if c.status == Status::Passed {
            paint("2", &c.title)
        } else {
            c.title.clone()
        };
        if c.detail.is_empty() {
            let _ = writeln!(out, "  {mark} {title}");
        } else {
            let _ = writeln!(out, "  {mark} {title}: {}", paint("2", &c.detail));
        }
    }
}

/// The source places of `findings`, for the list (`d.tex:4, 9`); the
/// first few, then their number.
fn places(findings: &[Diagnostic]) -> String {
    let mut by_file: Vec<(&str, Vec<u32>)> = Vec::new();
    for d in findings {
        let (Some(f), Some(l)) = (d.file.as_deref(), d.line) else {
            continue;
        };
        let f = f.strip_prefix("./").unwrap_or(f);
        match by_file.iter_mut().find(|(g, _)| *g == f) {
            Some((_, lines)) if !lines.contains(&l) => lines.push(l),
            Some(_) => {}
            None => by_file.push((f, vec![l])),
        }
    }
    let total: usize = by_file.iter().map(|(_, l)| l.len()).sum();
    let mut shown = 0;
    let mut parts = Vec::new();
    for (f, lines) in &by_file {
        let take: Vec<String> = lines
            .iter()
            .take(4usize.saturating_sub(shown))
            .map(u32::to_string)
            .collect();
        if take.is_empty() {
            break;
        }
        shown += take.len();
        parts.push(format!("{f}:{}", take.join(", ")));
    }
    let mut out = parts.join("; ");
    if total > shown {
        out.push_str(&format!(" and {} more", total - shown));
    }
    out
}

/// `n thing`/`n things`.
fn plural(n: usize, s: &str) -> String {
    format!("{n} {s}{}", if n == 1 { "" } else { "s" })
}
