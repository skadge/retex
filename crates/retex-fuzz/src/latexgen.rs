//! Random LaTeX documents for the lualatex format.
//!
//! Each document starts with the line `% format: latex` (which tells the
//! regression harness and `minimize.py` to use the format), loads the
//! article class and a random subset of fontspec, unicode-math, amsmath,
//! graphicx, tikz and hyperref, and has a random body: sectioning,
//! lists, tables, math, `\verb`, footnotes, floats, definitions, images,
//! pictures, links, font changes, Lua code and unbalanced input. retex
//! runs it in its default mode (several passes, preamble snapshots) or
//! with some of its options.

use std::fmt::Write as _;

use crate::mutate::Rng;

/// Packages a document may load.
const PACKAGES: &[&str] = &[
    "fontspec",
    "unicode-math",
    "amsmath",
    "amssymb",
    "graphicx",
    "tikz",
    "hyperref",
];

/// Words of text.
const WORDS: &[&str] = &[
    "lorem",
    "ipsum",
    "dolor",
    "sit",
    "amet",
    "office",
    "affine",
    "Wave",
    "AVATAR",
    "naïve",
    "Straße",
    "hyphenation",
    "x",
    "--",
    "---",
    "``quoted''",
    "\\LaTeX{}",
    "\\TeX",
    "\\today",
    "~",
    "\\\\",
    "\\par",
    "\n\n",
    "\\,",
    "\\@",
    "\\%",
    "\\&",
    "\\#",
    "\\$",
    "\\_",
    "\\{",
    "\\}",
    "\\textbackslash",
    "é",
    "\u{1F600}",
    "مرحبا",
    "नमस्ते",
];

/// Characters that are errors in text (or start something).
const SPECIALS: &[&str] = &["&", "#", "_", "^", "$", "{", "}", "%", "\\", "\\undefined"];

/// Labels and keys.
const LABELS: &[&str] = &["a", "b", "sec:x", "fig:1", "eq", "", "x y", "#", "é"];

fn words(rng: &mut Rng, out: &mut String) {
    for _ in 0..1 + rng.below(8) {
        if rng.one_in(25) {
            out.push_str(rng.word(SPECIALS));
        } else {
            out.push_str(rng.word(WORDS));
        }
        out.push(' ');
    }
}

/// What the preamble loaded.
#[derive(Clone, Copy, Default)]
struct Ctx {
    fontspec: bool,
    unicode_math: bool,
    amsmath: bool,
    graphicx: bool,
    tikz: bool,
    hyperref: bool,
}

/// Math material.
fn math(rng: &mut Rng, depth: usize, out: &mut String) {
    // (Most environments and commands need amsmath; errors are fine.)
    const ATOMS: &[&str] = &[
        "x",
        "x^2",
        "a_{i,j}",
        "\\alpha",
        "\\sum_{i=0}^n",
        "\\int_0^\\infty",
        "\\prod",
        "\\lim_{x\\to 0}",
        "\\infty",
        "\\partial",
        "\\mathbb{R}",
        "\\mathcal{L}",
        "\\mathrm{d}x",
        "\\mathbf{v}",
        "\\operatorname{sin}",
        "\\text{text}",
        "\\left(",
        "\\right)",
        "\\left.",
        "\\right|",
        "\\middle/",
        "\\big(",
        "\\Bigg]",
        "+",
        "-",
        "=",
        "<",
        "\\leq",
        "\\cdots",
        "\\ldots",
        "\\quad",
        "\\!",
        "&",
        "\\\\",
        "^",
        "_",
        "''",
        "\\over",
        "\\displaystyle",
        "\\scriptscriptstyle",
        "\\hat{x}",
        "\\widehat{xyz}",
        "\\overline{ab}",
        "\\underbrace{ab}_{c}",
        "\\overset{a}{b}",
        "\\xrightarrow{abc}",
        "\\not=",
        "\\notin",
        "\\mathchoice{a}{b}{c}{d}",
        "\\vcenter{x}",
        "\\hbox{$x$}",
        "\\tag{1}",
        "\\nonumber",
        "\\label{eq}",
        "\\intertext{x}",
        "\\symbf{x}",
        "\\mathscr{A}",
        "\\boldsymbol{x}",
        "\\big",
        "\\Uchar\"1D400",
        "\u{1D400}",
        "∑",
        "√",
    ];
    for _ in 0..1 + rng.below(6) {
        match rng.below(8) {
            0 if depth > 0 => {
                let f = rng.word(&[
                    "\\frac",
                    "\\dfrac",
                    "\\binom",
                    "\\sqrt",
                    "\\sqrt[3]",
                    "\\stackrel",
                ]);
                out.push_str(f);
                for _ in 0..2 {
                    out.push('{');
                    math(rng, depth - 1, out);
                    out.push('}');
                }
            }
            1 if depth > 0 => {
                let env = rng.word(&[
                    "matrix", "pmatrix", "bmatrix", "cases", "aligned", "array", "split",
                ]);
                let _ = write!(out, "\\begin{{{env}}}");
                if env == "array" {
                    out.push_str(rng.word(&["{cc}", "{l|r}", "{}", "{c@{}c}"]));
                }
                math(rng, depth - 1, out);
                out.push('&');
                math(rng, depth - 1, out);
                out.push_str("\\\\");
                math(rng, depth - 1, out);
                if !rng.one_in(10) {
                    let _ = write!(out, "\\end{{{env}}}");
                }
            }
            _ => out.push_str(rng.word(ATOMS)),
        }
        out.push(' ');
    }
}

