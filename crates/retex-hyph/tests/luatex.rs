//! Differential tests against LuaTeX.
//!
//! Each suite is a `tests/data/<suite>.spec` file describing a language and
//! test words; `tests/data/<suite>.ref` holds LuaTeX's results, produced by
//! `tests/luatex/gen.lua` (run inside `luatex --ini`, using LuaTeX's own
//! `\patterns`, `lang.patterns`, `lang.hyphenation` and `lang.hyphenate`).
//!
//! * `matches_luatex_reference` checks retex against the committed
//!   references. It always runs (suites that need TeX Live files, like
//!   `hyphen.tex`, are skipped if `kpsewhich` cannot find them).
//! * `references_are_current` regenerates the references with the
//!   installed `luatex` and compares them with the committed ones; it is
//!   skipped when `luatex` is not installed. Set `RETEX_HYPH_BLESS=1` to
//!   write the regenerated files into `tests/data` instead.
//!
//! Spec format, one command per line (`#` starts a comment line):
//!
//! | command | meaning |
//! |---|---|
//! | `patterns-tex FILE` | `\input FILE` at the TeX level (must come first) |
//! | `hj CHARS` | hj code of each char = itself |
//! | `hjmap FROM TO` | hj code of `FROM[i]` = `TO[i]` |
//! | `hjlen C N` | hj code of `C` = `N` (a length, 1–32) |
//! | `patterns TEXT` | one `lang.patterns` call |
//! | `exceptions TEXT` | one `lang.hyphenation` call |
//! | `hmin N` | `lang.hyphenationmin` |
//! | `test LM RM WORD...` | hyphenate words with these minima |
//! | `test-file LM RM FILE` | the same, one word per line of `FILE` |
//!
//! A `.ref` line is `LM RM WORD RESULT`, where `RESULT` is the word with
//! `-` for an ordinary discretionary and `{pre}{post}{replace}` otherwise.

use std::path::{Path, PathBuf};
use std::process::Command;

use retex_hyph::files::extract_tex_hyphenation;
use retex_hyph::{BreakKind, Language, LanguageView, Outcome};

const SUITES: &[&str] = &[
    "en-us", "de-synth", "fr-synth", "exc", "sem", "len", "astral", "random",
];

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data")
}

fn chars(s: &str) -> Vec<u32> {
    s.chars().map(|c| c as u32).collect()
}

fn kpsewhich(name: &str) -> Option<PathBuf> {
    let out = Command::new("kpsewhich").arg(name).output().ok()?;
    let p = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!p.is_empty()).then(|| PathBuf::from(p))
}

/// One hyphenation case of a suite, with the language state it runs in.
struct Case {
    step: usize,
    lm: u32,
    rm: u32,
    word: String,
}

/// A suite: the language after each state-changing step, and the cases.
struct Suite {
    states: Vec<Language>,
    cases: Vec<Case>,
}

