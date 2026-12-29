//! The pass driver: runs passes until the auxiliary files settle, with the
//! tools in between.

use crate::cmdline::Args;
use crate::convert::svg_output;
use crate::formats::{fetch_file, fetch_tex_file};
use crate::jobfiles::{
    IDENTITY_FILE, aux_dir, first_line, odf_prelude, prelude_first_line, remembers_identity,
};
use crate::pass::{
    Buffer, CANCELLED, PDFTEX_PROBE, PDFTEX_PROBE_FAILED, PDFTEX_PROBE_SEEN, PassResult, run_pass,
    write_recorder,
};
use crate::setup::{interaction, job_search_path, latexmkrc_dir, max_expansions, start_int_params};
use crate::tools::{bib_commands, bib_kpathsea, run_bibtex, run_makeindex};
use crate::{
    a11y, bib, cmdline, explain, identity, json, pdfx, preflight, progress, report, serve,
    snapshot, texlive, uptodate, watch,
};
use retex_engine::init::Options;

/// The maximum number of passes the driver runs by default.
const DEFAULT_MAX_PASSES: u32 = 5;

/// The pass driver: runs passes until the auxiliary files settle.
#[derive(Clone)]
pub(crate) struct Driver {
    pub(crate) args: Args,
    pub(crate) opts: Options,
    /// The default output mode (not `--compat`).
    pub(crate) friendly: bool,
    pub(crate) started: std::time::Instant,
    pub(crate) max_passes: u32,
    /// The number of the current pass, from 1.
    pub(crate) pass: u32,
    /// What earlier passes wrote, for oscillation detection.
    pub(crate) seen: Vec<Vec<(std::path::PathBuf, u64)>>,
    /// `--watch`.
    pub(crate) watch: bool,
    /// The files the last pass of the last build depended on.
    pub(crate) inputs: Vec<std::path::PathBuf>,
    /// What the profiler found (`retex profile`).
    pub(crate) profile: Option<retex_engine::profile::Summary>,
    /// `--watch`: the file whose change started this build.
    pub(crate) changed: Option<std::path::PathBuf>,
    /// `--watch`: whether the program restarted for this build.
    pub(crate) restarted: bool,
    /// `--watch`: the page after which this build resumed (0: at
    /// `\begin{document}`), if it did.
    pub(crate) resumed: Option<u32>,
    /// `--watch`: the errors of the last build.
    pub(crate) previous_errors: Option<usize>,
    /// `--open`: whether the viewer was started.
    pub(crate) opened: bool,
    /// Whether the checks of the written PDF found errors that fail the
    /// build: those of `--accessible`, and a PDF/X that could not be made.
    pub(crate) output_errors: bool,
    /// Whether a build that ends well is recorded (`uptodate.rs`).
    pub(crate) recorded: bool,
    /// The tools' messages as the last build showed them, if the record
    /// can show them again (not a PDF/X, whose checks are made with it).
    pub(crate) shown_tools: Option<Vec<retex_engine::diag::Diagnostic>>,
    /// The packages of hyphenation patterns downloaded for the languages
    /// of this run, or tried ([`Driver::missing_languages`]).
    pub(crate) languages_tried: Vec<String>,
    /// The font packages downloaded for fonts asked for by name in this
    /// build ([`Driver::missing_fonts`]), or tried.
    pub(crate) fonts_tried: Vec<String>,
}

