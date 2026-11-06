//! The language end to end: chunks executed as mplib executes them,
//! compared with MetaPost 2.11's output on the same input.

use retex_mp::{Mp, Options};

fn run(code: &str) -> String {
    let mut mp = Mp::initialize(Options::default());
    let r = mp.execute(code.as_bytes());
    let mut s = String::from_utf8_lossy(&r.term).into_owned();
    s.push_str("\n--log--\n");
    s.push_str(&String::from_utf8_lossy(&r.log));
    s
}

#[test]
fn strings_macros_loops() {
    let out = run("message \"hello\"; def greet(expr s) = message s enddef; \
         greet(\"you\"); for s=\"a\",\"b\": message s; endfor; show \"x\"; \
         showtoken greet; string t; t = \"tee\"; show t; end");
    eprintln!("{out}");
    assert!(out.contains("hello"), "{out}");
}

#[test]
fn random_numbers() {
    let code = "randomseed:=42; show normaldeviate; show uniformdeviate 10; end";
    let run_in = |mode| {
        let mut mp = Mp::initialize(Options {
            mode,
            ..Options::default()
        });
        String::from_utf8_lossy(&mp.execute(code.as_bytes()).log).into_owned()
    };
    // mpost 2.11: `normaldeviate` first, then `uniformdeviate 10`.
    let scaled = run_in(retex_mp::number::Mode::Scaled);
    assert!(scaled.contains(">> 0.3803"), "{scaled}");
    let double = run_in(retex_mp::number::Mode::Double);
    assert!(double.contains(">> 0.63591943984973054"), "{double}");
}

/// A program found by fuzzing, run as one chunk (its lines joined), in
/// number system `mode`, with plain.mp from TeX Live when it inputs it.
/// None, and the test is skipped, when it inputs plain.mp and kpsewhich
/// does not find it (no TeX Live, as under Wine).
fn run_fuzz_input(name: &str, mode: retex_mp::number::Mode) -> Option<String> {
    fn plain_mp() -> Option<String> {
        let out = std::process::Command::new("kpsewhich")
            .arg("plain.mp")
            .output()
            .ok()?;
        let p = String::from_utf8(out.stdout).ok()?;
        Some(p.trim().to_owned()).filter(|p| !p.is_empty())
    }
    struct Plain;
    impl retex_mp::files::Host for Plain {
        fn find_file(&mut self, name: &str, mode: &str, _ftype: i32) -> Option<String> {
            if !mode.starts_with('r') || name.trim_end_matches(".mp") != "plain" {
                return None;
            }
            plain_mp()
        }
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/fuzz")
        .join(name);
    let code: Vec<u8> = std::fs::read(path)
        .unwrap()
        .split(|&b| b == b'\n')
        .flat_map(|l| l.iter().copied().chain([b' ']))
        .collect();
    if code.windows(11).any(|w| w == b"input plain") && plain_mp().is_none() {
        eprintln!("skipped: {name} inputs plain.mp, which kpsewhich does not find");
        return None;
    }
    let mut mp = Mp::initialize(Options {
        mode,
        interaction: 1,
        host: Box::new(Plain),
        ..Options::default()
    });
    let r = mp.execute(&code);
    Some(String::from_utf8_lossy(&r.log).into_owned())
}

/// Dividing a dependency by 2^n when its first terms vanish read the
/// list's head as a dependency node (a panic); it runs to its end.
#[test]
fn fuzz_divide_dependency_by_2_n() {
    let Some(log) = run_fuzz_input("divide-by-2n.mp", retex_mp::number::Mode::Double) else {
        return;
    };
    assert!(!log.contains("can't happen"), "{log}");
}

/// make_fraction by 0 in the scaled system panicked; it is a confusion,
/// as in mpost (-ini): after the errors before it, "I can't go on
/// meeting you like this".
#[test]
fn fuzz_fraction_by_zero_is_a_confusion() {
    let Some(log) = run_fuzz_input("fraction-by-zero.mp", retex_mp::number::Mode::Scaled) else {
        return;
    };
    assert!(log.contains("I can't go on meeting you like this"), "{log}");
}

/// A subpath of a cycle with huge times goes round it that many times
/// (mpost runs out of memory): a capacity error, not the process's
/// memory.
#[test]
fn fuzz_subpath_round_a_cycle_is_a_capacity_error() {
    let Some(log) = run_fuzz_input("subpath-round-a-cycle.mp", retex_mp::number::Mode::Double)
    else {
        return;
    };
    assert!(
        log.contains("MetaPost capacity exceeded, sorry [path size="),
        "{log}"
    );
}

/// An arc length in the decimal system whose bisection never met its
/// test recursed until the stack overflowed (mpost crashes too); the
/// recursion is limited.
#[test]
fn fuzz_arc_test_depth_is_limited() {
    // It runs to its end (a stack overflow aborts the test).
    let Some(log) = run_fuzz_input("arc-test-depth.mp", retex_mp::number::Mode::Decimal) else {
        return;
    };
    assert!(!log.is_empty());
}

/// The subscript equal to the largest number was the collective
/// subscript `x[]` (the end of the search for a subscript), and an
/// equation on it ended in a null node (mpost crashes); it is a
/// subscript of its own.
#[test]
fn fuzz_subscript_largest_number() {
    let Some(log) = run_fuzz_input("subscript-largest.mp", retex_mp::number::Mode::Scaled) else {
        return;
    };
    assert!(log.contains(">> U\n>> 3"), "{log}");
}

/// An infinite subscript (the double system) ran past the end of the
/// subscript list.
#[test]
fn fuzz_subscript_infinite() {
    let Some(log) = run_fuzz_input("subscript-infinite.mp", retex_mp::number::Mode::Double) else {
        return;
    };
    assert!(log.contains(">> U\n>> x2\n>> 3"), "{log}");
}
