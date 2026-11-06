//! Random LPeg cases for the `lpeg` target and the `lpegdiff` mode: one
//! `T(name, function() ... end)` per case, in the format of the
//! differential driver of retex-lpeg (`tests/lpeg/driver.lua`), with
//! patterns built from every constructor, capture and operator, grammars,
//! and subjects that match them partly.

use std::fmt::Write as _;

use crate::mutate::Rng;

/// The prelude of a case file (the names the cases use).
pub const PRELUDE: &str = "local P, R, S, V, B = lpeg.P, lpeg.R, lpeg.S, lpeg.V, lpeg.B\n\
local C, Carg, Cb, Cc, Cf, Cg, Cmt, Cp, Cs, Ct =\n  \
lpeg.C, lpeg.Carg, lpeg.Cb, lpeg.Cc, lpeg.Cf, lpeg.Cg, lpeg.Cmt, lpeg.Cp, lpeg.Cs, lpeg.Ct\n\
local m = lpeg.match\n";

/// A case file of `n` random cases.
pub fn cases(rng: &mut Rng, n: usize) -> String {
    let mut out = String::from(PRELUDE);
    for i in 0..n {
        let mut g = Gen { rng, depth: 0 };
        let p = g.pattern();
        let subject = g.subject();
        let init = match g.rng.below(6) {
            0 => format!(", {}", g.rng.below(8) as i64 - 3),
            1 => ", 100".to_owned(),
            _ => String::new(),
        };
        let extra = if g.rng.one_in(6) { ", \"arg1\", 2" } else { "" };
        let what = match g.rng.below(8) {
            0 => format!("lpeg.type({p}), lpeg.version and 1"),
            1 => {
                format!("(function() local q = {p} return m(q, {subject}{init}), m(q, \"\") end)()")
            }
            _ => format!("m({p}, {subject}{init}{extra})"),
        };
        // Not a tail call: the name of a function in an error message
        // comes from its caller's frame.
        let _ = writeln!(
            out,
            "T(\"c{i}\", function() local r = table.pack({what}) return table.unpack(r, 1, r.n) end)"
        );
    }
    out
}

struct Gen<'a> {
    rng: &'a mut Rng,
    depth: usize,
}

impl Gen<'_> {
    fn pattern(&mut self) -> String {
        if self.depth > 4 {
            return self.atom();
        }
        self.depth += 1;
        let s = match self.rng.below(26) {
            0..=4 => self.atom(),
            5 | 6 => format!("({} * {})", self.pattern(), self.pattern()),
            7 | 8 => format!("({} + {})", self.pattern(), self.pattern()),
            9 => format!("({} - {})", self.pattern(), self.pattern()),
            10 => {
                let n = *self.rng.pick(&[0i64, 1, 2, -1, -3, 5]);
                format!("({}^{n})", self.pattern())
            }
            11 => format!("#({})", self.pattern()),
            12 => format!("-({})", self.pattern()),
            13 => format!("C({})", self.pattern()),
            14 => format!("Cs({})", self.pattern()),
            15 => format!("Ct({})", self.pattern()),
            16 => {
                let name = self.rng.word(&["\"k\"", "\"v\"", "1", ""]);
                let sep = if name.is_empty() { "" } else { ", " };
                format!("Cg({}{sep}{name})", self.pattern())
            }
            17 => format!("Cb({})", self.rng.word(&["\"k\"", "\"v\"", "1"])),
            18 => {
                let f = self.rng.word(&[
                    "function(a, b) return (a or '') .. '|' .. (type(b) == 'table' and 'T' or tostring(b)) end",
                    "function(a, b) return a end",
                    "function(a) return a end",
                ]);
                format!("Cf({}, {f})", self.pattern())
            }
            19 => {
                let f = self.rng.word(&[
                    "function(s, i) return i end",
                    "function(s, i) return true end",
                    "function(s, i) return false end",
                    "function(s, i, ...) return i + 1, ... end",
                    "function(s, i) return #s + 1 end",
                    "function(s, i) return i - 1 end",
                ]);
                format!("Cmt({}, {f})", self.pattern())
            }
            20 => {
                let rhs = self.rng.word(&[
                    "\"x\"",
                    "\"%0-%1\"",
                    "3",
                    "{a = 1}",
                    "string.upper",
                    "function(...) return select('#', ...) end",
                    "0",
                ]);
                format!("({} / {rhs})", self.pattern())
            }
            21 => self.grammar(),
            22 => format!("B({})", self.pattern()),
            23 => format!(
                "(Cc({}) * {})",
                self.rng.word(&["1", "\"a\", 2", "nil", ""]),
                self.pattern()
            ),
            24 => format!("(Cp() * {} * Cp())", self.pattern()),
            _ => format!("(Carg({}) * {})", self.rng.below(3) + 1, self.pattern()),
        };
        self.depth -= 1;
        s
    }

    fn atom(&mut self) -> String {
        match self.rng.below(12) {
            0 => format!("P({})", self.rng.below(5) as i64 - 1),
            1 => format!("P({})", self.lit()),
            2 => self
                .rng
                .word(&["P(true)", "P(false)", "P(0)", "P(-1)"])
                .to_owned(),
            3 => format!(
                "R({})",
                self.rng
                    .word(&["\"az\"", "\"09\", \"AZ\"", "\"\\0\\127\"", "\"za\"", ""])
            ),
            4 => format!("S({})", self.lit()),
            5 => format!("V({})", self.rng.word(&["1", "\"a\"", "\"b\""])),
            6 => "lpeg.locale().alpha".to_owned(),
            7 => self.rng.word(&["P(1)", "P(2)", "1", "\"a\""]).to_owned(),
            8 => "lpeg.locale().space^1".to_owned(),
            9 => "P(function(s, i) return i end)".to_owned(),
            10 => "P{\"a\"; a = \"x\" * V\"a\" + \"y\"}".to_owned(),
            _ => self.lit(),
        }
    }

    fn grammar(&mut self) -> String {
        let n = 1 + self.rng.below(3);
        let names = ["a", "b", "c"];
        let mut s = format!("P{{\"{}\"; ", self.rng.word(&names[..n]));
        for name in &names[..n] {
            let body = self.pattern();
            let refer = if self.rng.one_in(2) {
                let other = self.rng.word(&names[..n]);
                // The reference may come first (left recursion, an error).
                if self.rng.one_in(4) {
                    format!("V\"{other}\" * {body}")
                } else {
                    format!("{body} * V\"{other}\" + {}", self.lit())
                }
            } else {
                body
            };
            let _ = write!(s, "{name} = {refer}; ");
        }
        s.push('}');
        s
    }

    fn lit(&mut self) -> String {
        let s = self
            .rng
            .word(&["a", "ab", "abc", "", "x", " ", "\\0", "é", "\\255", "aa"]);
        format!("\"{s}\"")
    }

    fn subject(&mut self) -> String {
        let mut s = String::new();
        let n = if self.rng.one_in(20) {
            500 + self.rng.below(2000)
        } else {
            self.rng.below(12)
        };
        for _ in 0..n {
            s.push_str(self.rng.word(&[
                "a", "b", "c", "x", "y", " ", "1", "é", "\\0", "\\n", "z", "abc",
            ]));
        }
        format!("\"{s}\"")
    }
}
