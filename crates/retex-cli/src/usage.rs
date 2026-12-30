//! What `--help`, `--version` and `--credits` print, and the manual page.

use crate::cmdline::Args;
use crate::{VERSION, bundles, texlive};

pub(crate) const CREDITS: &str = "\
retex: a TeX engine in Rust, compatible with LuaTeX 1.22 and 1.24 (lualatex),
written from tex.web, etex.ch, mf.web, LuaTeX's documentation and the
observed behaviour of LuaTeX. Released under CC0.

LuaTeX, whose behaviour retex reproduces, is a ConTeXt community project
by Hans Hagen, Hartmut Henkel, Taco Hoekwater, Luigi Scarso and others.
TeX was written by Donald E. Knuth; e-TeX by Peter Breitenlohner and the
NTS team. Lua is by Roberto Ierusalimschy, Waldemar Celes and Luiz Henrique
de Figueiredo.
";

/// The `--help` text.
pub(crate) const USAGE: &str = "\
retex: compiles LaTeX documents to PDF, a drop-in for lualatex

Usage: retex [options] file.tex
       retex profile [options] file.tex     where the time goes
       retex explain '\\name'... [file.tex]   what commands are, where defined
       retex packages list|which|install|update|prune   downloaded packages
       retex bundle LIST [--locked]         an archive of TeX Live packages
       retex prepare                        the formats, before the first build
       retex config [--global] KEY [VALUE]  settings (packages.download)
       retex check --pdfx=x-4 FILE.pdf     PDF/X conformance and print checks

Examples:
  retex paper.tex                compile, with as many passes as needed
  retex --watch paper.tex        rebuild on every change
  retex -file-line-error paper.tex   one line per message, for editors
  retex explain '\\section'       what \\section is, and where it comes from

Build:
  --watch                rebuild whenever a file the document uses changes
  --no-clear             with --watch: do not clear the screen for a rebuild
  --notify               with --watch: notify when errors appear or are fixed
  --open                 open the PDF in the viewer after the first good build
  --accessible           a tagged, accessible PDF (PDF/UA-2) with LaTeX's
                         tagging, and checks of what screen readers need
  --output-intent=NAME   a PDF/X's printing condition: a registered name
                         (FOGRA39, the default; FOGRA51, GRACoL, SWOP, ...)
                         or a CMYK ICC profile (FILE.icc)
  --bleed=LENGTH         a PDF/X's bleed (3mm): the page becomes the
                         TrimBox, the BleedBox is larger by LENGTH
  --crop-marks           crop marks on a PDF/X's pages, outside the bleed
  --no-black-overprint   a PDF/X's black text under 12 pt and black lines
                         under 2 pt knock out (default: they overprint)
  --passes=N             at most N passes (1: a single run, as lualatex)
  --max-expansions=N     stop a pass after N macro expansions without a
                         command or a line of input, an endless loop
                         (default: 100000000; 0: no limit)
  --interactive          stop at errors and ask, as TeX does on a terminal
                         (default: report every error and go on)
  -halt-on-error         stop at the first error
  -shell-escape          allow \\write18 and os.execute (default: restricted;
                         -no-shell-escape: never)
  --socket               luasocket's socket module for the document's Lua
                         (default: with -shell-escape only; --nosocket:
                         never)
  -synctex=1             write <job>.synctex.gz for editors and viewers
  -output-format=FMT     pdf (default), dvi, svg (one SVG file), odp (an
                         OpenDocument presentation), odt (an OpenDocument
                         text document), html, epub, md (Markdown and a
                         directory of pictures), docx (a Word document)
                         or pptx (a PowerPoint presentation; these seven
                         experimental);
                         pdf-x4, pdf-x1a (a PDF/X for the press), pdf-ua
                         (an accessible PDF, as --accessible); pdf,pdf-x4:
                         the PDF and the PDF/X (<job>.pdf-x4.pdf) at once
  --layout=simple|accurate  html, epub: the structure with a short style
                         sheet, in the reader's fonts (simple, the default
                         of epub), or the document's fonts, sizes and
                         spaces (accurate, the default of html)
  --page-references=keep|replace  html, epub, md: \\pageref as the page of
                         the PDF (keep, the default of html in the accurate
                         layout), or a link without it (replace)
  --css=FILE             html, epub: a style sheet after retex's own
  --html-assets=files    HTML: fonts, images and pictures as files in
                         <job>_files/ (default: inline, in the page)
  --html-split=chapter   HTML: a page per chapter (section: per section
                         too; default: none, one page)
  --html-raster-above=SIZE  HTML: SVG pictures larger than SIZE as PNG
                         or JPEG images (default: 500k; none: never)
  --overlays=slides      odp, pptx: a slide per page of a beamer frame
                         (default: animations, one slide per frame)
  --formulas=pictures    odt, docx: formulas as pictures, as TeX set them
                         (default: editable, those that have an equivalent)
  --list-formats         list the output formats and exit
  -draftmode             typeset without writing the PDF
  --draft-images         images as framed boxes with their names (graphicx's
                         draft option): faster builds, a smaller PDF
  --tl=YEAR              the TeX Live year (default: the installed TeX
                         Live's; another year, or none installed: retex's
                         own tree of the year, downloaded as needed)
  --offline              never download missing TeX Live packages
                         (default: ask on a terminal, download without
                         one; `retex config packages.download` sets it)
  --force                build even if the output is up to date (by default,
                         a document whose files have not changed since its
                         last good build is not built again)
