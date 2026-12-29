//! Office Math of a formula (ECMA-376 Part 1, 22.1): what Word's equation
//! editor reads.
//!
//! An argument without content shows as an empty box in Word, and an
//! operator or a function has its operand as an argument. Where a part of
//! a formula is empty, it holds a space of no width; an operator that
//! nothing follows is a symbol with scripts.

use std::fmt::Write as _;

use super::{Atom, Class, Math, Node, Side, Variant, class_of, escape, is_function, is_name};

/// `m` as the content of an `m:oMath` element; `props`: the properties of
/// its text (elements of `w:rPr`, the font among them).
pub fn write(m: &Math, props: &str) -> String {
    let mut w = Writer {
        out: String::new(),
        props,
        run: None,
    };
    w.row(items(&m.root));
    w.flush();
    w.out
}

/// The parts of a row, or the node alone.
fn items(n: &Node) -> &[Node] {
    match n {
        Node::Row(l) => l,
        n => std::slice::from_ref(n),
    }
}

struct Writer<'a> {
    out: String,
    props: &'a str,
    /// The run being written: its `m:rPr` and its text.
    run: Option<(String, String)>,
}

impl Writer<'_> {
    fn flush(&mut self) {
        if let Some((style, text)) = self.run.take() {
            let props = match self.props {
                "" => String::new(),
                p => format!("<w:rPr>{p}</w:rPr>"),
            };
            let _ = write!(self.out, "<m:r>{style}{props}<m:t xml:space=\"preserve\">");
            escape(&text, &mut self.out);
            self.out.push_str("</m:t></m:r>");
        }
    }

    /// Text of style `style` (`m:rPr`); that of one style is one run.
    fn text(&mut self, style: &str, text: &str) {
        match &mut self.run {
            Some((s, t)) if s == style => t.push_str(text),
            _ => {
                self.flush();
                self.run = Some((style.to_owned(), text.to_owned()));
            }
        }
    }

    fn raw(&mut self, xml: &str) {
        self.flush();
        self.out.push_str(xml);
    }

    /// The properties of an object: `own`, then those of its signs.
    fn props(&mut self, tag: &str, own: &str) {
        let control = match self.props {
            "" => String::new(),
            p => format!("<m:ctrlPr><w:rPr>{p}</w:rPr></m:ctrlPr>"),
        };
        if !own.is_empty() || !control.is_empty() {
            self.raw(&format!("<m:{tag}>{own}{control}</m:{tag}>"));
        }
    }

    /// `l` as argument `tag` of an object.
    fn argument(&mut self, tag: &str, l: &[Node]) {
        self.raw(&format!("<m:{tag}>"));
        let start = self.out.len();
        self.row(l);
        self.flush();
        if self.out.len() == start {
            self.text("", "\u{200b}");
        }
        self.raw(&format!("</m:{tag}>"));
    }

    fn row(&mut self, l: &[Node]) {
        // (Word's editor makes such an object of what is typed, too.)
        let l = &super::fenced(l, true)[..];
        let mut k = 0;
        while k < l.len() {
            let n = &l[k];
            k += 1;
            if let Some((sign, sub, sup, limits)) = large(n) {
                let end = k + operand(&l[k..], true);
                if l[k..end].iter().any(|n| !n.is_empty()) {
                    self.nary(sign, (sub, sup), limits, &l[k..end]);
                    k = end;
                    continue;
                }
            } else if is_function(n) {
                let end = k + operand(&l[k..], false);
                if l[k..end].iter().any(|n| !n.is_empty()) {
                    self.raw("<m:func>");
                    self.props("funcPr", "");
                    self.argument("fName", std::slice::from_ref(n));
                    self.argument("e", &l[k..end]);
                    self.raw("</m:func>");
                    k = end;
                    continue;
                }
            }
            self.node(n);
        }
    }

    /// A large operator and its operand.
    fn nary(
        &mut self,
        sign: &str,
        (sub, sup): (Option<&Node>, Option<&Node>),
        limits: bool,
        operand: &[Node],
    ) {
        let mut own = String::from("<m:chr m:val=\"");
        escape(sign, &mut own);
        let _ = write!(
            own,
            "\"/><m:limLoc m:val=\"{}\"/>",
            if limits { "undOvr" } else { "subSup" }
        );
        for (tag, s) in [("subHide", sub), ("supHide", sup)] {
            if s.is_none() {
                let _ = write!(own, "<m:{tag} m:val=\"1\"/>");
            }
        }
        self.raw("<m:nary>");
        self.props("naryPr", &own);
        for (tag, s) in [("sub", sub), ("sup", sup)] {
            match s {
                Some(s) => self.argument(tag, items(s)),
                None => self.raw(&format!("<m:{tag}/>")),
            }
        }
        self.argument("e", operand);
        self.raw("</m:nary>");
    }

    /// Object `tag` of arguments `args`, with properties `own`.
    fn object(&mut self, tag: &str, own: &str, args: &[(&str, &Node)]) {
        self.raw(&format!("<m:{tag}>"));
        self.props(&format!("{tag}Pr"), own);
        for (name, n) in args {
            self.argument(name, items(n));
        }
        self.raw(&format!("</m:{tag}>"));
    }

    fn node(&mut self, n: &Node) {
        match n {
            Node::Row(l) => self.row(l),
            Node::Atom(a) => self.text(&style(a), &a.text),
            Node::Text(t) => self.text("<m:rPr><m:nor/></m:rPr>", t),
            Node::Space(w) => self.text("", &space(*w)),
            Node::Script {
                base,
                sub,
                sup,
                limits: false,
            } => match (sub, sup) {
                (Some(b), Some(p)) => {
                    self.object("sSubSup", "", &[("e", base), ("sub", b), ("sup", p)]);
                }
                (Some(b), None) => self.object("sSub", "", &[("e", base), ("sub", b)]),
                (None, Some(p)) => self.object("sSup", "", &[("e", base), ("sup", p)]),
                (None, None) => self.node(base),
            },
            Node::Script { base, sub, sup, .. } => {
                // The limit below in the one above.
                if let Some(p) = sup {
                    self.raw("<m:limUpp>");
                    self.props("limUppPr", "");
                    self.raw("<m:e>");
                    self.below(base, sub.as_deref());
                    self.raw("</m:e>");
                    self.argument("lim", items(p));
                    self.raw("</m:limUpp>");
                } else {
                    self.below(base, sub.as_deref());
                }
            }
            Node::Fraction { num, denom, rule } => {
                let own = if *rule {
                    ""
                } else {
                    "<m:type m:val=\"noBar\"/>"
                };
                self.object("f", own, &[("num", num), ("den", denom)]);
            }
            Node::Root { radicand, degree } => {
                self.raw("<m:rad>");
                match degree {
                    Some(d) => {
                        self.props("radPr", "");
                        self.argument("deg", items(d));
                    }
                    None => {
                        self.props("radPr", "<m:degHide m:val=\"1\"/>");
                        self.raw("<m:deg/>");
                    }
                }
                self.argument("e", items(radicand));
                self.raw("</m:rad>");
            }
            Node::Accent { base, mark, below } => self.accent(base, *mark, *below),
            Node::Fence {
                open,
                close,
                content,
            } => {
                let mut own = String::new();
                for (tag, d) in [("begChr", open), ("endChr", close)] {
                    let _ = write!(own, "<m:{tag} m:val=\"");
                    escape(d, &mut own);
                    own.push_str("\"/>");
                }
                self.object("d", &own, &[("e", content)]);
            }
            Node::Table {
                columns,
                rows,
                display,
            } => self.table(columns, rows, *display),
        }
    }

    /// `base` with `sub` below it.
    fn below(&mut self, base: &Node, sub: Option<&Node>) {
        match sub {
            Some(b) => self.object("limLow", "", &[("e", base), ("lim", b)]),
            None => self.node(base),
        }
    }

    fn accent(&mut self, base: &Node, mark: char, below: bool) {
        let position = |below| if below { "bot" } else { "top" };
        if matches!(mark, '¯' | '_') {
            let own = format!("<m:pos m:val=\"{}\"/>", position(below));
            return self.object("bar", &own, &[("e", base)]);
        }
        match combining(mark) {
            Some(c) if !below => {
                let own = format!("<m:chr m:val=\"{c}\"/>");
                self.object("acc", &own, &[("e", base)]);
            }
            _ => {
                let own = format!(
                    "<m:chr m:val=\"{mark}\"/><m:pos m:val=\"{0}\"/><m:vertJc m:val=\"{1}\"/>",
                    position(below),
                    position(!below)
                );
                self.object("groupChr", &own, &[("e", base)]);
            }
        }
    }

    fn table(&mut self, columns: &[Side], rows: &[Vec<Node>], display: bool) {
        // Lines aligned at a relation: `&` in the text of an array of
        // equations marks the places, as in LaTeX.
        if display {
            self.raw("<m:eqArr>");
            self.props("eqArrPr", "");
            for r in rows {
                self.raw("<m:e>");
                for (k, n) in r.iter().enumerate() {
                    if k > 0 {
                        self.text("", "&");
                    }
                    self.row(items(n));
                }
                self.raw("</m:e>");
            }
            return self.raw("</m:eqArr>");
        }
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut own = String::from("<m:plcHide m:val=\"1\"/><m:mcs>");
        for k in 0..width {
            let side = match columns.get(k) {
                Some(Side::Left) => "left",
                Some(Side::Right) => "right",
                _ => "center",
            };
            let _ = write!(
                own,
                "<m:mc><m:mcPr><m:count m:val=\"1\"/><m:mcJc m:val=\"{side}\"/></m:mcPr></m:mc>"
            );
        }
        own.push_str("</m:mcs>");
        self.raw("<m:m>");
        self.props("mPr", &own);
        for r in rows {
            self.raw("<m:mr>");
            for k in 0..width {
                self.argument("e", r.get(k).map_or(&[], items));
            }
            self.raw("</m:mr>");
        }
        self.raw("</m:m>");
    }
}

