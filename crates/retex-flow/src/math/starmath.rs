//! A formula in the language of LibreOffice's formula editor (StarMath
//! 5.0), from which it reads a formula object when there is one: its
//! reading of MathML loses accents and puts each part of a row on a line.
//!
//! An operation needs its operands: `{}` stands for a missing one.

use super::encodings::styled;
use super::{Atom, Class, Math, Node, Side, Variant, is_name};

pub fn write(m: &Math) -> String {
    let mut out = Vec::new();
    row(items(&m.root), &mut out);
    out.join(" ")
}

fn items(n: &Node) -> &[Node] {
    match n {
        Node::Row(l) => l,
        n => std::slice::from_ref(n),
    }
}

/// `n` in braces.
fn group(n: &Node) -> String {
    let mut out = Vec::new();
    row(items(n), &mut out);
    format!("{{{}}}", out.join(" "))
}

/// Characters as they are, not as commands.
fn quoted(t: &str) -> String {
    format!("\"{}\"", t.replace('"', "\u{201d}"))
}

fn row(l: &[Node], out: &mut Vec<String>) {
    let l = &super::fenced(l, false)[..];
    // Parentheses that have their counterparts can stay as they are typed;
    // others (`[0, 1)`) are escaped.
    let paired = paired(l);
    // Whether an operation has its operand before it.
    let mut left = false;
    for (k, n) in l.iter().enumerate() {
        let next = l[k + 1..].iter().find(|n| !matches!(n, Node::Space(_)));
        // Whether an operand follows.
        let right = next.is_some_and(|n| match n {
            Node::Atom(a) => match operation(a) {
                Some(o) => o.sign,
                None => a.class != Class::Closing,
            },
            _ => true,
        });
        match n {
            Node::Atom(a) => {
                if let Some(o) = operation(a) {
                    if !left && !o.sign {
                        out.push("{}".to_owned());
                    }
                    out.push(o.name.to_owned());
                    if !right {
                        out.push("{}".to_owned());
                    }
                    left = !right;
                    continue;
                }
                match a.class {
                    Class::Opening | Class::Closing if !paired => {
                        out.push(escaped(&a.text));
                    }
                    Class::Opening | Class::Closing => out.push(a.text.clone()),
                    _ => atom(a, out),
                }
                left = a.class != Class::Opening;
                if is_large(a) && !right {
                    out.push("{}".to_owned());
                }
            }
            Node::Space(w) => {
                space(*w, out);
                continue;
            }
            n => {
                node(n, out);
                left = true;
                if matches!(n, Node::Script { base, .. } if matches!(&**base, Node::Atom(a) if is_large(a)))
                    && !right
                {
                    out.push("{}".to_owned());
                }
            }
        }
    }
}

/// Whether the round and square brackets of `l` are in pairs.
fn paired(l: &[Node]) -> bool {
    let mut open = Vec::new();
    for n in l {
        // (A closing one may have a script: `(a)^2`.)
        match n {
            Node::Atom(a) if a.class == Class::Opening => match a.text.as_str() {
                "(" => open.push(")"),
                "[" => open.push("]"),
                _ => return false,
            },
            Node::Atom(a) if a.class == Class::Closing => {
                if open.pop() != Some(&a.text) {
                    return false;
                }
            }
            Node::Script { base, .. } if matches!(&**base, Node::Atom(a) if matches!(a.class, Class::Opening | Class::Closing)) =>
            {
                return false;
            }
            _ => {}
        }
    }
    open.is_empty()
}

/// A delimiter as a symbol that needs no counterpart.
fn escaped(d: &str) -> String {
    match delimiter(d, true) {
        "none" => quoted(d),
        n => format!("\\{n}"),
    }
}

/// A delimiter's name; `none` for one that has none.
fn delimiter(d: &str, open: bool) -> &'static str {
    match d {
        "(" => "(",
        ")" => ")",
        "[" => "[",
        "]" => "]",
        "{" => "lbrace",
        "}" => "rbrace",
        "⟨" | "〈" => "langle",
        "⟩" | "〉" => "rangle",
        "⌊" => "lfloor",
        "⌋" => "rfloor",
        "⌈" => "lceil",
        "⌉" => "rceil",
        "⟦" => "ldbracket",
        "⟧" => "rdbracket",
        "|" | "∣" if open => "lline",
        "|" | "∣" => "rline",
        "‖" | "∥" if open => "ldline",
        "‖" | "∥" => "rdline",
        _ => "none",
    }
}