impl Driver {
    /// Whether the build was cancelled: by the library's token, or by
    /// the process's interrupt flag (a worker's signal).
    pub(crate) fn cancel_requested(&self) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        retex_engine::INTERRUPT.load(Relaxed)
            || self.args.cancel.as_ref().is_some_and(|c| c.load(Relaxed))
    }

    /// A driver for the job of `args`, in the default output mode if
    /// `friendly`, a single pass if `classic` and not asked otherwise.
    pub(crate) fn new(args: Args, friendly: bool, classic: bool, profiling: bool) -> Driver {
        // The build's own search paths, for the lookups of this job only
        // (an embedding program runs one build at a time).
        for var in crate::latexmkrc::SEARCH_PATHS {
            retex_kpath::set_job_var(var, job_search_path(&args, var));
        }
        let mut preludes: Vec<String> = odf_prelude(&args).into_iter().collect();
        preludes.extend(a11y::prelude(&args).map(str::to_owned));
        preludes.extend(args.preludes.iter().cloned());
        let wrapped = prelude_first_line(&args, &preludes);
        let opts = Options {
            ini: args.ini,
            pdftex: args.pdftex,
            eight_bit: args.eight_bit,
            interaction: interaction(&args, friendly),
            job_name: wrapped
                .as_ref()
                .map_or_else(|| args.job_name.clone(), |o| o.1.clone()),
            output_dir: match &args.output_dir {
                Some(d) => Some(d.into()),
                // External programs (-shell-escape) expect LuaTeX's file
                // layout: auxiliary files stay next to the document.
                None if friendly && !args.no_aux_dir && args.shell_escape != Some(1) => {
                    aux_dir(&args)
                }
                None => None,
            },
            first_line: wrapped.map_or_else(|| first_line(&args.rest), |o| o.0),
            file_line_error: args.file_line_error,
            // One date for all passes.
            epoch: Some(
                retex_engine::clock::source_date_epoch().unwrap_or_else(retex_engine::clock::now),
            ),
            utc: args.utc,
            shell_escape: args.shell_escape.unwrap_or(2),
            shell_in_process: args.shell_in_process && args.shell_escape == Some(2),
            line_lengths: (79, 79, 50),
            halt_on_error: args.halt_on_error,
            output_comment: args.output_comment.clone(),
            int_params: start_int_params(&args, friendly),
            cancel: args.cancel.clone(),
            max_expansions: max_expansions(&args),
        };
        // A profile is of one pass, with the auxiliary files of the last
        // build.
        let max_passes = if profiling {
            1
        } else {
            args.passes
                .unwrap_or(if classic { 1 } else { DEFAULT_MAX_PASSES })
                .max(1)
        };
        Driver {
            args,
            opts,
            friendly,
            started: std::time::Instant::now(),
            max_passes,
            pass: 1,
            seen: Vec::new(),
            watch: false,
            inputs: Vec::new(),
            profile: None,
            changed: None,
            restarted: false,
            resumed: None,
            previous_errors: None,
            // A program restarted by `--watch` opened the viewer already.
            opened: std::env::var_os(watch::CHANGED_VAR).is_some(),
            output_errors: false,
            recorded: false,
            shown_tools: None,
            languages_tried: Vec::new(),
            fonts_tried: Vec::new(),
        }
    }
}

/// What the driver does after a pass.
pub(crate) enum Next {
    /// The job is over, with this exit code.
    Done(u8),
    /// Another pass is needed.
    Rerun,
    /// The build starts again from its first pass, in the pdfTeX
    /// identity ([`Driver::pdftex_rerun`]).
    Restart,
}

impl Driver {
    /// Runs the passes; returns the exit code. With `snapshots`, later
    /// passes resume from a snapshot taken at `\begin{document}` (see
    /// [`snapshot`]).
    pub(crate) fn run(&mut self, snapshots: bool) -> u8 {
        self.run_from(snapshots, None)
    }

