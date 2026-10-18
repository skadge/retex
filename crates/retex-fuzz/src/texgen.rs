//! Random TeX input for the `retex` binary.
//!
//! Each input is an ini-mode document: catcodes, LuaTeX's primitives, a TFM
//! font and PDF output, then random statements built from a vocabulary of
//! primitives (definitions, expansion, conditionals, registers, boxes,
//! alignments, math, paragraphs, pages, `\scantokens`, Lua chunks from
//! [`crate::luagen`]), with random characters and unbalanced braces mixed
//! in. `retex` runs it in batch mode in a scratch directory. A panic (exit code 101, or
//! "panicked" in its output) or a signal is a crash. A timeout is a hang
//! only if LuaTeX finishes the same input in time.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::mutate::Rng;

/// The time limit of one run.
const TIMEOUT: Duration = Duration::from_secs(10);

const PREAMBLE: &str = "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\catcode`\\$=3 \
\\catcode`\\&=4 \\catcode`\\^=7 \\catcode`\\_=8 \\catcode`\\~=13 \\catcode`\\^^I=10\n\
\\directlua{tex.enableprimitives('',tex.extraprimitives())}\n\
\\outputmode=1 \\pdfvariable compresslevel=0\n\
\\font\\rm=cmr10 \\rm \\textfont0=\\rm \\scriptfont0=\\rm \\scriptscriptfont0=\\rm\n\
\\font\\sy=cmsy10 \\textfont2=\\sy \\scriptfont2=\\sy \\scriptscriptfont2=\\sy\n\
\\font\\ex=cmex10 \\textfont3=\\ex \\scriptfont3=\\ex \\scriptscriptfont3=\\ex\n\
\\hsize=200pt \\vsize=300pt \\parindent=10pt \\baselineskip=12pt \\tolerance=10000\n\
\\pagewidth=300pt \\pageheight=400pt \\maxdepth=2pt \\output={\\shipout\\box255}\n";

/// Control sequences used as macro names.
const NAMES: &[&str] = &["\\a", "\\b", "\\c", "\\x", "\\y", "\\next", "\\z"];

/// Integer-valued things.
const INTS: &[&str] = &[
    "\\count1",
    "\\count255",
    "\\catcode`\\a",
    "\\lccode`\\b",
    "\\uccode`\\c",
    "\\sfcode`\\.",
    "\\mathcode`\\x",
    "\\delcode`\\(",
    "\\pretolerance",
    "\\tolerance",
    "\\linepenalty",
    "\\hyphenpenalty",
    "\\looseness",
    "\\language",
    "\\lefthyphenmin",
    "\\endlinechar",
    "\\escapechar",
    "\\newlinechar",
    "\\mag",
    "\\badness",
    "\\inputlineno",
    "\\lastpenalty",
    "\\tracingonline",
    "\\globaldefs",
    "\\fam",
    "\\spacefactor",
    "\\prevgraf",
    "\\deadcycles",
    "\\insertpenalties",
    "\\interlinepenalty",
    "\\clubpenalty",
    "\\widowpenalty",
    "\\attribute5",
    "\\numexpr 3*(4+5)/2\\relax",
    "\\lastnodetype",
    "\\currentgrouplevel",
];

/// Dimensions.
const DIMENS: &[&str] = &[
    "\\dimen0",
    "\\dimen9",
    "\\hsize",
    "\\vsize",
    "\\parindent",
    "\\hoffset",
    "\\boxmaxdepth",
    "\\emergencystretch",
    "\\lineskiplimit",
    "\\wd0",
    "\\ht1",
    "\\dp2",
    "\\fontdimen2\\rm",
    "\\fontdimen6\\sy",
    "\\prevdepth",
    "\\pagegoal",
    "\\pagetotal",
    "\\lastkern",
    "\\dimexpr 1pt*3/4\\relax",
    "\\mathsurround",
    "\\nulldelimiterspace",
];

/// Glue.
const GLUES: &[&str] = &[
    "\\skip0",
    "\\skip7",
    "\\baselineskip",
    "\\lineskip",
    "\\parskip",
    "\\leftskip",
    "\\rightskip",
    "\\spaceskip",
    "\\xspaceskip",
    "\\parfillskip",
    "\\topskip",
    "\\abovedisplayskip",
    "\\thinmuskip",
    "\\lastskip",
    "\\glueexpr 1pt plus 2fil\\relax",
];