/// Interprets a spec. Returns `None` if a TeX Live file is missing.
fn load(suite: &str) -> Option<Suite> {
    let spec = std::fs::read_to_string(data_dir().join(format!("{suite}.spec"))).unwrap();
    let mut l = Language::new();
    let mut states = Vec::new();
    let mut cases = Vec::new();
    let mut dirty = true;
    for line in spec.lines() {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
        let mut push_case = |l: &Language, lm: &str, rm: &str, w: &str, dirty: &mut bool| {
            if *dirty {
                states.push(l.clone());
                *dirty = false;
            }
            cases.push(Case {
                step: states.len() - 1,
                lm: lm.parse().unwrap(),
                rm: rm.parse().unwrap(),
                word: w.to_owned(),
            });
        };
        match cmd {
            "patterns-tex" => {
                let path = kpsewhich(rest)?;
                let text = std::fs::read_to_string(path).unwrap();
                let tex = extract_tex_hyphenation(&text);
                for p in &tex.patterns {
                    l.add_patterns(p);
                }
                // TeX-level \hyphenation in a language without hj codes keys
                // with the \lccodes (INITEX: A-Z -> a-z).
                let lc = |c: u32| match char::from_u32(c) {
                    Some(ch) if ch.is_ascii_alphabetic() => ch.to_ascii_lowercase() as u32,
                    _ => 0,
                };
                for e in &tex.exceptions {
                    l.add_exceptions_with(e, &lc).unwrap();
                }
            }
            "hj" => {
                for c in rest.chars() {
                    l.set_hj_code(c as u32, c as u32);
                }
            }
            "hjmap" => {
                let (from, to) = rest.split_once(' ').unwrap();
                for (a, b) in from.chars().zip(to.chars()) {
                    l.set_hj_code(a as u32, b as u32);
                }
            }
            "hjlen" => {
                let (c, n) = rest.split_once(' ').unwrap();
                l.set_hj_code(c.chars().next().unwrap() as u32, n.parse().unwrap());
            }
            "patterns" => l.add_patterns(rest),
            "exceptions" => l.add_exceptions(rest).unwrap(),
            "hmin" => l.settings.hyphenation_min = rest.parse().unwrap(),
            "test" => {
                let mut it = rest.split_whitespace();
                let (lm, rm) = (it.next().unwrap(), it.next().unwrap());
                for w in it {
                    push_case(&l, lm, rm, w, &mut dirty);
                }
            }
            "test-file" => {
                let mut it = rest.split_whitespace();
                let (lm, rm, file) = (it.next().unwrap(), it.next().unwrap(), it.next().unwrap());
                let words = std::fs::read_to_string(data_dir().join(file)).unwrap();
                for w in words.lines().filter(|w| !w.is_empty()) {
                    push_case(&l, lm, rm, w, &mut dirty);
                }
            }
            other => panic!("unknown spec command {other}"),
        }
        if !matches!(cmd, "test" | "test-file") {
            dirty = true;
        }
    }
    Some(Suite { states, cases })
}

/// Hyphenates `word` (unmapped characters) the way the engine would: map
/// through the hj codes, pass lengths for hj codes 1–32, and render the
/// result like the generator.
fn render(
    word: &str,
    hj: impl Fn(u32) -> u32,
    hyph: impl FnOnce(&[u32], Option<&[u8]>, &mut Vec<usize>) -> Option<Vec<(usize, String, usize)>>,
) -> String {
    let raw = chars(word);
    let mut mapped = Vec::with_capacity(raw.len());
    let mut lens = Vec::with_capacity(raw.len());
    for &c in &raw {
        let h = hj(c);
        assert!(h != 0, "test word {word:?} has a character without hj code");
        if h <= 32 {
            mapped.push(c);
            lens.push(h as u8);
        } else {
            mapped.push(h);
            lens.push(0);
        }
    }
    let lens = lens.iter().any(|&x| x != 0).then_some(lens.as_slice());
    let mut out = Vec::new();
    // Breaks as (position, text, covered characters).
    let breaks: Vec<(usize, String, usize)> = match hyph(&mapped, lens, &mut out) {
        Some(b) => b,
        None => out.iter().map(|&p| (p, "-".to_owned(), 0)).collect(),
    };
    let mut s = String::new();
    let mut i = 0;
    let mut bi = 0;
    let wc: Vec<char> = word.chars().collect();
    while i <= wc.len() {
        while bi < breaks.len() && breaks[bi].0 == i {
            s.push_str(&breaks[bi].1);
            i += breaks[bi].2;
            bi += 1;
        }
        if i < wc.len() {
            s.push(wc[i]);
        }
        i += 1;
    }
    s
}

fn exception_breaks(outcome: Outcome<'_>) -> Option<Vec<(usize, String, usize)>> {
    let Outcome::Exception(e) = outcome else {
        return None;
    };
    let text = |c: retex_hyph::Chars<'_>| c.iter().filter_map(char::from_u32).collect::<String>();
    Some(
        e.breaks()
            .map(|b| match b.kind {
                BreakKind::Hyphen => (b.position, "-".to_owned(), 0),
                BreakKind::Discretionary {
                    pre, post, replace, ..
                } => (
                    b.position,
                    format!("{{{}}}{{{}}}{{{}}}", text(pre), text(post), text(replace)),
                    replace.len(),
                ),
            })
            .collect(),
    )
}

