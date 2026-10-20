//! `cargo xtask latex2e` and `cargo xtask l3`: the LaTeX team's l3build
//! regression suites (`latex3/latex2e`: kernel and required packages;
//! `latex3/latex3`: expl3 and its packages) with the candidate engine.
//!
//! Each repository is cloned into `target/<suite>` at the commit pinned in
//! `xtask/<suite>.lock`, which also lists the l3build modules (directories
//! with a `build.lua`) to test. Both repositories are pinned to the release
//! that matches the installed TeX Live, so that the baseline is clean.
//!
//! # Tests
//!
//! For each module, the configurations are the module's `checkconfigs`
//! (default: `build`, the module's own `build.lua`). A configuration takes
//! part if luatex is among its `checkengines`: the configuration file's,
//! else the module's, else the repository's default in `build-config.lua`.
//! Its tests are the `.lvt`/`.pvt` files of its `testfiledir` (default
//! `testfiles`), less the documented `excludetests`, or only the
//! `includetests` when given. These settings are read from the Lua files
//! with patterns (assignments at the start of a line), not by running them.
//! Every test runs as `l3build check [-c CONFIG] -e luatex NAME` in the
//! module's directory of a worker mirror (see [`crate::l3build`]).
//!
//! # Engine override
//!
//! Both repositories build their own LaTeX formats in the sandbox before
//! the tests: their `build.lua` runs `luahbtex -etex -ini lualatex.ini`
//! (latex2e, from the unpacked kernel sources) or `luatex -etex -ini`
//! (latex3, which also replaces the `specialformats` table). The tests
//! then run `luahbtex --fmt=lualatex` with the format in the test
//! directory. So the engine is substituted through `PATH`: the wrappers
//! `target/<suite>-work/bin/luahbtex` and `luatex` run the candidate for
//! both the format build and the tests, or the installed programs for
//! `--baseline`.
//!
//! `build-config.lua` of both repositories asks git for the branch name to
//! tell releases from development versions; the worker mirrors have no
//! `.git`, so the documented GitHub Actions variables `GITHUB_REF_TYPE=branch`
//! and `GITHUB_REF_NAME=main` answer instead (the release branch).

use std::fs;
use std::path::Path;

use regex::Regex;
use serde_json::json;

use crate::l3build::{self, EngineSetup, Lock, Suite, Test};
use crate::util::{self, Args, Result};

/// Runs `cargo xtask latex2e` or `cargo xtask l3` (`suite`).
pub fn run(suite: &'static str, args: Args) -> Result<bool> {
    let usage = format!(
        "usage: cargo xtask {suite} [--engine CMD] [--baseline] [--filter REGEX] \
         [-j N] [--timeout SECS] [--list] [--tl YEAR]"
    );
    let opts = l3build::parse_common(args, &usage)?;
    util::require_tools(&["git", "l3build", "texlua", "timeout", "luatex", "luahbtex"])?;
    let root = util::workspace_root();
    let name = opts.variant(suite);
    let lock = Lock::read(&root.join(format!("xtask/{name}.lock")))?;
    let (repository, commit) = (lock.repository()?, lock.commit()?);
    let checkout = root.join(format!("target/{name}"));
    l3build::ensure_checkout(&checkout, &repository, &commit)?;
    let modules: Vec<String> = lock
        .get("modules")?
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let tests = discover_tests(&checkout, &modules)?;
    let mut meta = serde_json::Map::new();
    meta.insert("repository".into(), json!(repository));
    meta.insert("commit".into(), json!(commit));
    meta.insert("release".into(), json!(lock.get("release")?));
    let suite = Suite {
        command: suite,
        name,
        checkout,
        commit,
        meta,
        tests,
        setup: EngineSetup::PathWrappers,
        env: vec![
            ("GITHUB_REF_TYPE".into(), "branch".into()),
            ("GITHUB_REF_NAME".into(), "main".into()),
        ],
        extra_files: Vec::new(),
        chunk: 25,
        rerun_across_configs: false,
        preinstall: if suite == "l3" {
            vec!["l3kernel".into(), "l3backend".into()]
        } else {
            Vec::new()
        },
    };
    l3build::run(suite, opts)
}

/// Removes Lua comments (`--` to the end of the line, and `--[[ ... ]]`).
pub(crate) fn strip_comments(text: &str) -> String {
    let block = Regex::new(r"(?s)--\[(=*)\[.*?\]\]").expect("valid regex");
    let text = block.replace_all(text, "");
    let line = Regex::new(r"--[^\n]*").expect("valid regex");
    line.replace_all(&text, "").into_owned()
}

