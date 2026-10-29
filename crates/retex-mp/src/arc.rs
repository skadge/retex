//! Measuring paths: arc lengths and arc times (`mp.w`).

/// The globals of this part of `mp.w`.
#[derive(Clone, Debug, Default)]
pub struct State {}

use crate::Mp;
use crate::knot::KnotId;

impl Mp {
    /// `mp_path_bbox`: the bounding box of path `h`, in `bbmin` and
    /// `bbmax`.
    pub fn path_bbox(&mut self, h: KnotId) {
        let _ = h;
        todo!("path_bbox")
    }
}