    /// Runs the passes, the first already run if `first` is its result (a
    /// pass resumed from the browser's snapshot); returns the exit code.
    pub(crate) fn run_from(&mut self, mut snapshots: bool, mut first: Option<PassResult>) -> u8 {
        use std::sync::atomic::Ordering::Relaxed;
        if self.pass == 1 && first.is_none() {
            self.bibliography_first();
        }
        loop {
            let last_allowed = self.pass == self.max_passes;
            let buffer = Buffer::default();
            let result = if let Some(r) = first.take() {
                r
            } else {
                let term: Box<dyn std::io::Write> = if self.args.embedded {
                    // Embedded: the terminal output is the log's.
                    Box::new(std::io::sink())
                } else if last_allowed || !self.friendly {
                    // In compatibility mode every pass shows its output
                    // as it runs, as lualatex runs one after the other.
                    Box::new(std::io::BufWriter::new(std::io::stdout()))
                } else {
                    Box::new(buffer.clone())
                };
                let hook = (snapshots && self.pass == 1 && !last_allowed)
                    .then(|| snapshot::hook(self.clone()));
                PDFTEX_PROBE.store(self.may_rerun_as_pdftex(), Relaxed);
                PDFTEX_PROBE_FAILED.store(false, Relaxed);
                PDFTEX_PROBE_SEEN.store(0, Relaxed);
                let result = run_pass(&self.args, &self.opts, term, self.friendly, hook);
                PDFTEX_PROBE.store(false, Relaxed);
                let result = match result {
                    Ok(r) => r,
                    Err(code) => {
                        // No pass ran: the end of the build is still
                        // reported (#107).
                        report::ended_before_pass(code == CANCELLED);
                        return code;
                    }
                };
                if snapshot::is_resumed() {
                    // A pass resumed from a snapshot: the process holding
                    // the snapshot decides what comes next.
                    snapshot::send_result(&result);
                }
                result
            };
            match self.after_pass(result, &buffer.0.borrow()) {
                Next::Done(code) => return code,
                Next::Rerun => {}
                Next::Restart => snapshots = false,
            }
        }
    }

    /// Before the first pass of a build: runs BibTeX or biber if their
    /// inputs changed since the last build, from the `.bcf` or `.aux`
    /// files it kept (a `.bib` file was edited), so that the first pass
    /// reads the new `.bbl` file instead of a pass being spent on the old
    /// one. Not for a single pass, nor without the files of a last build.
    /// The check after each pass stays: when the pass changes the tool's
    /// inputs (a new citation), the tool runs again. The diagnostics are
    /// reported after the pass, which reads the tool's transcript again.
    pub(crate) fn bibliography_first(&self) {
        if self.max_passes < 2 || self.opts.ini || self.cancel_requested() {
            return;
        }
        let job = self.opts.job_name.clone().or_else(|| {
            let main = self
                .args
                .rest
                .iter()
                .find(|a| !a.starts_with(['\\', '&']))?;
            let stem = std::path::Path::new(main).file_stem()?;
            Some(stem.to_string_lossy().into_owned())
        });
        let Some(job) = job else {
            return;
        };
        let dir = self
            .opts
            .output_dir
            .clone()
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        if !dir.join(format!("{job}.bcf")).is_file() && !dir.join(format!("{job}.aux")).is_file() {
            return;
        }
        let Some(mut kpse) = bib_kpathsea() else {
            return;
        };
        let commands = bib_commands(&self.args, &dir, &job, None);
        let units = bib::kept_units(&dir, &job);
        let _ = bib::update(&dir, &job, &mut kpse, &units, &commands);
        for unit in &units {
            let _ = bib::update(&dir, unit, &mut kpse, &[], &commands);
        }
    }

