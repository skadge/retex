//! Presentation MathML of a formula, with the elements and attributes of
//! MathML Core.

use std::fmt::Write as _;

use super::encodings::styled;
use super::{Atom, Class, Math, Node, Side, Variant};

pub fn write(m: &Math, block: bool) -> String {
    let attribute = if block {
        " display=\"block\""
    } else if m.display {
        " displaystyle=\"true\""
    } else {
        ""
    };
    let mut out = format!("<math xmlns=\"http://www.w3.org/1998/Math/MathML\"{attribute}>");
    match &m.root {
        Node::Row(l) => row(l, &mut out),
        n => node(n, &mut out),
    }
    out.push_str("</math>");
    out
}

fn escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
}

/// The nodes of a row. The first operator of an operand is a sign.
fn row(l: &[Node], out: &mut String) {
    let mut operand = true;
    for (k, n) in l.iter().enumerate() {
        match n {
            Node::Atom(a) if a.class == Class::Binary && operand => {
                out.push_str("<mo form=\"prefix\">");
                escape(&a.text, out);
                out.push_str("</mo>");
            }
            n => node(n, out),
        }
        let class = class_of(n);
        operand = match class {
            Some(c) => matches!(
                c,
                Class::Relation | Class::Opening | Class::Punctuation | Class::Binary
            ),
            None => operand && matches!(n, Node::Space(_)),
        };
        // A function and its argument.
        if is_function(n)
            && let Some(next) = l.get(k + 1)
            && !matches!(next, Node::Space(_))
        {
            let apart = match class_of(next) {
                Some(Class::Opening) => false,
                Some(Class::Relation | Class::Binary | Class::Punctuation | Class::Closing) => {
                    continue;
                }
                _ => !matches!(next, Node::Fence { .. }),
            };
            out.push_str("<mo>\u{2061}</mo>");
            if apart {
                out.push_str("<mspace width=\"0.167em\"/>");
            }
        }
    }
}

/// The class of a node: of its base with scripts.
fn class_of(n: &Node) -> Option<Class> {
    match n {
        Node::Atom(a) => Some(a.class),
        Node::Script { base, .. } => class_of(base),
        _ => None,
    }
}

/// Whether a node is a function's name (`sin`, `lim` with its limits).
fn is_function(n: &Node) -> bool {
    match n {
        Node::Atom(a) => is_name(a),
        Node::Script { base, .. } => is_function(base),
        _ => false,
    }
}

fn is_name(a: &Atom) -> bool {
    a.class == Class::Operator && a.text.starts_with(|c: char| c.is_ascii_alphabetic())
}

/// A node as one element.
fn node(n: &Node, out: &mut String) {
    let two = |tag: &str, a: &Node, b: &Node, out: &mut String| {
        let _ = write!(out, "<{tag}>");
        node(a, out);
        node(b, out);
        let name = tag.split(' ').next().unwrap_or(tag);
        let _ = write!(out, "</{name}>");
    };
    match n {
        Node::Row(l) => {
            out.push_str("<mrow>");
            row(l, out);
            out.push_str("</mrow>");
        }
        Node::Atom(a) => atom(a, false, out),
        Node::Script {
            base,
            sub,
            sup,
            limits,
        } => {
            let tag = match (sub.is_some(), sup.is_some(), limits) {
                (true, true, false) => "msubsup",
                (true, false, false) => "msub",
                (_, _, false) => "msup",
                (true, true, true) => "munderover",
                (true, false, true) => "munder",
                (_, _, true) => "mover",
            };
            let _ = write!(out, "<{tag}>");
            match &**base {
                Node::Atom(a) => atom(a, *limits, out),
                b => node(b, out),
            }
            for s in [sub, sup].into_iter().flatten() {
                node(s, out);
            }
            let _ = write!(out, "</{tag}>");
        }
        Node::Fraction { num, denom, rule } => {
            let tag = if *rule {
                "mfrac"
            } else {
                "mfrac linethickness=\"0\""
            };
            two(tag, num, denom, out);
        }
        Node::Root {
            radicand,
            degree: Some(d),
        } => two("mroot", radicand, d, out),
        Node::Root { radicand, .. } => {
            out.push_str("<msqrt>");
            node(radicand, out);
            out.push_str("</msqrt>");
        }
        Node::Accent { base, mark, below } => {
            let tag = if *below { "munder" } else { "mover" };
            let accent = if *below { "accentunder" } else { "accent" };
            let _ = write!(out, "<{tag} {accent}=\"true\">");
            node(base, out);
            // As wide as its base: a rule, an accent on several symbols.
            let wide = matches!(mark, '¯' | '_') || matches!(&**base, Node::Row(l) if l.len() > 1);
            let _ = write!(out, "<mo stretchy=\"{wide}\">");
            escape(&mark.to_string(), out);
            let _ = write!(out, "</mo></{tag}>");
        }
        Node::Fence {
            open,
            close,
            content,
        } => {
            let delimiter = |d: &str, form: &str, out: &mut String| {
                if !d.is_empty() {
                    let _ = write!(out, "<mo form=\"{form}\" stretchy=\"true\" fence=\"true\">");
                    escape(d, out);
                    out.push_str("</mo>");
                }
            };
            out.push_str("<mrow>");
            delimiter(open, "prefix", out);
            node(content, out);
            delimiter(close, "postfix", out);
            out.push_str("</mrow>");
        }
        Node::Table {
            columns,
            rows,
            display,
        } => table(columns, rows, *display, out),
        Node::Text(t) => {
            // MathML drops the spaces at the ends.
            let inner = t.trim_matches(' ');
            let (before, after) = (t.starts_with(' '), t.ends_with(' ') && !inner.is_empty());
            out.push_str("<mtext>");
            out.push_str(if before { "\u{a0}" } else { "" });
            escape(inner, out);
            out.push_str(if after { "\u{a0}" } else { "" });
            out.push_str("</mtext>");
        }
        Node::Space(w) => {
            if *w > 0.0 {
                let _ = write!(
                    out,
                    "<mspace width=\"{}em\"/>",
                    (w * 1000.0).round() / 1000.0
                );
            }
        }
    }
}