/// A large operator (`∑`, `∫`), with its scripts and whether they are
/// above and below it.
type Large<'a> = (&'a str, Option<&'a Node>, Option<&'a Node>, bool);

fn large(n: &Node) -> Option<Large<'_>> {
    let sign = |n: &'_ Node| matches!(n, Node::Atom(a) if a.class == Class::Operator && !is_name(a) && a.text.chars().count() == 1);
    match n {
        Node::Atom(a) if sign(n) => Some((&a.text, None, None, false)),
        Node::Script {
            base,
            sub,
            sup,
            limits,
        } if sign(base) => match &**base {
            Node::Atom(a) => Some((&a.text, sub.as_deref(), sup.as_deref(), *limits)),
            _ => None,
        },
        _ => None,
    }
}

/// How many nodes of `l`, which follows an operator (`large`) or a
/// function, are its operand: up to a relation, an operation, a
/// punctuation mark, a delimiter without a counterpart or a wide space;
/// for a function also up to any space or the next function, and no more
/// than what is in parentheses.
fn operand(l: &[Node], large: bool) -> usize {
    let mut content = false;
    for (k, n) in l.iter().enumerate() {
        let fence = match n {
            Node::Script { base, .. } => matches!(**base, Node::Fence { .. }),
            n => matches!(n, Node::Fence { .. }),
        };
        let over = match n {
            Node::Space(w) => *w > 0.9 || content && !large,
            n => match class_of(n) {
                // (A sign before the operand is a part of it.)
                Some(Class::Binary) => content,
                Some(Class::Operator) => content && !large,
                Some(Class::Relation | Class::Punctuation | Class::Opening | Class::Closing) => {
                    true
                }
                _ => false,
            },
        };
        if over {
            return k;
        }
        if fence && !large && !content {
            return k + 1;
        }
        content |= !n.is_empty();
    }
    l.len()
}