fn run_owned(l: &Language, c: &Case) -> String {
    render(
        &c.word,
        |x| l.hj_code(x),
        |w, lens, out| {
            let o = match lens {
                Some(lens) => l.hyphenate_with_lengths_into(w, lens, c.lm, c.rm, out),
                None => l.hyphenate_into(w, c.lm, c.rm, out),
            };
            exception_breaks(o)
        },
    )
}

fn run_view(v: &LanguageView<'_>, c: &Case) -> String {
    render(
        &c.word,
        |x| v.hj_code(x),
        |w, lens, out| {
            let o = match lens {
                Some(lens) => v.hyphenate_with_lengths_into(w, lens, c.lm, c.rm, out),
                None => v.hyphenate_into(w, c.lm, c.rm, out),
            };
            exception_breaks(o)
        },
    )
}

fn read_ref(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn matches_luatex_reference() {
    let mut failures = Vec::new();
    let mut total = 0;
    for suite in SUITES {
        let Some(s) = load(suite) else {
            eprintln!("{suite}: TeX Live file not found; skipping suite");
            continue;
        };
        let refs = read_ref(&data_dir().join(format!("{suite}.ref")));
        assert_eq!(refs.len(), s.cases.len(), "{suite}: reference out of date");
        for (c, r) in s.cases.iter().zip(&refs) {
            let mut f = r.splitn(4, ' ');
            let (lm, rm, word, expected) = (f.next(), f.next(), f.next(), f.next().unwrap_or(""));
            assert_eq!(
                (lm, rm, word),
                (
                    Some(c.lm.to_string().as_str()),
                    Some(c.rm.to_string().as_str()),
                    Some(c.word.as_str())
                ),
                "{suite}: reference out of date"
            );
            total += 1;
            let got = run_owned(&s.states[c.step], c);
            if got != expected {
                failures.push(format!(
                    "{suite}: {} {} {}: luatex {expected}, retex {got}",
                    c.lm, c.rm, c.word
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {total} cases differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn serialized_view_matches_owned() {
    for suite in SUITES {
        let Some(s) = load(suite) else { continue };
        let bytes: Vec<Vec<u8>> = s.states.iter().map(Language::to_bytes).collect();
        let backs: Vec<Language> = bytes
            .iter()
            .map(|b| LanguageView::new(b).unwrap().to_language())
            .collect();
        for c in &s.cases {
            let l = &s.states[c.step];
            let v = LanguageView::new(&bytes[c.step]).unwrap();
            // A loaded format re-reads all patterns in one call.
            if l.pattern_calls() <= 1 {
                assert_eq!(run_view(&v, c), run_owned(l, c), "{suite}: {}", c.word);
            }
            assert_eq!(
                run_owned(&backs[c.step], c),
                run_view(&v, c),
                "{suite}: {}",
                c.word
            );
        }
    }
}

#[test]
fn references_are_current() {
    if Command::new("luatex").arg("--version").output().is_err() {
        eprintln!("luatex not installed; skipping reference regeneration");
        return;
    }
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let bless = std::env::var_os("RETEX_HYPH_BLESS").is_some();
    let work = std::env::temp_dir().join(format!("retex-hyph-gen-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let suites: Vec<&str> = SUITES
        .iter()
        .copied()
        .filter(|s| *s != "en-us" || kpsewhich("hyphen.tex").is_some())
        .collect();
    let status = Command::new("luatex")
        .current_dir(&work)
        .env("GEN_LUA", crate_dir.join("tests/luatex/gen.lua"))
        .env("SPEC_DIR", data_dir())
        .env("SUITES", suites.join(" "))
        .args(["--ini", "--interaction=nonstopmode"])
        .arg(crate_dir.join("tests/luatex/gen.tex"))
        .output()
        .expect("running luatex");
    assert!(
        status.status.success(),
        "luatex failed:\n{}",
        String::from_utf8_lossy(&status.stdout)
    );
    for suite in suites {
        let name = format!("{suite}.ref");
        if bless {
            std::fs::copy(work.join(&name), data_dir().join(&name)).unwrap();
        } else {
            assert_eq!(
                read_ref(&work.join(&name)),
                read_ref(&data_dir().join(&name)),
                "{name} differs from luatex's output; rerun with RETEX_HYPH_BLESS=1"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&work);
}
