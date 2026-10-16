//! Typesetting: list building, boxes, marks, the page builder.
//!
//! This module holds the state shared by the typesetting routines. Most
//! routines are being implemented in stages (Milestone 0, step 8); commands
//! not yet supported report an error instead of silently misbehaving.

use std::collections::HashMap;

use crate::Engine;
use crate::cmd::Cmd;
use crate::maincontrol::BoxContext;
use crate::nodes::{NodeRef, Nodes};
use crate::scan::{SET_AUX_PREV_DEPTH, ValLevel};
use crate::token::TokenList;

/// Mark texts: `\topmark` … `\splitbotmark` for each marks class.
#[derive(Debug, Default, Clone)]
pub struct Marks {
    /// For each class: top, first, bot, split first, split bot.
    pub classes: HashMap<u32, [Option<TokenList>; 5]>,
}

impl Marks {
    /// The mark text of `class` and kind `code` (0–4).
    pub fn get(&self, class: u32, code: u32) -> Option<TokenList> {
        self.classes
            .get(&class)
            .and_then(|m| m.get(code as usize).cloned().flatten())
    }
}

/// The state of the page builder.
#[derive(Debug, Default, Clone)]
pub struct PageState {
    /// Head of the contribution list.
    pub contrib_head: NodeRef,
    /// Head of the current page.
    pub page_head: NodeRef,
    /// Tail of the current page.
    pub page_tail: NodeRef,
    /// `page_so_far`: goal, total, stretch (4 orders + fi), shrink, depth.
    pub so_far: [i32; 8],
    /// `page_max_depth`.
    pub max_depth: i32,
}

impl PageState {
    /// Allocates the list heads.
    pub fn init(&mut self, nodes: &mut Nodes) {
        self.contrib_head = nodes.new_temp();
        self.page_head = nodes.new_temp();
        self.page_tail = self.page_head;
    }
}

impl Engine {
    /// Whether the current page and contributions are empty.
    pub fn page_is_empty(&self) -> bool {
        self.page.page_head == self.page.page_tail
            && self.nodes.next(self.page.contrib_head).is_null()
    }

    /// The page builder (`build_page`).
    pub fn build_page(&mut self) {
        // Until the page builder is implemented, contributions are dropped.
        let first = self.nodes.next(self.cur_list().head);
        if self.nest.len() == 1 && !first.is_null() {
            let head = self.cur_list().head;
            self.nodes.flush_list(first);
            self.nodes.get_mut(head).next = NodeRef::NULL;
            self.cur_list_mut().tail = head;
        }
    }

    /// Shows the current page in `\showlists`.
    pub fn show_page_contents(&mut self) {}

    /// Displays a node list (`show_box` body).
    pub fn display_node_list(&mut self, _p: NodeRef) {}

    /// Inserts the `v` part of an alignment template (`insert_v_template`).
    pub fn insert_v_template(&mut self) {
        self.fatal_error("(interwoven alignment preambles are not allowed)");
    }

    /// Reports a command that is not implemented yet.
    pub fn not_implemented(&mut self, what: &str) {
        self.print_err("retex: not implemented yet: ");
        self.printer.print_str(what);
        self.help(&["This command is not supported by retex yet."]);
        self.error();
    }

    /// Characters in horizontal mode (TeX's main loop).
    pub fn main_loop_char(&mut self) {
        self.not_implemented("characters");
        self.get_x_token();
    }

    /// `\boundary` and friends.
    pub fn append_boundary(&mut self) {
        self.scan_int();
    }

    /// A space in horizontal mode.
    pub fn app_space_main(&mut self) {}

    /// `\ ` (explicit space).
    pub fn app_explicit_space(&mut self) {}

    /// Commands that build lists and boxes.
    pub fn typeset_command(&mut self) {
        match self.cur_cmd {
            Cmd::ParEnd => {
                // \par in vertical mode: normal_paragraph.
                if self.mode.abs_kind() == crate::maincontrol::ModeKind::Vertical {
                    self.normal_paragraph();
                }
            }
            _ => {
                let (c, r) = (self.cur_cmd, self.cur_chr);
                let s = self.print_to_string(|e| e.print_cmd_chr(c, r));
                self.not_implemented(&String::from_utf8_lossy(&s));
            }
        }
    }

    /// Resets paragraph shape parameters (`normal_paragraph`).
    pub fn normal_paragraph(&mut self) {
        use crate::eqtb::{Loc, Val};
        use crate::primitives_gen::assign_int as ip;
        if self.eqtb.int(ip::LOOSENESS) != 0 {
            self.eq_define(Loc::IntPar(ip::LOOSENESS), Val::Int(0));
        }
        if self
            .eqtb
            .dimen(crate::primitives_gen::assign_dimen::HANGINDENT)
            != 0
        {
            self.eq_define(
                Loc::DimenPar(crate::primitives_gen::assign_dimen::HANGINDENT),
                Val::Int(0),
            );
        }
        if self.eqtb.int(ip::HANGAFTER) != 1 {
            self.eq_define(Loc::IntPar(ip::HANGAFTER), Val::Int(1));
        }
        if self.eqtb.par_shape.val.is_some() {
            self.eq_define(Loc::ParShape, Val::Shape(None));
        }
        if self.eqtb.etex_shape[crate::primitives_gen::set_etex_shape::INTERLINEPENALTIES as usize]
            .val
            .is_some()
        {
            self.eq_define(
                Loc::EtexShape(crate::primitives_gen::set_etex_shape::INTERLINEPENALTIES),
                Val::Shape(None),
            );
        }
    }

