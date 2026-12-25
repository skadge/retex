//! What the builder of a text document collects: its styles, each once,
//! its fonts, files and formulas.

use std::collections::HashMap;
use std::fmt::Debug;

use retex_flow::{Formula, ListStyle, ParaStyle, TextStyle};

use crate::para::Files;
use crate::styles::Fonts;

/// Styles of a kind, numbered, equal ones once. Number 0 is the default
/// style.
pub struct Set<T> {
    pub items: Vec<T>,
    /// The numbers, by the styles as text (lengths are rounded).
    numbers: HashMap<String, usize>,
}

impl<T: Debug + Default> Set<T> {
    fn new() -> Set<T> {
        let mut set = Set {
            items: Vec::new(),
            numbers: HashMap::new(),
        };
        set.get(T::default());
        set
    }

    /// The number of `style`.
    pub fn get(&mut self, style: T) -> usize {
        let next = self.items.len();
        let k = *self.numbers.entry(format!("{style:?}")).or_insert(next);
        if k == next {
            self.items.push(style);
        }
        k
    }
}

/// The styles, fonts, files and formulas of a text document.
pub struct Store<'a> {
    pub fonts: Fonts<'a>,
    pub files: Files,
    /// The links of the page being converted: boxes and targets.
    pub links: Vec<([f64; 4], String)>,
    pub text: Set<TextStyle>,
    pub para: Set<ParaStyle>,
    pub lists: Set<ListStyle>,
    /// The formulas whose structure is known (nothing shown in them yet),
    /// and which each one of the pages is (page and sequence).
    pub formulas: Vec<Formula>,
    pub formula_of: HashMap<(usize, usize), Option<usize>>,
}

impl<'a> Store<'a> {
    pub fn new(fonts: Fonts<'a>) -> Store<'a> {
        Store {
            fonts,
            files: Files::default(),
            links: Vec::new(),
            text: Set::new(),
            para: Set::new(),
            lists: Set::new(),
            formulas: Vec::new(),
            formula_of: HashMap::new(),
        }
    }
}