fn space(w: f64, out: &mut Vec<String>) {
    if w > 0.0 {
        out.push(match w {
            w if w < 0.2 => "`".to_owned(),
            w if w < 0.5 => "``".to_owned(),
            w => "~".repeat(((w * 2.0).round() as usize).clamp(1, 40)),
        });
    }
}

fn node(n: &Node, out: &mut Vec<String>) {
    match n {
        Node::Row(_) => out.push(group(n)),
        Node::Atom(a) => atom(a, out),
        Node::Text(t) => out.push(quoted(t)),
        Node::Space(w) => space(*w, out),
        Node::Script {
            base,
            sub,
            sup,
            limits,
        } => {
            let large = matches!(&**base, Node::Atom(a) if is_large(a));
            let mut text = match &**base {
                Node::Atom(a) if large => a.name_of_large().to_owned(),
                Node::Atom(a) if matches!(a.class, Class::Opening | Class::Closing) => {
                    format!("{{{}}}", escaped(&a.text))
                }
                b => group(b),
            };
            let (below, above) = match (large, limits) {
                (true, true) => (" from ", " to "),
                (_, true) => (" csub ", " csup "),
                _ => ("_", "^"),
            };
            for (sign, s) in [(below, sub), (above, sup)] {
                if let Some(s) = s {
                    text.push_str(sign);
                    text.push_str(&group(s));
                }
            }
            out.push(text);
        }
        Node::Fraction { num, denom, rule } => out.push(if *rule {
            format!("{{{} over {}}}", group(num), group(denom))
        } else {
            format!("binom {} {}", group(num), group(denom))
        }),
        Node::Root { radicand, degree } => out.push(match degree {
            Some(d) => format!("nroot {} {}", group(d), group(radicand)),
            None => format!("sqrt {}", group(radicand)),
        }),
        Node::Accent { base, mark, below } => {
            let wide = matches!(&**base, Node::Row(l) if l.len() > 1);
            let name = match (mark, below, wide) {
                ('_', _, _) => "underline",
                (_, true, _) => "",
                ('¯', _, true) => "overline",
                ('¯', ..) => "bar",
                ('^', _, true) => "widehat",
                ('^', ..) => "hat",
                ('~', _, true) => "widetilde",
                ('~', ..) => "tilde",
                ('→', _, true) => "widevec",
                ('→', ..) => "vec",
                ('`', ..) => "grave",
                ('´', ..) => "acute",
                ('˘', ..) => "breve",
                ('ˇ', ..) => "check",
                ('˙', ..) => "dot",
                ('¨', ..) => "ddot",
                ('⃛', ..) => "dddot",
                ('˚', ..) => "circle",
                _ => "",
            };
            out.push(match name {
                "" => format!(
                    "{} {} {{{}}}",
                    group(base),
                    if *below { "csub" } else { "csup" },
                    quoted(&mark.to_string())
                ),
                n => format!("{n} {}", group(base)),
            });
        }
        Node::Fence {
            open,
            close,
            content,
        } => out.push(format!(
            "left {} {} right {}",
            delimiter(open, true),
            group(content),
            delimiter(close, false)
        )),
        Node::Table { columns, rows, .. } => {
            let width = rows.iter().map(Vec::len).max().unwrap_or(0);
            let rows: Vec<String> = rows
                .iter()
                .map(|r| {
                    let cells: Vec<String> = (0..width)
                        .map(|k| {
                            let cell = r.get(k).map_or("{}".to_owned(), group);
                            match columns.get(k) {
                                Some(Side::Left) => format!("alignl {cell}"),
                                Some(Side::Right) => format!("alignr {cell}"),
                                _ => cell,
                            }
                        })
                        .collect();
                    cells.join(" # ")
                })
                .collect();
            out.push(if width == 1 {
                format!("stack{{{}}}", rows.join(" # "))
            } else {
                format!("matrix{{{}}}", rows.join(" ## "))
            });
        }
    }
}