    /// The languages the pass asked for that pdflatex's format was built
    /// without (`pdftex_languages`): with downloads on, their packages
    /// are downloaded and the build starts again, the format built again
    /// with them; else a warning for each package.
    /// After a pass in which fontspec found no font of a family it was
    /// asked for by name (`\setmainfont{TeX Gyre Pagella}`): when
    /// downloads are on and the package database has a file of that
    /// family ([`texlive::font_file`]), its package is downloaded and the
    /// build starts again. Without downloads, the diagnostic names the
    /// package (`explain`).
    pub(crate) fn missing_fonts(&mut self, result: &PassResult) -> Option<Next> {
        if self.opts.pdftex || !texlive::downloads_enabled() || self.cancel_requested() {
            return None;
        }
        let mut names: Vec<String> = Vec::new();
        for name in result
            .diagnostics
            .iter()
            .filter_map(explain::fontspec_missing)
        {
            if !name.contains('.') && !names.contains(&name) {
                names.push(name);
            }
        }
        let mut fetched: Vec<(String, String)> = Vec::new();
        for name in names {
            let Some((file, package)) = texlive::font_file(&name) else {
                continue;
            };
            if self.fonts_tried.contains(&package) {
                continue;
            }
            self.fonts_tried.push(package.clone());
            let format = if file.to_ascii_lowercase().ends_with(".otf") {
                retex_kpath::FileFormat::OpenType
            } else {
                retex_kpath::FileFormat::TrueType
            };
            if fetch_file(&file, format, false) {
                fetched.push((name, package));
            }
        }
        if fetched.is_empty() {
            return None;
        }
        // The fonts' names are read again, with the new files.
        retex_font::names::NameDatabase::forget_shared();
        report::abandon_pass();
        if report::config().format == report::Format::Human && !report::config().quiet {
            let _hold = progress::hold(false);
            let list: Vec<String> = fetched
                .iter()
                .map(|(name, package)| format!("{name} (`{package}`)"))
                .collect();
            eprintln!("retex: building again with the fonts {}", list.join(", "));
        }
        self.pass = 1;
        self.seen.clear();
        if self.friendly {
            progress::start_pass(1, "again with new fonts");
        }
        Some(Next::Restart)
    }

    pub(crate) fn missing_languages(&mut self, result: &mut PassResult) -> Option<Next> {
        if result.languages.is_empty() {
            return None;
        }
        // By package: its languages asked for, and a file it has.
        let mut packages: Vec<(String, Vec<String>, String)> = Vec::new();
        for l in &result.languages {
            match packages.iter_mut().find(|p| p.0 == l.package) {
                Some(p) => p.1.push(l.name.clone()),
                None => packages.push((l.package.clone(), vec![l.name.clone()], l.file.clone())),
            }
        }
        let new: Vec<&(String, Vec<String>, String)> = packages
            .iter()
            .filter(|p| !self.languages_tried.contains(&p.0))
            .collect();
        if !new.is_empty() && texlive::downloads_enabled() && !self.cancel_requested() {
            let mut fetched = Vec::new();
            for (package, names, file) in &new {
                self.languages_tried.push(package.clone());
                if fetch_tex_file(file, self.opts.pdftex) {
                    fetched.extend(names.iter().cloned());
                }
            }
            if !fetched.is_empty() {
                report::abandon_pass();
                if report::config().format == report::Format::Human {
                    let _hold = progress::hold(false);
                    eprintln!(
                        "retex: building the pdflatex format again, with the hyphenation \
                         patterns of {}",
                        fetched.join(", ")
                    );
                }
                self.pass = 1;
                self.seen.clear();
                if self.friendly {
                    progress::start_pass(1, "again with new hyphenation patterns");
                }
                return Some(Next::Restart);
            }
        }
        for (package, names, _) in &packages {
            let mut d = retex_engine::diag::Diagnostic::new(
                retex_engine::diag::Severity::Warning,
                format!(
                    "the pdflatex format has no hyphenation patterns for {}",
                    names.join(", ")
                ),
            );
            d.notes.push(format!(
                "pdfTeX loads hyphenation patterns only when it builds its format, and \
                 these are in the TeX Live package `{package}`, which is not installed"
            ));
            d.help.push(format!(
                "a build with package downloads allowed downloads `{package}` and builds \
                 the format again with it"
            ));
            result.diagnostics.push(d);
        }
        None
    }