    /// Right braces closing box groups and other non-simple groups.
    pub fn handle_right_brace_typesetting(&mut self) {
        self.unsave();
    }

    /// Scans a box specification and builds it (`scan_box`).
    pub fn scan_box(&mut self, ctx: BoxContext) {
        let _ = ctx;
        self.get_nonblank_nonrelax_noncall();
        self.not_implemented("boxes");
    }

    /// `\spacefactor`, `\prevdepth` (`alter_aux`).
    pub fn alter_aux(&mut self) {
        let c = self.cur_chr;
        self.scan_optional_equals();
        if c == SET_AUX_PREV_DEPTH {
            self.scan_normal_dimen();
            self.cur_list_mut().prev_depth = self.cur_val;
        } else {
            self.scan_int();
            self.cur_list_mut().space_factor = self.cur_val;
        }
    }

    /// `\prevgraf` (`alter_prev_graf`).
    pub fn alter_prev_graf(&mut self) {
        self.scan_optional_equals();
        self.scan_int();
        let v = self.cur_val;
        self.cur_list_mut().prev_graf = v;
    }

    /// `\pagegoal` etc. (`alter_page_so_far`).
    pub fn alter_page_so_far(&mut self) {
        let c = self.cur_chr as usize;
        self.scan_optional_equals();
        self.scan_normal_dimen();
        if c < self.page.so_far.len() {
            self.page.so_far[c] = self.cur_val;
        }
    }

    /// `\wd`, `\ht`, `\dp` assignments (`alter_box_dimen`).
    pub fn alter_box_dimen(&mut self) {
        let c = self.cur_chr;
        self.scan_register_num();
        let b = self.eqtb.boxes[self.cur_val as usize].val;
        self.scan_optional_equals();
        self.scan_normal_dimen();
        let v = self.cur_val;
        if let Some(bd) = self.nodes.box_data_mut(b) {
            match c {
                2 => bd.width = v,
                3 => bd.depth = v,
                _ => bd.height = v,
            }
        }
    }

    /// `\spacefactor`/`\prevdepth` values for `\the`.
    pub fn fetch_aux(&mut self, m: u32) -> Option<(i32, ValLevel)> {
        let cl = self.cur_list();
        if m == SET_AUX_PREV_DEPTH {
            Some((cl.prev_depth, ValLevel::Dimen))
        } else {
            Some((cl.space_factor, ValLevel::Int))
        }
    }

    /// `\prevgraf` value.
    pub fn fetch_prev_graf(&mut self) -> i32 {
        self.cur_list().prev_graf
    }

    /// `\pagegoal` etc. values.
    pub fn page_so_far_value(&self, m: u32) -> i32 {
        self.page.so_far.get(m as usize).copied().unwrap_or(0)
    }

    /// `\lastpenalty`, `\lastkern`, `\lastskip`, `\lastnodetype`.
    pub fn fetch_last_node_item(&mut self, m: u32) -> (i32, crate::glue::Glue, ValLevel) {
        use crate::nodes::NodeData;
        use crate::scan::last_item as li;
        let level = match m {
            li::LAST_KERN => ValLevel::Dimen,
            li::LAST_SKIP => ValLevel::Glue,
            _ => ValLevel::Int,
        };
        let tail = self.cur_list().tail;
        let head = self.cur_list().head;
        if m == li::LAST_NODE_TYPE {
            if tail == head {
                return (-1, crate::glue::Glue::ZERO, level);
            }
            return (
                i32::from(self.nodes.id(tail)) + 1,
                crate::glue::Glue::ZERO,
                level,
            );
        }
        if tail != head {
            match &self.nodes.get(tail).data {
                NodeData::Penalty { penalty } if m == li::LAST_PENALTY => {
                    return (*penalty, crate::glue::Glue::ZERO, level);
                }
                NodeData::Kern { kern, .. } if m == li::LAST_KERN => {
                    return (*kern, crate::glue::Glue::ZERO, level);
                }
                NodeData::Glue { spec, .. } if m == li::LAST_SKIP => {
                    let l = if self.nodes.get(tail).subtype == crate::nodes::glue_sub::MU_GLUE {
                        ValLevel::Mu
                    } else {
                        level
                    };
                    return (spec.width, *spec, l);
                }
                _ => {}
            }
        }
        (0, crate::glue::Glue::ZERO, level)
    }

    /// Whether box `p` is an hlist.
    pub fn box_is_hlist(&self, p: NodeRef) -> bool {
        self.nodes.id(p) == crate::nodes::id::HLIST
    }

    /// Current math style (`\mathstyle`), or −1 outside math.
    pub fn cur_math_style(&self) -> i32 {
        if self.mode.abs_kind() == crate::maincontrol::ModeKind::Math {
            self.cur_list().math_style
        } else {
            -1
        }
    }

    /// `\insertht`.
    pub fn insert_height(&self, _n: u32) -> i32 {
        0
    }

    /// `\leftmarginkern`, `\rightmarginkern`.
    pub fn margin_kern(&self, _n: u32, _left: bool) -> i32 {
        0
    }
}
