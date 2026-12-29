//! Formulas as trees, read from TeX's math lists.
//!
//! The support code of `retex-odf` transcribes each math list, after the
//! expansion of macros and before TeX makes boxes of it, into the mark of
//! the formula ([`transcript`] has the notation). [`Math::read`]
//! interprets a transcription, and [`Math::mathml`] writes Presentation
//! MathML. A formula with anything that is not understood has no tree: it
//! stays the picture or the text that it is without one.

mod build;
mod encodings;
mod mathml;
mod omml;
mod starmath;
mod transcript;

pub use encodings::{is_symbol, symbol, unstyled};

/// A formula.
#[derive(Clone, Debug, PartialEq)]
pub struct Math {
    /// Whether it is set in TeX's display style.
    pub display: bool,
    /// Its content.
    pub root: Node,
}

/// A part of a formula.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    /// Parts in sequence.
    Row(Vec<Node>),
    /// A symbol, a number or a name.
    Atom(Atom),
    /// A base with a subscript and a superscript, beside it or (`limits`)
    /// below and above it.
    Script {
        /// What the scripts belong to.
        base: Box<Node>,
        /// The subscript.
        sub: Option<Box<Node>>,
        /// The superscript.
        sup: Option<Box<Node>>,
        /// Whether they are below and above the base.
        limits: bool,
    },
    /// A fraction, with a rule or (binomials) without.
    Fraction {
        /// The numerator.
        num: Box<Node>,
        /// The denominator.
        denom: Box<Node>,
        /// Whether there is a rule between them.
        rule: bool,
    },
    /// A root.
    Root {
        /// What is under the root sign.
        radicand: Box<Node>,
        /// The degree, if one is written.
        degree: Option<Box<Node>>,
    },
    /// An accent, or a rule, above or below its base.
    Accent {
        /// What it is on.
        base: Box<Node>,
        /// The accent as a character that takes space (`^`, `¯`, `→`).
        mark: char,
        /// Whether it is below the base.
        below: bool,
    },
    /// Delimiters as high as what they enclose (`\left`, `\right`); an
    /// empty one is not drawn.
    Fence {
        /// The delimiter at the left.
        open: String,
        /// The delimiter at the right.
        close: String,
        /// What is between them.
        content: Box<Node>,
    },
    /// A matrix, `cases`, aligned equations.
    Table {
        /// The side of each column's cells.
        columns: Vec<Side>,
        /// The rows, each with a cell for each column.
        rows: Vec<Vec<Node>>,
        /// Whether the cells are in display style: aligned equations, whose
        /// columns at the right and the left of a relation touch.
        display: bool,
    },
    /// Text (`\text`).
    Text(String),
    /// A space, in ems.
    Space(f64),
}

/// Where the cells of a column are set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// At its left.
    Left,
    /// In its middle.
    Center,
    /// At its right.
    Right,
}

/// A symbol, a number or a name.
#[derive(Clone, Debug, PartialEq)]
pub struct Atom {
    /// What it is.
    pub class: Class,
    /// Its characters, without their style: `R` in [`Variant::Blackboard`]
    /// for ℝ.
    pub text: String,
    /// The alphabet of its letters.
    pub variant: Variant,
}

/// What an atom is: TeX's class of the noad, ordinary symbols divided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// A letter, or a name of several.
    Identifier,
    /// A number.
    Number,
    /// An ordinary symbol that is not a letter (`/`, `|`, `′`).
    Symbol,
    /// A binary operator.
    Binary,
    /// A relation.
    Relation,
    /// A large operator (`∑`) or a function's name (`lim`).
    Operator,
    /// An opening delimiter.
    Opening,
    /// A closing delimiter.
    Closing,
    /// Punctuation.
    Punctuation,
}

/// The alphabet of a letter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(missing_docs)] // their names say it
pub enum Variant {
    #[default]
    Upright,
    Bold,
    Italic,
    BoldItalic,
    Script,
    BoldScript,
    Fraktur,
    BoldFraktur,
    Blackboard,
    SansSerif,
    BoldSansSerif,
    SansSerifItalic,
    SansSerifBoldItalic,
    Monospace,
}

impl Math {
    /// The formula of a transcription, if all of it is understood and it
    /// holds a symbol.
    pub fn read(transcription: &str) -> Option<Math> {
        let (display, list) = transcript::parse(transcription)?;
        let root = build::formula(&list)?;
        Some(Math { display, root })
    }

    /// Whether a part of the formula is in the size of the text: not in
    /// `$\frac{a}{b}$`, whose letters are all smaller.
    pub fn has_full_size(&self) -> bool {
        fn full(n: &Node) -> bool {
            match n {
                Node::Row(l) => l.iter().any(full),
                Node::Atom(_) | Node::Text(_) | Node::Fence { .. } => true,
                Node::Script { base, .. } | Node::Accent { base, .. } => full(base),
                Node::Root { radicand, .. } => full(radicand),
                Node::Table { rows, .. } => rows.iter().flatten().any(full),
                Node::Fraction { .. } | Node::Space(_) => false,
            }
        }
        self.display || full(&self.root)
    }

    /// The formula as Presentation MathML; `block`: on a line of its own.
    pub fn mathml(&self, block: bool) -> String {
        mathml::write(self, block)
    }

