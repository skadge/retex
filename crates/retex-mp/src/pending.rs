//! Functions that other parts of the port provide, until they are merged
//! or written (placeholders).

use crate::Mp;
use crate::knot::KnotId;
use crate::node::NodeId;
use crate::number::Number;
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

    /// `mp_make_pen` (pens.rs).
    pub fn make_pen(&mut self, h: KnotId, need_hull: bool) -> KnotId {
        let _ = (h, need_hull);
        todo!("make_pen")
    }

    /// `mp_print_pen` (pens.rs).
    pub fn print_pen(&mut self, h: KnotId, s: &str, nuline: bool) {
        let _ = (h, s, nuline);
        todo!("print_pen")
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

    /// `mp_do_nullary`.
    pub fn do_nullary(&mut self, c: u16) {
        let _ = c;
        todo!("do_nullary")
    }

    /// `mp_do_unary`.
    pub fn do_unary(&mut self, c: u16) {
        let _ = c;
        todo!("do_unary")
    }

    /// `mp_do_binary`.
    pub fn do_binary(&mut self, p: NodeId, c: u16) {
        let _ = (p, c);
        todo!("do_binary")
    }

    /// `mp_frac_mult`.
    pub fn frac_mult(&mut self, n: Number, d: Number) {
        let _ = (n, d);
        todo!("frac_mult")
    }
}