Files:
  -output-directory=DIR  write all output files to DIR
  -jobname=NAME          name of the output files
  --no-aux-dir           auxiliary files next to the document
                         (default: .retex/<job>-<hash>/)
  --no-latexmkrc         leave out the latexmkrc next to the document
                         (its $makeindex, $bibtex, $biber and ensure_path)
  --texinputs=PATH       TeX's search path for this build, as TEXINPUTS
                         (./style//: searches style/, then the default)
  -recorder              list the files read and written in <job>.fls
Messages:
  -q, --quiet            only errors (and the summary of a failed build)
  --verbose              every warning in full, the passes and tools run
  --message-format=FMT   human (default); short: one line per message,
                         file:line:col: error: ... (also -file-line-error);
                         json: JSON Lines on stdout, for tools
  --log-file=FILE        also write every message in full to FILE, whatever
                         the terminal shows
  --symbols              with json: the document's commands, labels,
                         citations and sections, for editors
  --color=WHEN           auto (default: on a terminal), always, never
  --hyperlinks=WHEN      clickable locations and files: auto (on terminals
                         known to support them), always, never
  --hyperlink-format=F   where a location opens: file (default), vscode,
                         vscodium, cursor, textmate, macvim, kitty, or a
                         template with {path}, {line}, {column}
Commands:
  --stacks=FILE          with `profile`: also write the samples as
                         collapsed stacks, for flame graph tools
Compatibility:
  --compat=lualatex      behave as lualatex: LuaTeX's output, aux files next
                         to the document (also under the name lualatex or
                         luatex, then with one pass)
  --compat=pdflatex      behave as pdflatex: pdfTeX's primitives, 8-bit
                         input and pdflatex's format; its PDF and output
                         (also under the name pdflatex or pdftex)
  -interaction=MODE      batchmode, nonstopmode, scrollmode, errorstopmode
  -ini, -fmt=NAME        build or use a format
  -lua=FILE, -safer      a Lua initialization script; no Lua that runs
                         programs or opens files
  --luaonly FILE ARGS    run a Lua script (like texlua)
  -v, --version, -h, --help

Every luatex option is accepted (see `man retex`); those with no meaning
for retex (-kpathsea-debug, -mktex, ...) are ignored. Options may be
abbreviated, and a value may follow as the next argument.

Environment: NO_COLOR, CLICOLOR_FORCE, RETEX_HINTS=0|all, RETEX_CACHE,
RETEX_TL=YEAR, RETEX_OFFLINE=1, RETEX_REPOSITORY, RETEX_MAX_EXPANSIONS=N,
SOURCE_DATE_EPOCH, and TeX Live's variables (TEXINPUTS, ...). Debugging:
RETEX_TIMING=1, RETEX_DEBUG_PASSES=1, RETEX_DEBUG_EXPANSIONS=1, RETEX_NO_SNAPSHOT=1,
RETEX_CHECKPOINT_MS=N (the least time between page checkpoints of --watch).
";

/// The manual page, `retex.1`.
const MAN_PAGE: &str = include_str!("../retex.1");

/// For a `cargo install`ed retex (in `<cargo home>/bin`): puts the manual
/// page in `<cargo home>/share/man/man1`, where `man` looks for the
/// programs of `<cargo home>/bin` (cargo installs nothing but programs).
/// Done when the page is missing or changed; failures are ignored.
pub(crate) fn install_man_page() {
    if cfg!(windows) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(home) = exe
        .parent()
        .filter(|b| b.ends_with("bin"))
        .and_then(|b| b.parent())
    else {
        return;
    };
    let cargo_home = std::env::var_os("CARGO_HOME").map(std::path::PathBuf::from);
    let is_cargo_home = match &cargo_home {
        Some(h) => h == home,
        None => home.ends_with(".cargo"),
    };
    if !is_cargo_home {
        return;
    }
    let dir = home.join("share/man/man1");
    let page = dir.join("retex.1");
    if std::fs::read(&page).is_ok_and(|p| p == MAN_PAGE.as_bytes()) {
        return;
    }
    let _ = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&page, MAN_PAGE));
}

