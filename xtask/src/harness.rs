//! What the differential harnesses share: a queue of cases on several
//! threads, the options of `cargo xtask bib` and `cargo xtask index`, and
//! the comparison of their results with a baseline.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;

use crate::corpus;
use crate::util::{self, Args, Result};

/// `f` applied to each item (with its position), on `jobs` threads. The
/// items are started in their order, and the results are in it.
pub fn parallel<T: Sync, R: Send>(
    items: &[T],
    jobs: usize,
    f: impl Fn(usize, &T) -> R + Sync,
) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let results = Mutex::new(Vec::with_capacity(items.len()));
    std::thread::scope(|s| {
        for _ in 0..jobs.max(1) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(i) else { break };
                    let r = f(i, item);
                    results.lock().expect("results").push((i, r));
                }
            });
        }
    });
    let mut results = results.into_inner().expect("results");
    results.sort_by_key(|(i, _)| *i);
    results.into_iter().map(|(_, r)| r).collect()
}

/// The directory of a harness: the environment variable `var`, else
/// `name` in the corpus cache.
pub fn cache_root(var: &str, name: &str) -> PathBuf {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| corpus::cache_dir().join(name))
}

/// The program and its arguments of a candidate given on the command
/// line.
pub fn command_words(spec: &str, cwd: &Path) -> Result<Vec<String>> {
    let e = util::EngineCmd::parse(spec, cwd)?;
    e.check_exists()?;
    Ok(std::iter::once(e.program).chain(e.args).collect())
}

/// The options that `bib` and `index` share.
pub struct Settings {
    /// The directory the command was started in.
    pub cwd: PathBuf,
    /// `-j`: how many cases run at the same time.
    pub jobs: usize,
    /// `--self`: the candidate is the reference program.
    pub self_test: bool,
    /// `--fresh`: the reference program runs again.
    pub fresh: bool,
    /// `--keep`: the directories of failing cases stay.
    pub keep: bool,
    /// `--results`.
    results: PathBuf,
    /// `--compare`.
    compare: Option<PathBuf>,
    /// `--save-baseline`.
    save_baseline: bool,
    /// The baseline in the repository.
    baseline: PathBuf,
}

impl Settings {
    /// Takes the options of the harness `name` from `args`.
    pub fn parse(args: &mut Args, name: &str) -> Result<Settings> {
        let root = util::workspace_root();
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        Ok(Settings {
            jobs: args.parsed::<usize>(&["-j", "--jobs"])?.unwrap_or(2).max(1),
            self_test: args.flag("--self"),
            fresh: args.flag("--fresh"),
            keep: args.flag("--keep"),
            results: args
                .value(&["--results"])?
                .map(|r| cwd.join(r))
                .unwrap_or_else(|| root.join(format!("target/{name}/results.json"))),
            compare: args.value(&["--compare"])?.map(|c| cwd.join(c)),
            save_baseline: args.flag("--save-baseline"),
            baseline: root.join(format!("bench/{name}-baseline.json")),
            cwd,
        })
    }

    /// Writes the results `doc` (as the baseline with `--save-baseline`),
    /// and compares the records (the id, the status and the note of each
    /// case) with the baseline: whether no case that passed fails.
    pub fn finish<'a>(
        self,
        doc: &Value,
        records: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
    ) -> Result<bool> {
        let out = if self.save_baseline {
            &self.baseline
        } else {
            &self.results
        };
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        util::write_json(out, doc)?;
        println!("results written to {}", util::display_path(out));
        if self.save_baseline {
            return Ok(true);
        }
        let baseline = self.compare.or(Some(self.baseline).filter(|p| p.is_file()));
        Ok(util::gate(records, baseline.as_deref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_are_in_the_items_order() {
        let items: Vec<usize> = (0..200).collect();
        let doubled = parallel(&items, 7, |i, x| {
            assert_eq!(i, *x);
            2 * x
        });
        assert_eq!(doubled, items.iter().map(|x| 2 * x).collect::<Vec<_>>());
        assert!(parallel(&[] as &[u8], 3, |_, x| *x).is_empty());
    }
}
