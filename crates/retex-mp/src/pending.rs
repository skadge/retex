//! Functions that other parts of the port provide, until they are merged
//! or written (placeholders).

use crate::Mp;
use crate::node::NodeId;

impl Mp {
    /// `mp_set_text_box`: the box of a text node, from its font.
    pub fn set_text_box(&mut self, p: NodeId) {
        let _ = p;
        todo!("set_text_box")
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
}
