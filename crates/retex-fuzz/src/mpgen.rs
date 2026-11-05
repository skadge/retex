//! Random MetaPost programs for the `mp` target: expressions of every
//! type (numerics, pairs, colours, transforms, paths, pens, pictures,
//! strings, booleans), equations for the linear solver, path
//! construction with every connector, macros and loops that end, and
//! numbers at the edges of each number system.

use std::fmt::Write as _;

/// `writeln!` to the generator's output, its arguments evaluated first
/// (they may draw from the generator).
macro_rules! emitln {
    ($g:expr, $($arg:tt)*) => {{
        let line = format!($($arg)*);
        $g.out.push_str(&line);
        $g.out.push('\n');
    }};
}

/// `write!` to the generator's output, likewise.
macro_rules! emit {
    ($g:expr, $($arg:tt)*) => {{
        let text = format!($($arg)*);
        $g.out.push_str(&text);
    }};
}

use crate::mutate::Rng;

/// Variables of each type, declared at the start.
const NUMERICS: &[&str] = &["a", "b", "c", "n[1]", "n[2]", "x1", "y1"];
const PAIRS: &[&str] = &["p", "q", "zz1", "zz2", "w"];
const PATHS: &[&str] = &["P", "Q", "R"];
const PENS: &[&str] = &["pp", "qq"];
const PICTURES: &[&str] = &["pic", "currentpicture"];
const STRINGS: &[&str] = &["s", "t"];
const TRANSFORMS: &[&str] = &["T", "U"];
const COLORS: &[&str] = &["col", "kol"];

/// A random MetaPost program (with plain.mp loaded when `plain`).
pub fn program(rng: &mut Rng, plain: bool) -> String {
    let mut g = Gen {
        rng,
        out: String::new(),
        depth: 0,
        plain,
        macros: Vec::new(),
    };
    g.program();
    g.out
}

struct Gen<'a> {
    rng: &'a mut Rng,
    out: String,
    depth: usize,
    plain: bool,
    /// Macros defined so far (none calls a later one: no recursion).
    macros: Vec<String>,
}