/// `--version`: retex's version and what a bug report needs to know of
/// the TeX installation it uses: on the first line `retex 1.2.0 (TeX
/// Live 2025, LaTeX 2025-11-01; LuaTeX 1.22 compatible)`, on the second
/// the TeX Live year, its tree and why (`retex_texlive::Selection`), or
/// why `--tl` or `RETEX_TL` cannot be followed.
pub(crate) fn version_text(
    request: Result<Option<retex_texlive::Request>, retex_texlive::year::Error>,
) -> String {
    let mut k = texlive::kpathsea();
    let installed = k.as_mut().and_then(retex_texlive::year::installed);
    // The bundles found, none extracted: `--version` changes nothing.
    let found = bundles::candidates();
    let years: Vec<(u16, String)> = found.iter().map(|c| (c.year, c.label())).collect();
    let selection = request
        .and_then(|r| retex_texlive::Selection::choose_with_bundles(r, installed, &years))
        .map(|(mut s, used)| {
            // The bundle's tree, or its archive until it is extracted.
            if let Some(i) = used {
                s.bundle = match (bundles::extracted(&found[i]), &found[i].kind) {
                    (Some(b), _) => Some(b.root),
                    (None, bundles::Kind::Archive(p) | bundles::Kind::Tree(p)) => Some(p.clone()),
                    (None, bundles::Kind::Compiled) => {
                        Some(std::path::PathBuf::from("(compiled in)"))
                    }
                };
            }
            texlive::with_own_tree(s)
        });
    let mut parts = Vec::new();
    match &selection {
        // A bundle of TeX Live packages; its kernel once extracted.
        Ok(s) if s.tree.is_none() && s.bundle.is_some() => {
            k = None;
            if s.bundle
                .as_ref()
                .is_some_and(|b| b.join("MANIFEST.toml").is_file())
            {
                retex_kpath::set_tree(s.bundle.clone());
                k = texlive::kpathsea();
            }
            parts.push(format!("TeX Live {}", s.year));
        }
        // retex's own tree, once made: its year and kernel.
        Ok(s) if s.own.is_some() => {
            k = None;
            if let Some(own) = s
                .own
                .as_ref()
                .filter(|o| retex_texlive::Tree::new(o.parent().unwrap_or(o), s.year).is_complete())
            {
                retex_kpath::set_tree(Some(own.clone()));
                k = texlive::kpathsea();
                parts.push(format!("TeX Live {}", s.year));
            }
        }
        Ok(s) if s.tree.is_some() => parts.push(format!("TeX Live {}", s.year)),
        _ => {}
    }
    if let Some(date) = k
        .as_mut()
        .and_then(|k| k.find_file("latex.ltx", retex_kpath::FileFormat::Tex))
        .and_then(|ltx| std::fs::read(ltx).ok())
        .and_then(|text| retex_texlive::year::kernel_date(&String::from_utf8_lossy(&text)))
    {
        parts.push(format!("LaTeX {date}"));
    }
    let tex = if parts.is_empty() {
        String::new()
    } else {
        format!("{}; ", parts.join(", "))
    };
    let bundle_lines = bundles::version_lines(selection.as_ref().ok());
    let mut texlive = match selection {
        Ok(s) => {
            let line = s.to_string();
            texlive::set(s);
            line
        }
        Err(e) => format!("TeX Live: {e}"),
    };
    for l in bundle_lines {
        texlive.push('\n');
        texlive.push_str(&l);
    }
    texlive.push_str(&format!(
        "\npackage downloads: {}",
        texlive::decide_policy(false).describe()
    ));
    if let Some(line) = texlive::tree().as_ref().and_then(texlive::downloaded_line) {
        texlive.push('\n');
        texlive.push_str(&line);
    }
    let luatex = texlive::luatex_version();
    format!(
        "retex {VERSION} ({tex}LuaTeX {}.{} compatible)\n{texlive}",
        luatex / 100,
        luatex % 100
    )
}

/// The owner of the format's macros, for reports.
pub(crate) fn kernel_name(args: &Args) -> String {
    let fmt = args.fmt.as_deref().unwrap_or("lualatex");
    if fmt.contains("latex") {
        "LaTeX kernel".to_owned()
    } else {
        format!("format {fmt}")
    }
}