/// One random piece of the body.
fn block(rng: &mut Rng, ctx: Ctx, depth: usize, out: &mut String) {
    let sub = |rng: &mut Rng, out: &mut String| {
        if depth > 0 {
            for _ in 0..1 + rng.below(3) {
                block(rng, ctx, depth - 1, out);
            }
        } else {
            words(rng, out);
        }
    };
    // Package commands mostly when the package is loaded.
    let has = |p: bool, rng: &mut Rng| p || rng.one_in(10);
    match rng.below(34) {
        0..=4 => words(rng, out),
        5 => {
            let cmd = rng.word(&[
                "\\section",
                "\\section*",
                "\\subsection",
                "\\subsubsection",
                "\\paragraph",
                "\\part",
                "\\section[short]",
            ]);
            out.push_str(cmd);
            out.push('{');
            words(rng, out);
            out.push('}');
            if rng.one_in(2) {
                let _ = write!(out, "\\label{{{}}}", rng.word(LABELS));
            }
        }
        6 => {
            let _ = write!(
                out,
                "{}{{{}}}",
                rng.word(&[
                    "\\ref",
                    "\\pageref",
                    "\\eqref",
                    "\\autoref",
                    "\\cite",
                    "\\label"
                ]),
                rng.word(LABELS)
            );
        }
        7 => {
            let env = rng.word(&["itemize", "enumerate", "description"]);
            let _ = write!(out, "\\begin{{{env}}}");
            for _ in 0..rng.below(5) {
                out.push_str(rng.word(&["\\item ", "\\item[x] ", "\\item[] "]));
                sub(rng, out);
            }
            if !rng.one_in(10) {
                let _ = write!(out, "\\end{{{env}}}");
            }
        }
        8 => {
            let spec = rng.word(&[
                "{lcr}",
                "{|l|c|r|}",
                "{p{2cm}c}",
                "{@{}l@{}}",
                "{*{3}{c}}",
                "{c}",
                "{}",
                "{lll",
                "{!{x}c}",
                "{>{\\bfseries}l}",
            ]);
            let _ = write!(out, "\\begin{{tabular}}{spec}");
            for _ in 0..rng.below(4) {
                for _ in 0..rng.below(4) {
                    sub(rng, out);
                    out.push_str(" & ");
                }
                out.push_str(rng.word(&["\\\\", "\\\\ \\hline", "\\\\[2pt]", "\\cr", ""]));
            }
            if rng.one_in(3) {
                out.push_str("\\multicolumn{2}{c}{x}");
            }
            if !rng.one_in(10) {
                out.push_str("\\end{tabular}");
            }
        }
        9 => {
            let (open, close) = *rng.pick(&[
                ("$", "$"),
                ("\\(", "\\)"),
                ("\\[", "\\]"),
                ("$$", "$$"),
                ("\\begin{equation}", "\\end{equation}"),
                ("\\begin{equation*}", "\\end{equation*}"),
                ("\\begin{align}", "\\end{align}"),
                ("\\begin{align*}", "\\end{align*}"),
                ("\\begin{gather}", "\\end{gather}"),
                ("\\begin{multline}", "\\end{multline}"),
                ("\\begin{eqnarray}", "\\end{eqnarray}"),
                ("\\ensuremath{", "}"),
            ]);
            let ams = [
                "\\begin{equation*}",
                "\\begin{align}",
                "\\begin{align*}",
                "\\begin{gather}",
                "\\begin{multline}",
            ];
            let (open, close) = if ams.contains(&open) && !has(ctx.amsmath, rng) {
                ("$", "$")
            } else {
                (open, close)
            };
            out.push_str(open);
            math(rng, 2, out);
            if !rng.one_in(12) {
                out.push_str(close);
            }
        }
        10 => {
            let d = rng.word(&["|", "+", "!", "*"]);
            let _ = write!(
                out,
                "\\verb{d}{}{d}",
                rng.word(&["x#y", "\\par", "{", "%", "a b", "$x$", "~"])
            );
            if rng.one_in(4) {
                out.push_str("\\verb*|a b|");
            }
        }
        11 => {
            out.push_str("\\begin{verbatim}\n");
            words(rng, out);
            out.push_str("\n\\end{verbatim}\n");
        }
        12 => {
            out.push_str(rng.word(&["\\footnote{", "\\marginpar{", "\\footnotetext{", "\\mbox{"]));
            sub(rng, out);
            out.push('}');
        }
        13 => {
            let env = rng.word(&["figure", "table", "figure*", "table*"]);
            let place = rng.word(&["", "[h]", "[htbp]", "[H]", "[!t]", "[p]", "[x]"]);
            let _ = write!(out, "\\begin{{{env}}}{place}\\centering ");
            sub(rng, out);
            if rng.one_in(2) {
                out.push_str("\\caption{");
                words(rng, out);
                out.push('}');
            }
            let _ = write!(out, "\\label{{{}}}", rng.word(LABELS));
            if !rng.one_in(10) {
                let _ = write!(out, "\\end{{{env}}}");
            }
        }
        14 => {
            let (cmd, args) = *rng.pick(&[
                ("\\newcommand{\\foo}", "{x#1}"),
                ("\\newcommand{\\foo}[1]", "{x#1}"),
                ("\\newcommand{\\foo}[2][d]", "{#1-#2}"),
                ("\\renewcommand{\\foo}[1]", "{\\foo{#1}}"),
                ("\\providecommand{\\bar}", "{bar}"),
                ("\\newcommand*{\\baz}[9]", "{#9}"),
                ("\\newenvironment{env}", "{\\begin{center}}{\\end{center}}"),
                ("\\renewenvironment{env}[1]", "{[#1}{]}"),
                ("\\def\\foo", "{\\foo}"),
                ("\\let\\foo", "\\relax"),
                ("\\newcounter{cnt}", ""),
                ("\\setcounter{cnt}", "{-5}"),
                ("\\addtocounter{page}", "{1000}"),
                ("\\setlength{\\parindent}", "{-1cm}"),
                ("\\setlength{\\textwidth}", "{1pt}"),
                ("\\newlength{\\len}", ""),
            ]);
            out.push_str(cmd);
            out.push_str(args);
            if rng.one_in(2) {
                out.push_str(rng.word(&[
                    "\\foo{a}",
                    "\\foo[b]{c}",
                    "\\bar",
                    "\\baz",
                    "\\begin{env}x\\end{env}",
                    "\\begin{env}{y}z\\end{env}",
                    "\\thecnt",
                    "\\Roman{cnt}",
                    "\\alph{page}",
                    "\\fnsymbol{cnt}",
                ]));
            }
        }
        15 if has(ctx.graphicx, rng) => {
            let opts = rng.word(&[
                "",
                "[width=2cm]",
                "[width=\\linewidth,angle=45]",
                "[scale=0]",
                "[height=-1cm]",
                "[page=3]",
                "[trim=1 2 3 4,clip]",
                "[viewport=0 0 10 10]",
                "[bogus=1]",
            ]);
            let file = rng.word(&[
                "example-image-a",
                "example-image-b.jpg",
                "example-image.png",
                "example-image-a.pdf",
                "nonexistent",
                "",
            ]);
            let _ = write!(out, "\\includegraphics{opts}{{{file}}}");
        }
        16 if has(ctx.graphicx, rng) => {
            let cmd = rng.word(&[
                "\\rotatebox{30}",
                "\\scalebox{-1}",
                "\\scalebox{0}",
                "\\resizebox{0pt}{!}",
                "\\resizebox{2cm}{1cm}",
                "\\reflectbox",
                "\\fbox",
                "\\framebox[3cm][r]",
                "\\parbox{1pt}",
                "\\makebox[0pt][l]",
                "\\raisebox{-2ex}",
                "\\colorbox{red}",
                "\\textcolor{blue}",
            ]);
            out.push_str(cmd);
            out.push('{');
            sub(rng, out);
            out.push('}');
        }
        17 if has(ctx.tikz, rng) => {
            out.push_str("\\begin{tikzpicture}");
            for _ in 0..1 + rng.below(4) {
                out.push_str(rng.word(&[
                    "\\draw (0,0) -- (1,1);",
                    "\\draw[->,thick,red] (0,0) arc (0:270:1);",
                    "\\fill[blue!20] (0,0) circle (1);",
                    "\\node[draw] at (1,2) {text};",
                    "\\node (a) {A}; \\node[right of=a] (b) {B}; \\draw (a) -- (b);",
                    "\\foreach \\i in {1,...,5} {\\draw (\\i,0) -- (\\i,1);}",
                    "\\draw (0,0) .. controls (1,1) and (2,-1) .. (3,0);",
                    "\\draw[scale=0] (0,0) -- (1,1);",
                    "\\draw (0,0) -- (16000pt,0);",
                    "\\pgfmathparse{1/0}",
                    "\\draw plot[domain=0:3] (\\x,{sin(\\x r)});",
                    "\\shade[left color=red] (0,0) rectangle (1,1);",
                    "\\clip (0,0) circle (1);",
                    "\\draw (0,0) grid (3,3);",
                    "\\path[use as bounding box] (0,0);",
                    "\\draw (0,0) -- ;",
                    "\\node {$x^2$};",
                ]));
            }
            if !rng.one_in(10) {
                out.push_str("\\end{tikzpicture}");
            }
        }
        18 if has(ctx.hyperref, rng) => {
            out.push_str(rng.word(&[
                "\\href{https://example.org/x#y}{link}",
                "\\url{https://example.org/~x?a=b&c#d}",
                "\\hyperlink{t}{to t}",
                "\\hypertarget{t}{t}",
                "\\texorpdfstring{$x$}{x}",
                "\\pdfbookmark{x}{y}",
                "\\href{run:x}{y}",
                "\\nolinkurl{x}",
                "\\hypersetup{colorlinks}",
                "\\phantomsection",
            ]));
        }
        19 => {
            out.push_str(rng.word(&[
                "\\textbf{",
                "\\emph{",
                "\\textit{",
                "\\texttt{",
                "\\textsc{",
                "\\textsf{",
                "\\underline{",
                "{\\large ",
                "{\\Huge ",
                "{\\tiny ",
                "\\textsuperscript{",
            ]));
            sub(rng, out);
            out.push('}');
        }
        20 => {
            let env = rng.word(&[
                "center",
                "quote",
                "flushright",
                "abstract",
                "minipage}{3cm",
                "quotation",
                "verse",
                "env",
                "nonexistent",
            ]);
            let _ = write!(out, "\\begin{{{env}}}");
            sub(rng, out);
            if !rng.one_in(8) {
                let name = env.split('}').next().unwrap_or(env);
                let _ = write!(out, "\\end{{{name}}}");
            }
        }
        21 => {
            out.push_str(rng.word(&[
                "\\newpage",
                "\\clearpage",
                "\\cleardoublepage",
                "\\linebreak",
                "\\pagebreak[4]",
                "\\nopagebreak",
                "\\noindent",
                "\\hspace{-1cm}",
                "\\hspace*{\\fill}",
                "\\vspace{2in}",
                "\\vspace*{-5cm}",
                "\\hfill",
                "\\vfill",
                "\\rule{1cm}{100cm}",
                "\\rule{-1pt}{1pt}",
                "\\smallskip",
                "\\tableofcontents",
                "\\listoffigures",
                "\\maketitle",
                "\\appendix",
                "\\twocolumn",
                "\\onecolumn",
                "\\pagestyle{empty}",
                "\\thispagestyle{headings}",
                "\\pagenumbering{roman}",
            ]));
        }
        22 if has(ctx.fontspec, rng) => {
            let font = crate::fontgen::NAMES[rng.below(crate::fontgen::NAMES.len())];
            let file = crate::fontgen::FILES[rng.below(crate::fontgen::FILES.len())];
            let cmd = rng.word(&[
                "\\fontspec",
                "\\setmainfont",
                "\\setsansfont",
                "\\newfontfamily\\ff",
                "\\setmathfont",
            ]);
            let name = if rng.one_in(2) { font } else { file };
            let _ = write!(out, "{cmd}{{{name}}}[{}]", fontspec_options(rng));
            if cmd.starts_with("\\newfontfamily") {
                out.push_str("{\\ff ");
                out.push_str(&crate::fontgen::text(rng));
                out.push('}');
            } else {
                out.push_str(&crate::fontgen::text(rng));
            }
        }
        23 if has(ctx.fontspec, rng) => {
            let _ = write!(out, "\\addfontfeatures{{{}}}", fontspec_options(rng));
            out.push_str(&crate::fontgen::text(rng));
        }
        24 => {
            out.push_str(&crate::fontgen::text(rng));
        }
        25 => {
            let _ = write!(out, "\\directlua{{{}}}", crate::luagen::chunk(rng));
        }
        26 => {
            out.push_str("\\begin{thebibliography}{9}\\bibitem{a} A. ");
            words(rng, out);
            out.push_str("\\bibitem[x]{b} B.");
            if !rng.one_in(8) {
                out.push_str("\\end{thebibliography}");
            }
        }
        27 => {
            // Raw TeX.
            out.push_str(rng.word(&[
                "\\makeatletter\\@tempa",
                "\\makeatletter\\def\\@tempa{x}\\makeatother",
                "\\catcode`\\@=11 ",
                "\\csname foo\\endcsname",
                "\\expandafter\\show\\csname x\\endcsname",
                "\\showthe\\textwidth",
                "\\the\\value{page}",
                "\\input{nonexistent}",
                "\\input{fuzz}",
                "\\include{fuzz}",
                "\\end{document}",
                "\\begin{document}",
                "\\documentclass{article}",
                "\\usepackage{color}",
                "\\errmessage{x}",
                "\\batchmode",
                "\\tracingall",
                "\\showlists",
                "\\shipout\\hbox{x}",
                "\\vadjust{x}",
                "\\insert100{x}",
                "\\mark{x}",
                "\\output={}",
                "\\everypar{\\relax}",
                "\\protect\\foo",
                "\\DeclareRobustCommand{\\qq}{q}\\qq",
                "\\ExplSyntaxOn \\tl_set:Nn \\l_tmpa_tl {x} \\tl_use:N \\l_tmpa_tl \\ExplSyntaxOff",
                "\\NewDocumentCommand{\\nd}{m o}{#1}\\nd{a}[b]",
                "\\IfFileExists{fuzz.aux}{y}{n}",
                "\\immediate\\write18{true}",
                "\\luaexec{tex.print('x')}",
            ]));
        }
        28 => {
            // A paragraph with odd parameters.
            out.push_str(rng.word(&[
                "\\parshape 2 1cm 2cm 0pt 1pt ",
                "\\hangindent=-3cm \\hangafter=-2 ",
                "\\looseness=-1 ",
                "\\emergencystretch=16383pt ",
                "\\tolerance=-1 ",
                "\\pretolerance=10000 ",
                "\\linewidth=0pt ",
                "\\baselineskip=0pt ",
                "\\lineskiplimit=100pt ",
                "\\parskip=0pt plus 1fil ",
                "\\raggedright ",
                "\\sloppy ",
                "\\frenchspacing ",
            ]));
            sub(rng, out);
            out.push_str("\\par ");
        }
        29 => {
            // A TeX statement from the ini-mode vocabulary.
            let mut s = String::new();
            crate::texgen::statement_for_latex(rng, &mut s);
            out.push_str(&s);
        }
        30 => {
            out.push('{');
            sub(rng, out);
            if !rng.one_in(6) {
                out.push('}');
            }
        }
        _ => sub(rng, out),
    }
    if rng.one_in(3) {
        out.push(*rng.pick(&[' ', '\n', '\n', '%']));
    }
}

