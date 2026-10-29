//! Symbolic tokens (`mp.w`, "The hash table").
//!
//! MetaPost keeps them in two AVL trees, the symbols and the frozen
//! symbols used for error recovery; here each is a hash map from the name
//! to an entry of one arena.

use std::collections::HashMap;

use crate::codes::*;
use crate::node::{Data, NodeId};

/// A symbol in the arena; [`SymId::NULL`] is no symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct SymId(pub u32);

impl SymId {
    /// No symbol (`NULL`).
    pub const NULL: SymId = SymId(0);

    /// Whether this is [`SymId::NULL`].
    pub fn is_null(self) -> bool {
        self.0 == 0
    }
}

/// A symbol (`mp_symbol_entry`).
#[derive(Clone, Debug, Default)]
pub struct Symbol {
    /// `eq_type`: the command code.
    pub ty: u16,
    /// `v.type`.
    pub vty: u16,
    /// `v.data`: `equiv` is `data.indep.serial`, `equiv_node` is
    /// `data.node`, `equiv_sym` is `data.sym`.
    pub data: Data,
    /// The name.
    pub text: Vec<u8>,
}

/// The symbol tables.
#[derive(Clone, Debug)]
pub struct Symbols {
    syms: Vec<Symbol>,
    normal: HashMap<Vec<u8>, SymId>,
    frozen: HashMap<Vec<u8>, SymId>,
    /// `st_count`: the number of symbols in the normal table.
    pub st_count: i32,
}

impl Default for Symbols {
    fn default() -> Symbols {
        Symbols::new()
    }
}

impl Symbols {
    /// Empty tables.
    pub fn new() -> Symbols {
        Symbols {
            syms: vec![Symbol::default()],
            normal: HashMap::new(),
            frozen: HashMap::new(),
            st_count: 0,
        }
    }

    fn new_entry(&mut self, name: &[u8]) -> SymId {
        self.syms.push(Symbol {
            ty: TAG_TOKEN,
            vty: KNOWN,
            data: Data::default(),
            text: name.to_vec(),
        });
        SymId(self.syms.len() as u32 - 1)
    }

    /// `mp_id_lookup`: the symbol named `name`, made if `insert`.
    pub fn lookup(&mut self, name: &[u8], insert: bool) -> SymId {
        if let Some(&s) = self.normal.get(name) {
            return s;
        }
        if !insert {
            return SymId::NULL;
        }
        let s = self.new_entry(name);
        self.st_count += 1;
        self.normal.insert(name.to_vec(), s);
        s
    }

    /// The symbol named `name`, if there is one (a lookup that inserts
    /// nothing, through a shared reference).
    pub fn find(&self, name: &[u8]) -> Option<SymId> {
        self.normal.get(name).copied()
    }

    /// `mp_frozen_id_lookup`.
    pub fn frozen_lookup(&mut self, name: &[u8], insert: bool) -> SymId {
        if let Some(&s) = self.frozen.get(name) {
            return s;
        }
        if !insert {
            return SymId::NULL;
        }
        let s = self.new_entry(name);
        self.frozen.insert(name.to_vec(), s);
        s
    }

    /// `equiv_node` of a symbol.
    pub fn equiv_node(&self, s: SymId) -> NodeId {
        self.syms[s.0 as usize].data.node
    }
}

impl std::ops::Index<SymId> for Symbols {
    type Output = Symbol;
    fn index(&self, id: SymId) -> &Symbol {
        &self.syms[id.0 as usize]
    }
}

impl std::ops::IndexMut<SymId> for Symbols {
    fn index_mut(&mut self, id: SymId) -> &mut Symbol {
        &mut self.syms[id.0 as usize]
    }
}
