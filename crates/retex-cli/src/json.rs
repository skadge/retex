//! `--message-format=json`: what a build reports, as JSON Lines on
//! stdout, one object per event, for editors and other tools. Nothing
//! else goes to stdout (except what a document's Lua code prints); the
//! human messages are not written.
//!
//! Records, each with a `type`:
//!
//! * `diagnostic`: `severity` (`error`, `warning`, `note`, `hint`),
//!   `message`, `origin` (who reports it: `LaTeX`, `Package hyperref`,
//!   `BibTeX`; `null` for TeX), `file`, `line`, `column` (from 1) and
//!   `end_column` of the marked span, `source` (the line), `notes`,
//!   `help`;
//! * `pass`: a pass is rerun: `pass` (from 2) and `reason` (the files
//!   that changed);
//! * `build-started` (`--watch`): `changed` (the files that changed);
//! * `package-download`: a TeX Live package (or, with `package` `null`,
//!   the year's package database) is downloaded: `package`, `year`,
//!   `bytes` (the archive's size), `file` (the file that needs it),
//!   `repository`;
//! * `progress`: how far the build is, at each pass, page and step
//!   between passes, and for the files read (at most every 100 ms):
//!   `pass`, `pages` (shipped in this pass), `expected` (the pages of the
//!   last pass, or `null`), `file` (the file read last, before the first
//!   page, or `null`), `note` (why the pass runs, or what runs between
//!   passes: `running biber`; or `null`);
//! * `finished`: the end of a build: `status` (`ok`, `errors`, `failed`),
//!   `output` (the file written, or `null`), `pages`, `bytes`, `seconds`,
//!   `passes`, `errors`, `warnings`, `log`, `texlive` (the TeX Live used:
//!   `year`, `tree`, the root of its files or `null`, and `reason`, why
//!   this year; `null` when not known), and `version`, the version of
//!   this schema (2, stable: fields are only added; the language server
//!   reads it);
//! * `pdfx` and `print_check` (a PDF/X): its rules and the findings of
//!   its print checks (see [`print_checks`]);
//! * `check` (a PDF/X, or a tagged PDF), before `finished`: one per
//!   check of the list that `--verbose` prints, in its order: `section`
//!   (`standard`, `print`, `accessibility`), `check` (its stable name:
//!   `fonts`, `low-resolution`, `image-alt-text`), `title`, `status`
//!   (`passed`, `note`, `warning`, `error`, `not-run`), `reason` (why it
//!   did not run, or `null`), `findings` (diagnostic objects);
//! * `symbols` (`--symbols`), before `finished`: the document's index
//!   for the language server, from the last pass (see `symbols.rs`);
//! * `profile` (`retex profile`): `total_us`, and lists of objects with
//!   microseconds (`us`): `phases` (`name`), `slow_pages` (`page`),
//!   `loading` and `packages` (`package`), `work` (`work`), `macros`
//!   (`name`, `own_us`, `incl_us`, `calls`);
//! * `explain` (`retex explain`): `name`, `kind` (`macro`, `primitive`,
//!   `undefined`, `other`), `meaning`, `parameters`, `defined` and
//!   `earlier` (places: `file`, `line`, `package`), `aliases`, `native`,
//!   `similar`, `inner` (the command a robust or document command stands
//!   for: `how` and its own `explain` object).

use std::io::Write;

use retex_engine::describe::{Description, Kind, Place};
use retex_engine::diag::{Diagnostic, Severity};

/// The version of the records' schema.
pub const VERSION: u32 = 2;

/// The records of a library build ([`crate::Retex`]), kept instead of
/// written while it runs.
static CAPTURE: std::sync::Mutex<Option<Vec<String>>> = std::sync::Mutex::new(None);

/// Keeps the records from now on, until [`end_capture`].
pub fn start_capture() {
    if let Ok(mut c) = CAPTURE.lock() {
        *c = Some(Vec::new());
    }
}

/// The records kept since [`start_capture`]; they are written again.
pub fn end_capture() -> Vec<String> {
    if let Ok(mut s) = SINK.lock() {
        *s = None;
    }
    CAPTURE
        .lock()
        .ok()
        .and_then(|mut c| c.take())
        .unwrap_or_default()
}

/// A function that sees each record of a library build as it is made
/// (the progress callback of [`crate::Retex::on_progress`]).
type Sink = Box<dyn FnMut(&str) + Send>;