/// fontspec options.
fn fontspec_options(rng: &mut Rng) -> String {
    const OPTIONS: &[&str] = &[
        "Ligatures=TeX",
        "Ligatures=Rare",
        "Ligatures={Common,Discretionary}",
        "Numbers=OldStyle",
        "Numbers={Proportional,Lining}",
        "Letters=SmallCaps",
        "Scale=2",
        "Scale=MatchLowercase",
        "Scale=0",
        "LetterSpace=5",
        "LetterSpace=-100",
        "FakeBold=2",
        "FakeSlant=0.3",
        "FakeStretch=0",
        "Color=FF0000",
        "Color=red",
        "Opacity=0.5",
        "Script=Arabic",
        "Script=Devanagari",
        "Script=Hebrew",
        "Script=Math",
        "Script=Nonexistent",
        "Language=Turkish",
        "Language=Arabic",
        "RawFeature=+ss01",
        "RawFeature={+zzzz;-kern}",
        "Renderer=HarfBuzz",
        "Renderer=Node",
        "Renderer=Base",
        "Kerning=Off",
        "Contextuals=Alternate",
        "StylisticSet=3",
        "CharacterVariant=1:2",
        "Variant=2",
        "Style=Swash",
        "Fractions=On",
        "VerticalPosition=Superior",
        "Mapping=tex-text",
        "Extension=.otf",
        "Path=/nonexistent/",
        "BoldFont=*",
        "ItalicFont=nonexistent",
        "SizeFeatures={{Size=-8,Font=*}}",
        "WordSpace=3",
        "PunctuationSpace=0",
        "HyphenChar=None",
        "Alternate=1",
    ];
    let n = rng.below(4);
    let opts: Vec<&str> = (0..n).map(|_| rng.word(OPTIONS)).collect();
    opts.join(",")
}

