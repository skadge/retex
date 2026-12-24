//! BibTeX, biber and makeindex, run after a pass.

use crate::cmdline::Args;
use crate::jobfiles::normalize;
use crate::pass::PassResult;
use crate::setup::latexmkrc_dir;
use crate::{bib, index, latexmkrc, texlive};
use retex_engine::init::Options;

/// Files LaTeX packages write for external tools only, whose changes do
/// not call for another pass: biblatex's `.run.xml` (logreq) file, which
/// records whether a rerun is requested.
pub(crate) fn is_tool_request_file(p: &std::path::Path) -> bool {
    p.to_string_lossy().ends_with(".run.xml")
}

/// The file lookup of BibTeX and biber: styles and databases of TeX Live
/// (`plain.bst`) are downloaded as the files TeX opens are.
pub(crate) fn bib_kpathsea() -> Option<retex_kpath::Kpathsea> {
    texlive::kpathsea_with_downloads()
}

/// The commands of a project set up for latexmk (its `$bibtex` and
/// `$biber`) for job `job` in `dir`. With `log`, the log of a pass in the
/// default output mode, a command other than retex's own is announced.
pub(crate) fn bib_commands(
    args: &Args,
    dir: &std::path::Path,
    job: &str,
    log: Option<&std::path::Path>,
) -> bib::Commands {
    let mut commands = bib::Commands::default();
    let Some(rc_dir) = latexmkrc_dir(args) else {
        return commands;
    };
    let biblatex = dir.join(format!("{job}.bcf")).is_file();
    for (tool, used) in [("bibtex", !biblatex), ("biber", biblatex)] {
        let Some(s) = latexmkrc::setting(&rc_dir, tool) else {
            continue;
        };
        // Said once the document uses that tool (outside the
        // compatibility mode, whose log is lualatex's).
        // A plain `bibtex %O %S` changes nothing: retex's own runs.
        if let Some(log) = log
            && used
            && let Some(words) = latexmkrc::bib_command(&s.template, job)
            && words != [tool, job]
        {
            latexmkrc::announce(
                &format!(
                    "the bibliography is made by `{}`, as {}:{} asks",
                    words.join(" "),
                    s.file.display(),
                    s.line
                ),
                log,
            );
        }
        if tool == "bibtex" {
            commands.bibtex = Some(s.template);
        } else {
            commands.biber = Some(s.template);
        }
    }
    commands
}

/// Runs BibTeX if needed after a pass and records a changed `.bbl` file.
pub(crate) fn run_bibtex(args: &Args, opts: &Options, friendly: bool, result: &mut PassResult) {
    let dir = opts
        .output_dir
        .clone()
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let Some(mut kpse) = bib_kpathsea() else {
        return;
    };
    // Bibliographies of their own: multibib, bibunits, bibtopic, and
    // chapterbib's included files.
    let base = normalize(&dir);
    let written: Vec<std::path::PathBuf> = result
        .written
        .iter()
        .filter(|(p, _)| p.extension().is_some_and(|e| e == "aux"))
        .filter_map(|(p, _)| p.strip_prefix(&base).ok().map(std::path::Path::to_path_buf))
        .collect();
    let chapterbib = result
        .read
        .iter()
        .any(|(p, _)| p.file_name().is_some_and(|n| n == "chapterbib.sty"));
    let units = bib::units(&dir, &result.job, &written, chapterbib);
    // A project set up for latexmk: its `$bibtex` and `$biber`.
    let log = std::path::PathBuf::from(&result.log);
    let commands = bib_commands(args, &dir, &result.job, friendly.then_some(log.as_path()));
    let mut outs = vec![bib::update(&dir, &result.job, &mut kpse, &units, &commands)];
    for unit in &units {
        outs.push(bib::update(&dir, unit, &mut kpse, &[], &commands));
    }
    // The databases are the tools' inputs, not the pass's: watched too.
    for job in std::iter::once(&result.job).chain(&units) {
        for p in bib::inputs(&dir, job, &mut kpse) {
            if !result.watched.contains(&p) {
                result.watched.push(p);
            }
        }
    }
    for out in outs {
        if let Some(bbl) = out.ran {
            record_tool_output(result, &bbl);
        }
        result.tools.extend(out.diagnostics);
    }
}

