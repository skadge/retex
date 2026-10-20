//! The native `\pgfmathparse` (retex-engine `native/pgfmath.rs`) against
//! pgfmath's TeX code: the same document runs with and without native
//! macros (`RETEX_NO_NATIVE=1`), and `\pgfmathresult`, the unit flags and
//! the other state `\pgfmathparse` leaves behind must be identical for
//! every expression. Skipped when pgf is not installed.

mod common;

use std::path::Path;
use std::process::Command;

fn have(file: &str) -> bool {
    Command::new("kpsewhich")
        .arg(file)
        .output()
        .map(|o| o.status.success() && !o.stdout.is_empty())
        .unwrap_or(false)
}

/// Edge cases, and expressions outside the native subset (the TeX code
/// must still give its results).
const FIXED: &[&str] = &[
    "",
    "0",
    "007",
    "1.2.3",
    ".5",
    "5.",
    " 5",
    "1 2",
    "-0",
    "-0.0",
    "--1",
    "+-+1",
    "16383.99999",
    "16383.99999pt",
    "16383.99998+0.00001",
    "16383.99999+0.00002",
    "8192*2",
    "-16383.99999-1",
    "16384",
    "1/3",
    "2/3",
    "-1/3",
    "1/-3",
    "1/0.00002",
    "0.00002/1",
    "1/0.00001",
    "100/0.7",
    "1/7*7",
    "10/4",
    "12345.6789/1.00001",
    "0.5/0.5",
    "7/2.5",
    "3.14159/2.71828",
    "1/0",
    "2^10",
    "2^-2",
    "-2^2",
    "(-2)^2",
    "2^3^2",
    "0^0",
    "0^5",
    "1.5^3",
    "2^0.5",
    "10^5",
    "((((1+2))))",
    "(1+2",
    "1+2)",
    "()",
    "2*(3+4)*5",
    "-(1+2)*-(3-4)",
    "1pt+1cm",
    "1in-72.27pt",
    "2.5mm*4",
    "1bp+1dd+1cc+1pc+1sp+1nd+1nc",
    "1em+1ex",
    "1px",
    "10sp*10",
    "\\pgf@xa",
    "-\\pgf@xa",
    "2\\pgf@xa",
    "2.5\\pgf@xa+\\pgf@ya",
    "\\count@",
    "\\count@\\pgf@xa",
    "\\count@*\\pgf@ya",
    "\\mycnt/3",
    "\\the\\pgf@xa*2",
    "\\mynum*\\nested",
    "\\pgfmath@dimen+1",
    "sin(30)",
    "cos(60)",
    "max(1,2)",
    "min(1,2,3)",
    "abs(-2.5)",
    "sqrt(2)",
    "1e3",
    "1.5e-2",
    "0x1F",
    "0b101",
    "3>2",
    "2==2",
    "1?2:3",
    "{1+2}",
    "pi",
    "3!",
    "45r",
    "\\protectme",
    "rnd*0",
    "veclen(3,4)",
    "1mu",
];

thread_local! {
    /// Whether random expressions contain functions.
    static FUNCTIONS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A small deterministic generator (a linear congruential one).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn pick<'a>(&mut self, v: &[&'a str]) -> &'a str {
        v[self.below(v.len() as u64) as usize]
    }
}

fn number(r: &mut Rng) -> String {
    match r.below(10) {
        0 | 1 => r.below(20).to_string(),
        2 => format!(".{}", r.below(100000)),
        3 | 4 => format!("{}.{}", r.below(30), r.below(100000)),
        5 => r
            .pick(&[
                "16383.99999",
                "0.00001",
                "0.00002",
                "0",
                "1.",
                "00.5",
                "100",
            ])
            .into(),
        6 => {
            let digits: String = (0..5 + r.below(12))
                .map(|_| char::from(b'0' + r.below(10) as u8))
                .collect();
            format!("{}.{digits}", r.below(99))
        }
        _ => format!("{}.{}", r.below(12), r.below(1000)),
    }
}