/// The strings of a table assigned to `var` at the start of a line
/// (`var = {"a", "b"}`, also `var = var or {...}` over several lines).
pub(crate) fn lua_list(text: &str, var: &str) -> Option<Vec<String>> {
    let re = Regex::new(&format!(
        r"(?m)^[ \t]*{}[ \t]*=[\s]*(?:{}[\s]+or[\s]*)?\{{([^}}]*)\}}",
        regex::escape(var),
        regex::escape(var)
    ))
    .expect("valid regex");
    let body = re.captures(text)?.get(1)?.as_str().to_string();
    let item = Regex::new(r#""([^"]*)""#).expect("valid regex");
    Some(
        item.captures_iter(&body)
            .map(|c| c[1].to_string())
            .collect(),
    )
}

/// The string assigned to `var` at the start of a line.
pub(crate) fn lua_string_var(text: &str, var: &str) -> Option<String> {
    let re = Regex::new(&format!(
        r#"(?m)^[ \t]*{}[ \t]*=[ \t]*"([^"]*)""#,
        regex::escape(var)
    ))
    .expect("valid regex");
    Some(re.captures(text)?[1].to_string())
}

pub(crate) fn read_lua(path: &Path) -> Result<String> {
    fs::read_to_string(path)
        .map(|t| strip_comments(&t))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Lists the luatex tests of the modules (see the module documentation).
fn discover_tests(checkout: &Path, modules: &[String]) -> Result<Vec<Test>> {
    let defaults = read_lua(&checkout.join("build-config.lua"))?;
    let default_engines =
        lua_list(&defaults, "checkengines").ok_or("build-config.lua: no checkengines")?;
    let mut tests = Vec::new();
    for module in modules {
        let dir = checkout.join(module);
        let build = read_lua(&dir.join("build.lua"))?;
        let configs = lua_list(&build, "checkconfigs").unwrap_or_else(|| vec!["build".into()]);
        for config in configs {
            let config = config.strip_suffix(".lua").unwrap_or(&config).to_string();
            let text = if config == "build" {
                build.clone()
            } else {
                read_lua(&dir.join(format!("{config}.lua")))?
            };
            let setting = |f: &dyn Fn(&str) -> Option<Vec<String>>| f(&text).or_else(|| f(&build));
            let engines = setting(&|t| lua_list(t, "checkengines"))
                .unwrap_or_else(|| default_engines.clone());
            if !engines.iter().any(|e| e == "luatex") {
                continue;
            }
            let testfiledir = lua_string_var(&text, "testfiledir")
                .or_else(|| lua_string_var(&build, "testfiledir"))
                .unwrap_or_else(|| "testfiles".into());
            let testfiledir = testfiledir.trim_start_matches("./");
            if testfiledir.is_empty() || !dir.join(testfiledir).is_dir() {
                continue;
            }
            let include = setting(&|t| lua_list(t, "includetests"));
            let exclude = setting(&|t| lua_list(t, "excludetests")).unwrap_or_default();
            for name in l3build::list_tests(&dir.join(testfiledir))? {
                let matches = |pats: &[String]| pats.iter().any(|p| util::wildcard_match(p, &name));
                if include.as_ref().is_some_and(|i| !matches(i)) || matches(&exclude) {
                    continue;
                }
                tests.push(Test {
                    module: module.clone(),
                    config: config.clone(),
                    writes: l3build::written_files(&dir.join(testfiledir), &name),
                    name,
                });
            }
        }
    }
    Ok(tests)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lua_lists() {
        let text = strip_comments(
            "checkengines = checkengines\n  or {\"pdftex\", -- x\n \"luatex\"}\n\
             checkconfigs = {\"build\", \"config-TU.lua\"}\n  testfiledir = \"./t\"\n",
        );
        assert_eq!(
            lua_list(&text, "checkengines").unwrap(),
            vec!["pdftex", "luatex"]
        );
        assert_eq!(
            lua_list(&text, "checkconfigs").unwrap(),
            vec!["build", "config-TU.lua"]
        );
        assert_eq!(lua_string_var(&text, "testfiledir").unwrap(), "./t");
        assert!(lua_list(&text, "includetests").is_none());
    }

    #[test]
    fn lock_files_parse() {
        for suite in ["latex2e", "l3"] {
            let lock =
                Lock::read(&util::workspace_root().join(format!("xtask/{suite}.lock"))).unwrap();
            assert_eq!(lock.commit().unwrap().len(), 40);
            assert!(!lock.get("modules").unwrap().is_empty());
        }
    }
}