/// A random LaTeX document and retex's options for it.
pub fn document(rng: &mut Rng) -> (String, Vec<&'static str>) {
    let mut out = String::from("% format: latex\n\\documentclass");
    out.push_str(rng.word(&[
        "",
        "",
        "[twocolumn]",
        "[a5paper,12pt]",
        "[draft]",
        "[leqno,fleqn]",
    ]));
    out.push_str("{article}\n");
    let mut have = Vec::new();
    for p in PACKAGES {
        if rng.one_in(3) {
            let _ = writeln!(out, "\\usepackage{{{p}}}");
            have.push(*p);
        }
    }
    let ctx = Ctx {
        fontspec: have.contains(&"fontspec") || have.contains(&"unicode-math"),
        unicode_math: have.contains(&"unicode-math"),
        amsmath: have.contains(&"amsmath"),
        graphicx: have.contains(&"graphicx") || have.contains(&"tikz"),
        tikz: have.contains(&"tikz"),
        hyperref: have.contains(&"hyperref"),
    };
    if ctx.fontspec && rng.one_in(2) {
        let font = rng.word(crate::fontgen::NAMES);
        let _ = writeln!(out, "\\setmainfont{{{font}}}[{}]", fontspec_options(rng));
    }
    if ctx.unicode_math && rng.one_in(2) {
        let font = rng.word(&[
            "Latin Modern Math",
            "latinmodern-math.otf",
            "texgyretermes-math.otf",
            "Noto Sans Math",
            "lmroman10-regular.otf",
        ]);
        let _ = writeln!(out, "\\setmathfont{{{font}}}");
    }
    if rng.one_in(4) {
        // Preamble definitions.
        out.push_str(rng.word(&[
            "\\newcommand{\\foo}[1]{[#1]}\n",
            "\\title{T}\\author{A}\\date{}\n",
            "\\setcounter{secnumdepth}{-1}\n",
            "\\renewcommand{\\thesection}{\\Alph{section}}\n",
            "\\makeatletter\\def\\@seccntformat#1{}\\makeatother\n",
            "\\directlua{callback.register('pre_linebreak_filter', function(h) return true end)}\n",
        ]));
    }
    out.push_str("\\begin{document}\n");
    let n = 3 + rng.below(30);
    for _ in 0..n {
        block(rng, ctx, 3, &mut out);
    }
    if !rng.one_in(20) {
        out.push_str("\n\\end{document}\n");
    }
    let args = match rng.below(8) {
        0 => vec!["--passes=1"],
        1 => vec!["--compat=lualatex"],
        2 => vec!["--no-aux-dir"],
        _ => vec![],
    };
    (out, args)
}

/// The LaTeX documents for [`crate::runner`]: slower than ini-mode
/// ones, with a longer time limit; a quarter run twice, the second time
/// with the auxiliary files (and the preamble snapshot) of the first.
pub const MODE: crate::runner::Mode = crate::runner::Mode {
    name: "latex",
    generate: document,
    args: &[],
    reference: "lualatex",
    timeout: std::time::Duration::from_secs(60),
    twice: |rng| rng.one_in(4),
};