/// Statements with no arguments.
const ATOMS: &[&str] = &[
    "\\par",
    "\\indent",
    "\\noindent",
    "\\hfil",
    "\\hfill",
    "\\hss",
    "\\vfil",
    "\\vss",
    "\\penalty-10000",
    "\\penalty10000",
    "\\kern3pt",
    "\\kern-1000pt",
    "\\vskip 1pt plus 1fill",
    "\\hskip 2pt minus 1pt",
    "\\unskip",
    "\\unkern",
    "\\unpenalty",
    "\\break",
    "\\-",
    "\\/",
    "\\ ",
    "\\relax",
    "\\endgraf",
    "\\vrule",
    "\\hrule",
    "\\vrule width 1pt height 1000pt",
    "\\hrule height -5pt",
    "\\leaders\\hrule\\hfil",
    "\\cleaders\\hbox{.}\\hskip 20pt",
    "\\xleaders\\copy0\\vskip 30pt",
    "\\mark{m}",
    "\\marks3{n}",
    "\\insert100{ins}",
    "\\vadjust{\\kern1pt}",
    "\\showlists",
    "\\showbox0",
    "\\show\\a",
    "\\showthe\\count1",
    "\\message{\\meaning\\a}",
    "\\begingroup",
    "\\endgroup",
    "\\bgroup",
    "\\egroup",
    "{",
    "}",
    "\\shipout\\box0",
    "\\shipout\\hbox{x}",
    "\\shipout\\vbox{}",
    "\\end",
    "\\dump",
    "\\afterassignment\\a",
    "\\aftergroup\\b",
    "\\futurelet\\a\\b\\c",
    "\\noexpand\\a",
    "\\expandafter\\a\\b",
    "\\the\\toks0",
    "\\the\\everypar",
    "\\topmark",
    "\\firstmarks3",
    "\\splitbotmark",
    "\\lastbox",
    "\\unhbox0",
    "\\unvbox1",
    "\\unhcopy2",
    "\\unvcopy255",
    "\\vsplit0 to 10pt",
    "\\setbox0\\vsplit1 to 0pt",
    "\\accent127 a",
    "\\char65",
    "\\char\"10FFFF",
    "\\Uchar\"1F600",
    "\\discretionary{a}{b}{c}",
    "\\lastlinefit=500",
    "\\scantokens{\\a}",
    "\\scantokens{\\def\\x{y}\\x}",
    "\\scantokens{",
    "\\directlua{tex.print('x')}",
    "\\directlua{tex.sprint(-2, '\\\\a')}",
    "\\directlua{local n = node.new('glyph') n.char = 65 n.font = font.current() node.write(n)}",
    "\\directlua{error('x')}",
    "\\directlua{tex.count[1] = 2^40}",
    "\\directlua{tex.box[0] = node.hpack(node.new('glue'))}",
    "\\latelua{x=1}",
    "\\pdfextension literal{0 0 m}",
    "\\pdfextension dest name{d} xyz",
    "\\pdfextension annot width 1pt{/Subtype/Text}",
    "\\pdffeedback lastobj",
    "\\immediate\\write16{w}",
    "\\immediate\\openout3=fuzzout \\write3{x}\\closeout3",
    "\\openin1=fuzzout \\read1 to\\x",
    "\\input fuzzout ",
    "\\errmessage{e}",
    "\\uppercase{abc}",
    "\\lowercase{\\a}",
    "\\string\\a",
    "\\romannumeral 4000",
    "\\romannumeral-1",
    "\\number\\count1",
    "\\csname a\\endcsname",
    "\\csname\\endcsname",
    "\\ifcsname a\\endcsname T\\fi",
    "\\ifdefined\\zz T\\fi",
    "\\unless\\ifx aa F\\fi",
    "\\else",
    "\\fi",
    "\\or",
    "\\cr",
    "\\crcr",
    "\\noalign{}",
    "\\omit",
    "\\span",
    "&",
    "#",
    "$",
    "$$",
    "^",
    "_",
    "\\left(",
    "\\right)",
    "\\middle|",
    "\\over",
    "\\atop",
    "\\mathchoice{a}{b}{c}{d}",
    "\\displaylimits",
    "\\eqno",
    "\\mathchar\"7161",
    "\\radical\"270370",
    "\\Uradical 0 0 \"221A",
    "\\Umathaccent 0 0 \"302",
    "\\limits",
    "\\nolimits",
    "\\mathop{x}",
    "\\vcenter{}",
    "\\textstyle",
    "\\scriptscriptstyle",
    "\\nonscript",
    "\\mkern3mu",
    "\\mskip1mu plus 1fil",
    "\\fam1",
    "\\textdir TRT",
    "\\pardir TLT",
    "\\bodydir TRT",
    "\\localleftbox{L}",
    "\\localrightbox{}",
    "\\boundary 3",
    "\\protrusionboundary2",
    "\\nohrule",
    "\\novrule",
    "\\hpack{}",
    "\\vpack to 10pt{}",
    "\\tpack{}",
    "\\leftghost",
    "\\lpcode\\rm`a=100",
    "\\efcode\\rm`a=10",
    "\\adjustspacing=2",
    "\\protrudechars=2",
    "\\expandglyphsinfont\\rm 20 20 5",
    "\\hyphenation{ab-c}",
    "\\patterns{.a1b}",
    "\\savinghyphcodes=1",
    "\\hjcode`a=`a",
    "\\interactionmode=1",
    "\\tracingcommands=3",
    "\\tracingmacros=2",
    "\\tracingparagraphs=1",
    "\\tracingpages=1",
    "\\tracingrestores=1",
    "\\tracingassigns=1",
    "\\tracingnesting=2",
    "\\tracinggroups=1",
    "\\showgroups",
    "\\showtokens{a}",
    "\\showifs",
    "\\detokenize{#\\a}",
    "\\unexpanded{\\a}",
    "\\fontname\\rm",
    "\\fontid\\rm",
    "\\nullfont",
    "\\font\\q=cmr10 at -1pt",
    "\\font\\q=cmr10 scaled 100000",
    "\\font\\q=nonexistentfont",
    "\\font\\q={file:lmroman10-regular.otf}",
    "\\hyphenchar\\rm=-1",
    "\\skewchar\\rm=200",
    "\\fontdimen100\\rm=1pt",
    "\\pageheight=-1pt",
    "\\pagewidth=16000pt",
    "\\holdinginserts=1",
    "\\vbadness=-1",
    "\\predisplaysize",
    "\\everypar{\\a}",
    "\\everyhbox{\\b}",
    "\\everyeof{\\c}",
    "\\everycr{}",
    "\\output{\\unvbox255 \\penalty\\outputpenalty}",
    "\\output{}",
    "\\output{\\global\\setbox1\\box255}",
    "\\output={\\shipout\\box255}",
];

