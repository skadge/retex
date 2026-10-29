//! Functions that other parts of the port provide, until they are merged
//! or written (placeholders).

use crate::Mp;
use crate::node::NodeId;
use crate::number::Number;

impl Mp {
    /// `mp_set_text_box`: the box of a text node, from its font.
    pub fn set_text_box(&mut self, p: NodeId) {
        let _ = p;
        todo!("set_text_box")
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

    /// `mp_do_tfm_command`: the library writes no TFM files.
    pub fn do_tfm_command(&mut self) {
        todo!("do_tfm_command")
    }

    /// `mp_ship_out`.
    pub fn ship_out(&mut self, h: NodeId) {
        let _ = h;
        todo!("ship_out")
    }

    /// `mp_pair_to_path` (ops.rs).
    pub fn pair_to_path(&mut self) {
        todo!("pair_to_path")
    }
}
