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
mod transcript;

pub use encodings::unstyled;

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
    /// Text (`\text`).
    Text(String),
    /// A space, in ems.
    Space(f64),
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

    /// The formula as Presentation MathML; `block`: on a line of its own.
    pub fn mathml(&self, block: bool) -> String {
        mathml::write(self, block)
    }

    /// The letters and digits of the formula, without their style, sorted:
    /// to compare them with those the PDF draws.
    pub fn letters(&self) -> Vec<char> {
        let mut out = Vec::new();
        self.root.each_text(&mut |t| out.extend(letters(t)));
        out.sort_unstable();
        out
    }
}

/// Whether character `code` of the classic math font `font` (`CMSY10`) is
/// a symbol, not a letter or digit: a PDF file may give it the text of its
/// code (`6` for the slash of `\not`).
pub fn is_symbol(font: &str, code: u32) -> bool {
    // (Latin Modern's fonts have other names in a PDF file.)
    let tfm = [
        ("LMMathSymbols", "lmsy"),
        ("LMMathExtension", "lmex"),
        ("LMMathItalic", "lmmi"),
    ]
    .iter()
    .find(|n| font.starts_with(n.0))
    .map_or(font, |n| n.1);
    encodings::unicode(&transcript::Glyph::Tfm(tfm.to_owned(), code))
        .is_some_and(|(c, _)| letters(c.encode_utf8(&mut [0; 4])).next().is_none())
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

#[cfg(test)]
mod tests;