/// A random number, often an edge case.
fn number(rng: &mut Rng) -> String {
    match rng.below(8) {
        0 => "0".into(),
        1 => "-1".into(),
        2 => "2147483647".into(),
        3 => "-2147483647".into(),
        4 => "\"7FFFFFFF".into(),
        5 => "65536".into(),
        _ => (rng.below(300) as i64 - 50).to_string(),
    }
}

fn dimen(rng: &mut Rng) -> String {
    match rng.below(7) {
        0 => "16383.99999pt".into(),
        1 => "-16383.99pt".into(),
        2 => "1sp".into(),
        3 => "0pt".into(),
        4 => format!("{}em", rng.below(10)),
        5 => format!("{}fil", rng.below(3)),
        _ => format!("{}.{}pt", rng.below(500) as i64 - 100, rng.below(100)),
    }
}

fn glue(rng: &mut Rng) -> String {
    let order = ["", "fil", "fill", "filll"];
    format!(
        "{} plus {}{} minus {}{}",
        dimen(rng),
        rng.below(5),
        if rng.one_in(2) {
            *rng.pick(&order)
        } else {
            "pt"
        },
        rng.below(5),
        if rng.one_in(3) {
            *rng.pick(&order)
        } else {
            "pt"
        },
    )
}

/// Random text: letters, ligatures, spaces, some special characters.
fn text(rng: &mut Rng) -> String {
    const PIECES: &[&str] = &[
        "a",
        "b",
        "ffi",
        "fl",
        " ",
        "  ",
        "--",
        "---",
        "``",
        "''",
        "Wave",
        "AVA",
        "x",
        "Q",
        "é",
        "\u{1F600}",
        "^^M",
        "^^00",
        "^^^^0041",
        "\\",
        "%",
        "\n",
        "\n\n",
        "~",
        "!",
        "?`",
        "1",
        "hyphenation",
    ];
    let n = 1 + rng.below(12);
    (0..n).map(|_| *rng.pick(PIECES)).collect()
}