impl Gen<'_> {
    fn program(&mut self) {
        if self.plain {
            self.out.push_str("input plain;\n");
        }
        if self.rng.one_in(3) {
            let p = self.rng.word(&["8", "16", "34", "1", "38", "100"]);
            emitln!(self, "numberprecision:={p};");
        }
        if self.rng.one_in(4) {
            self.out.push_str("warningcheck:=0;\n");
        }
        self.out.push_str(
            "numeric a,b,c,n[],x[],y[]; pair p,q,zz[],w; path P,Q,R; pen pp,qq; \
             picture pic; string s,t; transform T,U; color col,kol; boolean bb;\n",
        );
        let n = 3 + self.rng.below(25);
        for _ in 0..n {
            self.statement();
        }
        if self.rng.one_in(2) {
            self.out.push_str("shipout currentpicture;\n");
        }
        self.out.push_str("end.\n");
    }

    fn statement(&mut self) {
        if self.depth > 3 {
            self.simple();
            return;
        }
        self.depth += 1;
        match self.rng.below(14) {
            0..=6 => self.simple(),
            7 => {
                let v = self.rng.word(&["k", "i", "j"]);
                let (a, b) = (self.small(), self.small());
                let step = *self.rng.pick(&["1", "0.5", "-1", "3", "0.25"]);
                emit!(self, "for {v}={a} step {step} until {b}: ");
                // A loop of at most some thousand rounds.
                for _ in 0..1 + self.rng.below(3) {
                    self.statement();
                }
                self.out.push_str("endfor;\n");
            }
            8 => {
                self.out.push_str("for e=");
                for i in 0..1 + self.rng.below(4) {
                    if i > 0 {
                        self.out.push(',');
                    }
                    let x = self.expr(0);
                    self.out.push_str(&x);
                }
                self.out.push_str(": show e; endfor;\n");
            }
            9 => {
                let c = self.boolean();
                emit!(self, "if {c}: ");
                self.statement();
                if self.rng.one_in(2) {
                    self.out.push_str("else: ");
                    self.statement();
                }
                self.out.push_str("fi;\n");
            }
            10 => self.define(),
            11 => {
                let name = self.macros.last().cloned();
                if let Some(m) = name {
                    let a = self.expr(0);
                    emitln!(self, "{m}({a});");
                } else {
                    self.simple();
                }
            }
            12 => {
                emitln!(
                    self,
                    "begingroup save a,p; a:={}; p:={}; show a,p endgroup;",
                    self.numeric(),
                    self.pair()
                );
            }
            _ => {
                let s = self.string();
                emitln!(self, "scantokens ({s});");
            }
        }
        self.depth -= 1;
    }

    fn define(&mut self) {
        let name = format!("m{}", self.macros.len());
        let kind = self
            .rng
            .word(&["def", "vardef", "primarydef", "secondarydef"]);
        match kind {
            "primarydef" | "secondarydef" => {
                emit!(self, "{kind} x {name} y = ");
                let body = self.rng.word(&["(x+y)", "x*y", "(x,y)", "x"]);
                emitln!(self, "{body} enddef;");
            }
            _ => {
                let param = self.rng.word(&["expr", "suffix", "text"]);
                emit!(self, "{kind} {name}({param} v) = ");
                if param == "expr" {
                    self.out.push_str("show v; ");
                }
                // The body may call earlier macros only.
                let prev = self.macros.last().cloned();
                if let Some(m) = prev
                    && self.rng.one_in(2)
                {
                    emit!(self, "{m}(1); ");
                }
                let x = self.expr(0);
                emitln!(self, "{x} enddef;");
            }
        }
        self.macros.push(name);
    }

    fn simple(&mut self) {
        match self.rng.below(22) {
            0 => {
                let (v, e) = (self.rng.word(NUMERICS), self.numeric());
                emitln!(self, "{v}:={e};");
            }
            1 => {
                // An equation for the linear solver.
                let (l, r) = (self.linear(), self.linear());
                emitln!(self, "{l}={r};");
            }
            2 => {
                let (v, e) = (self.rng.word(PAIRS), self.pair());
                emitln!(self, "{v}={e};");
            }
            3 => {
                let (v, e) = (self.rng.word(PATHS), self.path());
                emitln!(self, "{v}:={e};");
            }
            4 => {
                let (v, e) = (self.rng.word(PENS), self.pen());
                emitln!(self, "{v}:={e};");
            }
            5 => {
                let (v, e) = (self.rng.word(STRINGS), self.string());
                emitln!(self, "{v}:={e};");
            }
            6 => {
                let (v, e) = (self.rng.word(TRANSFORMS), self.transform());
                emitln!(self, "{v}:={e};");
            }
            7 => {
                let (v, e) = (self.rng.word(COLORS), self.color());
                emitln!(self, "{v}:={e};");
            }
            8 | 9 => {
                let p = self.path();
                let pic = self.rng.word(PICTURES);
                let verb = self.rng.word(&["contour", "doublepath", "also"]);
                let what = if verb == "also" { self.picture() } else { p };
                emit!(self, "addto {pic} {verb} {what}");
                if verb != "also" {
                    if self.rng.one_in(2) {
                        let pen = self.pen();
                        emit!(self, " withpen {pen}");
                    }
                    if self.rng.one_in(3) {
                        let c = self.color();
                        emit!(self, " withcolor {c}");
                    }
                    if self.rng.one_in(4) {
                        let d = self.picture();
                        emit!(self, " dashed {d}");
                    }
                    if self.rng.one_in(5) {
                        self.out
                            .push_str(" withprescript \"x\" withpostscript \"y\"");
                    }
                }
                self.out.push_str(";\n");
            }
            10 => {
                let (pic, p) = (self.rng.word(PICTURES), self.path());
                let verb = self.rng.word(&["clip", "setbounds"]);
                emitln!(self, "{verb} {pic} to {p};");
            }
            11 => {
                let e = self.expr(0);
                let verb =
                    self.rng
                        .word(&["show", "message", "showvariable", "showtoken", "errmessage"]);
                if verb == "message" || verb == "errmessage" {
                    let s = self.string();
                    emitln!(self, "{verb} {s};");
                } else if verb == "showvariable" || verb == "showtoken" {
                    let v = self.rng.word(&["a", "p", "P", "n", "x", "z", "T", "m0"]);
                    emitln!(self, "{verb} {v};");
                } else {
                    emitln!(self, "show {e};");
                }
            }
            12 => {
                let v = self.rng.word(&[
                    "tracingequations",
                    "tracingcapsules",
                    "tracingchoices",
                    "tracingspecs",
                    "tracingcommands",
                    "tracingmacros",
                    "tracingrestores",
                    "tracingonline",
                    "linejoin",
                    "linecap",
                    "miterlimit",
                    "autorounding",
                    "smoothing",
                    "granularity",
                    "fillin",
                    "turningcheck",
                    "truecorners",
                ]);
                let e = self.numeric();
                emitln!(self, "interim {v}:={e};");
            }
            13 => {
                let e = self.numeric();
                emitln!(self, "randomseed:={e};");
            }
            14 => {
                let s = self.string();
                emitln!(self, "special {s};");
            }
            15 => {
                let s = self.string();
                emitln!(self, "write {s} to \"fuzz.out\";");
            }
            16 if self.plain => {
                let p = self.path();
                let verb = self.rng.word(&[
                    "draw",
                    "fill",
                    "unfill",
                    "filldraw",
                    "drawarrow",
                    "drawdblarrow",
                    "undraw",
                    "cutdraw",
                ]);
                emitln!(self, "{verb} {p};");
            }
            17 if self.plain => {
                emitln!(
                    self,
                    "beginfig({}); draw {}; label(\"x\", {}); endfig;",
                    self.rng.below(5),
                    self.path(),
                    self.pair()
                );
            }
            18 => {
                let pic = self.picture();
                emitln!(
                    self,
                    "for e within {pic}: show pathpart e, penpart e, dashpart e, colormodel e, textpart e; endfor;"
                );
            }
            19 => {
                let (a, b) = (self.path(), self.path());
                emitln!(self, "show {a} intersectiontimes {b};");
            }
            20 => {
                let v = self.rng.word(&[
                    "charcode",
                    "chardp",
                    "charwd",
                    "charht",
                    "charic",
                    "designsize",
                    "fontmaking",
                ]);
                let e = self.numeric();
                emitln!(self, "{v}:={e};");
                if self.rng.one_in(3) {
                    self.out.push_str("ligtable \"a\": \"b\" =: \"c\", \"d\" kern 2; headerbyte 1: 1,2; fontdimen 2: 3;\n");
                }
            }
            _ => {
                let v = self.rng.word(NUMERICS);
                emitln!(self, "numeric {v}; {v}+{v}={};", self.numeric());
            }
        }
    }

    /// A linear expression in the unknowns.
    fn linear(&mut self) -> String {
        let mut s = String::new();
        for i in 0..1 + self.rng.below(4) {
            if i > 0 {
                s.push_str(self.rng.word(&["+", "-"]));
            }
            let (k, v) = (self.small(), self.rng.word(NUMERICS));
            let _ = write!(s, "{k}{v}");
        }
        if self.rng.one_in(2) {
            let _ = write!(s, "+{}", self.small());
        }
        s
    }

    fn expr(&mut self, depth: usize) -> String {
        match self.rng.below(9) {
            0..=2 => self.numeric_at(depth),
            3 => self.pair_at(depth),
            4 => self.path_at(depth),
            5 => self.string(),
            6 => self.boolean(),
            7 => self.color(),
            _ => self.transform(),
        }
    }

    fn numeric(&mut self) -> String {
        self.numeric_at(0)
    }

    fn numeric_at(&mut self, depth: usize) -> String {
        if depth > 3 {
            return self.number();
        }
        let d = depth + 1;
        match self.rng.below(16) {
            0..=3 => self.number(),
            4 => self.rng.word(NUMERICS).to_owned(),
            5 => {
                let (a, b) = (self.numeric_at(d), self.numeric_at(d));
                let op = self
                    .rng
                    .word(&["+", "-", "*", "/", "++", "+-+", "mod", "div", "**"]);
                format!("({a}{op}{b})")
            }
            6 => {
                let a = self.numeric_at(d);
                let f = self.rng.word(&[
                    "sqrt",
                    "sind",
                    "cosd",
                    "mlog",
                    "mexp",
                    "floor",
                    "round",
                    "abs",
                    "length",
                    "uniformdeviate",
                    "decimal",
                    "angle",
                    "hex",
                    "oct",
                    "ASCII",
                ]);
                match f {
                    "decimal" => format!("length decimal {a}"),
                    "angle" => {
                        let p = self.pair_at(d);
                        format!("angle {p}")
                    }
                    "hex" | "oct" | "ASCII" => {
                        let s = self.string();
                        format!("{f} {s}")
                    }
                    _ => format!("{f}({a})"),
                }
            }
            7 => {
                let p = self.pair_at(d);
                format!("{}part {p}", self.rng.word(&["x", "y"]))
            }
            8 => {
                let p = self.path_at(d);
                let f = self.rng.word(&["length", "arclength", "turningnumber"]);
                format!("{f} {p}")
            }
            9 => {
                let (n, p) = (self.numeric_at(d), self.path_at(d));
                format!("({n} arctime {p})")
            }
            10 => self
                .rng
                .word(&[
                    "normaldeviate",
                    "infinity",
                    "epsilon",
                    "-infinity",
                    "pausing",
                    "time",
                    "day",
                ])
                .to_owned(),
            11 => {
                let t = self.transform();
                format!(
                    "{}part {t}",
                    self.rng.word(&["x", "y", "xx", "xy", "yx", "yy"])
                )
            }
            12 => {
                let pic = self.picture();
                format!("xpart llcorner {pic}")
            }
            13 => {
                let a = self.numeric_at(d);
                let b = self.numeric_at(d);
                format!("({a}[{b},{}])", self.numeric_at(d))
            }
            14 => {
                let a = self.numeric_at(d);
                format!("(-{a})")
            }
            _ => {
                let s = self.string();
                format!("length {s}")
            }
        }
    }

    fn pair(&mut self) -> String {
        self.pair_at(0)
    }

    fn pair_at(&mut self, depth: usize) -> String {
        if depth > 3 {
            return format!("({},{})", self.number(), self.number());
        }
        let d = depth + 1;
        match self.rng.below(11) {
            0..=2 => format!("({},{})", self.numeric_at(d), self.numeric_at(d)),
            3 => self.rng.word(PAIRS).to_owned(),
            4 => {
                let (a, b) = (self.pair_at(d), self.pair_at(d));
                let op = self.rng.word(&["+", "-"]);
                format!("({a}{op}{b})")
            }
            5 => {
                let (a, k) = (self.pair_at(d), self.numeric_at(d));
                format!("({k}*{a})")
            }
            6 => {
                let (t, p) = (self.numeric_at(d), self.path_at(d));
                let f = self
                    .rng
                    .word(&["point", "precontrol", "postcontrol", "direction"]);
                format!("({f} {t} of {p})")
            }
            7 => {
                let (a, t) = (self.pair_at(d), self.transform());
                format!("({a} transformed {t})")
            }
            8 => {
                let (a, b) = (self.pair_at(d), self.pair_at(d));
                format!("(({a} dotprod {b}),xpart {a})")
            }
            9 => {
                let (p, q) = (self.path_at(d), self.path_at(d));
                format!("({p} intersectiontimes {q})")
            }
            _ => {
                let pic = self.picture();
                let c = self
                    .rng
                    .word(&["llcorner", "lrcorner", "ulcorner", "urcorner"]);
                format!("({c} {pic})")
            }
        }
    }

    fn path(&mut self) -> String {
        self.path_at(0)
    }

    fn path_at(&mut self, depth: usize) -> String {
        if depth > 2 {
            return format!("({}..{})", self.pair_at(3), self.pair_at(3));
        }
        let d = depth + 1;
        match self.rng.below(9) {
            0..=3 => {
                let mut s = String::from("(");
                let n = if self.rng.one_in(20) {
                    200 + self.rng.below(800)
                } else {
                    1 + self.rng.below(6)
                };
                for i in 0..n {
                    if i > 0 {
                        s.push_str(&self.connector());
                    }
                    let p = self.pair_at(d + 1);
                    s.push_str(&p);
                    if self.rng.one_in(4) {
                        let dir = self.rng.word(&[
                            "{up}", "{curl 2}", "{curl 0}", "{(1,1)}", "{dir 30}", "{-1,0}",
                        ]);
                        let dir = if self.plain || dir.starts_with("{curl") || dir.contains(',') {
                            dir
                        } else {
                            "{(0,1)}"
                        };
                        s.push_str(dir);
                    }
                }
                if self.rng.one_in(3) {
                    s.push_str(&self.connector());
                    s.push_str("cycle");
                }
                s.push(')');
                s
            }
            4 => self.rng.word(PATHS).to_owned(),
            5 => {
                let (p, a, b) = (self.path_at(d), self.numeric_at(d), self.numeric_at(d));
                format!("(subpath ({a},{b}) of {p})")
            }
            6 => {
                let p = self.path_at(d);
                let t = self.transform();
                format!("(reverse {p} transformed {t})")
            }
            7 => {
                let pen = self.pen();
                format!("(makepath {pen})")
            }
            _ => {
                let (p, q) = (self.path_at(d), self.path_at(d));
                format!("({p} & {q})")
            }
        }
    }

    fn connector(&mut self) -> String {
        match self.rng.below(8) {
            0..=2 => "..".to_owned(),
            3 => "--".to_owned(),
            4 => format!("..tension {} and {}..", self.tension(), self.tension()),
            5 => format!("..controls {} and {}..", self.pair_at(3), self.pair_at(3)),
            6 => "...".to_owned(),
            _ => format!("..tension atleast {}..", self.tension()),
        }
    }

    fn tension(&mut self) -> String {
        self.rng
            .word(&["0.75", "1", "4", "infinity", "0.7", "100", "3.9"])
            .to_owned()
    }

    fn pen(&mut self) -> String {
        match self.rng.below(5) {
            0 => format!("pencircle scaled {}", self.numeric()),
            1 => format!(
                "pencircle xscaled {} yscaled {} rotated {}",
                self.numeric(),
                self.numeric(),
                self.numeric()
            ),
            2 => format!("makepen {}", self.path()),
            3 => self
                .rng
                .word(&["nullpen", "pencircle", "pp", "qq"])
                .to_owned(),
            _ => {
                let base = if self.plain { "pensquare" } else { "pencircle" };
                format!("({base} scaled {})", self.small())
            }
        }
    }

    fn picture(&mut self) -> String {
        match self.rng.below(5) {
            0 => "nullpicture".to_owned(),
            1 => self.rng.word(PICTURES).to_owned(),
            2 => {
                let t = self.transform();
                format!("({} transformed {t})", self.rng.word(PICTURES))
            }
            3 => {
                let s = self.string();
                format!("({s} infont \"cmr10\")")
            }
            _ => "(currentpicture shifted (1,1))".to_owned(),
        }
    }

    fn transform(&mut self) -> String {
        let base = self.rng.word(&["identity", "T", "U"]);
        let mut s = format!("({base}");
        for _ in 0..1 + self.rng.below(3) {
            let op = self.rng.word(&[
                "shifted",
                "rotated",
                "slanted",
                "xscaled",
                "yscaled",
                "scaled",
                "zscaled",
                "reflectedabout",
            ]);
            match op {
                "shifted" | "zscaled" => {
                    let p = self.pair_at(3);
                    let _ = write!(s, " {op} {p}");
                }
                "reflectedabout" if self.plain => {
                    let (a, b) = (self.pair_at(3), self.pair_at(3));
                    let _ = write!(s, " reflectedabout({a},{b})");
                }
                "reflectedabout" => {}
                _ => {
                    let n = self.numeric_at(3);
                    let _ = write!(s, " {op} {n}");
                }
            }
        }
        if self.rng.one_in(6) {
            s.push_str(" transformed inverse T");
        }
        s.push(')');
        s
    }

    fn color(&mut self) -> String {
        match self.rng.below(4) {
            0 => format!("({},{},{})", self.small(), self.small(), self.small()),
            1 => format!(
                "({},{},{},{})",
                self.small(),
                self.small(),
                self.small(),
                self.small()
            ),
            2 => self.rng.word(COLORS).to_owned(),
            _ => self
                .rng
                .word(&["(1,0,0)", "white", "black", "red"])
                .to_owned(),
        }
    }

    fn string(&mut self) -> String {
        match self.rng.below(8) {
            0 => self.rng.word(STRINGS).to_owned(),
            1 => {
                let n = self.numeric();
                format!("decimal {n}")
            }
            2 => {
                let n = self.numeric();
                format!("char {n}")
            }
            3 => {
                let (s, a, b) = (self.rng.word(STRINGS), self.small(), self.small());
                format!("(substring ({a},{b}) of {s})")
            }
            4 => format!("({} & {})", self.rng.word(STRINGS), "\"abc\""),
            5 => {
                let t = self.rng.word(&[
                    "show 1;",
                    "a:=",
                    "def x = enddef;",
                    "endfor",
                    "fi",
                    "\\",
                    "(((",
                    "for i=1 upto 3: show i; endfor",
                ]);
                format!("\"{t}\"")
            }
            6 => {
                let n = if self.rng.one_in(20) {
                    5000
                } else {
                    1 + self.rng.below(10)
                };
                format!("\"{}\"", "x".repeat(n))
            }
            _ => "\"\"".to_owned(),
        }
    }

    fn boolean(&mut self) -> String {
        match self.rng.below(6) {
            0 => self.rng.word(&["true", "false", "bb"]).to_owned(),
            1 => {
                let (a, b) = (self.numeric(), self.numeric());
                let op = self.rng.word(&["<", ">", "=", "<>", "<=", ">="]);
                format!("({a}{op}{b})")
            }
            2 => {
                let p = self.path();
                format!("cycle {p}")
            }
            3 => {
                let e = self.expr(3);
                let t = self.rng.word(&[
                    "known",
                    "unknown",
                    "numeric",
                    "pair",
                    "path",
                    "string",
                    "pen",
                    "picture",
                    "transform",
                    "color",
                    "cmykcolor",
                    "boolean",
                ]);
                format!("({t} {e})")
            }
            4 => {
                let (a, b) = (self.boolean_simple(), self.boolean_simple());
                format!("({a} and not {b})")
            }
            _ => {
                let s = self.string();
                format!("odd length {s}")
            }
        }
    }

    fn boolean_simple(&mut self) -> &'static str {
        self.rng.word(&["true", "false", "(1<2)", "known a"])
    }

    /// A small number: for counts, coefficients and colours.
    fn small(&mut self) -> String {
        match self.rng.below(6) {
            0..=3 => format!("{}", self.rng.below(10) as i64 - 2),
            4 => format!("{:.3}", self.rng.below(1000) as f64 / 1000.0),
            _ => self.rng.word(&["0", "1/3", "epsilon", "0.5"]).to_owned(),
        }
    }

    /// A number: mostly ordinary, sometimes at an edge (the scaled
    /// system's largest number is 4095.99998; numbers above overflow).
    fn number(&mut self) -> String {
        match self.rng.below(12) {
            0..=5 => format!("{}", self.rng.below(200) as i64 - 50),
            6 => format!("{:.5}", (self.rng.below(20000) as f64 - 10000.0) / 997.0),
            7 => self
                .rng
                .word(&["4095.99998", "4096", "32767", "32768", "1e5", "1e300"])
                .to_owned(),
            8 => self
                .rng
                .word(&["0.00001", "0.000001", "1/65536", "epsilon"])
                .to_owned(),
            9 => self
                .rng
                .word(&["infinity", "-infinity", "infinity+1", "2**31", "2**1000"])
                .to_owned(),
            10 => self.rng.word(&["-0", "0/0", "1/0", "0.5[1,2]"]).to_owned(),
            _ => format!("{}", self.rng.next() as i32),
        }
    }
}