    /// The formula as the content of an `m:oMath` element, Word's; `props`:
    /// the properties of its text (elements of `w:rPr`).
    pub fn omml(&self, props: &str) -> String {
        omml::write(self, props)
    }

    /// The formula in the language of LibreOffice's formula editor.
    pub fn starmath(&self) -> String {
        starmath::write(self)
    }

    /// The formula as the content of an OpenDocument formula: its MathML,
    /// annotated with what LibreOffice's editor shows.
    pub fn formula_object(&self) -> String {
        let math = self.mathml(true);
        let at = math.find('>').map_or(0, |k| k + 1);
        let content = math[at..].trim_end_matches("</math>");
        let mut out = format!("{}<semantics><mrow>{content}</mrow>", &math[..at]);
        out.push_str("<annotation encoding=\"StarMath 5.0\">");
        escape(&self.starmath(), &mut out);
        out.push_str("</annotation></semantics></math>");
        out
    }

    /// The letters and digits of the formula, without their style, sorted:
    /// to compare them with those the PDF draws.
    pub fn letters(&self) -> Vec<char> {
        let mut out = Vec::new();
        // (`\Re` and `\Im` are symbols, as in `is_symbol`.)
        self.root.each_text(&mut |t| {
            let t: String = t.chars().filter(|c| !matches!(c, 'ℜ' | 'ℑ')).collect();
            out.extend(letters(&t));
        });
        out.sort_unstable();
        out
    }
}

/// The ASCII letters and digits of `text`, styled ones included.
pub fn letters(text: &str) -> impl Iterator<Item = char> {
    text.chars()
        .flat_map(|c| {
            match c {
                '\u{fb00}' => "ff".chars(),
                '\u{fb01}' => "fi".chars(),
                '\u{fb02}' => "fl".chars(),
                '\u{fb03}' => "ffi".chars(),
                '\u{fb04}' => "ffl".chars(),
                _ => "".chars(),
            }
            .chain((!('\u{fb00}'..='\u{fb04}').contains(&c)).then(|| unstyled(c).0))
        })
        .filter(char::is_ascii_alphanumeric)
}

impl Node {
    fn each_text<'a>(&'a self, f: &mut dyn FnMut(&'a str)) {
        match self {
            Node::Row(l) => l.iter().for_each(|n| n.each_text(f)),
            Node::Atom(a) => f(&a.text),
            Node::Text(t) => f(t),
            Node::Script { base, sub, sup, .. } => {
                base.each_text(f);
                for n in [sub, sup].into_iter().flatten() {
                    n.each_text(f);
                }
            }
            Node::Fraction { num, denom, .. } => {
                num.each_text(f);
                denom.each_text(f);
            }
            Node::Root { radicand, degree } => {
                radicand.each_text(f);
                if let Some(d) = degree {
                    d.each_text(f);
                }
            }
            Node::Accent { base, .. } => base.each_text(f),
            Node::Fence { content, .. } => content.each_text(f),
            Node::Table { rows, .. } => rows.iter().flatten().for_each(|n| n.each_text(f)),
            Node::Space(_) => {}
        }
    }

    /// Whether the node shows nothing.
    pub fn is_empty(&self) -> bool {
        match self {
            Node::Row(l) => l.iter().all(Node::is_empty),
            Node::Space(_) => true,
            _ => false,
        }
    }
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

/// `l` with an opening delimiter, its counterpart and what is between them
/// as one [`Node::Fence`] (the base of the counterpart's scripts), where
/// `all` or, otherwise, where it matters: with scripts, or around a part
/// that is higher than a letter.
fn fenced(l: &[Node], all: bool) -> Vec<Node> {
    /// The delimiter that `n` is, and whether it has scripts.
    fn delimiter(n: &Node, class: Class) -> Option<(&str, bool)> {
        match n {
            Node::Atom(a) if a.class == class => Some((&a.text, false)),
            Node::Script { base, .. } => delimiter(base, class).map(|d| (d.0, true)),
            _ => None,
        }
    }
    let high = |n: &Node| match n {
        Node::Fraction { .. } | Node::Table { .. } | Node::Fence { .. } => true,
        Node::Script { limits, .. } => *limits,
        _ => false,
    };
    // The rows inside open delimiters, the outermost first.
    let mut rows: Vec<(Option<&Node>, Vec<Node>)> = vec![(None, Vec::new())];
    for n in l {
        if matches!(n, Node::Atom(a) if a.class == Class::Opening) {
            rows.push((Some(n), Vec::new()));
            continue;
        }
        let mut n = n.clone();
        if let Some((close, scripts)) = delimiter(&n, Class::Closing)
            && let Some((Some(Node::Atom(open)), content)) = rows.pop_if(|r| r.0.is_some())
        {
            if all || scripts || content.iter().any(high) {
                let fence = Node::Fence {
                    open: open.text.clone(),
                    close: close.to_owned(),
                    content: Box::new(Node::Row(content)),
                };
                match &mut n {
                    Node::Script { base, .. } => **base = fence,
                    n => *n = fence,
                }
            } else if let Some(row) = rows.last_mut() {
                row.1.push(Node::Atom(open.clone()));
                row.1.extend(content);
            }
        }
        if let Some(row) = rows.last_mut() {
            row.1.push(n);
        }
    }
    // (Those that nothing closes.)
    rows.into_iter()
        .flat_map(|(open, content)| open.cloned().into_iter().chain(content))
        .collect()
}

#[cfg(test)]
mod tests;