/// One random statement, nested up to `depth`.
fn statement(rng: &mut Rng, depth: usize, out: &mut String) {
    let sub = |rng: &mut Rng, out: &mut String| {
        if depth > 0 {
            let n = rng.below(4);
            for _ in 0..n {
                statement(rng, depth - 1, out);
            }
        } else {
            out.push_str(&text(rng));
        }
    };
    let name = *rng.pick(NAMES);
    match rng.below(30) {
        0..=5 => out.push_str(rng.word(ATOMS)),
        6 => out.push_str(&text(rng)),
        7 => {
            let prefix = *rng.pick(&[
                "",
                "\\global",
                "\\long",
                "\\outer",
                "\\protected",
                "\\global\\long",
            ]);
            let kind = *rng.pick(&["\\def", "\\edef", "\\gdef", "\\xdef"]);
            let params = *rng.pick(&["", "#1", "#1#2", "#1.#2\\end", "#1#", "#2", "##"]);
            let _ = write!(out, "{prefix}{kind}{name}{params}{{");
            sub(rng, out);
            if rng.one_in(3) {
                // A macro that calls itself at its very end loops forever
                // in both engines; a token after the call fills the input
                // stack instead.
                let tail = format!("{name}\\relax");
                out.push_str(rng.word(&["#1", "#2", "##1", &tail, "\\a\\a"]));
            }
            out.push('}');
        }
        8 => {
            let _ = write!(out, "{name}");
            for _ in 0..rng.below(3) {
                out.push('{');
                sub(rng, out);
                out.push('}');
            }
        }
        9 => {
            let lhs = *rng.pick(INTS);
            let op = *rng.pick(&["", "\\global", "\\advance", "\\multiply", "\\divide"]);
            let by = if op == "\\multiply" || op == "\\divide" {
                String::new()
            } else {
                "=".into()
            };
            let _ = write!(out, "{op}{lhs}{by}{} ", number(rng));
        }
        10 => {
            let lhs = *rng.pick(DIMENS);
            let _ = write!(out, "{lhs}={} ", dimen(rng));
        }
        11 => {
            let lhs = *rng.pick(GLUES);
            let _ = write!(out, "{lhs}={} ", glue(rng));
        }
        12 => {
            let cond = match rng.below(9) {
                0 => format!("\\ifnum{}<{}", number(rng), rng.pick(INTS)),
                1 => format!("\\ifdim{}>{}", dimen(rng), rng.pick(DIMENS)),
                2 => "\\ifx\\a\\b".into(),
                3 => "\\if\\a\\b".into(),
                4 => format!("\\ifcase{}", number(rng)),
                5 => "\\ifvmode".into(),
                6 => "\\ifvoid0".into(),
                7 => "\\ifcat\\noexpand\\a a".into(),
                _ => format!("\\ifodd{}", rng.pick(INTS)),
            };
            out.push_str(&cond);
            out.push(' ');
            sub(rng, out);
            if rng.one_in(2) {
                out.push_str(rng.word(&["\\else", "\\or"]));
                sub(rng, out);
            }
            if !rng.one_in(8) {
                out.push_str("\\fi");
            }
        }
        13 => {
            let b = *rng.pick(&["\\hbox", "\\vbox", "\\vtop", "\\vcenter"]);
            let spec = match rng.below(3) {
                0 => format!(" to {}", dimen(rng)),
                1 => format!(" spread {}", dimen(rng)),
                _ => String::new(),
            };
            let reg = rng.below(3);
            let pre = if rng.one_in(2) {
                format!("\\setbox{reg}=")
            } else {
                String::new()
            };
            let _ = write!(out, "{pre}{b}{spec}{{");
            sub(rng, out);
            out.push('}');
        }
        14 => {
            let _ = write!(
                out,
                "\\halign{}{{#\\tabskip{}&&\\hfil#\\cr ",
                if rng.one_in(2) { " to 100pt" } else { "" },
                glue(rng)
            );
            for _ in 0..rng.below(4) {
                sub(rng, out);
                out.push_str(rng.word(&["&", "\\cr", "\\span", "\\omit", "\\noalign{\\kern1pt}"]));
            }
            out.push_str("\\cr}");
        }
        15 => {
            let d = *rng.pick(&["$", "$$"]);
            out.push_str(d);
            sub(rng, out);
            out.push_str(rng.word(&["^", "_", "\\over", "\\left(", "\\right)", "\\sqrt", ""]));
            sub(rng, out);
            out.push_str(d);
        }
        16 => {
            out.push_str("\\toks0={");
            sub(rng, out);
            out.push('}');
        }
        17 => {
            let _ = write!(out, "\\expandafter{name}\\csname x{}\\endcsname", text(rng));
        }
        18 => {
            out.push_str("\\scantokens{");
            sub(rng, out);
            out.push('}');
        }
        19 => {
            let _ = write!(
                out,
                "\\let{name}={}",
                rng.pick(&[
                    "\\relax",
                    "\\par",
                    "\\fi",
                    "\\a",
                    "{",
                    "}",
                    "a",
                    "\\undefined",
                    "\\end"
                ])
            );
        }
        20 => {
            let _ = write!(
                out,
                "\\catcode`\\{}={} ",
                rng.pick(&["a", "{", "}", "\\\\", "#", "%", "^^M", " ", "$", "~", "@"]),
                rng.below(16)
            );
        }
        21 => {
            // Recursion; TeX's capacity limits must catch it. (Not
            // `\\def\\r{\\r}`, which loops forever in LuaTeX too.)
            let _ = write!(
                out,
                "\\def\\r{{\\r{}}}\\r",
                rng.pick(&["\\r", "x", "{", "\\expandafter", "\\relax"])
            );
        }
        22 => {
            out.push_str("\\vsplit0 to ");
            out.push_str(&dimen(rng));
            out.push_str(" \\setbox0\\vbox{");
            sub(rng, out);
            out.push('}');
        }
        23 => {
            let _ = write!(out, "\\parshape {} ", rng.below(4));
            for _ in 0..rng.below(8) {
                let _ = write!(out, "{} ", dimen(rng));
            }
        }
        24 => {
            let _ = write!(
                out,
                "\\directlua{{tex.{} = {}}}",
                rng.pick(&[
                    "count[1]",
                    "dimen[2]",
                    "hsize",
                    "catcode[97]",
                    "skip[3]",
                    "box[0]",
                    "toks[0]",
                    "attribute[1]"
                ]),
                rng.pick(&["1", "-1", "2^31", "nil", "'x'", "{}", "0/0", "1e300"])
            );
        }
        25 | 26 => {
            let _ = write!(out, "\\directlua{{{}}}", crate::luagen::chunk(rng));
        }
        27 => {
            let _ = write!(out, "\\latelua{{{}}}", crate::luagen::chunk(rng));
        }
        28 => {
            // A callback, then material that calls it.
            let _ = write!(out, "\\directlua{{{}}}", crate::luagen::callback(rng));
            out.push_str(rng.word(&[
                "x\\par",
                "\\hbox{x}",
                "\\vbox{x}",
                "$x^2\\over y$",
                "$$x$$",
                "fi x\\-y\\penalty-10000\\par",
                "\\shipout\\hbox{x}",
                "\\vbox{\\hsize=1pt x x x}",
            ]));
            sub(rng, out);
        }
        _ => {
            // Characters straight from the generator.
            for _ in 0..rng.below(20) {
                out.push(char::from(b' ' + rng.below(95) as u8));
            }
        }
    }
    if rng.one_in(3) {
        out.push(*rng.pick(&[' ', '\n', '%']));
    }
}

