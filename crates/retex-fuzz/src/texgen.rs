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

/// More statements: splitting, inserts, marks, directions, LuaTeX's math
/// parameters and characters, expansion and the PDF backend.
const MORE_ATOMS: &[&str] = &[
    r"\setbox1\vsplit0 to -1pt",
    r"\setbox1\vsplit0 upto 5pt",
    r"\setbox0\vbox{\hrule height 5pt\penalty0\hrule height 5pt}\setbox1\vsplit0 to 3pt",
    r"\splitmaxdepth=-1pt",
    r"\splittopskip=2pt plus 1fil",
    r"\vbox{\insert255{x}}",
    r"\insert0{\vskip 1pt}",
    r"\insert254{\penalty-10000}",
    r"\insert100{\insert100{x}}",
    r"\count100=500 \dimen100=10pt \skip100=1pt",
    r"\holdinginserts=1",
    r"\floatingpenalty=-10000",
    r"\splitfirstmark",
    r"\splitfirstmarks5",
    r"\botmarks2",
    r"\topmarks0",
    r"\marks65535{x}",
    r"\marks-1{x}",
    r"\mark{\mark{x}}",
    r"\clearmarks3",
    r"\vadjust pre{\kern2pt}",
    r"\vadjust{\vadjust{x}}",
    r"\vadjust{\insert100{y}}",
    r"\hbox{\vadjust{x}}",
    r"\localleftbox{\hbox{L}}",
    r"\localrightbox{\vrule width 5pt}",
    r"\localleftbox{\localleftbox{x}}",
    r"\localinterlinepenalty=100",
    r"\localbrokenpenalty=-100",
    r"\pardir TRT",
    r"\pardir TLT",
    r"\textdir TRT",
    r"\textdir RTT",
    r"\mathdir TRT",
    r"\linedir TRT",
    r"\boxdir0 TRT",
    r"\pagedir TRT",
    r"\hbox dir TRT{ab}",
    r"\vbox dir RTT{ab}",
    r"\Umathaxis\textstyle=5pt",
    r"\Umathquad\displaystyle=-1pt",
    r"\Umathfractionrule\textstyle=16383pt",
    r"\Umathsubshiftdown\scriptstyle=-16383pt",
    r"\Umathoverbarkern\crampedtextstyle=1pt",
    r"\Umathstackvgap\displaystyle=0pt",
    r"\Umathradicalkern\textstyle=-5pt",
    r"\Umathradicaldegreeraise\textstyle=200",
    r"\Umathspaceafterscript\textstyle=1pt",
    r"\Umathordordspacing\textstyle=3mu",
    r"\Umathopbinspacing\displaystyle=1mu plus 1fil",
    r"\Umathlimitabovebgap\textstyle=1pt",
    r"\Umathconnectoroverlapmin\textstyle=1pt",
    r"\Umathcode`a=0 1 `b",
    r"\Umathcode`x=7 255 `y",
    r#"\Umathchardef\q=1 1 "1D400"#,
    r#"\Udelcode`(=0 "28"#,
    r#"\Umathchar"0"00"0041"#,
    r#"\Udelimiter 4 0 "28"#,
    r#"\Uoverdelimiter 0 "23DE{x}"#,
    r#"\Uunderdelimiter 0 "23DF{x}"#,
    r#"\Uhextensible 0 "2190"#,
    r#"\Uradical 0 "221A {x}"#,
    r#"\Uroot 0 "221A {3}{x}"#,
    r"\Ustack{a\over b}",
    r"\Uskewed /{a}{b}",
    r"\Uskewedwithdelims /()",
    r"\Ustartmath x\Ustopmath",
    r"\Ustartdisplaymath x\Ustopdisplaymath",
    r"\Ustartmath\Ustartmath",
    r"\Ustopmath",
    r"\Usuperscript",
    r"\Usubscript",
    r"\Unosuperscript",
    r"\Unosubscript",
    r"\Uleft( x\Umiddle| y\Uright)",
    r"\Uleft\Uright",
    r"\Umathaccent bottom 0 0 `x",
    r"\Umathaccent fixed 0 0 `\^ {x}",
    r"\Uchar-1",
    r#"\Uchar"110000"#,
    r"\Uchar0",
    r"\Uchar 32",
    r#"\Uchar"D800"#,
    r#"\Uchar"10FFFF"#,
    r"\Ucharcat 65 11",
    r"\Ucharcat 65 99",
    r"\Ucharcat 1 1",
    r"\Ucharcat-1 12",
    r"\scantokens{\scantokens{\scantokens{x}}}",
    r"\scantokens{\endinput}",
    r"\scantokens{\input fuzzout }",
    r"\everyeof{\noexpand}\edef\x{\scantokens{a}}",
    r"\edef\x{\scantokens{\x}}",
    r"\csname\csname a\endcsname\endcsname",
    r"\csname\csname\csname\endcsname\endcsname\endcsname",
    r"\csname\relax\endcsname",
    r"\csname\par\endcsname",
    r"\csname\hbox\endcsname",
    r"\csname x\string\endcsname",
    r"\expandafter\def\csname\endcsname{x}\csname\endcsname",
    r"\begincsname a\endcsname",
    r"\lastnamedcs",
    r"\ifcsname\csname\endcsname\endcsname\fi",
    r"\edef\x{\unexpanded{\a#}}",
    r"\edef\x{\unexpanded\expandafter{\x}}",
    r"\unexpanded",
    r"\expanded{\a\b}",
    r"\expanded{\unexpanded{\x}}",
    r"\edef\x{\detokenize{##\par}}",
    r"\detokenize\expandafter{\x}",
    r"\detokenize",
    r"\immediateassignment\count1=5",
    r"\immediateassigned{\def\x{y}}",
    r"\pdfextension obj{x}",
    r"\pdfextension obj reserveobjnum",
    r"\pdfextension obj useobjnum 99999 {x}",
    r"\pdfextension obj stream{x}",
    r"\pdfextension obj file{nonexistent}",
    r"\pdfextension refobj 1",
    r"\pdfextension refobj -1",
    r"\pdfextension xform 0",
    r"\pdfextension refxform 1",
    r"\pdfextension refxform 999",
    r"\pdfextension ximage{nonexistent.png}",
    r"\pdfextension refximage 1",
    r"\pdfextension outline goto page 1{/Fit}{x}",
    r"\pdfextension outline count -5 goto name{x}{y}",
    r"\pdfextension thread num 1",
    r"\pdfextension startthread name{t}",
    r"\pdfextension endthread",
    r"\pdfextension startlink attr{/C[1 0 0]} goto page 1{/Fit}",
    r"\pdfextension startlink user{/S/URI/URI(x)}",
    r"\pdfextension endlink",
    r"\pdfextension save",
    r"\pdfextension restore",
    r"\pdfextension setmatrix{1 0 0 1}",
    r"\pdfextension setmatrix{x}",
    r"\pdfextension colorstack 0 push{1 0 0 rg}",
    r"\pdfextension colorstack 0 pop",
    r"\pdfextension colorstack 99 current",
    r"\pdfextension colorstackinit page direct{0 g}",
    r"\pdfextension info{/Title(x)}",
    r"\pdfextension catalog{/PageMode/UseNone} openaction goto page 1{/Fit}",
    r"\pdfextension names{/x 1 0 R}",
    r"\pdfextension trailer{/x 1}",
    r"\pdfextension mapfile{nonexistent.map}",
    r"\pdfextension mapline{cmr10 CMR10 <cmr10.pfb}",
    r"\pdfextension fontattr\rm{/x 1}",
    r"\pdfextension glyphtounicode{a}{0041}",
    r"\pdfextension literal direct{0 0 m}",
    r"\pdfextension literal page{q Q}",
    r"\pdfextension literal shipout{x}",
    r"\pdfextension dest num 5 fitr width 10pt",
    r"\pdfextension dest name{x} fitbh",
    r"\pdfextension annot reserveobjnum",
    r"\pdfextension annot useobjnum 1 {/x}",
    r"\pdfextension linkstate 1",
    r"\pdfextension nonexistent",
    r"\pdfvariable horigin=-1in",
    r"\pdfvariable vorigin=16383pt",
    r"\pdfvariable compresslevel=10",
    r"\pdfvariable objcompresslevel=3",
    r"\pdfvariable minorversion=99",
    r"\pdfvariable majorversion=2",
    r"\pdfvariable decimaldigits=-5",
    r"\pdfvariable decimaldigits=10",
    r"\pdfvariable pkresolution=0",
    r"\pdfvariable imageresolution=-1",
    r"\pdfvariable gentounicode=1",
    r"\pdfvariable linkmargin=-10pt",
    r"\pdfvariable threadmargin=1pt",
    r"\pdfvariable pageattr{/Rotate 90}",
    r"\pdfvariable pagesattr{/x 1}",
    r"\pdfvariable pageresources{/x 1}",
    r"\pdfvariable nonexistent=1",
    r"\showthe\pdffeedback lastlink",
    r"\showthe\pdffeedback lastannot",
    r"\pdffeedback xformname 1",
    r"\pdffeedback fontname\rm",
    r"\pdffeedback fontobjnum\rm",
    r"\pdffeedback fontsize\rm",
    r"\pdffeedback pageref 1",
    r"\pdffeedback colorstackinit page{0 g}",
    r"\pdffeedback creationdate",
    r"\pdffeedback nonexistent",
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
        0..=3 => out.push_str(rng.word(ATOMS)),
        4 | 5 => out.push_str(rng.word(MORE_ATOMS)),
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

/// A statement with an OpenType font loaded through luaotfload.
fn opentype(rng: &mut Rng, out: &mut String) {
    let name = rng.word(&["\\o", "\\p", "\\rm"]);
    match rng.below(8) {
        0..=2 => {
            let _ = write!(
                out,
                "\\font{name}={{{}}}{} {name} {}",
                crate::fontgen::spec(rng),
                crate::fontgen::size(rng),
                crate::fontgen::text(rng)
            );
        }
        3 => {
            let _ = write!(
                out,
                "{name} {}\\par{}",
                crate::fontgen::text(rng),
                rng.word(&["", "\\showlists", "\\showbox0", "\\shipout\\hbox{x}"])
            );
        }
        4 => {
            // An OpenType math font in all families.
            let _ = write!(
                out,
                "\\font\\m={{{}}}{} \\textfont0=\\m \\scriptfont0=\\m \\textfont1=\\m \
                 \\textfont2=\\m \\scriptfont2=\\m \\textfont3=\\m \\scriptscriptfont3=\\m \
                 \\Umathcode`x=0 1 `x ${}$",
                rng.word(&[
                    "file:latinmodern-math.otf",
                    "file:texgyretermes-math.otf:mode=base;script=math",
                    "name:Noto Sans Math",
                    "file:lmroman10-regular.otf",
                ]),
                crate::fontgen::size(rng),
                rng.word(&[
                    "x^2_3",
                    r"\Umathchar 1 0 `x",
                    r#"\Uradical 0 "221A {x}"#,
                    r#"\Uroot 0 "221A {3}{x}"#,
                    r#"\Uleft 0 "28 x \Uright 0 "29"#,
                    r#"\Uoverdelimiter 0 "23DE{xx}"#,
                    r#"\Umathaccent 0 0 "302 {x}"#,
                    r#"\Umathchar 1 0 "222B\limits^a_b"#,
                    r#"\Udelimiter 4 0 "7B x \over y"#,
                    r"{x\over y}\mathchoice{a}{b}{c}{d}",
                    r#"\Uhextensible 0 "2190"#,
                    r"\Ustack{x \atop y}",
                ])
            );
        }
        5 => {
            let _ = write!(
                out,
                "\\showthe\\fontdimen{} {name}",
                rng.word(&["1", "2", "6", "7", "8", "22", "99"])
            );
        }
        6 => {
            let _ = write!(
                out,
                "\\directlua{{pcall(function() local f = font.getfont(font.id('{}')) \
                 if f then {} end end)}}",
                &name[1..],
                rng.word(&[
                    "for k in pairs(f.characters) do local c = f.characters[k] end",
                    "f.characters[65] = nil",
                    "f.size = -1",
                    "font.setfont(font.id('o'), f)",
                    "texio.write_nl(tostring(f.name))",
                    "local x = f.parameters.quad",
                    "local x = f.resources",
                ])
            );
        }
        _ => {
            let _ = write!(
                out,
                "\\setbox0\\hbox{{{name} {}}}\\showbox0 \\wd0",
                crate::fontgen::text(rng)
            );
        }
    }
}

/// A random document.
pub fn document(rng: &mut Rng) -> String {
    let otf = rng.one_in(3);
    let mut out = if otf {
        // The font loader needs plain TeX's allocation macros and
        // ltluatex's callback management.
        PREAMBLE.replacen(
            "extraprimitives())}\n",
            "extraprimitives())}\n\\input plain \\input ltluatex\n\
             \\directlua{require('luaotfload-main') luaotfload.main()}\n",
            1,
        )
    } else {
        PREAMBLE.to_owned()
    };
    let n = 5 + rng.below(60);
    for _ in 0..n {
        if otf && rng.one_in(4) {
            opentype(rng, &mut out);
        } else {
            statement(rng, 3, &mut out);
        }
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