fn is_large(a: &Atom) -> bool {
    a.class == Class::Operator && !is_name(a) && !a.name_of_large().is_empty()
}

impl Atom {
    /// The name of a large operator.
    fn name_of_large(&self) -> &'static str {
        match self.text.as_str() {
            "∑" => "sum",
            "∏" => "prod",
            "∐" => "coprod",
            "∫" => "int",
            "∬" => "iint",
            "∭" => "iiint",
            "∮" => "lint",
            "⋃" => "oper \u{22c3}",
            "⋂" => "oper \u{22c2}",
            _ => "",
        }
    }
}

fn atom(a: &Atom, out: &mut Vec<String>) {
    if is_large(a) {
        return out.push(a.name_of_large().to_owned());
    }
    let one = a.text.chars().count() == 1;
    let alphabetic = a.text.chars().all(char::is_alphabetic);
    let name = match a.text.as_str() {
        "∞" => "infinity",
        "∂" => "partial",
        "∇" => "nabla",
        "∅" => "emptyset",
        "∀" => "forall",
        "∃" => "exists",
        "…" => "dotslow",
        "⋯" => "dotsaxis",
        "⋮" => "dotsvert",
        "⋱" => "dotsdown",
        "ℏ" => "hbar",
        "ℵ" => "aleph",
        _ => "",
    };
    out.push(match (a.class, a.variant) {
        _ if !name.is_empty() => name.to_owned(),
        (Class::Number, Variant::Upright) => a.text.clone(),
        (_, Variant::Bold) if alphabetic && one => format!("nitalic bold {}", a.text),
        (_, Variant::BoldItalic) if alphabetic && one => format!("bold {}", a.text),
        (_, Variant::Bold) => format!("bold {}", quoted(&a.text)),
        (_, Variant::Italic) if alphabetic && one => a.text.clone(),
        (_, Variant::Upright) if alphabetic && one => format!("nitalic {}", a.text),
        (_, Variant::Upright | Variant::Italic) if a.text == "," => a.text.clone(),
        (_, Variant::Upright | Variant::Italic) => quoted(&a.text),
        (_, v) => {
            let text: String = a.text.chars().map(|c| styled(c, v)).collect();
            quoted(&text)
        }
    });
}

/// An operation between two operands.
struct Operation {
    name: &'static str,
    /// Whether it is also a sign before an operand.
    sign: bool,
}

fn operation(a: &Atom) -> Option<Operation> {
    let name = match a.text.as_str() {
        "+" => "+",
        "−" | "-" => "-",
        "±" => "+-",
        "∓" => "-+",
        "=" => "=",
        "<" => "<",
        ">" => ">",
        "≤" | "⩽" => "<=",
        "≥" | "⩾" => ">=",
        "≠" => "<>",
        "≪" => "<<",
        "≫" => ">>",
        "≈" => "approx",
        "∼" => "sim",
        "≃" => "simeq",
        "≡" => "equiv",
        "∝" => "prop",
        "→" => "toward",
        "⇒" => "drarrow",
        "⇐" => "dlarrow",
        "⇔" => "dlrarrow",
        "∈" => "in",
        "∉" => "notin",
        "∋" => "owns",
        "⊂" => "subset",
        "⊆" => "subseteq",
        "⊃" => "supset",
        "⊇" => "supseteq",
        "∪" => "union",
        "∩" => "intersection",
        "∖" => "setminus",
        "×" => "times",
        "⋅" | "·" => "cdot",
        "÷" => "div",
        "∗" | "*" => "*",
        "/" => "/",
        "∘" => "circ",
        "⊕" => "oplus",
        "⊖" => "ominus",
        "⊗" => "otimes",
        "⊙" => "odot",
        "∧" => "and",
        "∨" => "or",
        "⊥" if a.class == Class::Relation => "ortho",
        "∥" if a.class == Class::Relation => "parallel",
        "∣" if a.class == Class::Relation => "divides",
        _ => return None,
    };
    Some(Operation {
        name,
        sign: matches!(name, "+" | "-" | "+-" | "-+"),
    })
}
