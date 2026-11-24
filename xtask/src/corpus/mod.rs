//! `cargo xtask corpus`: real-world documents from arXiv and CTAN.
//!
//! `corpus/manifest.toml` lists the documents: where each archive comes
//! from (an arXiv paper's source with its version, or an archive of the
//! frozen TeX Live 2025 repository for CTAN package documentation), its
//! SHA-256, the main file and tags. The documents themselves are not in the
//! repository (their licenses vary): `fetch` downloads them into the corpus
//! cache (see [`fetch::cache_dir`]), outside the checkout so that worktrees
//! and `cargo clean` do not download them again.
//!
//! See `docs/manual/chapters/testing.tex` for the commands and the manifest format.

mod add;
mod detect;
mod fetch;
mod manifest;
mod run;

pub use run::drive_tools;

use std::path::PathBuf;
use std::time::Duration;

use crate::util::{self, Args, EngineCmd, Result};
pub use manifest::Entry;

const USAGE: &str = "usage: cargo xtask corpus <command> [options]

commands:
  list [NAME...] [--tag T]...         the manifest's entries
  fetch [NAME...] [--tag T]...        download and unpack entries into the cache
        [--all] [--max-size BYTES]
  run [NAME...] [--tag T]...          compile with the reference (lualatex, or the
                                      entry's engine) and the candidate, compare
        [--engine CMD] [-j N] [--timeout SECS] [--dpi N] [--fresh-reference]
        [--keep] [--no-compat] [--results FILE] [--compare FILE] [--save-baseline]
        [--prelude TEX]               TeX code both engines run before each document
        [--reference lualatex|pdflatex]  every entry against this engine (the
                                      candidate with --compat=…), instead of
                                      the manifest's; with --all, also those
                                      excluded for the other engine
  add SOURCE...                       add entries (arxiv:ID[vN], a bare arXiv id,
        [--main FILE] [--name N]      texlive:PKG.doc|PKG.source, url:URL); each is
        [--title T] [--tags A,B]      fetched, tagged and compiled with lualatex
        [--no-check] [-j N]           (failures are added as excluded)
  recheck [NAME...] [-j N]            compile excluded entries again with lualatex;
                                      include those that work now
  search QUERY [--max N] [--start N]  arXiv API search (e.g. 'cat:math.AG AND
                                      submittedDate:[2018 TO 2019]')

NAME is a wildcard pattern (*, ?) matched against entry names; --tag
(repeatable, wildcards allowed) keeps entries with every given tag.
Excluded entries take part only with --all. The default candidate is
target/release/retex; results go to target/corpus/results.json and are
compared with bench/corpus-baseline.json (with --reference pdflatex,
bench/corpus-pdflatex-baseline.json).";

/// The manifest's path.
pub fn manifest_path() -> PathBuf {
    util::workspace_root().join("corpus/manifest.toml")
}

/// The manifest's entries.
pub fn manifest_entries() -> Result<Vec<Entry>> {
    manifest::read(&manifest_path())
}

pub use fetch::cache_dir;
pub use fetch::cached as cached_source;

/// Runs the command.
pub fn run(mut args: Args) -> Result<bool> {
    let root = util::workspace_root();
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let all = args.flag("--all");
    let mut tags = Vec::new();
    while let Some(t) = args.value(&["--tag"])? {
        tags.push(t);
    }
    let max_size = args
        .parsed::<u64>(&["--max-size"])?
        .unwrap_or(fetch::DEFAULT_MAX_SIZE);
    let max = args.parsed::<usize>(&["--max"])?;
    let start = args.parsed::<usize>(&["--start"])?.unwrap_or(0);
    let engine = args.value(&["--engine"])?;
    let jobs = args.parsed::<usize>(&["-j", "--jobs"])?.unwrap_or(1).max(1);
    let timeout = args.parsed::<u64>(&["--timeout"])?;
    let dpi = args.parsed::<u32>(&["--dpi"])?.unwrap_or(150);
    let fresh_reference = args.flag("--fresh-reference");
    let keep = args.flag("--keep");
    let no_compat = args.flag("--no-compat");
    let results = args.value(&["--results"])?;
    let compare = args.value(&["--compare"])?;
    let save_baseline = args.flag("--save-baseline");
    let prelude = args.value(&["--prelude"])?;
    let reference = args.value(&["--reference"])?;
    if let Some(r) = &reference
        && !matches!(r.as_str(), "lualatex" | "pdflatex")
    {
        return Err(format!("--reference: {r} (known: lualatex, pdflatex)"));
    }
    let main = args.value(&["--main"])?;
    let name = args.value(&["--name"])?;
    let title = args.value(&["--title"])?;
    let extra_tags = args.value(&["--tags"])?;
    let no_check = args.flag("--no-check");
    let mut words = args.positional()?;
    if words.is_empty() {
        return Err(USAGE.into());
    }
    let command = words.remove(0);
    let select = |entries: Vec<Entry>| -> Vec<Entry> {
        entries
            .into_iter()
            .filter(|e| all || e.exclude.is_none())
            .filter(|e| words.is_empty() || words.iter().any(|w| util::wildcard_match(w, &e.name)))
            .filter(|e| e.has_tags(&tags))
            .collect()
    };
    let fetch_tools = ["curl", "sha256sum", "tar", "gzip", "unzip"];
    match command.as_str() {
        "list" => {
            let entries = select(manifest::read(&manifest_path())?);
            list(&entries);
            Ok(true)
        }
        "fetch" => {
            util::require_tools(&fetch_tools)?;
            let entries = select(manifest::read(&manifest_path())?);
            fetch_entries(&entries, max_size).map(|failed| failed.is_empty())
        }
        "run" => {
            util::require_tools(&["lualatex", "kpsewhich", "pdftoppm", "pdfinfo"])?;
            let entries = select(manifest::read(&manifest_path())?);
            if entries.is_empty() {
                return Err("no entries selected".into());
            }
            let missing: Vec<Entry> = entries
                .iter()
                .filter(|e| entry_dir(e).is_none())
                .cloned()
                .collect();
            if !missing.is_empty() {
                util::require_tools(&fetch_tools)?;
                fetch_entries(&missing, max_size)?;
            }
            let selected: Vec<(Entry, PathBuf)> = entries
                .into_iter()
                .filter_map(|e| entry_dir(&e).map(|d| (e, d)))
                .map(|(mut e, d)| {
                    e.prelude = prelude.clone();
                    // `--reference`: every entry against that engine, the
                    // candidate in its compatibility mode.
                    if let Some(r) = &reference {
                        e.engine = (r == "pdflatex").then(|| r.clone());
                    }
                    (e, d)
                })
                .collect();
            if selected.iter().any(|(e, _)| run::is_pdflatex(e)) {
                util::require_tools(&["pdflatex"])?;
            }
            let engine = engine
                .unwrap_or_else(|| root.join("target/release/retex").to_string_lossy().into());
            let engine = EngineCmd::parse(&engine, &cwd)?;
            engine.check_exists()?;
            let classic = engine.program_name().starts_with("lua");
            let baseline = match compare {
                Some(f) => Some(cwd.join(f)),
                // The baseline is of the documents as they are, against
                // their own reference; another of every entry against
                // pdflatex.
                None if prelude.is_none() && reference.as_deref() == Some("pdflatex") => {
                    Some(root.join("bench/corpus-pdflatex-baseline.json")).filter(|p| p.is_file())
                }
                None if prelude.is_some() || reference.is_some() => None,
                None => Some(root.join("bench/corpus-baseline.json")).filter(|p| p.is_file()),
            };
            let opts = run::RunOptions {
                extra_args: if classic || no_compat {
                    Vec::new()
                } else {
                    vec!["--compat=lualatex".into()]
                },
                candidate_fixpoint: classic,
                engine,
                jobs,
                timeout: Duration::from_secs(timeout.unwrap_or(600)),
                dpi,
                fresh_reference,
                keep,
                results: results
                    .map(|r| cwd.join(r))
                    .unwrap_or_else(|| root.join("target/corpus/results.json")),
                baseline,
                save_baseline,
            };
            run::run(&selected, &opts)
        }
        "add" => {
            util::require_tools(&fetch_tools)?;
            util::require_tools(&["lualatex", "kpsewhich", "pdfinfo"])?;
            let opts = add::AddOptions {
                main,
                name,
                title,
                tags: extra_tags
                    .map(|t| {
                        t.split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect()
                    })
                    .unwrap_or_default(),
                check: !no_check,
                jobs,
                max_size,
                timeout: Duration::from_secs(timeout.unwrap_or(600)),
            };
            if words.is_empty() {
                return Err(USAGE.into());
            }
            add::add(&words, &opts)
        }
        "recheck" => {
            util::require_tools(&fetch_tools)?;
            util::require_tools(&["lualatex", "kpsewhich", "pdfinfo"])?;
            let entries: Vec<Entry> = manifest::read(&manifest_path())?
                .into_iter()
                .filter(|e| {
                    words.is_empty() || words.iter().any(|w| util::wildcard_match(w, &e.name))
                })
                .filter(|e| e.has_tags(&tags))
                .collect();
            add::recheck(
                &entries,
                max_size,
                jobs,
                Duration::from_secs(timeout.unwrap_or(600)),
            )
        }
        "search" => {
            util::require_tools(&["curl"])?;
            let query = words.join(" ");
            if query.is_empty() {
                return Err(USAGE.into());
            }
            for p in fetch::arxiv_search(&query, max.unwrap_or(20), start)? {
                println!("{:18} {:10} {}  {}", p.id, p.category, p.published, p.title);
            }
            Ok(true)
        }
        "help" | "-h" | "--help" => {
            println!("{USAGE}");
            Ok(true)
        }
        other => Err(format!("unknown corpus command `{other}`\n\n{USAGE}")),
    }
}

fn list(entries: &[Entry]) {
    let cache = fetch::cache_dir();
    let width = entries.iter().map(|e| e.name.len()).max().unwrap_or(4);
    for e in entries {
        let fetched = e
            .source()
            .ok()
            .and_then(|s| fetch::cached(&cache, &s, &e.sha256))
            .is_some();
        println!(
            "{:width$}  {:7}  {}{}",
            e.name,
            if fetched { "fetched" } else { "-" },
            e.tags.join(","),
            e.exclude
                .as_deref()
                .map(|x| format!("  [excluded: {x}]"))
                .unwrap_or_default()
        );
    }
    println!(
        "{} entries; cache: {}",
        entries.len(),
        util::display_path(&cache)
    );
}

/// Downloads the entries that are not cached yet; returns the names of
/// those that failed.
pub fn fetch_entries(entries: &[Entry], max_size: u64) -> Result<Vec<String>> {
    let cache = fetch::cache_dir();
    let mut failed = Vec::new();
    let (mut fetched, mut cached) = (0, 0);
    for e in entries {
        if entry_dir(e).is_some() {
            cached += 1;
            continue;
        }
        println!("{}:", e.name);
        match ensure_entry(e, max_size) {
            Ok(dir) if dir.join(&e.main).is_file() => fetched += 1,
            Ok(_) => {
                println!("  main file {} missing from the archive", e.main);
                failed.push(e.name.clone());
            }
            Err(err) => {
                println!("  {err}");
                failed.push(e.name.clone());
            }
        }
    }
    println!(
        "fetch: {fetched} downloaded, {cached} already cached, {} failed{}; cache: {}",
        failed.len(),
        if failed.is_empty() {
            String::new()
        } else {
            format!(" ({})", failed.join(", "))
        },
        cache.display()
    );
    Ok(failed)
}

/// The archives of an entry: its source, then those of `also`.
fn entry_parts(e: &Entry) -> Result<Vec<(manifest::Source, String)>> {
    let mut parts = vec![(e.source()?, e.sha256.clone())];
    parts.extend(e.also_sources()?);
    Ok(parts)
}

/// The unpacked tree of an entry, if it is cached.
pub fn entry_dir(e: &Entry) -> Option<PathBuf> {
    let cache = fetch::cache_dir();
    if e.also.is_empty() {
        return fetch::cached(&cache, &e.source().ok()?, &e.sha256);
    }
    fetch::cached_merged(&cache, &e.name, &entry_parts(e).ok()?)
}

/// Downloads and unpacks an entry's archives unless they are cached;
/// returns its tree.
pub fn ensure_entry(e: &Entry, max_size: u64) -> Result<PathBuf> {
    let cache = fetch::cache_dir();
    if e.also.is_empty() {
        return fetch::ensure(&cache, &e.source()?, Some(&e.sha256), max_size).map(|(d, _)| d);
    }
    let next_to = std::path::Path::new(&e.main)
        .parent()
        .unwrap_or(std::path::Path::new(""));
    fetch::ensure_merged(&cache, &e.name, &entry_parts(e)?, next_to, max_size)
}