/// Runs makeindex if needed after a pass and records a changed `.ind`
/// file, glossary (`.gls`, …) or doc's change history.
pub(crate) fn run_makeindex(args: &Args, opts: &Options, friendly: bool, result: &mut PassResult) {
    let dir = opts
        .output_dir
        .clone()
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    // Documentation made with the doc package: doc's index style.
    let doc = result
        .read
        .iter()
        .any(|(p, _)| p.file_name().is_some_and(|n| n == "doc.sty"));
    let loaded = |name: &str| {
        result
            .read
            .iter()
            .any(|(p, _)| p.file_name().is_some_and(|n| n == name))
    };
    // The index program the document asks for: xindex (`xindex.sty`), or
    // the command imakeidx names when the shell escape did not run it
    // ("Remember to run ... after calling `texindy y.idx'").
    let main_idx = format!("{}.idx", result.job);
    let asked = result.diagnostics.iter().find_map(|d| {
        let cmd = d
            .message
            .split_once("after calling `")?
            .1
            .rsplit_once('\'')?
            .0;
        let words = index::shell_words(cmd)?;
        (matches!(words.first().map(String::as_str), Some("texindy" | "xindy"))
            && words.last() == Some(&main_idx))
        .then_some(words)
    });
    // A project set up for latexmk: its `$makeindex` (`latexmkrc` next to
    // the document) makes the main index.
    let rc = latexmkrc_dir(args)
        .and_then(|d| latexmkrc::makeindex(&d))
        .and_then(|s| {
            let words = latexmkrc::index_command(&s.template, &result.job)?;
            Some((s, words))
        });
    let main = if let Some((s, words)) = &rc {
        let at = format!("{}:{}", s.file.display(), s.line);
        // Said with the summary and in the log, once per build: the index
        // is not retex's choice (outside the compatibility mode, whose log
        // is lualatex's).
        // latexmk's default (`makeindex %O -o %D %S`) changes nothing.
        let default = [
            "makeindex".to_owned(),
            "-o".to_owned(),
            format!("{}.ind", result.job),
            format!("{}.idx", result.job),
        ];
        if friendly && words[..] != default[..] {
            latexmkrc::announce(
                &format!("the index is made by `{}`, as {at} asks", words.join(" ")),
                std::path::Path::new(&result.log),
            );
        }
        index::update_command(
            &dir,
            &result.job,
            words,
            "latexmkrc",
            &format!("{at} asks for"),
        )
    } else if loaded("xindex.sty") {
        index::update_xindex(&dir, &result.job)
    } else if let Some(words) = &asked {
        index::update_command(
            &dir,
            &result.job,
            words,
            "imakeidx",
            "the document asks for",
        )
    } else {
        index::update(
            &dir,
            &result.job,
            (doc && index::doc_entries(&dir, &result.job)).then_some("gind.ist"),
        )
    };
    // retex has made the index imakeidx asks to make by hand.
    if asked.is_some() {
        result
            .diagnostics
            .retain(|d| !(d.message.contains("after calling `") && d.message.contains(&main_idx)));
    }
    let mut outs = vec![main];
    // nomencl's list of symbols.
    if loaded("nomencl.sty") {
        let style = if loaded("nomentbl.sty") {
            "nomentbl.ist"
        } else {
            "nomencl.ist"
        };
        outs.push(index::update_nomenclature(&dir, &result.job, style));
    }
    // The further indexes of the index package.
    for (input, output) in &result.indexes {
        outs.push(index::update_named_index(&dir, &result.job, input, output));
    }
    // The glossaries of the glossaries package, as makeglossaries makes
    // them; or else doc's change history, which uses the same `.glo`.
    match index::update_glossaries(&dir, &result.job) {
        Some(g) => outs.extend(g),
        None if doc => outs.push(index::update_changes(&dir, &result.job)),
        None => {}
    }
    for out in outs {
        if let Some(ind) = out.ran {
            record_tool_output(result, &ind);
        }
        result.tools.extend(out.diagnostics);
    }
}

/// Records that a tool wrote `path` (a `.bbl` or `.ind` file): another
/// pass follows if it differs from what the pass read.
fn record_tool_output(result: &mut PassResult, path: &std::path::Path) {
    let new = std::fs::read(path)
        .ok()
        .map(|d| retex_engine::files::content_hash(&d));
    let path = normalize(path);
    let old = result
        .read
        .iter()
        .find(|(p, _)| *p == path)
        .map(|(_, h)| *h)
        .unwrap_or(None);
    if old != new && !result.changed.contains(&path) {
        result.changed.push(path);
    }
}