    /// Prepares the driver for a new build (`--watch`).
    /// Why the build runs again in the pdfTeX identity, after its first
    /// pass in LuaTeX's stopped at an error that shows a document written
    /// for pdfTeX (docs/design/pdftex-compat.md, phase 8): in the default
    /// mode, for a document whose sources do not point to LuaTeX
    /// ([`identity::may_rerun`]). The reason names the error and where it
    /// is (`\pdfstrcmp undefined in LuaTeX, doc.tex:4`).
    pub(crate) fn pdftex_rerun(&self, result: &PassResult) -> Option<String> {
        if !self.may_rerun_as_pdftex() {
            return None;
        }
        let (why, d) = result
            .diagnostics
            .iter()
            .filter(|d| d.severity == retex_engine::diag::Severity::Error)
            .find_map(|d| identity::pdftex_failure(&d.message).map(|w| (w, d)))?;
        let file = d.file.as_deref().map(|f| f.strip_prefix("./").unwrap_or(f));
        Some(match (file, d.line) {
            (Some(f), Some(l)) => format!("{why}, {f}:{l}"),
            (Some(f), None) => format!("{why}, {f}"),
            _ => why,
        })
    }

    /// Whether an error of the coming pass that shows a document written
    /// for pdfTeX makes the build run again as pdflatex
    /// ([`Driver::pdftex_rerun`]).
    pub(crate) fn may_rerun_as_pdftex(&self) -> bool {
        // An engine named (`--compat`, a host's identity) is kept: its
        // errors are the document's under that engine (#86).
        if !self.friendly
            || self.args.compat
            || self.args.pdftex
            || self.args.ini
            || self.args.fmt.is_some()
            || self.pass != 1
            || self.watch
            || cfg!(target_family = "wasm")
        {
            return false;
        }
        self.args
            .rest
            .first()
            .filter(|f| !f.starts_with(['\\', '&']))
            .is_some_and(|main| identity::may_rerun(std::path::Path::new(main)))
    }

    pub(crate) fn new_build(&mut self) {
        self.pass = 1;
        self.seen.clear();
        self.started = std::time::Instant::now();
        self.restarted = false;
        self.resumed = None;
        if self.friendly {
            if report::config().verbose
                && let Some(s) = texlive::get()
            {
                eprintln!("retex: {s}");
            }
            progress::enable();
            let why = self
                .changed
                .as_ref()
                .map(|c| format!("{} changed", c.display()))
                .unwrap_or_default();
            progress::start_pass(1, &why);
            if report::config().format == report::Format::Json {
                let changed: Vec<String> = self
                    .changed
                    .iter()
                    .map(|c| c.display().to_string())
                    .collect();
                json::Object::new("build-started")
                    .strs("changed", &changed)
                    .emit();
            }
        }
    }

    /// What `--watch` says about this build.
    pub(crate) fn watch_build(&self) -> Option<report::WatchBuild> {
        self.watch.then(|| report::WatchBuild {
            document: self.args.rest.first().cloned().unwrap_or_default(),
            changed: self.changed.as_ref().map(|c| c.display().to_string()),
            resumed: self.resumed.map(|p| {
                if p == 0 {
                    "from \\begin{document}".to_owned()
                } else {
                    format!("from page {}", p + 1)
                }
            }),
            restarted: self.restarted,
            previous_errors: self.previous_errors,
        })
    }