/// A function call, a constant, a comparison or a conditional.
fn function(r: &mut Rng, depth: u32) -> String {
    let small = |r: &mut Rng| format!("{}.{}", r.below(10), r.below(1000));
    let arg = |r: &mut Rng| {
        if depth < 2 && r.below(3) == 0 {
            expr(r, depth + 1)
        } else {
            match r.below(4) {
                0 => small(r),
                1 => format!("-{}", small(r)),
                2 => format!("{}.{}", r.below(400), r.below(100)),
                _ => number(r),
            }
        }
    };
    match r.below(34) {
        0 => format!("sin({})", arg(r)),
        1 => format!("cos({})", arg(r)),
        2 => format!("tan({})", arg(r)),
        3 => format!("atan({})", arg(r)),
        4 => format!("atan2({},{})", arg(r), arg(r)),
        5 => format!("veclen({},{})", arg(r), arg(r)),
        6 => format!("sqrt({})", arg(r)),
        7 => format!("abs({})", arg(r)),
        8 => format!("min({},{},{})", arg(r), arg(r), arg(r)),
        9 => format!("max({},{})", arg(r), arg(r)),
        10 => format!("mod({},{})", arg(r), arg(r)),
        11 => format!("round({})", arg(r)),
        12 => format!("floor({})", arg(r)),
        13 => format!("ceil({})", arg(r)),
        14 => format!("exp({})", small(r)),
        15 => format!("ln({})", arg(r)),
        16 => format!(
            "pow({},{})",
            small(r),
            r.pick(&["2", "3", "0.5", "1.5", "-1", "-0.5"])
        ),
        17 => format!("deg({})", small(r)),
        18 => format!("rad({})", arg(r)),
        19 => r
            .pick(&["pi", "e", "rnd", "rand", "true", "false", "pi*2", "2*pi"])
            .into(),
        20 => format!(
            "{}{}{}",
            arg(r),
            r.pick(&["<", ">", "==", "!=", "<=", ">="]),
            arg(r)
        ),
        21 => format!("{}?{}:{}", arg(r), arg(r), arg(r)),
        22 => format!("!{}", arg(r)),
        23 => format!("{}{}{}", arg(r), r.pick(&["&&", "||"]), arg(r)),
        24 => format!(
            "{}e{}",
            small(r),
            r.pick(&["1", "2", "-1", "-3", "+2", "0", "-5"])
        ),
        25 => format!("{}!", r.below(8)),
        26 => format!("{} r", small(r)),
        27 => format!("sin {}", small(r)),
        28 => format!("asin({})", r.pick(&["0.5", "-0.25", "1", "0", "0.123"])),
        29 => format!("acos({})", r.pick(&["0.5", "-0.25", "1", "0", "0.987"])),
        30 => format!("max({})", arg(r)),
        31 => format!("veclen({},{})*{}", arg(r), arg(r), small(r)),
        32 => format!("(1,{})", arg(r)),
        _ => format!("cos({})*sin({})", arg(r), arg(r)),
    }
}

fn operand(r: &mut Rng, depth: u32) -> String {
    if FUNCTIONS.with(|f| f.get()) && depth < 3 && r.below(3) == 0 {
        return function(r, depth);
    }
    match r.below(20) {
        0 | 1 if depth < 3 => format!("({})", expr(r, depth + 1)),
        2 | 3 => format!("-{}", operand(r, depth)),
        4 => format!("+{}", operand(r, depth)),
        5 | 6 => r
            .pick(&[
                "\\pgf@xa",
                "\\pgf@ya",
                "\\count@",
                "\\mycnt",
                "\\mynum",
                "\\mydim",
                "\\the\\pgf@ya",
            ])
            .into(),
        7 => format!("{}\\pgf@xa", number(r)),
        8..=11 => {
            let unit = r.pick(&[
                "pt", "pt", "pt", "cm", "mm", "in", "bp", "pc", "dd", "cc", "sp", "em", "ex",
            ]);
            format!("{}{unit}", number(r))
        }
        _ => number(r),
    }
}