static SINK: std::sync::Mutex<Option<Sink>> = std::sync::Mutex::new(None);

/// Passes each record kept from now on to `sink` too, until
/// [`end_capture`].
pub fn set_sink(sink: Sink) {
    if let Ok(mut s) = SINK.lock() {
        *s = Some(sink);
    }
}

/// Writes record `line` on stdout, or keeps it.
fn write_record(line: String) {
    let kept = if let Ok(mut c) = CAPTURE.lock()
        && let Some(v) = c.as_mut()
    {
        v.push(line.clone());
        true
    } else {
        false
    };
    if kept {
        if let Ok(mut s) = SINK.lock()
            && let Some(f) = s.as_mut()
        {
            f(&line);
        }
        return;
    }
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// The last pass's `symbols` record, until the end of the build.
static SYMBOLS: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Keeps the `symbols` record of a pass (the last one's is written).
pub fn set_symbols(record: String) {
    if let Ok(mut s) = SYMBOLS.lock() {
        *s = Some(record);
    }
}

/// Writes the `symbols` record kept, if any, on stdout.
/// The records of the PDF/X and its print checks: `pdfx` (the file, the
/// variant, the standard's rules and their problems), then one
/// `print_check` per finding.
pub fn print_checks(
    summary: &crate::preflight::Summary,
    findings: &[crate::preflight::PrintFinding],
) {
    let rules: Vec<String> = summary
        .rules
        .iter()
        .map(|(rule, problems)| {
            Object::fields()
                .str("rule", rule.title(summary.variant))
                .strs("problems", problems)
                .finish()
        })
        .collect();
    Object::new("pdfx")
        .str("file", &summary.file)
        .str("variant", summary.variant.name())
        .raw("rules", &format!("[{}]", rules.join(",")))
        .bool("checked", !summary.print_failed)
        .emit();
    for f in findings {
        let (x, y, w, h) = f.area;
        Object::new("print_check")
            .str("kind", crate::preflight::kind_id(f.kind))
            .str("title", &f.kind.title())
            .str(
                "severity",
                match f.severity {
                    retex_engine::diag::Severity::Error => "error",
                    retex_engine::diag::Severity::Warning => "warning",
                    _ => "note",
                },
            )
            .num("page", Some(f64::from(f.page)))
            .raw(
                "area",
                &format!("{{\"x\":{x:.2},\"y\":{y:.2},\"width\":{w:.2},\"height\":{h:.2}}}"),
            )
            .num("count", Some(f.count as f64))
            .num("value", Some(f.value))
            .num("limit", crate::preflight::limit(f.kind))
            .opt_str("detail", f.detail.as_deref())
            .opt_str("file", f.file.as_deref())
            .num("line", f.line.map(f64::from))
            .opt_str("image", f.image.as_deref())
            .emit();
    }
}

pub fn emit_symbols() {
    let Some(record) = SYMBOLS.lock().ok().and_then(|mut s| s.take()) else {
        return;
    };
    write_record(record);
}

/// `s` as a JSON string.
fn string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A JSON object, built field by field.
pub struct Object(String);

impl Object {
    /// An object of type `kind`.
    pub fn new(kind: &str) -> Object {
        Object(format!("{{\"type\":{}", string(kind)))
    }

    /// An object without a type (inside a record).
    pub fn fields() -> Object {
        Object("{".to_owned())
    }

    fn key(&mut self, key: &str) {
        if !self.0.ends_with('{') {
            self.0.push(',');
        }
        self.0.push_str(&string(key));
        self.0.push(':');
    }

    /// A string field.
    pub fn str(mut self, key: &str, value: &str) -> Object {
        self.key(key);
        self.0.push_str(&string(value));
        self
    }

    /// A string field, or `null`.
    pub fn opt_str(mut self, key: &str, value: Option<&str>) -> Object {
        self.key(key);
        match value {
            Some(v) => self.0.push_str(&string(v)),
            None => self.0.push_str("null"),
        }
        self
    }

    /// A number field, or `null`.
    pub fn num(mut self, key: &str, value: Option<f64>) -> Object {
        self.key(key);
        match value {
            Some(v) if v.fract() == 0.0 && v.abs() < 1e15 => {
                self.0.push_str(&format!("{}", v as i64));
            }
            Some(v) if v.is_finite() => self.0.push_str(&format!("{v:.3}")),
            _ => self.0.push_str("null"),
        }
        self
    }

    /// A boolean field.
    pub fn bool(mut self, key: &str, value: bool) -> Object {
        self.key(key);
        self.0.push_str(if value { "true" } else { "false" });
        self
    }

    /// An array of strings.
    pub fn strs(mut self, key: &str, values: &[String]) -> Object {
        self.key(key);
        let items: Vec<String> = values.iter().map(|v| string(v)).collect();
        self.0.push_str(&format!("[{}]", items.join(",")));
        self
    }

    /// A field holding JSON as given (an object, an array).
    pub fn raw(mut self, key: &str, json: &str) -> Object {
        self.key(key);
        self.0.push_str(json);
        self
    }

    /// The object's JSON text.
    pub fn finish(mut self) -> String {
        self.0.push('}');
        self.0
    }

    /// Writes the object as a line on stdout.
    pub fn emit(self) {
        write_record(self.finish());
    }
}

/// Whether `d` is one of TeX's bad boxes.
pub fn is_bad_box(d: &Diagnostic) -> bool {
    d.fact(retex_engine::diag::BAD_BOX).is_some()
}

/// The record of a diagnostic (`hint` for hints about the source), with
/// its marked span (`span`: the column and the length, from 1).
pub fn diagnostic(d: &Diagnostic, hint: bool, span: Option<(usize, usize)>) -> Object {
    let severity = match d.severity {
        _ if hint => "hint",
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Note => "note",
    };
    Object::new("diagnostic")
        .str("severity", severity)
        .str("message", &d.message)
        .opt_str(
            "category",
            is_bad_box(d).then_some(crate::embed::Category::Layout.id()),
        )
        .opt_str("origin", d.origin.as_deref())
        .opt_str(
            "file",
            d.file.as_deref().map(|f| f.strip_prefix("./").unwrap_or(f)),
        )
        .num("line", d.line.map(f64::from))
        .num("column", span.map(|s| s.0 as f64))
        .num("end_column", span.map(|s| (s.0 + s.1) as f64))
        .opt_str("source", d.source.as_deref().map(str::trim_end))
        .strs("notes", &d.notes)
        .strs("help", &d.help)
        .raw("fixes", &fixes(d))
}

/// The fixes of `d`: their columns from 1, the end excluded; a fix of
/// another line than the diagnostic's names its file, line and text.
fn fixes(d: &Diagnostic) -> String {
    let items: Vec<String> = d
        .fixes
        .iter()
        .map(|f| {
            let mut o = Object::fields()
                .num("column", Some((f.start + 1) as f64))
                .num("end_column", Some((f.end + 1) as f64))
                .str("replacement", &f.replacement)
                .opt_str("title", f.title.as_deref());
            if let Some(p) = &f.place {
                o = o
                    .str("file", p.file.strip_prefix("./").unwrap_or(&p.file))
                    .num("line", Some(f64::from(p.line)))
                    .str("source", p.source.trim_end());
            }
            o.finish()
        })
        .collect();
    format!("[{}]", items.join(","))
}

fn place(p: &Place) -> String {
    Object::fields()
        .str("file", &p.file)
        .num("line", Some(f64::from(p.line)))
        .opt_str("package", p.package.as_deref())
        .finish()
}

/// The record of a description of `retex explain`.
pub fn explain(d: &Description) -> Object {
    let (kind, flags) = match d.kind {
        Kind::Undefined => ("undefined", Vec::new()),
        Kind::Macro {
            protected,
            long,
            outer,
        } => {
            let mut f = Vec::new();
            for (on, name) in [(protected, "protected"), (long, "long"), (outer, "outer")] {
                if on {
                    f.push(name.to_owned());
                }
            }
            ("macro", f)
        }
        Kind::Primitive => ("primitive", Vec::new()),
        Kind::Other => ("other", Vec::new()),
    };
    let earlier: Vec<String> = d
        .earlier
        .iter()
        .map(|p| p.as_ref().map_or_else(|| "null".to_owned(), place))
        .collect();
    let mut o = Object::new("explain")
        .str("name", &d.name)
        .str("kind", kind)
        .strs("prefixes", &flags)
        .str("meaning", &d.meaning)
        .str("parameters", &d.parameters)
        .opt_str("primitive", d.primitive)
        .raw(
            "defined",
            &d.defined.as_ref().map_or_else(|| "null".to_owned(), place),
        )
        .bool("from_format", d.from_format)
        .raw("earlier", &format!("[{}]", earlier.join(",")))
        .num("definitions", Some((d.redefinitions + 1) as f64))
        .strs("aliases", &d.aliases)
        .opt_str("native", d.native)
        .strs("similar", &d.similar);
    o = match &d.inner {
        Some(i) => o.raw(
            "inner",
            &Object::fields()
                .str("how", &i.how)
                .raw("command", &explain(&i.description).finish())
                .finish(),
        ),
        None => o.raw("inner", "null"),
    };
    o
}

/// The record of `retex profile`'s tables.
pub fn profile(t: &crate::profile::Tables) -> Object {
    let list = |items: Vec<String>| format!("[{}]", items.join(","));
    let named = |key: &str, v: &[(String, u64)]| {
        list(
            v.iter()
                .map(|(n, us)| {
                    Object::fields()
                        .str(key, n)
                        .num("us", Some(*us as f64))
                        .finish()
                })
                .collect(),
        )
    };
    Object::new("profile")
        .num("total_us", Some(t.total as f64))
        .raw("phases", &named("name", &t.phases))
        .raw(
            "slow_pages",
            &list(
                t.slow_pages
                    .iter()
                    .map(|(p, us)| {
                        Object::fields()
                            .num("page", Some(*p as f64))
                            .num("us", Some(*us as f64))
                            .finish()
                    })
                    .collect(),
            ),
        )
        .raw("loading", &named("package", &t.loading))
        .raw("packages", &named("package", &t.packages))
        .raw(
            "work",
            &named(
                "work",
                &t.work
                    .iter()
                    .map(|(w, us)| (w.map_or("TeX", |w| w.label()).to_owned(), *us))
                    .collect::<Vec<_>>(),
            ),
        )
        .raw(
            "macros",
            &list(
                t.macros
                    .iter()
                    .map(|(n, own, incl, calls)| {
                        Object::fields()
                            .str("name", n)
                            .num("own_us", Some(*own as f64))
                            .num("incl_us", Some(*incl as f64))
                            .num("calls", Some(*calls as f64))
                            .finish()
                    })
                    .collect(),
            ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records() {
        let mut d = Diagnostic::new(Severity::Error, "undefined command \\textbff");
        d.file = Some("./f.tex".into());
        d.line = Some(5);
        d.help = vec!["did you mean \"\\textbf\"?".into()];
        d.fixes = vec![retex_engine::diag::Fix::new(5, 13, "\\textbf").titled("Use \\textbf")];
        assert_eq!(
            diagnostic(&d, false, Some((6, 8))).finish(),
            "{\"type\":\"diagnostic\",\"severity\":\"error\",\
             \"message\":\"undefined command \\\\textbff\",\"category\":null,\"origin\":null,\"file\":\"f.tex\",\
             \"line\":5,\"column\":6,\"end_column\":14,\"source\":null,\"notes\":[],\
             \"help\":[\"did you mean \\\"\\\\textbf\\\"?\"],\
             \"fixes\":[{\"column\":6,\"end_column\":14,\"replacement\":\"\\\\textbf\",\
             \"title\":\"Use \\\\textbf\"}]}"
        );
        assert_eq!(
            Object::new("finished")
                .num("seconds", Some(0.25))
                .num("pages", Some(3.0))
                .finish(),
            "{\"type\":\"finished\",\"seconds\":0.250,\"pages\":3}"
        );
        // A fix of another line.
        d.fixes = vec![
            retex_engine::diag::Fix::new(23, 23, "\n\\usepackage{xcolor}")
                .titled("Add \\usepackage{xcolor}")
                .at("./main.tex", 1, "\\documentclass{article}"),
        ];
        assert_eq!(
            fixes(&d),
            "[{\"column\":24,\"end_column\":24,\"replacement\":\"\\n\\\\usepackage{xcolor}\",\
             \"title\":\"Add \\\\usepackage{xcolor}\",\"file\":\"main.tex\",\"line\":1,\
             \"source\":\"\\\\documentclass{article}\"}]"
        );
        assert_eq!(string("a\u{1}\tb"), "\"a\\u0001\\tb\"");
    }
}
