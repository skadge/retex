//! Pens and envelopes (`mp.w`).

/// The globals of this part of `mp.w`.
#[derive(Clone, Debug, Default)]
pub struct State {}

use crate::Mp;
use crate::knot::KnotId;
use crate::number::Number;

impl Mp {
    /// `mp_find_offset`: the offset of pen `h` in direction `(x,y)`, in
    /// `cur_x` and `cur_y`.
    pub fn find_offset(&mut self, x: Number, y: Number, h: KnotId) {
        let _ = (x, y, h);
        todo!("find_offset")
    }

    /// `mp_pr_pen`: prints a pen.
    pub fn pr_pen(&mut self, h: KnotId) {
        let _ = h;
        todo!("pr_pen")
    }

    /// `mp_pen_bbox`: the bounding box of pen `h`, in `bbmin` and `bbmax`.
    pub fn pen_bbox(&mut self, h: KnotId) {
        let _ = h;
        todo!("pen_bbox")
    }
}
