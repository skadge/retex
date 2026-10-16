//! Math mode (not implemented yet).
//!
//! Math typesetting (*TeX: The Program* §680–§767, §1136–§1206 and
//! LuaTeX's OpenType math) is a later milestone. Until then, `$…$` and
//! `$$…$$` report a clear error and the formula is skipped, so that the
//! rest of the document is still processed. The entry points below are
//! the ones main control and the box builders call; they are where the
//! math list builder will hook in.

use crate::Engine;
use crate::cmd::Cmd;
use crate::nodes::NodeRef;

impl Engine {
    /// `$` in horizontal mode (`init_math`): reports that math is not
    /// implemented and skips the formula.
    pub fn init_math(&mut self) {
        // Look for `$$` (a display).
        self.get_token();
        let display =
            self.cur_cmd == Cmd::MathShift && self.mode == crate::maincontrol::Mode::Horizontal;
        if !display {
            self.back_input();
        }
        self.print_err("retex: math mode is not implemented yet");
        self.help(&[
            "retex cannot typeset formulas yet. I'm skipping this one;",
            "everything up to the matching math shift is ignored.",
        ]);
        self.error();
        // Skip to the closing math shift at brace level zero, expanding
        // macros so that `\)` and `\]` are recognised.
        let mut depth = 0i32;
        let mut guard = 0u64;
        loop {
            self.get_x_token();
            guard += 1;
            if guard > 10_000_000 {
                return;
            }
            match self.cur_cmd {
                Cmd::LeftBrace => depth += 1,
                Cmd::RightBrace => {
                    if depth == 0 {
                        self.back_input();
                        return;
                    }
                    depth -= 1;
                }
                Cmd::MathShift if depth == 0 => {
                    if display {
                        self.get_token();
                        if self.cur_cmd != Cmd::MathShift {
                            self.back_input();
                        }
                    }
                    return;
                }
                Cmd::ParEnd | Cmd::Stop if depth == 0 => {
                    self.back_input();
                    return;
                }
                _ => {}
            }
        }
    }

    /// Commands in math mode (math mode is never entered yet).
    pub fn math_command(&mut self) {
        self.not_implemented("math mode");
    }

    /// Appends a box in math mode.
    pub fn math_box_end(&mut self, b: NodeRef) {
        self.tail_append(b);
    }

    /// A right brace ending a math group.
    pub fn math_right_brace(&mut self) {
        self.unsave();
    }
}
