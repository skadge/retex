//! Functions that other parts of the port provide, until they are merged
//! or written (placeholders).

use crate::Mp;
use crate::node::NodeId;

impl Mp {
    /// `mp_new_indep` (deps.rs).
    pub fn new_indep(&mut self, p: NodeId) {
        let _ = p;
        todo!("new_indep")
    }

    /// `mp_recycle_value`.
    pub fn recycle_value(&mut self, p: NodeId) {
        let _ = p;
        todo!("recycle_value")
    }

    /// `mp_print_exp`.
    pub fn print_exp(&mut self, p: NodeId, verbosity: u16) {
        let _ = (p, verbosity);
        todo!("print_exp")
    }

    /// `mp_print_cmd_mod`.
    pub fn print_cmd_mod(&mut self, c: i32, m: i32) {
        let _ = (c, m);
        todo!("print_cmd_mod")
    }
}