fn expr(r: &mut Rng, depth: u32) -> String {
    let mut e = operand(r, depth);
    for _ in 0..r.below(if depth > 0 { 3 } else { 5 }) {
        let op = r.pick(&["+", "-", "*", "/", "*", "/", "^"]);
        if op == "^" {
            e.push('^');
            e.push_str(r.pick(&["2", "3", "0", "1", "-1", "-2", "5"]));
        } else {
            e.push_str(op);
            e.push_str(&operand(r, depth));
        }
    }
    e
}

fn document(exprs: &[String], ragged: bool) -> String {
    let mut doc = String::from(
        "\\documentclass{article}\n\\usepackage{tikz}\n\\makeatletter\n\
         \\newdimen\\mylen \\mylen=3.7pt \\newcount\\mycnt \\mycnt=-7\n\
         \\def\\mynum{2.5}\\def\\mydim{\\the\\pgf@xa}\\def\\nested{\\mynum*3}\
         \\protected\\def\\protectme{4}\n\
         \\pgf@xa=12.5pt \\pgf@ya=-0.33pt \\count@=3\n\
         \\newwrite\\out \\immediate\\openout\\out=\\jobname.res\n\
         \\def\\T#1{\\leavevmode\\pgfmathparse{#1}\\immediate\\write\\out{[\\detokenize{#1}] \
         [\\meaning\\pgfmathresult] \\ifpgfmathunitsdeclared U\\else N\\fi\
         \\ifpgfmathmathunitsdeclared M\\else -\\fi\\space\\meaning\\pgfmathloop@temp\\space\
         \\meaning\\font@name\\space\\expandafter\\string\\lastnamedcs\\space\\pgfmath@rnd@z}\\par}\n\
         \\begin{document}\n\\scrollmode\\pgfmathsetseed{4242}\n",
    );
    if ragged {
        // ragged2e's code in the selectfont hook, inactive and active.
        doc = doc.replace(
            "\\usepackage{tikz}",
            "\\usepackage{tikz}\\usepackage{ragged2e}",
        );
    }
    for (i, e) in exprs.iter().enumerate() {
        if ragged && i % 2 == 1 {
            doc.push_str(&format!(
                "{{\\RaggedRight\\relax\\T{{{e}}}\\immediate\\write\\out{{\\the\\spaceskip}}}}\n"
            ));
            continue;
        }
        doc.push_str(&match i % 3 {
            0 => format!("\\T{{{e}}}\n"),
            // In a picture (\nullfont: the parser selects the font again).
            1 => format!("\\tikz{{\\T{{{e}}}}}\n"),
            // After a size change.
            _ => format!("{{\\large\\T{{{e}}}}}\n"),
        });
    }
    doc.push_str("\\immediate\\closeout\\out\n\\end{document}\n");
    doc
}

