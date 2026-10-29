//! Functions that other parts of the port provide, until they are merged
//! or written (placeholders).

use crate::Mp;
use crate::node::NodeId;
use crate::sym::SymId;

impl Mp {
    /// `mp_set_text_box`: the box of a text node, from its font.
    pub fn set_text_box(&mut self, p: NodeId) {
        let _ = p;
        todo!("set_text_box")
    }

    /// `mp_print_cmd_mod`.
    pub fn print_cmd_mod(&mut self, c: i32, m: i32) {
        let _ = (c, m);
        todo!("print_cmd_mod")
    }

    /// `mp_scan_declared_variable`.
    pub fn scan_declared_variable(&mut self) -> NodeId {
        todo!("scan_declared_variable")
    }

    /// `mp_check_delimiter`.
    pub fn check_delimiter(&mut self, l_delim: SymId, r_delim: SymId) {
        let _ = (l_delim, r_delim);
        todo!("check_delimiter")
    }

    /// `mp_do_statement`.
    pub fn do_statement(&mut self) {
        todo!("do_statement")
    }
}
