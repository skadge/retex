//! The decimal number system end to end (`numbersystem` "decimal",
//! `mpmathdecimal.w`), compared with what MetaPost 2.11 (`mpost -ini
//! -numbersystem=decimal -interaction=nonstopmode`, linked with decNumber)
//! logs for the same input.

use retex_mp::files::Host;
use retex_mp::number::Mode;
use retex_mp::{Mp, Options};

/// The test data directory.
fn testdata() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/testdata")
}

/// A host that finds files in the test data directory, then with kpathsea.
struct TestHost;

impl Host for TestHost {
    fn find_file(&mut self, name: &str, mode: &str, _ftype: i32) -> Option<String> {
        let p = testdata().join(name);
        (!mode.starts_with('r') || p.exists()).then(|| p.to_string_lossy().into_owned())
    }
}

fn read(name: &str) -> String {
    std::fs::read_to_string(testdata().join(name)).unwrap()
}

/// The transcript from the first line after the file is opened, without
/// the parenthesis that closes the file.
fn body(log: &str) -> String {
    let lines: Vec<&str> = log.lines().collect();
    let start = lines
        .iter()
        .position(|l| l.contains('(') && l.ends_with(".mp"))
        .map_or(0, |i| i + 1);
    let s = lines[start..].join("\n");
    let s = s.trim_end();
    s.strip_suffix(')').unwrap_or(s).trim_end().to_string()
}

fn run_file(name: &str) -> String {
    let mut mp = Mp::initialize(Options {
        mode: Mode::Decimal,
        job_name: Some(name.into()),
        host: Box::new(TestHost),
        ..Options::default()
    });
    // mpost's `half_error_line` and `max_print_line` (texmf.cnf); mplib's
    // are 44 and 100.
    mp.half_error_line = 50;
    mp.max_print_line = 79;
    let r = mp.execute(format!("input {name}").as_bytes());
    String::from_utf8_lossy(&r.log).into_owned()
}

fn check_file(name: &str) {
    let got = body(&run_file(name));
    let want = body(&read(&format!("{name}.mplog")));
    if got != want {
        for (i, (g, w)) in got.lines().zip(want.lines()).enumerate() {
            if g != w {
                panic!("{name}: line {}:\n got: {g}\nwant: {w}\n\n{got}", i + 1);
            }
        }
        assert_eq!(got, want, "{name}");
    }
}

/// Arithmetic, rounding and printing at 34 and fewer digits, the number
/// scanner's errors, huge and tiny numbers, overflow.
#[test]
fn arithmetic() {
    check_file("decimal_arith");
}

/// Sines and cosines (mpmathdecimal.w's Taylor series), angles, and the
/// path, transform and equation machinery on decimal numbers, at 34 and
/// 12 digits.
#[test]
fn geometry() {
    check_file("decimal_geom");
}