fn run(dir: &Path, name: &str, native: bool) -> (String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_retex"));
    cmd.args(["--no-aux-dir", "--passes=1", &format!("{name}.tex")])
        .current_dir(dir)
        .env("RETEX_NATIVE_DEBUG", "1")
        .env("SOURCE_DATE_EPOCH", "0");
    if !native {
        cmd.env("RETEX_NO_NATIVE", "1");
    }
    common::tl_env(&mut cmd);
    let out = cmd.output().unwrap();
    let res = std::fs::read_to_string(dir.join(format!("{name}.res"))).unwrap_or_default();
    (res, String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn native_pgfmathparse_matches_tex_code() {
    if !have("pgfmathparser.code.tex") || !have("article.cls") {
        eprintln!("pgf not installed; skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-pgfmath-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // Each document stays below TeX's 100 errors (the TeX code reports
    // overflows, which the native code declines).
    let mut r = Rng(42);
    let mut chunks: Vec<Vec<String>> = vec![FIXED.iter().map(|s| s.to_string()).collect()];
    chunks.push((0..200).map(|_| expr(&mut r, 0)).collect());
    // With ragged2e (its code in the selectfont hook).
    chunks.push(chunks[0].clone());
    chunks.push((0..100).map(|_| expr(&mut r, 0)).collect());
    // Functions (RETEX_PGFMATH_CASES=<n> for more), in degrees and then
    // in radians.
    FUNCTIONS.with(|f| f.set(true));
    let cases: usize = std::env::var("RETEX_PGFMATH_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(240);
    let first_function_chunk = chunks.len();
    for _ in 0..cases.div_ceil(40) {
        chunks.push((0..40).map(|_| expr(&mut r, 0)).collect());
    }
    let radians = chunks.len();
    for _ in 0..(cases / 4).div_ceil(40) {
        chunks.push((0..40).map(|_| expr(&mut r, 0)).collect());
    }
    let _ = first_function_chunk;
    let mut compared = 0;
    let ks: Vec<usize> = (0..chunks.len()).collect();
    let runs = common::par_map(&ks, |&k| {
        let mut doc = document(&chunks[k], k == 2 || k == 3);
        if k >= radians {
            doc = doc.replace(
                "\\begin{document}",
                "\\pgfkeys{/pgf/trig format=rad}\\begin{document}",
            );
        }
        for name in [format!("n{k}"), format!("r{k}")] {
            std::fs::write(dir.join(format!("{name}.tex")), &doc).unwrap();
        }
        let (native, log) = run(&dir, &format!("n{k}"), true);
        let (reference, _) = run(&dir, &format!("r{k}"), false);
        (native, log, reference)
    });
    for (k, (native, log, reference)) in runs.into_iter().enumerate() {
        if !common::macro_matched(&log, "pgfmathparse") {
            eprintln!("pgf version without a native \\pgfmathparse; skipped");
            return;
        }
        assert!(
            log.contains("pgfmath native:"),
            "the native code never ran:\n{log}"
        );
        if k == 2 || k == 3 {
            assert!(
                log.contains("ragged2e dependencies: 0x6a4c7fbe2f8b6a95 matched")
                    || log.contains("ragged2e dependencies: 0x2f436856ed7572ad matched"),
                "ragged2e's active hook code was not seen:\n{}",
                common::native_lines(&log, "ragged")
            );
        }
        assert!(!reference.is_empty(), "no results");
        eprintln!(
            "document {k}: {} native, {} declined",
            log.matches("pgfmath native:").count(),
            log.matches("pgfmath declined:").count()
        );
        if std::env::var_os("RETEX_SHOW_DECLINES").is_some() {
            for l in log
                .lines()
                .filter(|l| l.contains("pgfmath declined:") || l.contains("pgfmath declines ("))
            {
                eprintln!("  {l}");
            }
        }
        for (i, (a, b)) in native.lines().zip(reference.lines()).enumerate() {
            assert_eq!(a, b, "document {k}, line {}", i + 1);
        }
        assert_eq!(native.lines().count(), reference.lines().count());
        compared += reference.lines().count();
    }
    eprintln!("{compared} expressions identical");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The function macros called directly (`\pgfmathsin@{…}`, as pgf does),
/// with arguments that are numbers, macros, registers through
/// `\pgf@sys@tonumber`, and arguments that read what the function changes.
#[test]
fn native_pgfmath_functions_called_directly() {
    if !have("pgfmathparser.code.tex") || !have("article.cls") {
        eprintln!("pgf not installed; skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-pgfmathfn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut r = Rng(7);
    let cases: usize = std::env::var("RETEX_PGFMATH_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(240);
    let arg = |r: &mut Rng| -> String {
        match r.below(8) {
            0 => r
                .pick(&[
                    "\\pgf@sys@tonumber\\pgf@x",
                    "\\pgfmath@tonumber{\\pgf@y}",
                    "\\pgf@sys@tonumber\\pgf@xa",
                    "\\pgfmathresult",
                    "\\mynum",
                    "\\the\\count@",
                    "\\pgf@sys@tonumber\\pgf@xc",
                    "\\pgf@sys@tonumber\\pgf@ya",
                ])
                .into(),
            1 => format!("-{}.{}", r.below(10), r.below(1000)),
            2 => format!("{}.{}", r.below(400), r.below(100)),
            _ => number(r),
        }
    };
    let funcs: &[(&str, usize)] = &[
        ("sin", 1),
        ("cos", 1),
        ("tan", 1),
        ("atan", 1),
        ("atan2", 2),
        ("veclen", 2),
        ("divide", 2),
        ("multiply", 2),
        ("reciprocal", 1),
        ("add", 2),
        ("subtract", 2),
        ("abs", 1),
        ("deg", 1),
        ("ln", 1),
        ("sqrt", 1),
        ("round", 1),
        ("mod", 2),
        ("exp", 1),
        ("pow", 2),
    ];
    let mut chunks: Vec<Vec<String>> = Vec::new();
    for _ in 0..cases.div_ceil(40) {
        chunks.push(
            (0..40)
                .map(|_| {
                    let (f, n) = funcs[r.below(funcs.len() as u64) as usize];
                    let mut call = format!("\\csname pgfmath{f}@\\endcsname");
                    for _ in 0..n {
                        call.push_str(&format!("{{{}}}", arg(&mut r)));
                    }
                    call
                })
                .collect(),
        );
    }
    let mut compared = 0;
    let ks: Vec<usize> = (0..chunks.len()).collect();
    let runs = common::par_map(&ks, |&k| {
        let calls = &chunks[k];
        let mut doc = String::from(
            "\\documentclass{article}\n\\usepackage{tikz}\n\\makeatletter\n\
             \\def\\mynum{2.5}\\newwrite\\out \\immediate\\openout\\out=\\jobname.res\n\
             \\def\\T#1{\\pgf@x=12.5pt \\pgf@y=-3.25pt \\pgf@xa=0.75pt \\pgf@xc=1.5pt \
             \\pgf@ya=7pt \\count@=3 \\def\\pgfmathresult{1.5}#1\
             \\immediate\\write\\out{[\\detokenize{#1}] [\\meaning\\pgfmathresult] \
             \\meaning\\pgfmathloop@temp\\space\\expandafter\\string\\lastnamedcs\\space\
             \\the\\pgf@x\\space\\the\\pgf@y}}\n\\begin{document}\n\\scrollmode\n",
        );
        for c in calls {
            doc.push_str(&format!("\\T{{{c}}}\n"));
        }
        doc.push_str("\\immediate\\closeout\\out\n\\end{document}\n");
        for name in [format!("n{k}"), format!("r{k}")] {
            std::fs::write(dir.join(format!("{name}.tex")), &doc).unwrap();
        }
        let (native, log) = run(&dir, &format!("n{k}"), true);
        let (reference, _) = run(&dir, &format!("r{k}"), false);
        (native, log, reference)
    });
    for (k, (native, log, reference)) in runs.into_iter().enumerate() {
        eprintln!(
            "document {k}: {} native",
            log.matches("pgfmath function native").count()
        );
        assert!(!reference.is_empty(), "no results");
        for (i, (a, b)) in native.lines().zip(reference.lines()).enumerate() {
            assert_eq!(a, b, "document {k}, line {}", i + 1);
        }
        assert_eq!(native.lines().count(), reference.lines().count());
        compared += reference.lines().count();
    }
    eprintln!("{compared} calls identical");
    let _ = std::fs::remove_dir_all(&dir);
}
