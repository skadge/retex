//! `cargo xtask file-sizes`: a limit on the lines of each Rust file. A
//! file has [`LIMIT`] lines at most, but for the ones that were longer
//! when the check was added: `xtask/file-sizes.txt` has their own limits,
//! which `--update` lowers when a file has been split and never raises.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::util::{self, Args, Result};

/// The most lines of a file that is not in the list.
const LIMIT: usize = 2000;

/// The list, from the workspace root.
const LIST: &str = "xtask/file-sizes.txt";

const HEADER: &str = "\
# The most lines of the Rust files longer than 2000 lines, checked by
# `cargo xtask ci`. `cargo xtask file-sizes --update` lowers the limits of
# files that have become shorter; a limit is raised by hand, with the
# reason in the commit's message.
";

/// Runs the command: false if a file is over its limit.
pub fn run(mut args: Args) -> Result<bool> {
    let update = args.flag("--update");
    args.positional()?;
    let root = util::workspace_root();
    let list = root.join(LIST);
    let text = std::fs::read_to_string(&list).map_err(|e| format!("{LIST}: {e}"))?;
    let limits = parse(&text)?;
    let mut lines = BTreeMap::new();
    for dir in ["crates", "xtask"] {
        for path in util::files_with_extension(&root.join(dir), "rs") {
            let name = path
                .strip_prefix(&root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let text = std::fs::read(&path).map_err(|e| format!("{name}: {e}"))?;
            lines.insert(name, text.iter().filter(|&&b| b == b'\n').count());
        }
    }
    let over = over(&lines, &limits);
    for (name, n, limit) in &over {
        println!("{name} has {n} lines, over its limit of {limit}: split it ({LIST})");
    }
    if update {
        let mut out = HEADER.to_owned();
        for (name, limit) in lowered(&lines, &limits) {
            let _ = writeln!(out, "{limit:5} {name}");
        }
        std::fs::write(&list, out).map_err(|e| format!("{LIST}: {e}"))?;
    }
    Ok(over.is_empty())
}

/// The limits of the list.
fn parse(text: &str) -> Result<BTreeMap<String, usize>> {
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let (n, name) = l.trim().split_once(' ').unwrap_or((l, ""));
            let n = n.parse().map_err(|_| format!("{LIST}: bad line `{l}`"))?;
            Ok((name.trim().to_owned(), n))
        })
        .collect()
}

/// The files over their limits, with their lines and the limit.
fn over<'a>(
    lines: &'a BTreeMap<String, usize>,
    limits: &BTreeMap<String, usize>,
) -> Vec<(&'a str, usize, usize)> {
    lines
        .iter()
        .map(|(name, &n)| (&**name, n, limits.get(name).copied().unwrap_or(LIMIT)))
        .filter(|(_, n, limit)| n > limit)
        .collect()
}

/// The limits, lowered to the next hundred above the lines each file has
/// now; without the files that need none any more.
fn lowered(
    lines: &BTreeMap<String, usize>,
    limits: &BTreeMap<String, usize>,
) -> BTreeMap<String, usize> {
    limits
        .iter()
        .filter_map(|(name, &limit)| {
            let limit = limit.min(lines.get(name)?.next_multiple_of(100));
            (limit > LIMIT).then(|| (name.clone(), limit))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(v: &[(&str, usize)]) -> BTreeMap<String, usize> {
        v.iter().map(|(k, n)| ((*k).to_owned(), *n)).collect()
    }

    #[test]
    fn limits_only_go_down() {
        let limits =
            parse("# comment\n 3000 a.rs\n 2500 b.rs\n 2300 gone.rs\n 2200 c.rs\n").unwrap();
        let lines = map(&[
            ("a.rs", 3001),
            ("b.rs", 2320),
            ("c.rs", 1500),
            ("d.rs", 2001),
        ]);
        assert_eq!(
            over(&lines, &limits),
            [("a.rs", 3001, 3000), ("d.rs", 2001, 2000)]
        );
        assert_eq!(
            lowered(&lines, &limits),
            map(&[("a.rs", 3000), ("b.rs", 2400)])
        );
        assert!(parse("x y\n").is_err());
    }
}
