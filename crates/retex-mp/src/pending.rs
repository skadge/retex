//! Functions that other parts of the port provide, until they are merged
//! or written (placeholders).

use crate::Mp;
use crate::node::NodeId;

impl Mp {
    /// `mp_ship_out`.
    pub fn ship_out(&mut self, h: NodeId) {
        let _ = h;
        todo!("ship_out")
    }
}