    /// Decides what follows a pass; `buffered` is the terminal output of a
    /// pass that was not known to be the last.
    pub(crate) fn after_pass(&mut self, mut result: PassResult, buffered: &[u8]) -> Next {
        // A cancel's grace period ends with the pass (`--serve`).
        serve::pass_ended();
        if let Some(why) = self.pdftex_rerun(&result) {
            // Later builds start in the pdfTeX identity.
            if remembers_identity(&self.args)
                && let Some(dir) = aux_dir(&self.args)
            {
                let _ = std::fs::write(dir.join(IDENTITY_FILE), format!("pdflatex\n{why}\n"));
            }
            // Only the build as pdflatex is reported: what this pass
            // reported is forgotten, and errors it showed already are
            // said to be its own.
            let shown = report::abandon_pass();
            if self.friendly && shown > 0 && report::config().format == report::Format::Human {
                let _hold = progress::hold(false);
                let errors = if shown == 1 {
                    "the error above comes from LuaTeX's mode and is".to_owned()
                } else {
                    format!("the {shown} errors above come from LuaTeX's mode and are")
                };
                eprintln!("retex: building again as pdflatex ({why}); {errors} not counted");
            }
            self.args.pdftex = true;
            self.opts.pdftex = true;
            self.args.chosen_identity = Some(why);
            self.pass = 1;
            self.seen.clear();
            if self.friendly {
                progress::start_pass(1, "again as pdflatex");
            }
            return Next::Restart;
        }
        if let Some(next) = self.missing_languages(&mut result) {
            return next;
        }
        if let Some(next) = self.missing_fonts(&result) {
            return next;
        }
        // A cancelled build ends with this pass: no tools, no more passes.
        let cancelled = result.code == CANCELLED || self.cancel_requested();
        if cancelled {
            result.code = CANCELLED;
        }
        // An endless expansion (`retex_engine::loops`) would only repeat
        // in the next pass.
        let looped = result
            .diagnostics
            .iter()
            .any(|d| d.message.starts_with("Expansion loop"));
        let last_allowed = self.pass == self.max_passes || cancelled || looped;
        report::add_shown(&result.shown_errors);
        if result.profile.is_some() {
            self.profile = result.profile.take();
        }
        if let Some(s) = result.symbols.take() {
            json::set_symbols(s);
        }
        // Bibliography: run BibTeX when its inputs changed; a new .bbl
        // that differs from what the pass read calls for another pass.
        if self.max_passes > 1 && !cancelled {
            run_bibtex(&self.args, &self.opts, self.friendly, &mut result);
            run_makeindex(&self.args, &self.opts, self.friendly, &mut result);
        }
        if self.friendly
            && let Some(dir) = latexmkrc_dir(&self.args)
        {
            let unread = crate::latexmkrc::unread_search_paths(&dir);
            result.tools.extend(unread);
        }
        let present = |d: &mut Driver, r: &PassResult, pass: u32| {
            explain::set_loaded(r.read.iter().map(|(p, _)| p.as_path()));
            if d.friendly {
                // The accessibility of a tagged PDF (`--accessible`, or a
                // document that turns tagging on).
                let mut tools = r.tools.clone();
                let mut accessibility = None;
                d.output_errors = false;
                if let Some((name, _, _)) = &r.output
                    && name.ends_with(".pdf")
                    && a11y::wanted(&d.args)
                {
                    let dir = std::path::Path::new(d.args.output_dir.as_deref().unwrap_or("."));
                    let main = d.args.rest.first().cloned().unwrap_or_default();
                    let (found, read) = a11y::check(&dir.join(name), &main, d.args.accessible);
                    accessibility = Some((name.clone(), read));
                    // Asked for with `--accessible`, a PDF screen readers
                    // cannot use fails the build; for a document that
                    // turns tagging on itself, the errors are reported.
                    d.output_errors = d.args.accessible
                        && found
                            .iter()
                            .any(|t| t.severity == retex_engine::diag::Severity::Error);
                    tools.extend(found);
                }
                // A PDF/X for the press (`-output-format=pdf-x4`, or a
                // document that claims to be one), from the finished PDF:
                // the summary gives the size of the file as rewritten.
                // With `-output-format=pdf,pdf-x4`, the PDF/X is a second
                // file and the PDF stays as it is.
                let mut output = r.output.clone();
                let mut also = None;
                let mut checks = None;
                let dir = std::path::Path::new(d.args.output_dir.as_deref().unwrap_or("."));
                if let Some((name, _, size)) = &mut output
                    && name.ends_with(".pdf")
                    && let Some(variant) = pdfx::wanted(&d.args, &dir.join(&*name))
                {
                    let main = d.args.rest.first().cloned().unwrap_or_default();
                    let path = dir.join(&*name);
                    let (found, made) = pdfx::make(&path, &variant, &d.args, &main);
                    d.output_errors |= found
                        .iter()
                        .any(|t| t.severity == retex_engine::diag::Severity::Error);
                    tools.extend(found);
                    if let Some(m) = made {
                        // What printers' preflight flags, in the source.
                        let sources = preflight::Sources {
                            synctex: r.synctex.clone(),
                            images: r.images.clone(),
                            pages: m.pages.clone(),
                        };
                        let checked = preflight::checked(&m.data, &sources, &main);
                        if let Some(v) = retex_pdfx::Variant::parse(&variant) {
                            let file = m
                                .path
                                .file_name()
                                .map(|f| f.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            let summary = preflight::Summary::new(&file, &m.data, v, &checked);
                            if report::config().format == report::Format::Json {
                                json::print_checks(&summary, &checked.findings);
                            }
                            checks = Some(summary);
                        }
                        tools.extend(checked.diagnostics);
                        if m.path == path {
                            *size = m.data.len() as u64;
                        } else {
                            let file = m
                                .path
                                .file_name()
                                .map(|f| f.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            also = Some((file, m.data.len() as u64));
                        }
                    }
                }
                d.shown_tools = (checks.is_none() && also.is_none()).then(|| tools.clone());
                let (errors, _) = report::present(
                    &r.diagnostics,
                    &tools,
                    &report::Outcome {
                        output: output.as_ref(),
                        also,
                        kept: kept_output(&d.args, r),
                        dir: d.args.output_dir.clone().unwrap_or_else(|| ".".to_owned()),
                        log: &r.log,
                        seconds: d.started.elapsed().as_secs_f64(),
                        passes: pass,
                        watch: d.watch_build(),
                        checks,
                        accessibility,
                        identity: d.args.chosen_identity.as_deref(),
                        cancelled: r.code == CANCELLED,
                        up_to_date: false,
                    },
                );
                d.previous_errors = Some(errors);
                if d.args.open && errors == 0 && !d.opened {
                    d.opened = true;
                    if let Some((name, _, _)) = &r.output {
                        open_viewer(
                            &std::path::Path::new(d.args.output_dir.as_deref().unwrap_or("."))
                                .join(name),
                        );
                    }
                }
                progress::expect_pages(r.output.as_ref().map_or(0, |o| o.1));
            }
        };
        let done = |d: &mut Driver, r: &PassResult| {
            // Files the build writes (.aux, .toc, ...) are not watched:
            // the passes rerun until they settle, and their last writes
            // could land after the build ends (a needless rebuild).
            d.inputs = r
                .read
                .iter()
                .map(|(p, _)| p)
                .filter(|p| !r.written.iter().any(|(w, _)| w == *p))
                .cloned()
                .collect();
            d.inputs.extend(r.watched.iter().cloned());
            if d.args.recorder {
                write_recorder(&d.opts, r);
            }
            // The tools' errors fail the build too, in the default mode
            // (lualatex's exit status is its own, whatever BibTeX or
            // makeindex report).
            let tool_errors = d.friendly
                && (d.output_errors
                    || r.tools
                        .iter()
                        .any(|t| t.severity == retex_engine::diag::Severity::Error));
            if !d.friendly {
                for t in &r.tools {
                    report::plain(t);
                }
            }
            if d.recorded && r.code == 0 && !tool_errors {
                uptodate::save(d, r);
            }
            Next::Done(if tool_errors { r.code.max(1) } else { r.code })
        };
        if last_allowed {
            svg_output(&self.args, &mut result);
            present(self, &result, self.pass);
            return done(self, &result);
        }
        let oscillating = !result.changed.is_empty() && self.seen.contains(&result.written);
        if result.changed.is_empty() || oscillating {
            // This pass is final: show its output.
            svg_output(&self.args, &mut result);
            if !self.args.embedded {
                use std::io::Write;
                let _ = std::io::stdout().write_all(buffered);
                let _ = std::io::stdout().flush();
            }
            if oscillating {
                let msg = format!(
                    "auxiliary files do not converge ({}); stopping after pass {}",
                    result
                        .changed
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", "),
                    self.pass
                );
                if self.friendly {
                    report::build_note(msg);
                } else {
                    eprintln!("retex: {msg}");
                }
            }
            present(self, &result, self.pass);
            return done(self, &result);
        }
        if result.prompted {
            // The pass asked questions on the terminal: another pass
            // would ask them again. Fix the errors, then run again.
            svg_output(&self.args, &mut result);
            present(self, &result, self.pass);
            progress::clear();
            eprintln!(
                "retex: pass {} stopped for questions, so no further pass ran; the references \
                 may be undefined until the next run",
                self.pass
            );
            return done(self, &result);
        }
        // The PDF of this pass, complete, while the next pass runs (an
        // editor shows it as a draft).
        if report::config().format == report::Format::Json
            && let Some((name, pages, _)) = &result.output
        {
            json::Object::new("draft")
                .num("pass", Some(f64::from(self.pass)))
                .str("output", name)
                .num("pages", Some(f64::from(*pages)))
                .emit();
        }
        self.seen.push(result.written);
        self.pass += 1;
        let changed = result
            .changed
            .iter()
            .map(|p| {
                p.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect::<Vec<_>>()
            .join(", ");
        progress::expect_pages(result.output.as_ref().map_or(0, |o| o.1));
        let why = rerun_reason(&result.changed);
        if report::config().format == report::Format::Json {
            json::Object::new("pass")
                .num("pass", Some(f64::from(self.pass)))
                .strs(
                    "reason",
                    &result
                        .changed
                        .iter()
                        .map(|p| {
                            let cwd = std::env::current_dir().unwrap_or_default();
                            p.strip_prefix(&cwd).unwrap_or(p).display().to_string()
                        })
                        .collect::<Vec<_>>(),
                )
                .emit();
        }
        if self.friendly && report::config().verbose {
            let _hold = progress::hold(false);
            eprintln!("retex: pass {}: {changed} changed ({why})", self.pass);
        }
        // Also for the `progress` records, without a progress line.
        progress::start_pass(self.pass, &why);
        if !self.friendly && report::config().verbose {
            eprintln!(
                "retex: rerunning (pass {}) because {changed} changed",
                self.pass
            );
        }
        Next::Rerun
    }
}

/// `--open`: opens `pdf` with the system's viewer (`xdg-open`, `open`,
/// `start`), in the background.
pub(crate) fn open_viewer(pdf: &std::path::Path) {
    let mut cmd = if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", ""]);
        c
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else {
        std::process::Command::new("xdg-open")
    };
    let started = cmd
        .arg(pdf)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Err(e) = started {
        let _hold = progress::hold(false);
        eprintln!("retex: cannot open {}: {e}", pdf.display());
    }
}

/// What a pass that changed auxiliary files reruns for, in words:
/// `cross-references, table of contents`.
fn rerun_reason(changed: &[std::path::PathBuf]) -> String {
    let mut words: Vec<String> = Vec::new();
    for p in changed {
        let ext = p.extension().map(|e| e.to_string_lossy().into_owned());
        let w = match ext.as_deref() {
            Some("aux") => "cross-references".to_owned(),
            Some("toc") => "table of contents".to_owned(),
            Some("lof") => "list of figures".to_owned(),
            Some("lot") => "list of tables".to_owned(),
            Some("bbl" | "bcf") => "bibliography".to_owned(),
            Some("ind" | "idx") => "index".to_owned(),
            Some("out") => "PDF bookmarks".to_owned(),
            Some("nav" | "snm") => "slide navigation".to_owned(),
            _ => p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        };
        if !words.contains(&w) {
            words.push(w);
        }
    }
    words.join(", ")
}

/// With no output written by `r`, the output file of an earlier build,
/// still there.
fn kept_output(args: &Args, r: &PassResult) -> Option<String> {
    if r.output.is_some() || args.draftmode {
        return None;
    }
    let ext = args.output_format.map_or("pdf", cmdline::OutputFormat::ext);
    let name = format!("{}.{ext}", r.job);
    let dir = std::path::Path::new(args.output_dir.as_deref().unwrap_or("."));
    dir.join(&name).is_file().then_some(name)
}
