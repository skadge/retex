//! Font metrics end to end: reading TFM files for `infont`, `fontsize`
//! and `charexists`, and the TFM file written for `fontmaking`, compared
//! with what MetaPost 2.11 (`mpost -ini`, scaled and
//! `-numbersystem=double`) logs and writes for the same input.

use retex_mp::files::Host;
use retex_mp::number::Mode;
use retex_mp::{Mp, Options};

/// The test data directory.
fn testdata() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/testdata")
}

/// A host that finds files in the test data directory. The names it
/// gives are relative to the crate (the tests' working directory), so
/// that the transcript does not depend on where the repository is: a
/// long path wraps the line that opens the file anywhere in its name.
struct TestHost;

impl Host for TestHost {
    fn find_file(&mut self, name: &str, mode: &str, _ftype: i32) -> Option<String> {
        let p = testdata().join(name);
        let short = std::path::Path::new("src/testdata").join(name);
        (!mode.starts_with('r') || p.exists()).then(|| short.to_string_lossy().into_owned())
    }
}

fn new_mp(mode: Mode, job: &str) -> Mp {
    let mut mp = Mp::initialize(Options {
        mode,
        job_name: Some(job.into()),
        host: Box::new(TestHost),
        ..Options::default()
    });
    mp.math.fused = true;
    mp
}

fn read(name: &str) -> String {
    std::fs::read_to_string(testdata().join(name)).unwrap()
}

/// The transcript from the first line after the file is opened, without
/// the parenthesis that closes the file. (A long path wraps the line that
/// opens it, so only its end is looked for.)
fn body(log: &str) -> String {
    let lines: Vec<&str> = log.lines().collect();
    let start = lines
        .iter()
        .position(|l| l.ends_with(".mp") && !l.starts_with("**"))
        .map_or(0, |i| i + 1);
    let s = lines[start..].join("\n");
    let s = s.trim_end();
    s.strip_suffix(')').unwrap_or(s).trim_end().to_string()
}

fn run_file(mode: Mode, name: &str) -> (Mp, String) {
    let mut mp = new_mp(mode, name);
    let r = mp.execute(format!("input {name}").as_bytes());
    let log = String::from_utf8_lossy(&r.log).into_owned();
    (mp, log)
}

#[test]
fn reading_scaled() {
    let (_, log) = run_file(Mode::Scaled, "fonts_read");
    assert_eq!(body(&log), body(&read("fonts_read.mplog")));
}

#[test]
fn reading_double() {
    let (_, log) = run_file(Mode::Double, "fonts_read");
    assert_eq!(body(&log), body(&read("fonts_read_double.mplog")));
}

/// The transcript of `fonts_tfm.mp` as mpost writes it, without the
/// memory statistics of `tracingstats` (which the library does not keep).
fn tfm_log_wanted() -> String {
    let log = body(&read("fonts_tfm.mplog"));
    let i = log.find("\n \nHere is how much").unwrap();
    let j = log[i..].find("stack positions out of").unwrap() + i;
    let k = log[j..].find('\n').unwrap() + j;
    format!("{}{}", &log[..i], &log[k..])
}

/// Runs `fonts_tfm.mp` (`charlist`, `ligtable`, `extensible`,
/// `headerbyte`, `fontdimen`, with errors), and compares the transcript
/// and the TFM file written with mpost's.
fn tfm_run(mode: Mode, tfm: &str) {
    let (mp, log) = run_file(mode, "fonts_tfm");
    assert_eq!(body(&log), tfm_log_wanted());
    let (name, data) = mp.written_files.last().cloned().unwrap();
    assert_eq!(name, "fonts_tfm.tfm");
    assert_eq!(data, std::fs::read(testdata().join(tfm)).unwrap());
}

#[test]
fn writing_scaled() {
    tfm_run(Mode::Scaled, "fonts_tfm.tfm");
}

#[test]
fn writing_double() {
    tfm_run(Mode::Double, "fonts_tfm_double.tfm");
}

/// `fonts_chars.mp`, with the work of `shipout` on the font metrics done
/// directly (pictures are not shipped out here): 300 characters, too many
/// distinct dimensions for the TFM format, perturbed to fit.
fn chars_run(mode: Mode, mplog: &str, tfm: &str) {
    let mut mp = new_mp(mode, "fonts_chars");
    let mut log = Vec::new();
    let r = mp.execute(b"delimiters (); tracingonline:=1; fontmaking:=1; designsize:=12;");
    log.extend(r.log);
    let mut ch = |c: i32, w: &str, h: &str, d: &str, i: &str| {
        let s = format!("charcode:={c}; charwd:={w}; charht:={h}; chardp:={d}; charic:={i};");
        log.extend(mp.execute(s.as_bytes()).log);
        mp.store_width_info(c.rem_euclid(256));
    };
    for k in 0..300 {
        ch(
            k,
            &format!("3+{k}/7"),
            &format!("5+{k}/5"),
            &format!("{k}/9"),
            &format!("{k}/13"),
        );
    }
    ch(65, "5", "7", "2", "0.5");
    ch(66, "5", "7", "0", "0");
    ch(300, "6", "0", "0", "0");
    ch(-3, "4.5", "1", "1", "0");
    let r = mp.execute(
        b"show charexists 65, charexists 67, charexists 44, charexists 253; \
          ligtable \"A\": \"B\" kern 0.5; charlist \"0\": \"1\": \"2\"; \
          fontdimen 2: 3.5; end",
    );
    log.extend(r.log);
    let log = String::from_utf8_lossy(&log).into_owned();
    // The end of mpost's transcript, but the shipped out files.
    let want = read(mplog);
    let i = want.find(">> true").unwrap();
    let j = want.find("\nFont metrics written").unwrap();
    let want = want[i..j].replace(" )\n", "\n");
    assert!(log.contains(&want), "{log}\n---\n{want}");
    let (name, data) = mp.written_files.last().cloned().unwrap();
    assert_eq!(name, "fonts_chars.tfm");
    assert_eq!(data, std::fs::read(testdata().join(tfm)).unwrap());
}

#[test]
fn characters_scaled() {
    chars_run(Mode::Scaled, "fonts_chars.mplog", "fonts_chars.tfm");
}

#[test]
fn characters_double() {
    chars_run(
        Mode::Double,
        "fonts_chars_double.mplog",
        "fonts_chars_double.tfm",
    );
}

/// An illegal design size and dimensions too large for the TFM format
/// (`fonts_big.mp`; the double system writes the same file).
#[test]
fn writing_out_of_range() {
    for mode in [Mode::Scaled, Mode::Double] {
        let (mp, log) = run_file(mode, "fonts_big");
        let want = read("fonts_big.mplog");
        let want = want.split_once("fonts_big.mp )").unwrap().1;
        assert!(log.ends_with(want), "{log}");
        let (_, data) = mp.written_files.last().cloned().unwrap();
        assert_eq!(
            data,
            std::fs::read(testdata().join("fonts_big.tfm")).unwrap()
        );
    }
}
