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

/// A host that finds files in the test data directory, then with
/// `kpsewhich` (for `plain.mp` and the ProfCollege macros).
struct TestHost;

impl Host for TestHost {
    fn find_file(&mut self, name: &str, mode: &str, _ftype: i32) -> Option<String> {
        let p = testdata().join(name);
        if !mode.starts_with('r') || p.exists() {
            return Some(p.to_string_lossy().into_owned());
        }
        kpsewhich(name)
    }
}

fn kpsewhich(name: &str) -> Option<String> {
    let out = std::process::Command::new("kpsewhich")
        .arg(name)
        .output()
        .ok()?;
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!path.is_empty()).then_some(path)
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
    check_file_after(name, "");
}

/// Compares the transcripts after the line that contains `marker`.
fn check_file_after(name: &str, marker: &str) {
    let after = |s: String| -> String {
        match s.lines().position(|l| l.contains(marker)) {
            Some(i) if !marker.is_empty() => s.lines().skip(i + 1).collect::<Vec<_>>().join("\n"),
            _ => s,
        }
    };
    let got = after(body(&run_file(name)));
    let want = after(body(&read(&format!("{name}.mplog"))));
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

/// String conversions (`decimal`, `scantokens`), linear equations and
/// their tracing, large and small products, `floor`, numbers kept from
/// a lower `numberprecision`.
#[test]
fn conversions_and_equations() {
    check_file("decimal_misc");
}

/// Sines and cosines (mpmathdecimal.w's Taylor series), angles, and the
/// path, transform and equation machinery on decimal numbers, at 34 and
/// 12 digits.
#[test]
fn geometry() {
    check_file("decimal_geom");
}

/// ProfCollege's calculator (`PfCCalculatrice.mp`, which
/// `\Calculatrice` runs with `numberprecision:=12` in the decimal
/// system), on top of `plain.mp`: `LCD` and the macros `**`, `tand`,
/// `arcsind`, `arccosd`, `arctand`. (No `endfig`: mpost 2.11 crashes
/// when it ships out a picture in the decimal system.) Skipped without a
/// TeX Live that has ProfCollege.
#[test]
fn profcollege_calculator() {
    if kpsewhich("PfCCalculatrice.mp").is_none() || kpsewhich("plain.mp").is_none() {
        eprintln!("PfCCalculatrice.mp or plain.mp not found: skipped");
        return;
    }
    // retex prints the names of files found with kpathsea differently.
    check_file_after("decimal_pfc", "PfCCalculatrice.mp");
}

/// retex's decimal numbers have at most 38 digits: a larger
/// `numberprecision` is reduced to 38, with an error (MetaPost accepts up
/// to 1000, and 1001 is out of range for both).
#[test]
fn precision_limit() {
    let mut mp = Mp::initialize(Options {
        mode: Mode::Decimal,
        ..Options::default()
    });
    let code = "numberprecision:=50; show numberprecision, 1/3; \
                numberprecision:=38; show 2/3; numberprecision:=1001; show numberprecision;";
    let log = String::from_utf8_lossy(&mp.execute(code.as_bytes()).log).into_owned();
    assert!(
        log.contains("! Precision 50 has been reduced to 38."),
        "{log}"
    );
    assert!(
        log.contains("This MetaPost keeps at most 38 digits"),
        "{log}"
    );
    let thirds = format!(">> 0.{}\n", "3".repeat(38));
    assert!(log.contains(&format!(">> 38\n{thirds}")), "{log}");
    assert!(
        log.contains(&format!(">> 0.{}7\n", "6".repeat(37))),
        "{log}"
    );
    assert!(
        log.contains("the allowed precision range is [2,1000]"),
        "{log}"
    );
}
