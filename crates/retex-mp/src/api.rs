//! The values a script can read back (`mp.w`, "The symbol table":
//! `mp_get_numeric_value` and the others mplib exports).

use crate::Mp;
use crate::codes::*;
use crate::export::GrPath;
use crate::sym::SymId;

impl Mp {
    /// The symbol named `s`, if there is one (`mp_id_lookup` without
    /// inserting). It takes `&self`: scripts read values while the
    /// instance runs.
    fn find_sym(&self, s: &[u8]) -> Option<SymId> {
        self.syms.find(s)
    }

    /// `mp_get_numeric_value`: the value of a loop variable, an internal
    /// quantity or a known numeric variable named `s`; 0 otherwise.
    pub fn get_numeric_value(&self, s: &[u8]) -> f64 {
        let Some(sym) = self.find_sym(s) else {
            return 0.0;
        };
        if let Some(l) = self.loop_stack.iter().rev().find(|l| l.var == sym) {
            return l.old_value.to_double();
        }
        if self.syms[sym].ty == INTERNAL_QUANTITY {
            let q = self.syms[sym].data.indep.serial as usize;
            return if self.internal[q].ty != STRING_TYPE {
                self.internal[q].n.to_double()
            } else {
                0.0
            };
        }
        let p = self.syms[sym].data.node;
        if !p.is_null() && self.ty(p) == KNOWN {
            return self.value_number(p).to_double();
        }
        0.0
    }

    /// `mp_get_boolean_value`: whether `s` is a boolean variable that is
    /// `true`.
    pub fn get_boolean_value(&self, s: &[u8]) -> bool {
        let Some(sym) = self.find_sym(s) else {
            return false;
        };
        let p = self.syms[sym].data.node;
        !p.is_null()
            && self.ty(p) == BOOLEAN_TYPE
            && self.value_number(p).to_boolean() == TRUE_CODE as i32
    }

    /// `mp_get_string_value`: the value of string variable `s`.
    pub fn get_string_value(&self, s: &[u8]) -> Option<crate::node::Str> {
        let sym = self.find_sym(s)?;
        let p = self.syms[sym].data.node;
        if !p.is_null() && self.ty(p) == STRING_TYPE {
            self.value_str(p)
        } else {
            None
        }
    }

    /// `mp_get_path_value`: the value of path variable `s`, as doubles.
    pub fn get_path_value(&self, s: &[u8]) -> Option<GrPath> {
        let sym = self.find_sym(s)?;
        let p = self.syms[sym].data.node;
        if !p.is_null() && self.ty(p) == PATH_TYPE {
            self.export_knot_list(self.value_knot(p))
        } else {
            None
        }
    }

    /// mplib's statistics: memory, hash, parameter and file nesting use.
    /// They are informational: retex-mp tracks the hash only, and the
    /// current file nesting.
    pub fn statistics(&self) -> (i64, i64, i64, i64) {
        (0, self.syms.st_count as i64, 0, self.in_open as i64)
    }
}