/// The `m:rPr` of an atom: its alphabet. Word sets letters in italics and
/// everything else upright by default.
fn style(a: &Atom) -> String {
    if a.variant == Variant::Upright && !a.text.contains(char::is_alphabetic) {
        return String::new();
    }
    let (script, style) = match a.variant {
        Variant::Upright => ("", "p"),
        Variant::Bold => ("", "b"),
        Variant::Italic => return String::new(),
        Variant::BoldItalic => ("", "bi"),
        Variant::Script => ("script", "p"),
        Variant::BoldScript => ("script", "b"),
        Variant::Fraktur => ("fraktur", "p"),
        Variant::BoldFraktur => ("fraktur", "b"),
        Variant::Blackboard => ("double-struck", "p"),
        Variant::SansSerif => ("sans-serif", "p"),
        Variant::BoldSansSerif => ("sans-serif", "b"),
        Variant::SansSerifItalic => ("sans-serif", "i"),
        Variant::SansSerifBoldItalic => ("sans-serif", "bi"),
        Variant::Monospace => ("monospace", "p"),
    };
    let script = match script {
        "" => String::new(),
        s => format!("<m:scr m:val=\"{s}\"/>"),
    };
    format!("<m:rPr>{script}<m:sty m:val=\"{style}\"/></m:rPr>")
}

/// Spaces about `w` em wide.
fn space(w: f64) -> String {
    let mut rest = w;
    let mut out = String::new();
    for (width, c) in [
        (1.0, '\u{2003}'),
        (0.5, '\u{2002}'),
        (0.27, '\u{2004}'),
        (0.2, '\u{2005}'),
        (0.1, '\u{2009}'),
    ] {
        while rest >= width - 0.01 && out.chars().count() < 40 {
            out.push(c);
            rest -= match c {
                '\u{2004}' => 0.333,
                '\u{2005}' => 0.25,
                '\u{2009}' => 0.167,
                _ => width,
            };
        }
    }
    out
}

/// The combining character of an accent, as Word names accents.
fn combining(mark: char) -> Option<char> {
    Some(match mark {
        '`' => '\u{300}',
        '´' => '\u{301}',
        '^' => '\u{302}',
        '~' => '\u{303}',
        '˘' => '\u{306}',
        '˙' => '\u{307}',
        '¨' => '\u{308}',
        '˚' => '\u{30a}',
        '˝' => '\u{30b}',
        'ˇ' => '\u{30c}',
        '→' => '\u{20d7}',
        '←' => '\u{20d6}',
        '↔' => '\u{20e1}',
        '⃛' => '\u{20db}',
        _ => return None,
    })
}