/// An alignment. MathML Core has no attributes for the sides of columns
/// and the space between them: they are styles.
fn table(columns: &[Side], rows: &[Vec<Node>], display: bool, out: &mut String) {
    out.push_str(if display {
        "<mtable displaystyle=\"true\">"
    } else {
        "<mtable>"
    });
    // The right and the left of a relation.
    let touch = |k: usize| {
        display && columns.get(k) == Some(&Side::Right) && columns.get(k + 1) == Some(&Side::Left)
    };
    for r in rows {
        out.push_str("<mtr>");
        for (k, n) in r.iter().enumerate() {
            let mut style = Vec::new();
            match columns.get(k) {
                Some(Side::Left) => style.push("text-align:left"),
                Some(Side::Right) => style.push("text-align:right"),
                _ => {}
            }
            if touch(k) {
                style.push("padding-right:0");
            }
            if k > 0 && touch(k - 1) {
                style.push("padding-left:0");
            }
            if style.is_empty() {
                out.push_str("<mtd>");
            } else {
                let _ = write!(out, "<mtd style=\"{}\">", style.join(";"));
            }
            match n {
                Node::Row(l) => row(l, out),
                n => node(n, out),
            }
            out.push_str("</mtd>");
        }
        out.push_str("</mtr>");
    }
    out.push_str("</mtable>");
}

/// An atom; `limits`: with scripts above and below it, in all styles.
fn atom(a: &Atom, limits: bool, out: &mut String) {
    let text: String = match a.variant {
        Variant::Upright => a.text.clone(),
        v => a.text.chars().map(|c| styled(c, v)).collect(),
    };
    let element = |tag: &str, attributes: &str, text: &str, out: &mut String| {
        let _ = write!(out, "<{tag}{attributes}>");
        escape(text, out);
        let _ = write!(out, "</{tag}>");
    };
    match a.class {
        Class::Number => element("mn", "", &text, out),
        Class::Identifier => {
            let one = a.text.chars().count() == 1;
            match a.variant {
                // The italic of a letter alone is the default.
                Variant::Italic if one => element("mi", "", &a.text, out),
                Variant::Upright if one => {
                    element("mi", " mathvariant=\"normal\"", &text, out);
                }
                _ => element("mi", "", &text, out),
            }
        }
        Class::Operator if is_name(a) && a.text.len() == 1 && a.variant == Variant::Italic => {
            element("mi", "", &a.text, out);
        }
        Class::Operator if is_name(a) => {
            let normal = if a.text.len() == 1 {
                " mathvariant=\"normal\""
            } else {
                ""
            };
            element("mi", normal, &text, out);
        }
        Class::Operator if limits => element("mo", " movablelimits=\"false\"", &text, out),
        Class::Symbol => element(
            "mo",
            " lspace=\"0\" rspace=\"0\" stretchy=\"false\"",
            &text,
            out,
        ),
        Class::Opening => element("mo", " form=\"prefix\" stretchy=\"false\"", &text, out),
        Class::Closing => element("mo", " form=\"postfix\" stretchy=\"false\"", &text, out),
        Class::Operator | Class::Binary | Class::Relation | Class::Punctuation => {
            element("mo", "", &text, out);
        }
    }
}
