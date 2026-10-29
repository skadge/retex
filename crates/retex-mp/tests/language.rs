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