/// A random document.
pub fn document(rng: &mut Rng) -> String {
    let mut out = String::from(PREAMBLE);
    let n = 5 + rng.below(60);
    for _ in 0..n {
        statement(rng, 3, &mut out);
    }
    out.push_str("\n\\end\n");
    out
}

/// How one run ended.
enum Outcome {
    Fine,
    Crash(String),
    Timeout,
}

/// Runs `cmd` on `doc` in `dir` with a time limit.
fn run(cmd: &Path, extra: &[&str], dir: &Path, doc: &str) -> Outcome {
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(dir.join("fuzz.tex"), doc);
    let child = Command::new("timeout")
        .args(["-s", "KILL", &TIMEOUT.as_secs().to_string()])
        .arg(cmd)
        .args(extra)
        .args(["-ini", "-interaction=batchmode", "fuzz.tex"])
        .current_dir(dir)
        .env("RETEX_NO_SNAPSHOT", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output();
    let Ok(out) = child else {
        return Outcome::Fine;
    };
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    if out.status.code() == Some(137) || out.status.code() == Some(124) {
        return Outcome::Timeout;
    }
    let panicked = stderr.contains("panicked") || stdout.contains("panicked");
    // Through `timeout`, a signal shows as 128 + its number.
    let signal = out.status.code().is_none_or(|c| c > 128);
    if panicked || out.status.code() == Some(101) || signal {
        let msg = stderr.lines().find(|l| l.contains("panicked")).map_or_else(
            || format!("{}\n{stderr}", out.status),
            |l| format!("{l}\n{stderr}"),
        );
        return Outcome::Crash(msg);
    }
    Outcome::Fine
}

/// The `retex` binary built with the fuzz profile (or release).
fn retex_binary() -> Option<PathBuf> {
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    ["fuzz/retex", "release/retex"]
        .iter()
        .map(|p| target.join(p))
        .find(|p| p.exists())
}

/// Runs random documents for `duration` on `jobs` threads.
pub fn fuzz(out: &Path, duration: Duration, jobs: usize) -> ExitCode {
    let Some(retex) = retex_binary() else {
        eprintln!("build retex first: cargo build --profile fuzz -p retex");
        return ExitCode::FAILURE;
    };
    println!("fuzzing {}", retex.display());
    let found_dir = out.join("tex");
    let end = Instant::now() + duration;
    let runs = AtomicUsize::new(0);
    let found = AtomicUsize::new(0);
    let base = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64);
    std::thread::scope(|s| {
        for j in 0..jobs {
            let (retex, found_dir, runs, found) = (&retex, &found_dir, &runs, &found);
            s.spawn(move || {
                let mut rng = Rng((base ^ (j as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)) | 1);
                let dir =
                    std::env::temp_dir().join(format!("retex-fuzz-{}-{j}", std::process::id()));
                while Instant::now() < end {
                    let doc = document(&mut rng);
                    runs.fetch_add(1, Ordering::Relaxed);
                    match run(retex, &[], &dir, &doc) {
                        Outcome::Fine => {}
                        Outcome::Crash(msg) => {
                            if crate::save(found_dir, "crash", "tex", doc.as_bytes(), &msg) {
                                println!("tex: {}", msg.lines().next().unwrap_or(""));
                                found.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        Outcome::Timeout => {
                            // A hang only if LuaTeX finishes.
                            if let Outcome::Fine = run(Path::new("luatex"), &[], &dir, &doc)
                                && crate::save(
                                    found_dir,
                                    "hang",
                                    "tex",
                                    doc.as_bytes(),
                                    "timeout; luatex finishes",
                                )
                            {
                                println!("tex: hang");
                                found.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                }
                let _ = std::fs::remove_dir_all(&dir);
            });
        }
    });
    let found = found.load(Ordering::Relaxed);
    println!(
        "tex: {} documents, {found} new finding(s) in {}",
        runs.load(Ordering::Relaxed),
        found_dir.display()
    );
    if found == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
