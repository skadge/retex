//! Doing the operations: the nullary, unary and binary operators, applied
//! to the current expression and capsules (`mp.w`, "Doing the
//! operations").

use crate::Mp;
use crate::codes::*;
use crate::edges::{CMYK_MODEL, GREY_MODEL, NO_MODEL, RGB_MODEL, UNINITIALIZED_MODEL};
use crate::edges::{has_color, has_pen, is_start_or_stop, is_stop};
use crate::input::{InFile, Name};
use crate::knot::{KnotId, METAPOST_USER, PROGRAM_CODE};
use crate::mp::*;
use crate::node::{NodeId, Str};
use crate::number::{Math, Number};

/// `metapost_version`.
const METAPOST_VERSION: &str = "2.11";

/// `mp_min_of`: the first operation printed as `... of`.
const MIN_OF: u16 = SUBSTRING_OF;

/// `bezier_error`.
const BEZIER_ERROR: f64 = (720 * (256 * 256 * 16) + 1) as f64;

/// The globals of this part of `mp.w`.
#[derive(Clone, Debug)]
pub struct State {
    /// `txx`: the current transform coefficients.
    pub txx: Number,
    /// `txy`.
    pub txy: Number,
    /// `tyx`.
    pub tyx: Number,
    /// `tyy`.
    pub tyy: Number,
    /// `tx`.
    pub tx: Number,
    /// `ty`.
    pub ty: Number,
    /// `rd_file`: the `readfrom` files.
    pub rd_file: Vec<Option<InFile>>,
    /// `rd_fname`: their names, `None` for a free slot.
    pub rd_fname: Vec<Option<Vec<u8>>>,
    /// `read_files`: the number of valid entries in the above.
    pub read_files: usize,
    /// `max_read_files`.
    pub max_read_files: usize,
    /// `eof_line`: the string read at the end of a file.
    pub eof_line: Str,
}

impl State {
    /// The initial state, in the number system of `math`.
    pub fn new(math: &Math) -> State {
        let z = math.zero();
        let max_read_files = 8;
        State {
            txx: z,
            txy: z,
            tyx: z,
            tyy: z,
            tx: z,
            ty: z,
            rd_file: vec![None; max_read_files + 1],
            rd_fname: vec![None; max_read_files + 1],
            read_files: 0,
            max_read_files,
            eof_line: (&b"\0"[..]).into(),
        }
    }
}

/// `mp_str_vs_str`: the sign of the lexicographic comparison of `s` and
/// `t`.
pub fn str_vs_str(s: &[u8], t: &[u8]) -> i32 {
    let l = s.len().min(t.len());
    for k in 0..l {
        if s[k] != t[k] {
            return if s[k] < t[k] { -1 } else { 1 };
        }
    }
    match s.len().cmp(&t.len()) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

/// `mp_cat`.
pub fn cat(a: &[u8], b: &[u8]) -> Str {
    let mut s = Vec::with_capacity(a.len() + b.len());
    s.extend_from_slice(a);
    s.extend_from_slice(b);
    s.into()
}

/// `mp_chop_string`: `substring (a,b) of s`.
pub fn chop_string(s: &[u8], mut a: i32, mut b: i32) -> Str {
    let reversed = if a <= b {
        false
    } else {
        std::mem::swap(&mut a, &mut b);
        true
    };
    let l = s.len() as i32;
    if a < 0 {
        a = 0;
        if b < 0 {
            b = 0;
        }
    }
    if b > l {
        b = l;
        if a > l {
            a = l;
        }
    }
    let mut r: Vec<u8> = s[a as usize..b as usize].to_vec();
    if reversed {
        r.reverse();
    }
    r.into()
}

/// A text node's or a stroked node's color part `c`: cyan, magenta,
/// yellow and grey share the fields of red, green, blue and red.
fn color_field(g: &crate::node::GrObj, c: u16) -> Number {
    match c {
        RED_PART | CYAN_PART | GREY_PART => g.red,
        GREEN_PART | MAGENTA_PART => g.green,
        BLUE_PART | YELLOW_PART => g.blue,
        _ => g.black,
    }
}

const BAD_TRANS_HELP: &[&str] = &[
    "The expression shown above has the wrong type,",
    "so I can't transform anything using it.",
    "Proceed, and I'll omit the transformation.",
];

impl Mp {
    /// `boolean_reset`.
    fn boolean_reset(&mut self, b: bool) {
        self.set_cur_exp_value_boolean(if b { TRUE_CODE } else { FALSE_CODE } as i32);
    }

    /// `set_number_from_boolean` of `true_code` or `false_code`.
    fn bool_number(&self, b: bool) -> Number {
        self.math
            .from_int(if b { TRUE_CODE } else { FALSE_CODE } as i32)
    }

    /// A fresh value holding the number `n`.
    fn value_of(&self, n: Number) -> crate::deps::Value {
        let mut v = self.new_value();
        v.data.n = n;
        v
    }

    /// `mp_print_op`.
    pub fn print_op(&mut self, c: u16) {
        if c <= NUMERIC_TYPE {
            self.print_type(c);
            return;
        }
        let s = match c {
            TRUE_CODE => "true",
            FALSE_CODE => "false",
            NULL_PICTURE_CODE => "nullpicture",
            NULL_PEN_CODE => "nullpen",
            READ_STRING_OP => "readstring",
            PEN_CIRCLE => "pencircle",
            NORMAL_DEVIATE => "normaldeviate",
            READ_FROM_OP => "readfrom",
            CLOSE_FROM_OP => "closefrom",
            ODD_OP => "odd",
            KNOWN_OP => "known",
            UNKNOWN_OP => "unknown",
            NOT_OP => "not",
            DECIMAL => "decimal",
            REVERSE => "reverse",
            MAKE_PATH_OP => "makepath",
            MAKE_PEN_OP => "makepen",
            OCT_OP => "oct",
            HEX_OP => "hex",
            ASCII_OP => "ASCII",
            CHAR_OP => "char",
            LENGTH_OP => "length",
            TURNING_OP => "turningnumber",
            X_PART => "xpart",
            Y_PART => "ypart",
            XX_PART => "xxpart",
            XY_PART => "xypart",
            YX_PART => "yxpart",
            YY_PART => "yypart",
            RED_PART => "redpart",
            GREEN_PART => "greenpart",
            BLUE_PART => "bluepart",
            CYAN_PART => "cyanpart",
            MAGENTA_PART => "magentapart",
            YELLOW_PART => "yellowpart",
            BLACK_PART => "blackpart",
            GREY_PART => "greypart",
            COLOR_MODEL_PART => "colormodel",
            FONT_PART => "fontpart",
            TEXT_PART => "textpart",
            PRESCRIPT_PART => "prescriptpart",
            POSTSCRIPT_PART => "postscriptpart",
            PATH_PART => "pathpart",
            PEN_PART => "penpart",
            DASH_PART => "dashpart",
            SQRT_OP => "sqrt",
            M_EXP_OP => "mexp",
            M_LOG_OP => "mlog",
            SIN_D_OP => "sind",
            COS_D_OP => "cosd",
            FLOOR_OP => "floor",
            UNIFORM_DEVIATE => "uniformdeviate",
            CHAR_EXISTS_OP => "charexists",
            FONT_SIZE => "fontsize",
            LL_CORNER_OP => "llcorner",
            LR_CORNER_OP => "lrcorner",
            UL_CORNER_OP => "ulcorner",
            UR_CORNER_OP => "urcorner",
            ARC_LENGTH => "arclength",
            ANGLE_OP => "angle",
            CYCLE_OP => "cycle",
            FILLED_OP => "filled",
            STROKED_OP => "stroked",
            TEXTUAL_OP => "textual",
            CLIPPED_OP => "clipped",
            BOUNDED_OP => "bounded",
            PLUS => "+",
            MINUS => "-",
            TIMES => "*",
            OVER => "/",
            PYTHAG_ADD => "++",
            PYTHAG_SUB => "+-+",
            OR_OP => "or",
            AND_OP => "and",
            LESS_THAN => "<",
            LESS_OR_EQUAL => "<=",
            GREATER_THAN => ">",
            GREATER_OR_EQUAL => ">=",
            EQUAL_TO => "=",
            UNEQUAL_TO => "<>",
            CONCATENATE => "&",
            ROTATED_BY => "rotated",
            SLANTED_BY => "slanted",
            SCALED_BY => "scaled",
            SHIFTED_BY => "shifted",
            TRANSFORMED_BY => "transformed",
            X_SCALED => "xscaled",
            Y_SCALED => "yscaled",
            Z_SCALED => "zscaled",
            IN_FONT => "infont",
            INTERSECT => "intersectiontimes",
            SUBSTRING_OF => "substring",
            SUBPATH_OF => "subpath",
            DIRECTION_TIME_OF => "directiontime",
            POINT_OF => "point",
            PRECONTROL_OF => "precontrol",
            POSTCONTROL_OF => "postcontrol",
            PEN_OFFSET_OF => "penoffset",
            ARC_TIME_OF => "arctime",
            VERSION => "mpversion",
            ENVELOPE_OF => "envelope",
            BOUNDINGPATH_OF => "boundingpath",
            GLYPH_INFONT => "glyph",
            M_GET_LEFT_ENDPOINT_OP => "interval_get_left_endpoint",
            M_GET_RIGHT_ENDPOINT_OP => "interval_get_right_endpoint",
            INTERVAL_SET_OP => "interval_set",
            _ => "..",
        };
        self.print(s);
    }

    // ------------------------------------------------------------------
    // Nullary operations.

    /// `mp_do_nullary`.
    pub fn do_nullary(&mut self, c: u16) {
        self.check_arith();
        if self
            .internal_value(TRACING_COMMANDS)
            .greater(self.math.c.two_t)
        {
            self.show_cmd_mod(NULLARY as i32, c as i32);
        }
        match c {
            TRUE_CODE | FALSE_CODE => {
                self.cur_exp.ty = BOOLEAN_TYPE;
                self.set_cur_exp_value_boolean(c as i32);
            }
            NULL_PICTURE_CODE => {
                self.cur_exp.ty = PICTURE_TYPE;
                let h = self.get_edge_header_node();
                self.set_cur_exp_node(h);
                self.init_edges(h);
            }
            NULL_PEN_CODE => {
                self.cur_exp.ty = PEN_TYPE;
                let z = self.math.zero();
                let k = self.get_pen_circle(z);
                self.set_cur_exp_knot(k);
            }
            NORMAL_DEVIATE => {
                let r = self.math.norm_rand();
                self.cur_exp.ty = KNOWN;
                self.set_cur_exp_value_number(r);
            }
            PEN_CIRCLE => {
                self.cur_exp.ty = PEN_TYPE;
                let u = self.math.c.unity_t;
                let k = self.get_pen_circle(u);
                self.set_cur_exp_knot(k);
            }
            VERSION => {
                self.cur_exp.ty = STRING_TYPE;
                self.set_cur_exp_str(METAPOST_VERSION.as_bytes().into());
            }
            READ_STRING_OP => {
                if self.noninteractive || self.interaction <= NONSTOP_MODE {
                    self.fatal_error("*** (cannot readstring in nonstop modes)");
                }
                self.begin_file_reading();
                self.cur_input.name = Name::Read;
                self.cur_input.limit = self.cur_input.start;
                self.prompt_input("");
                self.finish_read();
            }
            _ => {}
        }
        self.check_arith();
    }

    /// `mp_finish_read`: copies the buffer line to the current expression.
    fn finish_read(&mut self) {
        let s: Str = self.buffer[self.cur_input.start..self.last].into();
        self.end_file_reading();
        self.cur_exp.ty = STRING_TYPE;
        self.set_cur_exp_str(s);
    }

    // ------------------------------------------------------------------
    // Unary operations.

    /// `pict_color_type`: whether the first object of the current picture
    /// can be asked for color parts of model `a`.
    fn pict_color_type(&self, a: i32) -> bool {
        let item = self.link(self.edge_list(self.cur_exp_node()));
        if item.is_null() {
            return false;
        }
        if !has_color(self.ty(item)) {
            return true;
        }
        let m = self.gr(item).color_model;
        m == a
            || (m == UNINITIALIZED_MODEL
                && self.internal_value(DEFAULT_COLOR_MODEL).to_scaled()
                    / self.math.c.unity_t.to_scaled()
                    == a)
    }

    /// `type_range`.
    fn type_range(&mut self, a: u16, b: u16) {
        let t = self.cur_exp.ty;
        let v = self.value_of(self.bool_number(t >= a && t <= b));
        self.flush_cur_exp(v);
        self.cur_exp.ty = BOOLEAN_TYPE;
    }

    /// `type_test`.
    fn type_test(&mut self, a: u16) {
        let v = self.value_of(self.bool_number(self.cur_exp.ty == a));
        self.flush_cur_exp(v);
        self.cur_exp.ty = BOOLEAN_TYPE;
    }

    /// `mp_do_unary`.
    pub fn do_unary(&mut self, c: u16) {
        self.check_arith();
        if self
            .internal_value(TRACING_COMMANDS)
            .greater(self.math.c.two_t)
        {
            self.begin_diagnostic();
            self.print_nl("{");
            self.print_op(c);
            self.print_char(b'(');
            self.print_exp(NodeId::NULL, 0);
            self.print(")}");
            self.end_diagnostic(false);
        }
        let t = self.cur_exp.ty;
        match c {
            PLUS => {
                if t < COLOR_TYPE {
                    self.bad_unary(PLUS);
                }
            }
            MINUS => self.negate_cur_expr(),
            NOT_OP => {
                if t != BOOLEAN_TYPE {
                    self.bad_unary(NOT_OP);
                } else {
                    let bb = if self.cur_exp_value_boolean() == TRUE_CODE as i32 {
                        FALSE_CODE
                    } else {
                        TRUE_CODE
                    };
                    self.set_cur_exp_value_boolean(bb as i32);
                }
            }
            SQRT_OP
            | M_EXP_OP
            | M_LOG_OP
            | SIN_D_OP
            | COS_D_OP
            | FLOOR_OP
            | UNIFORM_DEVIATE
            | ODD_OP
            | CHAR_EXISTS_OP
            | M_GET_LEFT_ENDPOINT_OP
            | M_GET_RIGHT_ENDPOINT_OP => {
                if t != KNOWN {
                    self.bad_unary(c);
                } else {
                    self.do_known_unary(c);
                }
            }
            INTERVAL_SET_OP => {
                if self.nice_pair(self.cur_exp_node(), t) {
                    let p = self.value_node(self.cur_exp_node());
                    let a = self.value_number(self.part(p, 0));
                    let b = self.value_number(self.part(p, 1));
                    let x = (self.math.zero() + a + b).half();
                    let v = self.value_of(x);
                    self.flush_cur_exp(v);
                } else {
                    self.bad_unary(INTERVAL_SET_OP);
                }
            }
            ANGLE_OP => {
                if self.nice_pair(self.cur_exp_node(), t) {
                    let p = self.value_node(self.cur_exp_node());
                    let x = self.value_number(self.part(p, 0));
                    let y = self.value_number(self.part(p, 1));
                    let r = self.math.n_arg(x, y);
                    let narg = self.checked(r);
                    let v = self.value_of(narg.angle_to_scaled());
                    self.flush_cur_exp(v);
                } else {
                    self.bad_unary(ANGLE_OP);
                }
            }
            X_PART | Y_PART => {
                if t == PAIR_TYPE || t == TRANSFORM_TYPE {
                    self.take_part(c);
                } else if t == PICTURE_TYPE {
                    self.take_pict_part(c);
                } else {
                    self.bad_unary(c);
                }
            }
            XX_PART | XY_PART | YX_PART | YY_PART => {
                if t == TRANSFORM_TYPE {
                    self.take_part(c);
                } else if t == PICTURE_TYPE {
                    self.take_pict_part(c);
                } else {
                    self.bad_unary(c);
                }
            }
            RED_PART | GREEN_PART | BLUE_PART => {
                if t == COLOR_TYPE {
                    self.take_part(c);
                } else if t == PICTURE_TYPE {
                    if self.pict_color_type(RGB_MODEL) {
                        self.take_pict_part(c);
                    } else {
                        self.bad_color_part(c);
                    }
                } else {
                    self.bad_unary(c);
                }
            }
            CYAN_PART | MAGENTA_PART | YELLOW_PART | BLACK_PART => {
                if t == CMYKCOLOR_TYPE {
                    self.take_part(c);
                } else if t == PICTURE_TYPE {
                    if self.pict_color_type(CMYK_MODEL) {
                        self.take_pict_part(c);
                    } else {
                        self.bad_color_part(c);
                    }
                } else {
                    self.bad_unary(c);
                }
            }
            GREY_PART => {
                if t == KNOWN {
                } else if t == PICTURE_TYPE {
                    if self.pict_color_type(GREY_MODEL) {
                        self.take_pict_part(c);
                    } else {
                        self.bad_color_part(c);
                    }
                } else {
                    self.bad_unary(c);
                }
            }
            COLOR_MODEL_PART | FONT_PART | TEXT_PART | PATH_PART | PEN_PART | DASH_PART
            | PRESCRIPT_PART | POSTSCRIPT_PART => {
                if t == PICTURE_TYPE {
                    self.take_pict_part(c);
                } else {
                    self.bad_unary(c);
                }
            }
            CHAR_OP => {
                if t != KNOWN {
                    self.bad_unary(CHAR_OP);
                } else {
                    let vv = self.cur_exp_value_number().round_unscaled() % 256;
                    self.set_cur_exp_value_scaled(vv);
                    self.cur_exp.ty = STRING_TYPE;
                    if self.cur_exp_value_number().negative() {
                        let vv = self.cur_exp_value_number().to_scaled() + 256;
                        self.set_cur_exp_value_scaled(vv);
                    }
                    let ss = [self.cur_exp_value_number().to_scaled() as u8];
                    self.set_cur_exp_str((&ss[..]).into());
                }
            }
            DECIMAL => {
                if t != KNOWN {
                    self.bad_unary(DECIMAL);
                } else {
                    self.old_setting = self.selector;
                    self.selector = NEW_STRING;
                    let n = self.cur_exp_value_number();
                    self.print_number(n);
                    let s = self.make_string();
                    self.set_cur_exp_str(s);
                    self.selector = self.old_setting;
                    self.cur_exp.ty = STRING_TYPE;
                }
            }
            OCT_OP | HEX_OP | ASCII_OP => {
                if t != STRING_TYPE {
                    self.bad_unary(c);
                } else {
                    self.str_to_num(c);
                }
            }
            FONT_SIZE => {
                if t != STRING_TYPE {
                    self.bad_unary(FONT_SIZE);
                } else {
                    let s = self.cur_exp_str();
                    let f = self.find_font(&s);
                    let n = self.math.from_scaled((self.font_dsize(f) + 8) / 16);
                    let v = self.value_of(n);
                    self.flush_cur_exp(v);
                }
            }
            LENGTH_OP => match t {
                STRING_TYPE => {
                    let len = self.cur_exp_str().len() as i32;
                    let v = self.value_of(self.math.c.unity_t.multiply_int(len));
                    self.flush_cur_exp(v);
                }
                PATH_TYPE => {
                    let n = self.path_length();
                    let v = self.value_of(n);
                    self.flush_cur_exp(v);
                }
                KNOWN => {
                    let n = self.cur_exp_value_number().abs();
                    self.set_cur_exp_value_number(n);
                }
                PICTURE_TYPE => {
                    let n = self.pict_length();
                    let v = self.value_of(n);
                    self.flush_cur_exp(v);
                }
                _ => {
                    if self.nice_pair(self.cur_exp_node(), t) {
                        let q = self.value_node(self.cur_exp_node());
                        let x = self.value_number(self.part(q, 0));
                        let y = self.value_number(self.part(q, 1));
                        let n = self.math.pyth_add(x, y);
                        let v = self.value_of(n);
                        self.flush_cur_exp(v);
                    } else {
                        self.bad_unary(c);
                    }
                }
            },
            TURNING_OP => {
                if t == PAIR_TYPE {
                    let v = self.new_value();
                    self.flush_cur_exp(v);
                } else if t != PATH_TYPE {
                    self.bad_unary(TURNING_OP);
                } else if self.k(self.cur_exp_knot()).left_type == ENDPOINT {
                    let v = self.new_value();
                    self.flush_cur_exp(v);
                } else {
                    let k = self.cur_exp_knot();
                    let n = self.turn_cycles_wrapper(k);
                    let v = self.value_of(n);
                    self.flush_cur_exp(v);
                }
            }
            BOOLEAN_TYPE => self.type_range(BOOLEAN_TYPE, UNKNOWN_BOOLEAN),
            STRING_TYPE => self.type_range(STRING_TYPE, UNKNOWN_STRING),
            PEN_TYPE => self.type_range(PEN_TYPE, UNKNOWN_PEN),
            PATH_TYPE => self.type_range(PATH_TYPE, UNKNOWN_PATH),
            PICTURE_TYPE => self.type_range(PICTURE_TYPE, UNKNOWN_PICTURE),
            TRANSFORM_TYPE | COLOR_TYPE | CMYKCOLOR_TYPE | PAIR_TYPE => self.type_test(c),
            NUMERIC_TYPE => self.type_range(KNOWN, INDEPENDENT),
            KNOWN_OP | UNKNOWN_OP => self.test_known(c),
            CYCLE_OP => {
                let b = t == PATH_TYPE && self.k(self.cur_exp_knot()).left_type != ENDPOINT;
                let v = self.value_of(self.bool_number(b));
                self.flush_cur_exp(v);
                self.cur_exp.ty = BOOLEAN_TYPE;
            }
            ARC_LENGTH => {
                if self.cur_exp.ty == PAIR_TYPE {
                    self.pair_to_path();
                }
                if self.cur_exp.ty != PATH_TYPE {
                    self.bad_unary(ARC_LENGTH);
                } else {
                    let k = self.cur_exp_knot();
                    let n = self.get_arc_length(k);
                    let v = self.value_of(n);
                    self.flush_cur_exp(v);
                }
            }
            FILLED_OP | STROKED_OP | TEXTUAL_OP | CLIPPED_OP | BOUNDED_OP => {
                let b = if t != PICTURE_TYPE {
                    false
                } else {
                    let first = self.link(self.edge_list(self.cur_exp_node()));
                    !first.is_null() && self.ty(first) == c + FILL_NODE_TYPE - FILLED_OP
                };
                let v = self.value_of(self.bool_number(b));
                self.flush_cur_exp(v);
                self.cur_exp.ty = BOOLEAN_TYPE;
            }
            MAKE_PEN_OP => {
                if self.cur_exp.ty == PAIR_TYPE {
                    self.pair_to_path();
                }
                if self.cur_exp.ty != PATH_TYPE {
                    self.bad_unary(MAKE_PEN_OP);
                } else {
                    self.cur_exp.ty = PEN_TYPE;
                    let k = self.cur_exp_knot();
                    let h = self.make_pen(k, true);
                    self.set_cur_exp_knot(h);
                }
            }
            MAKE_PATH_OP => {
                if t != PEN_TYPE {
                    self.bad_unary(MAKE_PATH_OP);
                } else {
                    self.cur_exp.ty = PATH_TYPE;
                    let k = self.cur_exp_knot();
                    self.make_path(k);
                }
            }
            REVERSE => {
                if t == PATH_TYPE {
                    let k = self.cur_exp_knot();
                    let mut pk = self.htap_ypoc(k);
                    if self.k(pk).right_type == ENDPOINT {
                        pk = self.next_knot(pk);
                    }
                    self.toss_knot_list(k);
                    self.set_cur_exp_knot(pk);
                } else if t == PAIR_TYPE {
                    self.pair_to_path();
                } else {
                    self.bad_unary(REVERSE);
                }
            }
            LL_CORNER_OP | LR_CORNER_OP | UL_CORNER_OP | UR_CORNER_OP => {
                if !self.get_cur_bbox() {
                    self.bad_unary(c);
                } else {
                    let (x, y) = match c {
                        LL_CORNER_OP => (self.bbmin[X_CODE], self.bbmin[Y_CODE]),
                        LR_CORNER_OP => (self.bbmax[X_CODE], self.bbmin[Y_CODE]),
                        UL_CORNER_OP => (self.bbmin[X_CODE], self.bbmax[Y_CODE]),
                        _ => (self.bbmax[X_CODE], self.bbmax[Y_CODE]),
                    };
                    self.pair_value(x, y);
                }
            }
            READ_FROM_OP | CLOSE_FROM_OP => {
                if t != STRING_TYPE {
                    self.bad_unary(c);
                } else {
                    self.do_read_or_close(c);
                }
            }
            _ => {}
        }
        self.check_arith();
    }

    /// The unary operations on a known number.
    fn do_known_unary(&mut self, c: u16) {
        let x = self.cur_exp_value_number();
        match c {
            SQRT_OP => {
                let r = self.math.sqrt(x);
                let r1 = self.checked(r);
                self.set_cur_exp_value_number(r1);
            }
            M_EXP_OP => {
                let r1 = self.math.m_exp(x);
                self.set_cur_exp_value_number(r1);
            }
            M_LOG_OP => {
                let r = self.math.m_log(x);
                let r1 = self.checked(r);
                self.set_cur_exp_value_number(r1);
            }
            SIN_D_OP | COS_D_OP => {
                let arg2 = self.math.c.unity_t.multiply_int(360);
                let arg1 = x.modulo(arg2).scaled_to_angle();
                let (n_cos, n_sin) = self.math.sin_cos(arg1);
                if c == SIN_D_OP {
                    self.set_cur_exp_value_number(n_sin.fraction_to_round_scaled());
                } else {
                    self.set_cur_exp_value_number(n_cos.fraction_to_round_scaled());
                }
            }
            FLOOR_OP => self.set_cur_exp_value_number(x.floor()),
            UNIFORM_DEVIATE => {
                let vvx = self.math.unif_rand(x);
                self.set_cur_exp_value_number(vvx);
            }
            ODD_OP => {
                let vvx = crate::scaled::odd(x.round_unscaled() as i64);
                self.boolean_reset(vvx);
                self.cur_exp.ty = BOOLEAN_TYPE;
            }
            CHAR_EXISTS_OP => {
                self.set_cur_exp_value_scaled(x.round_unscaled() % 256);
                if self.cur_exp_value_number().negative() {
                    let vv = self.cur_exp_value_number().to_scaled();
                    self.set_cur_exp_value_scaled(vv + 256);
                }
                let b = self.char_exists(self.cur_exp_value_number().to_scaled());
                self.boolean_reset(b);
                self.cur_exp.ty = BOOLEAN_TYPE;
            }
            // The interval primitives of the scaled and double systems
            // (`mp_stub_m_get_left_endpoint` and `_right_`).
            _ => self.set_cur_exp_value_number(x),
        }
    }

    /// `mp_nice_pair`: whether `p` (of type `t`) is a known pair.
    pub fn nice_pair(&self, p: NodeId, t: u16) -> bool {
        if t == PAIR_TYPE {
            let p = self.value_node(p);
            if self.ty(self.part(p, 0)) == KNOWN && self.ty(self.part(p, 1)) == KNOWN {
                return true;
            }
        }
        false
    }

    /// `mp_nice_color_or_pair`: whether `p` (of type `t`) is a known pair,
    /// color or cmykcolor.
    pub fn nice_color_or_pair(&self, p: NodeId, t: u16) -> bool {
        let n = match t {
            PAIR_TYPE => 2,
            COLOR_TYPE => 3,
            CMYKCOLOR_TYPE => 4,
            _ => return false,
        };
        let q = self.value_node(p);
        (0..n).all(|i| self.ty(self.part(q, i)) == KNOWN)
    }

    /// `mp_print_known_or_unknown_type`.
    fn print_known_or_unknown_type(&mut self, t: u16, v: NodeId) {
        self.print_char(b'(');
        if t > KNOWN {
            self.print("unknown numeric");
        } else {
            if (t == PAIR_TYPE || t == COLOR_TYPE || t == CMYKCOLOR_TYPE)
                && !self.nice_color_or_pair(v, t)
            {
                self.print("unknown ");
            }
            self.print_type(t);
        }
        self.print_char(b')');
    }

    /// `mp_bad_unary`.
    fn bad_unary(&mut self, c: u16) {
        let old_setting = self.selector;
        self.selector = NEW_STRING;
        self.print_op(c);
        let (t, n) = (self.cur_exp.ty, self.cur_exp_node());
        self.print_known_or_unknown_type(t, n);
        let sname = self.make_string();
        self.selector = old_setting;
        let msg = format!("Not implemented: {}", String::from_utf8_lossy(&sname));
        self.disp_err(NodeId::NULL);
        self.back_error(
            &msg,
            &[
                "I'm afraid I don't know how to apply that operation to that",
                "particular type. Continue, and I'll simply return the",
                "argument (shown above) as the result of the operation.",
            ],
            true,
        );
        self.get_x_next();
    }

    /// `mp_negate_dep_list`.
    fn negate_dep_list(&mut self, mut p: NodeId) {
        loop {
            let v = -self.dep_value(p);
            self.nm(p).data.n = v;
            if self.dep_info(p).is_null() {
                return;
            }
            p = self.link(p);
        }
    }

    /// `negate_value`.
    fn negate_value(&mut self, r: NodeId) {
        if self.ty(r) == KNOWN {
            let v = -self.value_number(r);
            self.set_value_number(r, v);
        } else {
            let d = self.dep_list(r);
            self.negate_dep_list(d);
        }
    }

    /// `negate_cur_expr`.
    fn negate_cur_expr(&mut self) {
        match self.cur_exp.ty {
            COLOR_TYPE | CMYKCOLOR_TYPE | PAIR_TYPE | INDEPENDENT => {
                let q = self.cur_exp_node();
                self.make_exp_copy(q);
                if self.cur_exp.ty == DEPENDENT {
                    let d = self.dep_list(self.cur_exp_node());
                    self.negate_dep_list(d);
                } else if self.cur_exp.ty <= PAIR_TYPE {
                    let p = self.value_node(self.cur_exp_node());
                    let n = match self.cur_exp.ty {
                        PAIR_TYPE => 2,
                        COLOR_TYPE => 3,
                        CMYKCOLOR_TYPE => 4,
                        _ => 0,
                    };
                    for i in 0..n {
                        let r = self.part(p, i);
                        self.negate_value(r);
                    }
                }
                self.recycle_value(q);
                self.free_value_node(q);
            }
            DEPENDENT | PROTO_DEPENDENT => {
                let d = self.dep_list(self.cur_exp_node());
                self.negate_dep_list(d);
            }
            KNOWN => {
                self.cur_exp.data.n = -self.cur_exp.data.n;
            }
            _ => self.bad_unary(MINUS),
        }
    }

    /// `mp_pair_to_path`.
    pub fn pair_to_path(&mut self) {
        let k = self.pair_to_knot();
        self.set_cur_exp_knot(k);
        self.cur_exp.ty = PATH_TYPE;
    }

    /// `mp_bad_color_part`.
    fn bad_color_part(&mut self, c: u16) {
        let p = self.link(self.edge_list(self.cur_exp_node()));
        self.disp_err(NodeId::NULL);
        let old_setting = self.selector;
        self.selector = NEW_STRING;
        self.print_op(c);
        let sname = self.make_string();
        self.selector = old_setting;
        let sname = String::from_utf8_lossy(&sname);
        let what = match self.gr(p).color_model {
            GREY_MODEL => "grey",
            CMYK_MODEL => "cmyk",
            RGB_MODEL => "rgb",
            NO_MODEL => "marking",
            _ => "defaulted",
        };
        let msg = format!("Wrong picture color model: {sname} of {what} object");
        self.error(
            &msg,
            &[
                "You can only ask for the redpart, greenpart, bluepart of a rgb object,",
                "the cyanpart, magentapart, yellowpart or blackpart of a cmyk object, ",
                "or the greypart of a grey object. No mixing and matching, please.",
            ],
            true,
        );
        let n = if c == BLACK_PART {
            self.math.c.unity_t
        } else {
            self.math.zero()
        };
        let v = self.value_of(n);
        self.flush_cur_exp(v);
    }

    /// `mp_take_part`: replaces the current big node by its part `c`.
    fn take_part(&mut self, c: u16) {
        let p = self.value_node(self.cur_exp_node());
        let tv = self.temp_val;
        self.set_value_node(tv, p);
        self.set_ty(tv, self.cur_exp.ty);
        self.set_link(p, tv);
        self.free_value_node(self.cur_exp_node());
        // x_part and tx_part, y_part and ty_part are the same parts.
        let i = match c {
            X_PART => 0,
            Y_PART => 1,
            XX_PART => 2,
            XY_PART => 4,
            YX_PART => 3,
            YY_PART => 5,
            RED_PART | CYAN_PART => 0,
            GREEN_PART | MAGENTA_PART => 1,
            BLUE_PART | YELLOW_PART => 2,
            BLACK_PART => 3,
            _ => usize::MAX,
        };
        if i != usize::MAX {
            let r = self.part(p, i);
            self.make_exp_copy(r);
        }
        self.recycle_value(tv);
    }

    /// `mp_take_pict_part`.
    fn take_pict_part(&mut self, c: u16) {
        let p = self.link(self.edge_list(self.cur_exp_node()));
        if !p.is_null() && self.take_pict_part_found(p, c) {
            return;
        }
        // Convert the current expression to a null value appropriate for c.
        let mut v = self.new_value();
        match c {
            TEXT_PART | FONT_PART | PRESCRIPT_PART | POSTSCRIPT_PART => {
                v.data.str = Some((&b""[..]).into());
                self.flush_cur_exp(v);
                self.cur_exp.ty = STRING_TYPE;
            }
            PATH_PART => {
                v.data.p = self.new_knot();
                self.flush_cur_exp(v);
                let k = self.cur_exp_knot();
                let z = self.math.zero();
                let kk = self.km(k);
                kk.left_type = ENDPOINT;
                kk.right_type = ENDPOINT;
                kk.next = k;
                kk.x_coord = z;
                kk.y_coord = z;
                kk.originator = METAPOST_USER;
                self.cur_exp.ty = PATH_TYPE;
            }
            PEN_PART => {
                let z = self.math.zero();
                v.data.p = self.get_pen_circle(z);
                self.flush_cur_exp(v);
                self.cur_exp.ty = PEN_TYPE;
            }
            DASH_PART => {
                v.data.node = self.get_edge_header_node();
                self.flush_cur_exp(v);
                let h = self.cur_exp_node();
                self.init_edges(h);
                self.cur_exp.ty = PICTURE_TYPE;
            }
            _ => self.flush_cur_exp(v),
        }
    }

    /// The cases of `mp_take_pict_part` where the first object `p` has the
    /// part `c`; `false` for `NOT_FOUND`.
    fn take_pict_part_found(&mut self, p: NodeId, c: u16) -> bool {
        let mut v = self.new_value();
        let ty = self.ty(p);
        match c {
            X_PART | Y_PART | XX_PART | XY_PART | YX_PART | YY_PART => {
                if ty != TEXT_NODE_TYPE {
                    return false;
                }
                let g = self.gr(p);
                v.data.n = match c {
                    X_PART => g.tx,
                    Y_PART => g.ty,
                    XX_PART => g.txx,
                    XY_PART => g.txy,
                    YX_PART => g.tyx,
                    _ => g.tyy,
                };
                self.flush_cur_exp(v);
            }
            RED_PART | GREEN_PART | BLUE_PART => {
                if !has_color(ty) {
                    return false;
                }
                v.data.n = color_field(self.gr(p), c);
                self.flush_cur_exp(v);
            }
            CYAN_PART | MAGENTA_PART | YELLOW_PART | BLACK_PART => {
                if !has_color(ty) {
                    return false;
                }
                v.data.n = if self.gr(p).color_model == UNINITIALIZED_MODEL && c == BLACK_PART {
                    self.math.c.unity_t
                } else {
                    color_field(self.gr(p), c)
                };
                self.flush_cur_exp(v);
            }
            GREY_PART => {
                if !has_color(ty) {
                    return false;
                }
                v.data.n = color_field(self.gr(p), c);
                self.flush_cur_exp(v);
            }
            COLOR_MODEL_PART => {
                if !has_color(ty) {
                    return false;
                }
                let m = self.gr(p).color_model;
                v.data.n = if m == UNINITIALIZED_MODEL {
                    self.internal_value(DEFAULT_COLOR_MODEL)
                } else {
                    self.math.c.unity_t.multiply_int(m)
                };
                self.flush_cur_exp(v);
            }
            TEXT_PART => {
                if ty != TEXT_NODE_TYPE {
                    return false;
                }
                v.data.str = Some(
                    self.gr(p)
                        .text_p
                        .clone()
                        .unwrap_or_else(|| (&b""[..]).into()),
                );
                self.flush_cur_exp(v);
                self.cur_exp.ty = STRING_TYPE;
            }
            PRESCRIPT_PART | POSTSCRIPT_PART => {
                if !has_color(ty) {
                    return false;
                }
                let g = self.gr(p);
                let s = if c == PRESCRIPT_PART {
                    g.pre_script.clone()
                } else {
                    g.post_script.clone()
                };
                v.data.str = Some(s.unwrap_or_else(|| (&b""[..]).into()));
                self.flush_cur_exp(v);
                self.cur_exp.ty = STRING_TYPE;
            }
            FONT_PART => {
                if ty != TEXT_NODE_TYPE {
                    return false;
                }
                let f = self.gr(p).font_n;
                v.data.str = Some(self.font_name(f).into());
                self.flush_cur_exp(v);
                self.cur_exp.ty = STRING_TYPE;
            }
            PATH_PART => {
                if ty == TEXT_NODE_TYPE {
                    return false;
                }
                if is_stop(ty) {
                    self.confusion("pict");
                }
                let k = self.path_p(p);
                v.data.p = self.copy_path(k);
                self.flush_cur_exp(v);
                self.cur_exp.ty = PATH_TYPE;
            }
            PEN_PART => {
                if !has_pen(ty) {
                    return false;
                }
                let pen = self.gr(p).pen_p;
                if pen.is_null() {
                    return false;
                }
                v.data.p = self.copy_pen(pen);
                self.flush_cur_exp(v);
                self.cur_exp.ty = PEN_TYPE;
            }
            DASH_PART => {
                if ty != STROKED_NODE_TYPE {
                    return false;
                }
                let d = self.gr(p).dash_p;
                if d.is_null() {
                    return false;
                }
                self.add_edge_ref(d);
                let sf = self.gr(p).dash_scale;
                v.data.node = self.scale_edges(sf, d);
                self.flush_cur_exp(v);
                self.cur_exp.ty = PICTURE_TYPE;
            }
            _ => {}
        }
        true
    }

    /// `mp_str_to_num`: `oct`, `hex` and `ASCII`.
    fn str_to_num(&mut self, c: u16) {
        let s = self.cur_exp_str();
        let n: i32;
        if c == ASCII_OP {
            n = if s.is_empty() { -1 } else { s[0] as i32 };
        } else {
            let b = if c == OCT_OP { 8 } else { 16 };
            let mut nn = 0;
            let mut bad_char = false;
            for &ch in s.iter() {
                let mut m = match ch {
                    b'0'..=b'9' => (ch - b'0') as i32,
                    b'A'..=b'F' => (ch - b'A' + 10) as i32,
                    b'a'..=b'f' => (ch - b'a' + 10) as i32,
                    _ => {
                        bad_char = true;
                        0
                    }
                };
                if m >= b {
                    bad_char = true;
                    m = 0;
                }
                if nn < 32768 / b {
                    nn = nn * b + m;
                } else {
                    nn = 32767;
                }
            }
            n = nn;
            if bad_char {
                let hlp: &[&str] = if c == OCT_OP {
                    &["I zeroed out characters that weren't in the range 0..7."]
                } else {
                    &["I zeroed out characters that weren't hex digits."]
                };
                self.disp_err(NodeId::NULL);
                self.back_error("String contains illegal digits", hlp, true);
                self.get_x_next();
            }
            if n > 4095 && self.internal_value(WARNING_CHECK).positive() {
                let msg = format!("Number too large ({n})");
                self.back_error(
                    &msg,
                    &[
                        "I have trouble with numbers greater than 4095; watch out.",
                        "(Set warningcheck:=0 to suppress this message.)",
                    ],
                    true,
                );
                self.get_x_next();
            }
        }
        let v = self.value_of(self.math.c.unity_t.multiply_int(n));
        self.flush_cur_exp(v);
    }

    /// `mp_path_length`: the length of the current path.
    fn path_length(&mut self) -> Number {
        let unity = self.math.c.unity_t;
        let mut n = self.math.zero();
        let start = self.cur_exp_knot();
        let mut p = start;
        if self.k(p).left_type == ENDPOINT {
            n = n - unity;
        }
        loop {
            p = self.next_knot(p);
            n = n + unity;
            if p == start {
                break;
            }
        }
        n
    }

    /// `mp_pict_length`: the number of components of the current picture.
    fn pict_length(&mut self) -> Number {
        let unity = self.math.c.unity_t;
        let mut n = self.math.zero();
        let mut p = self.link(self.edge_list(self.cur_exp_node()));
        if !p.is_null() {
            if is_start_or_stop(self.ty(p)) && self.skip_1component(p).is_null() {
                p = self.link(p);
            }
            while !p.is_null() {
                let t = self.ty(p);
                if !is_start_or_stop(t) {
                    p = self.link(p);
                } else if !is_stop(t) {
                    p = self.skip_1component(p);
                } else {
                    return n;
                }
                n = n + unity;
            }
        }
        n
    }

    /// `mp_an_angle`: the angle of `(xpar,ypar)`, or zero for the origin.
    fn an_angle(&mut self, xpar: Number, ypar: Number) -> Number {
        if !(xpar.is_zero() && ypar.is_zero()) {
            let r = self.math.n_arg(xpar, ypar);
            self.checked(r)
        } else {
            self.math.zero()
        }
    }

    /// `mp_bezier_slope`: the turning of the cubic `a,b,c,d`.
    #[allow(clippy::too_many_arguments)]
    fn bezier_slope(
        &mut self,
        ax_n: Number,
        ay_n: Number,
        bx_n: Number,
        by_n: Number,
        cx_n: Number,
        cy_n: Number,
        dx_n: Number,
        dy_n: Number,
    ) -> Number {
        let ax = ax_n.to_double();
        let ay = ay_n.to_double();
        let bx = bx_n.to_double();
        let by = by_n.to_double();
        let cx = cx_n.to_double();
        let cy = cy_n.to_double();
        let dx = dx_n.to_double();
        let dy = dy_n.to_double();
        let mut deltax = bx_n - ax_n;
        let mut deltay = by_n - ay_n;
        if deltax.is_zero() && deltay.is_zero() {
            deltax = cx_n - ax_n;
            deltay = cy_n - ay_n;
        }
        if deltax.is_zero() && deltay.is_zero() {
            deltax = dx_n - ax_n;
            deltay = dy_n - ay_n;
        }
        let xi = self.an_angle(deltax, deltay);
        deltax = cx_n - bx_n;
        deltay = cy_n - by_n;
        let _xm = self.an_angle(deltax, deltay);
        deltax = dx_n - cx_n;
        deltay = dy_n - cy_n;
        if deltax.is_zero() && deltay.is_zero() {
            deltax = dx_n - bx_n;
            deltay = dy_n - by_n;
        }
        if deltax.is_zero() && deltay.is_zero() {
            deltax = dx_n - ax_n;
            deltay = dy_n - ay_n;
        }
        let xo = self.an_angle(deltax, deltay);
        let a = (bx - ax) * (cy - by) - (cx - bx) * (by - ay);
        let b = (bx - ax) * (dy - cy) - (by - ay) * (dx - cx);
        let c = (cx - bx) * (dy - cy) - (dx - cx) * (cy - by);
        let out = |v: Number| v.to_double() / 16.0;
        let sign = |v: f64| {
            if v > 0.0 {
                1
            } else if v < 0.0 {
                -1
            } else {
                0
            }
        };
        let wrap = |mut res: f64| {
            if res < -180.0 {
                res += 360.0;
            } else if res > 180.0 {
                res -= 360.0;
            }
            res
        };
        let res;
        if a == 0.0 && c == 0.0 {
            res = if b == 0.0 { 0.0 } else { out(xo) - out(xi) };
        } else if a == 0.0 || c == 0.0 {
            if sign(b) == sign(a) || sign(b) == sign(c) {
                res = wrap(out(xo) - out(xi));
            } else {
                res = out(xo) - out(xi);
            }
        } else if sign(a) * sign(c) < 0 || sign(a) == sign(b) {
            res = wrap(out(xo) - out(xi));
        } else if b * b == 4.0 * a * c {
            res = BEZIER_ERROR;
        } else if b * b < 4.0 * a * c {
            let mut r = out(xo) - out(xi);
            if r <= 0.0 && r > -180.0 {
                r += 360.0;
            } else if (0.0..180.0).contains(&r) {
                r -= 360.0;
            }
            res = r;
        } else {
            res = wrap(out(xo) - out(xi));
        }
        self.math.from_double(res).scaled_to_angle()
    }

    /// `mp_turn_cycles`: the turning number of cycle `c`.
    fn turn_cycles(&mut self, c: KnotId) -> Number {
        let unity = self.math.c.unity_t;
        let three_sixty = self.math.c.three_sixty_deg_t;
        let one_eighty = self.math.c.one_eighty_deg_t;
        let seven_twenty = three_sixty.double();
        let neg_one_eighty = -one_eighty;
        let mut turns = self.math.zero();
        let mut res = self.math.zero();
        let mut p = c;
        let old_setting = self.selector;
        self.selector = TERM_ONLY;
        if self.internal_value(TRACING_COMMANDS).greater(unity) {
            self.begin_diagnostic();
            self.print_nl("");
            self.end_diagnostic(false);
        }
        loop {
            let pk = self.k(p).clone();
            let pn = self.k(pk.next).clone();
            let pnn = self.k(pn.next).clone();
            let (xp, yp) = (pn.x_coord, pn.y_coord);
            let mut ang = self.bezier_slope(
                pk.x_coord, pk.y_coord, pk.right_x, pk.right_y, pn.left_x, pn.left_y, xp, yp,
            );
            if ang.greater(seven_twenty) {
                self.error("Strange path", &[], true);
                self.selector = old_setting;
                return self.math.zero();
            }
            res = res + ang;
            if res.greater(one_eighty) {
                res = res - three_sixty;
                turns = turns + unity;
            }
            if res.lessequal(neg_one_eighty) {
                res = res + three_sixty;
                turns = turns - unity;
            }
            // The incoming angle at the next point.
            let (mut x, mut y) = (pn.left_x, pn.left_y);
            if xp.equal(x) && yp.equal(y) {
                x = pk.right_x;
                y = pk.right_y;
            }
            if xp.equal(x) && yp.equal(y) {
                x = pk.x_coord;
                y = pk.y_coord;
            }
            let in_angle = self.an_angle(xp - x, yp - y);
            // The outgoing angle at the next point.
            x = pn.right_x;
            y = pn.right_y;
            if xp.equal(x) && yp.equal(y) {
                x = pnn.left_x;
                y = pnn.left_y;
            }
            if xp.equal(x) && yp.equal(y) {
                x = pnn.x_coord;
                y = pnn.y_coord;
            }
            let out_angle = self.an_angle(x - xp, y - yp);
            ang = out_angle - in_angle;
            self.reduce_angle(&mut ang);
            if ang.nonzero() {
                res = res + ang;
                if res.greaterequal(one_eighty) {
                    res = res - three_sixty;
                    turns = turns + unity;
                }
                if res.lessequal(neg_one_eighty) {
                    res = res + three_sixty;
                    turns = turns - unity;
                }
            }
            p = pk.next;
            if p == c {
                break;
            }
        }
        self.selector = old_setting;
        turns
    }

    /// `mp_turn_cycles_wrapper`.
    fn turn_cycles_wrapper(&mut self, c: KnotId) -> Number {
        if self.next_knot(c) == c {
            self.math.c.unity_t
        } else {
            self.turn_cycles(c)
        }
    }

    /// `mp_test_known`: `known` and `unknown`.
    fn test_known(&mut self, c: u16) {
        let mut b = false;
        let n = match self.cur_exp.ty {
            VACUOUS | BOOLEAN_TYPE | STRING_TYPE | PEN_TYPE | PATH_TYPE | PICTURE_TYPE | KNOWN => {
                b = true;
                0
            }
            TRANSFORM_TYPE => 6,
            COLOR_TYPE => 3,
            CMYKCOLOR_TYPE => 4,
            PAIR_TYPE => 2,
            _ => 0,
        };
        if n > 0 {
            let p = self.value_node(self.cur_exp_node());
            b = (0..n).all(|i| self.ty(self.part(p, i)) == KNOWN);
        }
        let v = if c == KNOWN_OP { b } else { !b };
        let v = self.value_of(self.bool_number(v));
        self.flush_cur_exp(v);
        self.cur_exp.data.node = NodeId::NULL;
        self.cur_exp.ty = BOOLEAN_TYPE;
    }

    /// `mp_pair_value`: the known pair `(x,y)` as the current expression.
    pub fn pair_value(&mut self, x: Number, y: Number) {
        let p = self.get_value_node();
        let mut v = self.new_value();
        v.ty = self.ty(p);
        v.data.node = p;
        self.flush_cur_exp(v);
        self.cur_exp.ty = PAIR_TYPE;
        self.set_name_type(p, CAPSULE);
        self.init_pair_node(p);
        let q = self.value_node(p);
        let (xp, yp) = (self.part(q, 0), self.part(q, 1));
        self.set_ty(xp, KNOWN);
        self.set_value_number(xp, x);
        self.set_ty(yp, KNOWN);
        self.set_value_number(yp, y);
    }

    /// `mp_get_cur_bbox`: the bounding box of the current expression in
    /// `bbmin` and `bbmax`; `false` if it has the wrong type.
    fn get_cur_bbox(&mut self) -> bool {
        match self.cur_exp.ty {
            PICTURE_TYPE => {
                let h = self.cur_exp_node();
                self.set_bbox(h, true);
                let e = self.eh(h).clone();
                if e.minx.greater(e.maxx) {
                    let z = self.math.zero();
                    self.bbmin = [z; 2];
                    self.bbmax = [z; 2];
                } else {
                    self.bbmin = [e.minx, e.miny];
                    self.bbmax = [e.maxx, e.maxy];
                }
            }
            PATH_TYPE => {
                let k = self.cur_exp_knot();
                self.path_bbox(k);
            }
            PEN_TYPE => {
                let k = self.cur_exp_knot();
                self.pen_bbox(k);
            }
            _ => return false,
        }
        true
    }

    /// `mp_start_read_input`: starts reading file `s` as `readfrom` file
    /// `n`, without setting `loc`, `limit` or `name`; `false` if it is
    /// empty or can't be opened.
    fn start_read_input(&mut self, s: &[u8], n: usize) -> bool {
        self.str_scan_file(s);
        let (nm, a, e) = (
            self.cur_name.clone(),
            self.cur_area.clone(),
            self.cur_ext.clone(),
        );
        self.pack_file_name(&nm, &a, &e);
        self.begin_file_reading();
        // `mp_open_in`.
        let name = self.name_of_file.clone();
        let data = self
            .host
            .find_file(&name, "r", crate::files::FILETYPE_TEXT + n as i32)
            .and_then(|path| self.host.read_file(&path));
        if let Some(data) = data {
            let mut f = InFile { data, pos: 0 };
            if self.input_ln(&mut f) {
                self.ops.rd_file[n] = Some(f);
                self.ops.rd_fname[n] = Some(s.to_vec());
                return true;
            }
        }
        self.end_file_reading();
        false
    }

    /// `mp_do_read_or_close`: `readfrom` and `closefrom` the file named by
    /// the current expression.
    fn do_read_or_close(&mut self, c: u16) {
        enum Outcome {
            Found,
            NotFound,
            CloseFile,
        }
        let v = self.new_value();
        let fname = self.cur_exp_str().to_vec();
        let mut n = self.ops.read_files;
        let mut n0 = self.ops.read_files;
        let mut outcome = None;
        while self.ops.rd_fname[n].as_deref() != Some(&fname[..]) {
            if n > 0 {
                n -= 1;
            } else if c == CLOSE_FROM_OP {
                outcome = Some(Outcome::CloseFile);
                break;
            } else {
                if n0 == self.ops.read_files {
                    if self.ops.read_files < self.ops.max_read_files {
                        self.ops.read_files += 1;
                    } else {
                        let l = self.ops.max_read_files + self.ops.max_read_files / 4;
                        self.ops.rd_file.resize(l + 1, None);
                        self.ops.rd_fname.resize(l + 1, None);
                        self.ops.max_read_files = l;
                    }
                }
                n = n0;
                outcome = Some(if self.start_read_input(&fname, n) {
                    Outcome::Found
                } else {
                    Outcome::NotFound
                });
                break;
            }
            if self.ops.rd_fname[n].is_none() {
                n0 = n;
            }
        }
        let outcome = match outcome {
            Some(o) => o,
            None => {
                if c == CLOSE_FROM_OP {
                    self.ops.rd_file[n] = None;
                    Outcome::NotFound
                } else {
                    self.begin_file_reading();
                    self.cur_input.name = Name::Read;
                    let mut f = self.ops.rd_file[n].take().unwrap_or_default();
                    let ok = self.input_ln(&mut f);
                    self.ops.rd_file[n] = Some(f);
                    if ok {
                        Outcome::Found
                    } else {
                        self.end_file_reading();
                        Outcome::NotFound
                    }
                }
            }
        };
        let outcome = match outcome {
            Outcome::NotFound => {
                // Record the end of file and set cur_exp to a dummy value.
                self.ops.rd_fname[n] = None;
                self.ops.rd_file[n] = None;
                if n + 1 == self.ops.read_files {
                    self.ops.read_files = n;
                }
                if c == CLOSE_FROM_OP {
                    Outcome::CloseFile
                } else {
                    let mut v = v;
                    v.data.str = Some(self.ops.eof_line.clone());
                    self.flush_cur_exp(v);
                    self.cur_exp.ty = STRING_TYPE;
                    return;
                }
            }
            o => o,
        };
        match outcome {
            Outcome::CloseFile => {
                self.flush_cur_exp(v);
                self.cur_exp.ty = VACUOUS;
            }
            _ => {
                self.flush_cur_exp(v);
                self.finish_read();
            }
        }
    }

    // ------------------------------------------------------------------
    // Binary operations.

    /// `mp_finish_binary`: recycles the sidestepped independent capsules.
    fn finish_binary(&mut self, old_p: NodeId, old_exp: NodeId) {
        self.check_arith();
        if !old_p.is_null() {
            self.recycle_value(old_p);
            self.free_value_node(old_p);
        }
        if !old_exp.is_null() {
            self.recycle_value(old_exp);
            self.free_value_node(old_exp);
        }
    }

    /// `mp_do_binary`: combines capsule `p` with the current expression by
    /// operation `c`.
    pub fn do_binary(&mut self, p: NodeId, c: u16) {
        let mut p = p;
        self.check_arith();
        if self
            .internal_value(TRACING_COMMANDS)
            .greater(self.math.c.two_t)
        {
            self.begin_diagnostic();
            self.print_nl("{(");
            self.print_exp(p, 0);
            self.print_char(b')');
            self.print_op(c);
            self.print_char(b'(');
            self.print_exp(NodeId::NULL, 0);
            self.print(")}");
            self.end_diagnostic(false);
        }
        // Sidestep independent cases in capsule p.
        let mut old_p = match self.ty(p) {
            TRANSFORM_TYPE | COLOR_TYPE | CMYKCOLOR_TYPE | PAIR_TYPE => self.tarnished(p),
            INDEPENDENT => NodeId::VOID,
            _ => NodeId::NULL,
        };
        if !old_p.is_null() {
            let q = self.stash_cur_exp();
            old_p = p;
            self.make_exp_copy(old_p);
            p = self.stash_cur_exp();
            self.unstash_cur_exp(q);
        }
        // Sidestep independent cases in the current expression.
        let mut old_exp = match self.cur_exp.ty {
            TRANSFORM_TYPE | COLOR_TYPE | CMYKCOLOR_TYPE | PAIR_TYPE => {
                self.tarnished(self.cur_exp_node())
            }
            INDEPENDENT => NodeId::VOID,
            _ => NodeId::NULL,
        };
        if !old_exp.is_null() {
            old_exp = self.cur_exp_node();
            self.make_exp_copy(old_exp);
        }
        if let Some(p) = self.binary_op(p, c) {
            self.recycle_value(p);
            self.free_value_node(p);
        }
        self.finish_binary(old_p, old_exp);
    }

    /// The `switch` of `mp_do_binary`: `Some(p)` if capsule `p` is still
    /// to be recycled, `None` for `binary_return`.
    fn binary_op(&mut self, mut p: NodeId, c: u16) -> Option<NodeId> {
        match c {
            PLUS | MINUS => {
                let (ct, pt) = (self.cur_exp.ty, self.ty(p));
                if ct < COLOR_TYPE || pt < COLOR_TYPE {
                    self.bad_binary(p, c);
                } else if ct > PAIR_TYPE && pt > PAIR_TYPE {
                    self.add_or_subtract(p, NodeId::NULL, c);
                } else if ct != pt {
                    self.bad_binary(p, c);
                } else {
                    let q = self.value_node(p);
                    let r = self.value_node(self.cur_exp_node());
                    let parts: &[usize] = match ct {
                        PAIR_TYPE => &[0, 1],
                        COLOR_TYPE => &[0, 1, 2],
                        CMYKCOLOR_TYPE => &[0, 1, 2, 3],
                        TRANSFORM_TYPE => &[0, 1, 2, 4, 3, 5],
                        _ => &[],
                    };
                    for &i in parts {
                        let (qi, ri) = (self.part(q, i), self.part(r, i));
                        self.add_or_subtract(qi, ri, c);
                    }
                }
            }
            LESS_THAN | LESS_OR_EQUAL | GREATER_THAN | GREATER_OR_EQUAL | EQUAL_TO | UNEQUAL_TO => {
                self.compare(p, c);
                self.math.arith_error = false; // ignore overflow in comparisons
            }
            AND_OP | OR_OP => {
                if self.ty(p) != BOOLEAN_TYPE || self.cur_exp.ty != BOOLEAN_TYPE {
                    self.bad_binary(p, c);
                } else {
                    let b = self.value_number(p).to_boolean();
                    if b == (c + FALSE_CODE - AND_OP) as i32 {
                        self.set_cur_exp_value_boolean(b);
                    }
                }
            }
            TIMES => {
                let (ct, pt) = (self.cur_exp.ty, self.ty(p));
                if ct < COLOR_TYPE || pt < COLOR_TYPE {
                    self.bad_binary(p, TIMES);
                } else if ct == KNOWN || pt == KNOWN {
                    // Multiply when at least one operand is known.
                    let vv;
                    if pt == KNOWN {
                        vv = self.value_number(p);
                        self.free_value_node(p);
                    } else {
                        vv = self.cur_exp_value_number();
                        self.unstash_cur_exp(p);
                    }
                    if self.cur_exp.ty == KNOWN {
                        let r = self.math.take_scaled(self.cur_exp_value_number(), vv);
                        self.set_cur_exp_value_number(r);
                    } else {
                        self.dep_mult_parts(vv, true);
                    }
                    return None;
                } else if (self.nice_color_or_pair(p, pt) && ct > PAIR_TYPE)
                    || (self.nice_color_or_pair(self.cur_exp_node(), ct) && pt > PAIR_TYPE)
                {
                    self.hard_times(p);
                    return None;
                } else {
                    self.bad_binary(p, TIMES);
                }
            }
            OVER => {
                if self.cur_exp.ty != KNOWN || self.ty(p) < COLOR_TYPE {
                    self.bad_binary(p, OVER);
                } else {
                    let v_n = self.cur_exp_value_number();
                    self.unstash_cur_exp(p);
                    if v_n.is_zero() {
                        // Squeal about division by zero.
                        self.disp_err(NodeId::NULL);
                        self.back_error(
                            "Division by zero",
                            &[
                                "You're trying to divide the quantity shown above the error",
                                "message by zero. I'm going to divide it by one instead.",
                            ],
                            true,
                        );
                        self.get_x_next();
                    } else if self.cur_exp.ty == KNOWN {
                        let r = self.math.make_scaled(self.cur_exp_value_number(), v_n);
                        self.set_cur_exp_value_number(r);
                    } else {
                        let n = match self.cur_exp.ty {
                            PAIR_TYPE => 2,
                            COLOR_TYPE => 3,
                            CMYKCOLOR_TYPE => 4,
                            _ => 0,
                        };
                        if n == 0 {
                            self.dep_div(NodeId::NULL, v_n);
                        } else {
                            for i in 0..n {
                                let r = self.part(self.value_node(self.cur_exp_node()), i);
                                self.dep_div(r, v_n);
                            }
                        }
                    }
                    return None;
                }
            }
            PYTHAG_ADD | PYTHAG_SUB => {
                if self.cur_exp.ty == KNOWN && self.ty(p) == KNOWN {
                    let (a, b) = (self.value_number(p), self.cur_exp_value_number());
                    let r = if c == PYTHAG_ADD {
                        self.math.pyth_add(a, b)
                    } else {
                        let r = self.math.pyth_sub(a, b);
                        self.checked(r)
                    };
                    self.set_cur_exp_value_number(r);
                } else {
                    self.bad_binary(p, c);
                }
            }
            ROTATED_BY | SLANTED_BY | SCALED_BY | SHIFTED_BY | TRANSFORMED_BY | X_SCALED
            | Y_SCALED | Z_SCALED => match self.ty(p) {
                PATH_TYPE => {
                    self.set_up_known_trans(c);
                    self.unstash_cur_exp(p);
                    let k = self.cur_exp_knot();
                    self.do_path_trans(k);
                    return None;
                }
                PEN_TYPE => {
                    self.set_up_known_trans(c);
                    self.unstash_cur_exp(p);
                    let k = self.cur_exp_knot();
                    self.do_pen_trans(k);
                    // Rounding errors could destroy convexity.
                    let k = self.cur_exp_knot();
                    let h = self.convex_hull(k);
                    self.set_cur_exp_knot(h);
                    return None;
                }
                PAIR_TYPE | TRANSFORM_TYPE => self.big_trans(p, c),
                PICTURE_TYPE => {
                    self.do_edges_trans(p, c);
                    return None;
                }
                _ => self.bad_binary(p, c),
            },
            CONCATENATE => {
                if self.cur_exp.ty == STRING_TYPE && self.ty(p) == STRING_TYPE {
                    let a = self.value_str(p).unwrap_or_else(|| (&b""[..]).into());
                    let s = cat(&a, &self.cur_exp_str());
                    self.set_cur_exp_str(s);
                } else {
                    self.bad_binary(p, CONCATENATE);
                }
            }
            SUBSTRING_OF => {
                if self.nice_pair(p, self.ty(p)) && self.cur_exp.ty == STRING_TYPE {
                    let q = self.value_node(p);
                    let a = self.value_number(self.part(q, 0)).round_unscaled();
                    let b = self.value_number(self.part(q, 1)).round_unscaled();
                    let s = chop_string(&self.cur_exp_str(), a, b);
                    self.set_cur_exp_str(s);
                } else {
                    self.bad_binary(p, SUBSTRING_OF);
                }
            }
            SUBPATH_OF => {
                if self.cur_exp.ty == PAIR_TYPE {
                    self.pair_to_path();
                }
                if self.nice_pair(p, self.ty(p)) && self.cur_exp.ty == PATH_TYPE {
                    let q = self.value_node(p);
                    self.chop_path(q);
                } else {
                    self.bad_binary(p, SUBPATH_OF);
                }
            }
            POINT_OF | PRECONTROL_OF | POSTCONTROL_OF => {
                if self.cur_exp.ty == PAIR_TYPE {
                    self.pair_to_path();
                }
                if self.cur_exp.ty == PATH_TYPE && self.ty(p) == KNOWN {
                    let v = self.value_number(p);
                    self.find_point(v, c);
                } else {
                    self.bad_binary(p, c);
                }
            }
            PEN_OFFSET_OF => {
                if self.cur_exp.ty == PEN_TYPE && self.nice_pair(p, self.ty(p)) {
                    let q = self.value_node(p);
                    self.set_up_offset(q);
                } else {
                    self.bad_binary(p, PEN_OFFSET_OF);
                }
            }
            DIRECTION_TIME_OF => {
                if self.cur_exp.ty == PAIR_TYPE {
                    self.pair_to_path();
                }
                if self.cur_exp.ty == PATH_TYPE && self.nice_pair(p, self.ty(p)) {
                    let q = self.value_node(p);
                    self.set_up_direction_time(q);
                } else {
                    self.bad_binary(p, DIRECTION_TIME_OF);
                }
            }
            ENVELOPE_OF => {
                if self.ty(p) != PEN_TYPE || self.cur_exp.ty != PATH_TYPE {
                    self.bad_binary(p, ENVELOPE_OF);
                } else {
                    self.set_up_envelope(p);
                }
            }
            BOUNDINGPATH_OF => {
                if self.ty(p) != PEN_TYPE || self.cur_exp.ty != PATH_TYPE {
                    self.bad_binary(p, BOUNDINGPATH_OF);
                } else {
                    self.set_up_boundingpath(p);
                }
            }
            GLYPH_INFONT => {
                if (self.ty(p) != STRING_TYPE && self.ty(p) != KNOWN)
                    || self.cur_exp.ty != STRING_TYPE
                {
                    self.bad_binary(p, GLYPH_INFONT);
                } else {
                    self.set_up_glyph_infont(p);
                }
            }
            ARC_TIME_OF => {
                if self.cur_exp.ty == PAIR_TYPE {
                    self.pair_to_path();
                }
                if self.cur_exp.ty == PATH_TYPE && self.ty(p) == KNOWN {
                    let (k, a) = (self.cur_exp_knot(), self.value_number(p));
                    let n = self.get_arc_time(k, a);
                    let v = self.value_of(n);
                    self.flush_cur_exp(v);
                } else {
                    self.bad_binary(p, c);
                }
            }
            INTERSECT => {
                if self.ty(p) == PAIR_TYPE {
                    let q = self.stash_cur_exp();
                    self.unstash_cur_exp(p);
                    self.pair_to_path();
                    p = self.stash_cur_exp();
                    self.unstash_cur_exp(q);
                }
                if self.cur_exp.ty == PAIR_TYPE {
                    self.pair_to_path();
                }
                if self.cur_exp.ty == PATH_TYPE && self.ty(p) == PATH_TYPE {
                    let (h, hh) = (self.value_knot(p), self.cur_exp_knot());
                    self.path_intersection(h, hh);
                    let (a, b) = (self.isect.cur_t, self.isect.cur_tt);
                    self.pair_value(a, b);
                } else {
                    self.bad_binary(p, INTERSECT);
                }
            }
            IN_FONT => {
                if self.cur_exp.ty != STRING_TYPE || self.ty(p) != STRING_TYPE {
                    self.bad_binary(p, IN_FONT);
                } else {
                    self.do_infont(p);
                    return None;
                }
            }
            _ => {}
        }
        Some(p)
    }

    /// `dep_mult` of each part of the current expression (or of the
    /// current expression itself, if it is not a big node) by `v`.
    fn dep_mult_parts(&mut self, v: Number, v_is_scaled: bool) {
        let n = match self.cur_exp.ty {
            PAIR_TYPE => 2,
            COLOR_TYPE => 3,
            CMYKCOLOR_TYPE => 4,
            _ => 0,
        };
        if n == 0 {
            self.dep_mult(NodeId::NULL, v, v_is_scaled);
        } else {
            for i in 0..n {
                let r = self.part(self.value_node(self.cur_exp_node()), i);
                self.dep_mult(r, v, v_is_scaled);
            }
        }
    }

    /// The comparisons of `mp_do_binary`, up to `DONE`.
    fn compare(&mut self, p: NodeId, c: u16) {
        self.check_arith();
        let (ct, pt) = (self.cur_exp.ty, self.ty(p));
        if ct > PAIR_TYPE && pt > PAIR_TYPE {
            self.add_or_subtract(p, NodeId::NULL, MINUS);
        } else if ct != pt {
            self.bad_binary(p, c);
            return;
        } else if ct == STRING_TYPE {
            let a = self.value_str(p).unwrap_or_else(|| (&b""[..]).into());
            let r = str_vs_str(&a, &self.cur_exp_str());
            let v = self.value_of(self.math.from_scaled(r));
            self.flush_cur_exp(v);
        } else if ct == UNKNOWN_STRING || ct == UNKNOWN_BOOLEAN {
            // Check if unknowns have been equated.
            let mut q = self.value_node(self.cur_exp_node());
            while q != self.cur_exp_node() && q != p {
                q = self.value_node(q);
            }
            if q == p {
                let v = self.new_value();
                self.set_cur_exp_node(NodeId::NULL);
                self.flush_cur_exp(v);
            }
        } else if (TRANSFORM_TYPE..=PAIR_TYPE).contains(&ct) {
            // Reduce comparison of big nodes to comparison of scalars.
            let q = self.value_node(p);
            let r = self.value_node(self.cur_exp_node());
            let parts: &[(usize, u16)] = match ct {
                PAIR_TYPE => &[(0, X_PART), (1, Y_PART)],
                COLOR_TYPE => &[(0, RED_PART), (1, GREEN_PART), (2, BLUE_PART)],
                CMYKCOLOR_TYPE => &[
                    (0, CYAN_PART),
                    (1, MAGENTA_PART),
                    (2, YELLOW_PART),
                    (3, BLACK_PART),
                ],
                _ => &[
                    (0, X_PART),
                    (1, Y_PART),
                    (2, XX_PART),
                    (4, XY_PART),
                    (3, YX_PART),
                    (5, YY_PART),
                ],
            };
            let mut part_type = 0;
            for &(i, pt) in parts {
                let rr = self.part(r, i);
                part_type = pt;
                let qi = self.part(q, i);
                self.add_or_subtract(qi, rr, MINUS);
                if self.ty(rr) != KNOWN || !self.value_number(rr).is_zero() {
                    break;
                }
            }
            self.take_part(part_type);
        } else if ct == BOOLEAN_TYPE {
            let d = self.cur_exp_value_number().to_scaled() - self.value_number(p).to_scaled();
            let v = self.value_of(self.math.from_int(d));
            self.flush_cur_exp(v);
        } else {
            self.bad_binary(p, c);
            return;
        }
        // Compare the current expression with zero.
        if self.cur_exp.ty != KNOWN {
            let mut hlp: &[&str] = &[
                "Oh dear. I can't decide if the expression above is positive,",
                "negative, or zero. So this comparison test won't be `true'.",
            ];
            if self.cur_exp.ty < KNOWN {
                self.disp_err(p);
                hlp = &["The quantities shown above have not been equated."];
            }
            self.disp_err(NodeId::NULL);
            let v = self.value_of(self.bool_number(false));
            self.back_error("Unknown relation will be considered false", hlp, true);
            self.get_x_next();
            self.flush_cur_exp(v);
        } else {
            let n = self.cur_exp_value_number();
            let b = match c {
                LESS_THAN => n.negative(),
                LESS_OR_EQUAL => n.nonpositive(),
                GREATER_THAN => n.positive(),
                GREATER_OR_EQUAL => n.nonnegative(),
                EQUAL_TO => n.is_zero(),
                _ => n.nonzero(),
            };
            self.boolean_reset(b);
        }
        self.cur_exp.ty = BOOLEAN_TYPE;
    }

    /// `mp_bad_binary`.
    fn bad_binary(&mut self, p: NodeId, c: u16) {
        let old_setting = self.selector;
        self.selector = NEW_STRING;
        if c >= MIN_OF {
            self.print_op(c);
        }
        self.print_known_or_unknown_type(self.ty(p), p);
        if c >= MIN_OF {
            self.print("of");
        } else {
            self.print_op(c);
        }
        let (t, n) = (self.cur_exp.ty, self.cur_exp_node());
        self.print_known_or_unknown_type(t, n);
        let sname = self.make_string();
        self.selector = old_setting;
        let msg = format!("Not implemented: {}", String::from_utf8_lossy(&sname));
        self.disp_err(p);
        self.disp_err(NodeId::NULL);
        self.back_error(
            &msg,
            &[
                "I'm afraid I don't know how to apply that operation to that",
                "combination of types. Continue, and I'll return the second",
                "argument (see above) as the result of the operation.",
            ],
            true,
        );
        self.get_x_next();
    }

    /// `mp_bad_envelope_pen`.
    fn bad_envelope_pen(&mut self) {
        self.disp_err(NodeId::NULL);
        self.disp_err(NodeId::NULL);
        self.back_error(
            "Not implemented: envelope(elliptical pen)of(path)",
            &[
                "I'm afraid I don't know how to apply that operation to that",
                "combination of types. Continue, and I'll return the second",
                "argument (see above) as the result of the operation.",
            ],
            true,
        );
        self.get_x_next();
    }

    /// `mp_tarnished`: `MP_VOID` if big node value `p` has an independent
    /// part, else `NULL`.
    fn tarnished(&self, p: NodeId) -> NodeId {
        let q = self.value_node(p);
        let parts: &[usize] = match self.ty(p) {
            PAIR_TYPE => &[0, 1],
            COLOR_TYPE => &[0, 1, 2],
            CMYKCOLOR_TYPE => &[0, 1, 2, 3],
            TRANSFORM_TYPE => &[0, 1, 2, 4, 3, 5],
            _ => &[],
        };
        for &i in parts {
            if self.ty(self.part(q, i)) == INDEPENDENT {
                return NodeId::VOID;
            }
        }
        NodeId::NULL
    }

    /// `mp_add_or_subtract`: replaces `q` (`NULL`: the current expression)
    /// by `p+q` or `p-q`.
    fn add_or_subtract(&mut self, p: NodeId, q: NodeId, c: u16) {
        let mut v = NodeId::NULL;
        let mut vv = self.math.zero();
        let mut t;
        if q.is_null() {
            t = self.cur_exp.ty;
            if t < DEPENDENT {
                vv = self.cur_exp_value_number();
            } else {
                v = self.dep_list(self.cur_exp_node());
            }
        } else {
            t = self.ty(q);
            if t < DEPENDENT {
                vv = self.value_number(q);
            } else {
                v = self.dep_list(q);
            }
        }
        if t == KNOWN {
            let mut qq = q;
            if c == MINUS {
                vv = -vv;
            }
            if self.ty(p) == KNOWN {
                vv = self.math.slow_add(vv, self.value_number(p));
                if q.is_null() {
                    self.set_cur_exp_value_number(vv);
                } else {
                    self.set_value_number(q, vv);
                }
                return;
            }
            // Add a known value to the constant term of dep_list(p).
            let mut r = self.dep_list(p);
            while !self.dep_info(r).is_null() {
                r = self.link(r);
            }
            vv = self.math.slow_add(vv, self.dep_value(r));
            self.set_dep_value(r, vv);
            if qq.is_null() {
                qq = self.get_dep_node();
                self.set_cur_exp_node(qq);
                self.cur_exp.ty = self.ty(p);
                self.set_name_type(qq, CAPSULE);
            }
            let d = self.dep_list(p);
            self.set_dep_list(qq, d);
            self.set_ty(qq, self.ty(p));
            let pd = self.prev_dep(p);
            self.set_prev_dep(qq, pd);
            self.set_link(pd, qq);
            self.set_ty(p, KNOWN); // keeps the recycler from collecting non-garbage
        } else {
            if c == MINUS {
                self.negate_dep_list(v);
            }
            if self.ty(p) == KNOWN {
                // Add the known value(p) to the constant term of v.
                while !self.dep_info(v).is_null() {
                    v = self.link(v);
                }
                vv = self.math.slow_add(self.value_number(p), self.dep_value(v));
                self.set_dep_value(v, vv);
            } else {
                let s = self.ty(p);
                let r = self.dep_list(p);
                'done: {
                    if t == DEPENDENT {
                        if s == DEPENDENT {
                            let ret1 = self.max_coef(r) + self.max_coef(v);
                            if ret1.less(self.math.c.coef_bound_k) {
                                v = self.p_plus_q(v, r, DEPENDENT);
                                break 'done;
                            }
                        }
                        t = PROTO_DEPENDENT;
                        let u = self.math.c.unity_t;
                        v = self.p_over_v(v, u, DEPENDENT, PROTO_DEPENDENT);
                    }
                    if s == PROTO_DEPENDENT {
                        v = self.p_plus_q(v, r, PROTO_DEPENDENT);
                    } else {
                        let u = self.math.c.unity_t;
                        v = self.p_plus_fq(v, u, r, PROTO_DEPENDENT, DEPENDENT);
                    }
                }
                // Output the answer, v (which might have become known).
                if !q.is_null() {
                    self.dep_finish(v, q, t);
                } else {
                    self.cur_exp.ty = t;
                    self.dep_finish(v, NodeId::NULL, t);
                }
            }
        }
    }

    /// `mp_dep_finish`: puts dependency list `v` of type `t` into `q`
    /// (`NULL`: the current expression).
    fn dep_finish(&mut self, v: NodeId, q: NodeId, t: u16) {
        let p = if q.is_null() { self.cur_exp_node() } else { q };
        self.set_dep_list(p, v);
        self.set_ty(p, t);
        if self.dep_info(v).is_null() {
            let vv = self.value_number(v);
            if q.is_null() {
                let nv = self.value_of(vv);
                self.flush_cur_exp(nv);
            } else {
                self.recycle_value(p);
                self.set_ty(q, KNOWN);
                self.set_value_number(q, vv);
            }
        } else if q.is_null() {
            self.cur_exp.ty = t;
        }
        if self.deps.fix_needed {
            self.fix_dependencies();
        }
    }

    /// `mp_dep_mult`: multiplies `p` (`NULL`: the current expression) by
    /// `v`, a scaled number or a fraction.
    fn dep_mult(&mut self, p: NodeId, v: Number, v_is_scaled: bool) {
        let mut q;
        if p.is_null() {
            q = self.cur_exp_node();
        } else if self.ty(p) != KNOWN {
            q = p;
        } else {
            let arg1 = self.dep_value(p);
            let r1 = if v_is_scaled {
                self.math.take_scaled(arg1, v)
            } else {
                self.math.take_fraction(arg1, v)
            };
            self.set_dep_value(p, r1);
            return;
        }
        let mut t = self.ty(q);
        q = self.dep_list(q);
        let s = t;
        if t == DEPENDENT && v_is_scaled {
            let arg1 = self.max_coef(q);
            let arg2 = v.abs();
            let r = self.math.ab_vs_cd(
                arg1,
                arg2,
                self.math.c.coef_bound_minus_1,
                self.math.c.unity_t,
            );
            if r.nonnegative() {
                t = PROTO_DEPENDENT;
            }
        }
        q = self.p_times_v(q, v, s, t, v_is_scaled);
        self.dep_finish(q, p, t);
    }

    /// `mp_frac_mult`: multiplies the current expression by `n/d`.
    pub fn frac_mult(&mut self, n: Number, d: Number) {
        if self
            .internal_value(TRACING_COMMANDS)
            .greater(self.math.c.two_t)
        {
            self.begin_diagnostic();
            self.print_nl("{(");
            self.print_number(n);
            self.print_char(b'/');
            self.print_number(d);
            self.print(")*(");
            self.print_exp(NodeId::NULL, 0);
            self.print(")}");
            self.end_diagnostic(false);
        }
        let mut old_exp = match self.cur_exp.ty {
            TRANSFORM_TYPE | COLOR_TYPE | CMYKCOLOR_TYPE | PAIR_TYPE => {
                self.tarnished(self.cur_exp_node())
            }
            INDEPENDENT => NodeId::VOID,
            _ => NodeId::NULL,
        };
        if !old_exp.is_null() {
            old_exp = self.cur_exp_node();
            self.make_exp_copy(old_exp);
        }
        let v = self.math.make_fraction(n, d);
        if self.cur_exp.ty == KNOWN {
            let arg1 = self.cur_exp_value_number();
            let r1 = self.math.take_fraction(arg1, v);
            self.set_cur_exp_value_number(r1);
        } else {
            self.dep_mult_parts(v, false);
        }
        if !old_exp.is_null() {
            self.recycle_value(old_exp);
            self.free_value_node(old_exp);
        }
    }

    /// `mp_hard_times`: multiplies a nice color or pair by a dependency
    /// list.
    fn hard_times(&mut self, p: NodeId) {
        let mut p = p;
        if self.ty(p) <= PAIR_TYPE {
            let q = self.stash_cur_exp();
            self.unstash_cur_exp(p);
            p = q;
        }
        let pp = p;
        // mp.w does cyan, yellow, magenta, black.
        let parts: &[usize] = match self.cur_exp.ty {
            PAIR_TYPE => &[0, 1],
            COLOR_TYPE => &[0, 1, 2],
            CMYKCOLOR_TYPE => &[0, 2, 1, 3],
            _ => &[],
        };
        for &i in parts {
            let r = self.part(self.value_node(self.cur_exp_node()), i);
            let v = self.value_number(r);
            let d = self.dep_list(pp);
            let c = self.copy_dep_list(d);
            let t = self.ty(pp);
            self.new_dep(r, t, c);
            self.dep_mult(r, v, true);
        }
    }

    /// `mp_dep_div`: divides `p` (`NULL`: the current expression) by `v`.
    fn dep_div(&mut self, p: NodeId, v: Number) {
        let mut q;
        if p.is_null() {
            q = self.cur_exp_node();
        } else if self.ty(p) != KNOWN {
            q = p;
        } else {
            let r = self.math.make_scaled(self.value_number(p), v);
            self.set_value_number(p, r);
            return;
        }
        let mut t = self.ty(q);
        q = self.dep_list(q);
        let s = t;
        if t == DEPENDENT {
            let arg1 = self.max_coef(q);
            let arg2 = v.abs();
            let r = self.math.ab_vs_cd(
                arg1,
                self.math.c.unity_t,
                self.math.c.coef_bound_minus_1,
                arg2,
            );
            if r.nonnegative() {
                t = PROTO_DEPENDENT;
            }
        }
        q = self.p_over_v(q, v, s, t);
        self.dep_finish(q, p, t);
    }

    /// `mp_set_up_trans`: makes the current expression the transform of
    /// operation `c` and its argument; if that is entirely known, moves it
    /// to `txx`...`ty` and makes the current expression zero.
    fn set_up_trans(&mut self, c: u16) {
        if c != TRANSFORMED_BY || self.cur_exp.ty != TRANSFORM_TYPE {
            // Put the current transform into cur_exp.
            let p = self.stash_cur_exp();
            let t = self.id_transform();
            self.set_cur_exp_node(t);
            self.cur_exp.ty = TRANSFORM_TYPE;
            let q = self.value_node(self.cur_exp_node());
            let pt = self.ty(p);
            let done = match c {
                ROTATED_BY if pt == KNOWN => {
                    // Install sines and cosines.
                    let arg2 = self.math.c.unity_t.multiply_int(360);
                    let arg1 = self.value_number(p).modulo(arg2).scaled_to_angle();
                    let (n_cos, n_sin) = self.math.sin_cos(arg1);
                    let n_sin = n_sin.fraction_to_round_scaled();
                    let n_cos = n_cos.fraction_to_round_scaled();
                    let (xx, yx, xy, yy) = (
                        self.part(q, 2),
                        self.part(q, 3),
                        self.part(q, 4),
                        self.part(q, 5),
                    );
                    self.set_value_number(xx, n_cos);
                    self.set_value_number(yx, n_sin);
                    let v = -self.value_number(yx);
                    self.set_value_number(xy, v);
                    let v = self.value_number(xx);
                    self.set_value_number(yy, v);
                    true
                }
                SLANTED_BY if pt > PAIR_TYPE => {
                    self.install(self.part(q, 4), p);
                    true
                }
                SCALED_BY if pt > PAIR_TYPE => {
                    self.install(self.part(q, 2), p);
                    self.install(self.part(q, 5), p);
                    true
                }
                SHIFTED_BY if pt == PAIR_TYPE => {
                    let r = self.value_node(p);
                    self.install(self.part(q, 0), self.part(r, 0));
                    self.install(self.part(q, 1), self.part(r, 1));
                    true
                }
                X_SCALED if pt > PAIR_TYPE => {
                    self.install(self.part(q, 2), p);
                    true
                }
                Y_SCALED if pt > PAIR_TYPE => {
                    self.install(self.part(q, 5), p);
                    true
                }
                Z_SCALED if pt == PAIR_TYPE => {
                    // Install a complex multiplier.
                    let r = self.value_node(p);
                    let (rx, ry) = (self.part(r, 0), self.part(r, 1));
                    self.install(self.part(q, 2), rx);
                    self.install(self.part(q, 5), rx);
                    self.install(self.part(q, 3), ry);
                    if self.ty(ry) == KNOWN {
                        let v = -self.value_number(ry);
                        self.set_value_number(ry, v);
                    } else {
                        let d = self.dep_list(ry);
                        self.negate_dep_list(d);
                    }
                    self.install(self.part(q, 4), ry);
                    true
                }
                _ => false,
            };
            if !done {
                self.disp_err(p);
                self.back_error("Improper transformation argument", BAD_TRANS_HELP, true);
                self.get_x_next();
            }
            self.recycle_value(p);
            self.free_value_node(p);
        }
        // If the current transform is entirely known, stash it in global
        // variables; otherwise return.
        let q = self.value_node(self.cur_exp_node());
        for i in [0, 1, 2, 4, 3, 5] {
            if self.ty(self.part(q, i)) != KNOWN {
                return;
            }
        }
        let val = |mp: &Mp, i| mp.value_number(mp.part(q, i));
        self.ops.txx = val(self, 2);
        self.ops.txy = val(self, 4);
        self.ops.tyx = val(self, 3);
        self.ops.tyy = val(self, 5);
        self.ops.tx = val(self, 0);
        self.ops.ty = val(self, 1);
        let v = self.new_value();
        self.flush_cur_exp(v);
    }

    /// `mp_set_up_known_trans`: `set_up_trans`, insisting on a known
    /// transform.
    fn set_up_known_trans(&mut self, c: u16) {
        self.set_up_trans(c);
        if self.cur_exp.ty != KNOWN {
            let v = self.new_value();
            self.disp_err(NodeId::NULL);
            self.back_error(
                "Transform components aren't all known",
                &[
                    "I'm unable to apply a partially specified transformation",
                    "except to a fully known pair or transform.",
                    "Proceed, and I'll omit the transformation.",
                ],
                true,
            );
            self.get_x_next();
            self.flush_cur_exp(v);
            let (z, u) = (self.math.zero(), self.math.c.unity_t);
            self.ops.txx = u;
            self.ops.txy = z;
            self.ops.tyx = z;
            self.ops.tyy = u;
            self.ops.tx = z;
            self.ops.ty = z;
        }
    }

    /// `mp_number_trans`: the transform of the point `(p,q)`.
    fn number_trans(&mut self, p: Number, q: Number) -> (Number, Number) {
        let o = &self.ops;
        let (txx, txy, tyx, tyy, tx, ty) = (o.txx, o.txy, o.tyx, o.tyy, o.tx, o.ty);
        let m = &mut self.math;
        let r1 = m.take_scaled(p, txx);
        let r2 = m.take_scaled(q, txy);
        let v = (r1 + r2) + tx;
        let r1 = m.take_scaled(p, tyx);
        let r2 = m.take_scaled(q, tyy);
        let q = (r1 + r2) + ty;
        (v, q)
    }

    /// `mp_do_path_trans`: transforms the coordinates of path `p`.
    fn do_path_trans(&mut self, p: KnotId) {
        let mut q = p;
        loop {
            let k = self.k(q).clone();
            if k.left_type != ENDPOINT {
                let (x, y) = self.number_trans(k.left_x, k.left_y);
                let kk = self.km(q);
                kk.left_x = x;
                kk.left_y = y;
            }
            let (x, y) = self.number_trans(k.x_coord, k.y_coord);
            let kk = self.km(q);
            kk.x_coord = x;
            kk.y_coord = y;
            if k.right_type != ENDPOINT {
                let (x, y) = self.number_trans(k.right_x, k.right_y);
                let kk = self.km(q);
                kk.right_x = x;
                kk.right_y = y;
            }
            q = k.next;
            if q == p {
                break;
            }
        }
    }

    /// `mp_do_pen_trans`: transforms the coordinates of pen `p`.
    fn do_pen_trans(&mut self, p: KnotId) {
        if self.pen_is_elliptical(p) {
            let k = self.k(p).clone();
            let (lx, ly) = self.number_trans(k.left_x, k.left_y);
            let (rx, ry) = self.number_trans(k.right_x, k.right_y);
            let kk = self.km(p);
            kk.left_x = lx;
            kk.left_y = ly;
            kk.right_x = rx;
            kk.right_y = ry;
        }
        let mut q = p;
        loop {
            let k = self.k(q).clone();
            let (x, y) = self.number_trans(k.x_coord, k.y_coord);
            let kk = self.km(q);
            kk.x_coord = x;
            kk.y_coord = y;
            q = k.next;
            if q == p {
                break;
            }
        }
    }

    /// `mp_edges_trans`: transforms picture `h` (made private first).
    fn edges_trans(&mut self, h: NodeId) -> NodeId {
        let h = self.private_edges(h);
        let o = self.ops.clone();
        let sqdet = self.sqrt_det(o.txx, o.txy, o.tyx, o.tyy);
        let sgndet = self.math.ab_vs_cd(o.txx, o.tyy, o.txy, o.tyx);
        if self.dash_list(h) != self.null_dash {
            // Try to transform the dash list of h.
            if o.txy.nonzero() || o.tyx.nonzero() || o.ty.nonzero() || o.txx.nonequalabs(o.tyy) {
                self.flush_dash_list(h);
            } else {
                if o.txx.negative() {
                    // Reverse the dash list of h.
                    let mut r = self.dash_list(h);
                    let nd = self.null_dash;
                    self.set_dash_list(h, nd);
                    while r != self.null_dash {
                        let s = r;
                        r = self.link(r);
                        let (a, b) = (self.start_x(s), self.stop_x(s));
                        self.set_start_x(s, b);
                        self.set_stop_x(s, a);
                        let d = self.dash_list(h);
                        self.set_link(s, d);
                        self.set_dash_list(h, s);
                    }
                }
                // Scale the dash list by txx and shift it by tx.
                let mut r = self.dash_list(h);
                while r != self.null_dash {
                    let a = self.math.take_scaled(self.start_x(r), o.txx);
                    self.set_start_x(r, a + o.tx);
                    let a = self.math.take_scaled(self.stop_x(r), o.txx);
                    self.set_stop_x(r, a + o.tx);
                    r = self.link(r);
                }
                let abs_tyy = o.tyy.abs();
                let ret = self.math.take_scaled(self.dash_y(h), abs_tyy);
                self.set_dash_y(h, ret);
            }
        }
        // Make the bounding box of h unknown if it can't be updated
        // properly without scanning the whole structure.
        'done1: {
            if o.txx.is_zero() && o.tyy.is_zero() {
                let e = self.ehm(h);
                std::mem::swap(&mut e.minx, &mut e.miny);
                std::mem::swap(&mut e.maxx, &mut e.maxy);
            } else if o.txy.nonzero() || o.tyx.nonzero() {
                self.init_bbox(h);
                break 'done1;
            }
            if self.eh(h).minx.lessequal(self.eh(h).maxx) {
                // Scale the bounding box by txx+txy and tyx+tyy; then shift
                // by (tx,ty).
                let e = self.eh(h).clone();
                let m = &mut self.math;
                let tot = o.txx + o.txy;
                let minx = m.take_scaled(e.minx, tot) + o.tx;
                let maxx = m.take_scaled(e.maxx, tot) + o.tx;
                let tot = o.tyx + o.tyy;
                let miny = m.take_scaled(e.miny, tot) + o.ty;
                let maxy = m.take_scaled(e.maxy, tot) + o.ty;
                let e = self.ehm(h);
                e.minx = minx;
                e.maxx = maxx;
                e.miny = miny;
                e.maxy = maxy;
                if (o.txx + o.txy).negative() {
                    std::mem::swap(&mut e.minx, &mut e.maxx);
                }
                if (o.tyx + o.tyy).negative() {
                    std::mem::swap(&mut e.miny, &mut e.maxy);
                }
            }
        }
        let mut q = self.link(self.edge_list(h));
        while !q.is_null() {
            // Transform graphical object q.
            match self.ty(q) {
                FILL_NODE_TYPE | STROKED_NODE_TYPE => {
                    let k = self.path_p(q);
                    self.do_path_trans(k);
                    self.transform_pen_of(q, sqdet, sgndet);
                }
                START_CLIP_NODE_TYPE | START_BOUNDS_NODE_TYPE => {
                    let k = self.path_p(q);
                    self.do_path_trans(k);
                }
                TEXT_NODE_TYPE => {
                    // Transform the compact transformation.
                    let g = self.gr(q).clone();
                    let (tx, ty) = self.number_trans(g.tx, g.ty);
                    let (sx, sy) = (self.ops.tx, self.ops.ty);
                    self.ops.tx = self.math.zero();
                    self.ops.ty = self.math.zero();
                    let (txx, tyx) = self.number_trans(g.txx, g.tyx);
                    let (txy, tyy) = self.number_trans(g.txy, g.tyy);
                    self.ops.tx = sx;
                    self.ops.ty = sy;
                    let g = self.grm(q);
                    g.tx = tx;
                    g.ty = ty;
                    g.txx = txx;
                    g.tyx = tyx;
                    g.txy = txy;
                    g.tyy = tyy;
                }
                _ => {}
            }
            q = self.link(q);
        }
        h
    }

    /// `@<Transform |mp_pen_p(qq)|, making sure polygonal pens stay
    /// counter-clockwise@>`.
    fn transform_pen_of(&mut self, q: NodeId, sqdet: Number, sgndet: Number) {
        let pen = self.gr(q).pen_p;
        if pen.is_null() {
            return;
        }
        let (sx, sy) = (self.ops.tx, self.ops.ty);
        self.ops.tx = self.math.zero();
        self.ops.ty = self.math.zero();
        self.do_pen_trans(pen);
        if sqdet.nonzero() && self.ty(q) == STROKED_NODE_TYPE && !self.gr(q).dash_p.is_null() {
            let ret = self.math.take_scaled(self.gr(q).dash_scale, sqdet);
            self.grm(q).dash_scale = ret;
        }
        if !self.pen_is_elliptical(pen) && sgndet.negative() {
            // This unreverses the pen (the old one is not freed, as in
            // mp.w).
            let c = self.copy_path(pen);
            let h = self.make_pen(c, true);
            self.grm(q).pen_p = h;
        }
        self.ops.tx = sx;
        self.ops.ty = sy;
    }

    /// `mp_do_edges_trans`.
    fn do_edges_trans(&mut self, p: NodeId, c: u16) {
        self.set_up_known_trans(c);
        let h = self.value_node(p);
        let h = self.edges_trans(h);
        self.set_value_node(p, h);
        self.unstash_cur_exp(p);
    }

    /// `mp_scale_edges`: picture `se_pic` scaled by `se_sf`.
    pub fn scale_edges(&mut self, se_sf: Number, se_pic: NodeId) -> NodeId {
        let z = self.math.zero();
        self.ops.txx = se_sf;
        self.ops.tyy = se_sf;
        self.ops.txy = z;
        self.ops.tyx = z;
        self.ops.tx = z;
        self.ops.ty = z;
        self.edges_trans(se_pic)
    }

    /// `mp_big_trans`: transforms the pair or transform capsule `p`.
    fn big_trans(&mut self, p: NodeId, c: u16) {
        let q = self.value_node(p);
        let parts: &[usize] = if self.ty(q) == PAIR_NODE_TYPE {
            &[0, 1]
        } else {
            &[0, 1, 2, 4, 3, 5]
        };
        if parts.iter().any(|&i| self.ty(self.part(q, i)) != KNOWN) {
            // Transform an unknown big node and return.
            self.set_up_known_trans(c);
            self.make_exp_copy(p);
            let r = self.value_node(self.cur_exp_node());
            let o = self.ops.clone();
            let z = self.math.zero();
            let pr = |mp: &Mp, i| mp.part(r, i);
            let pq = |mp: &Mp, i| mp.part(q, i);
            if self.cur_exp.ty == TRANSFORM_TYPE {
                self.bilin1(pr(self, 5), o.tyy, pq(self, 4), o.tyx, z);
                self.bilin1(pr(self, 3), o.tyy, pq(self, 2), o.tyx, z);
                self.bilin1(pr(self, 4), o.txx, pq(self, 5), o.txy, z);
                self.bilin1(pr(self, 2), o.txx, pq(self, 3), o.txy, z);
            }
            self.bilin1(pr(self, 1), o.tyy, pq(self, 0), o.tyx, o.ty);
            self.bilin1(pr(self, 0), o.txx, pq(self, 1), o.txy, o.tx);
            return;
        }
        // Transform a known big node.
        self.set_up_trans(c);
        let qv = |mp: &Mp, i| mp.value_number(mp.part(q, i));
        if self.cur_exp.ty == KNOWN {
            // Transform known by known.
            self.make_exp_copy(p);
            let r = self.value_node(self.cur_exp_node());
            let o = self.ops.clone();
            let z = self.math.zero();
            let pr = |mp: &Mp, i| mp.part(r, i);
            if self.cur_exp.ty == TRANSFORM_TYPE {
                self.bilin3(pr(self, 5), o.tyy, qv(self, 4), o.tyx, z);
                self.bilin3(pr(self, 3), o.tyy, qv(self, 2), o.tyx, z);
                self.bilin3(pr(self, 4), o.txx, qv(self, 5), o.txy, z);
                self.bilin3(pr(self, 2), o.txx, qv(self, 3), o.txy, z);
            }
            self.bilin3(pr(self, 1), o.tyy, qv(self, 0), o.tyx, o.ty);
            self.bilin3(pr(self, 0), o.txx, qv(self, 1), o.txy, o.tx);
        } else {
            let pp = self.stash_cur_exp();
            let qq = self.value_node(pp);
            self.make_exp_copy(p);
            let r = self.value_node(self.cur_exp_node());
            let pr = |mp: &Mp, i| mp.part(r, i);
            let pqq = |mp: &Mp, i| mp.part(qq, i);
            let nul = NodeId::NULL;
            if self.cur_exp.ty == TRANSFORM_TYPE {
                self.bilin2(pr(self, 5), pqq(self, 5), qv(self, 4), pqq(self, 3), nul);
                self.bilin2(pr(self, 3), pqq(self, 5), qv(self, 2), pqq(self, 3), nul);
                self.bilin2(pr(self, 4), pqq(self, 2), qv(self, 5), pqq(self, 4), nul);
                self.bilin2(pr(self, 2), pqq(self, 2), qv(self, 3), pqq(self, 4), nul);
            }
            let (y, x) = (pqq(self, 1), pqq(self, 0));
            self.bilin2(pr(self, 1), pqq(self, 5), qv(self, 0), pqq(self, 3), y);
            self.bilin2(pr(self, 0), pqq(self, 2), qv(self, 1), pqq(self, 4), x);
            self.recycle_value(pp);
            self.free_value_node(pp);
        }
    }

    /// `mp_bilin1`: replaces `p` by `p*t+q*u+delta`.
    fn bilin1(&mut self, p: NodeId, t: Number, q: NodeId, u: Number, delta_orig: Number) {
        let mut delta = delta_orig;
        if !t.equal(self.math.c.unity_t) {
            self.dep_mult(p, t, true);
        }
        if u.nonzero() {
            if self.ty(q) == KNOWN {
                let tmp = self.math.take_scaled(self.value_number(q), u);
                delta = delta + tmp;
            } else {
                // Ensure that type(p)=proto_dependent.
                if self.ty(p) != PROTO_DEPENDENT {
                    if self.ty(p) == KNOWN {
                        let c = self.const_dependency(self.value_number(p));
                        let t = self.ty(p);
                        self.new_dep(p, t, c);
                    } else {
                        let d = self.dep_list(p);
                        let u1 = self.math.c.unity_t;
                        let l = self.p_times_v(d, u1, DEPENDENT, PROTO_DEPENDENT, true);
                        self.set_dep_list(p, l);
                    }
                    self.set_ty(p, PROTO_DEPENDENT);
                }
                let (dp, dq, tq) = (self.dep_list(p), self.dep_list(q), self.ty(q));
                let l = self.p_plus_fq(dp, u, dq, PROTO_DEPENDENT, tq);
                self.set_dep_list(p, l);
            }
        }
        if self.ty(p) == KNOWN {
            let v = self.value_number(p) + delta;
            self.set_value_number(p, v);
        } else {
            let mut r = self.dep_list(p);
            while !self.dep_info(r).is_null() {
                r = self.link(r);
            }
            delta = delta + self.value_number(r);
            if r != self.dep_list(p) {
                self.set_value_number(r, delta);
            } else {
                self.recycle_value(p);
                self.set_ty(p, KNOWN);
                self.set_value_number(p, delta);
            }
        }
        if self.deps.fix_needed {
            self.fix_dependencies();
        }
    }

    /// `mp_add_mult_dep`: adds `v` times `r` to the proto-dependent `p`.
    fn add_mult_dep(&mut self, p: NodeId, v: Number, r: NodeId) {
        if self.ty(r) == KNOWN {
            let ret = self.math.take_scaled(self.value_number(r), v);
            let f = self.deps.dep_final;
            let d = self.dep_value(f) + ret;
            self.set_dep_value(f, d);
        } else {
            let (dp, dr, tr) = (self.dep_list(p), self.dep_list(r), self.ty(r));
            let l = self.p_plus_fq(dp, v, dr, PROTO_DEPENDENT, tr);
            self.set_dep_list(p, l);
            if self.deps.fix_needed {
                self.fix_dependencies();
            }
        }
    }

    /// `mp_bilin2`: replaces the known `p` by `p*t+v*u+q` (`q` may be
    /// `NULL`).
    fn bilin2(&mut self, p: NodeId, t: NodeId, v: Number, u: NodeId, q: NodeId) {
        let mut vv = self.value_number(p);
        let z = self.math.zero();
        let c = self.const_dependency(z);
        self.new_dep(p, PROTO_DEPENDENT, c);
        if vv.nonzero() {
            self.add_mult_dep(p, vv, t);
        }
        if v.nonzero() {
            self.add_mult_dep(p, v, u);
        }
        if !q.is_null() {
            let u1 = self.math.c.unity_t;
            self.add_mult_dep(p, u1, q);
        }
        if self.dep_list(p) == self.deps.dep_final {
            vv = self.dep_value(self.deps.dep_final);
            self.recycle_value(p);
            self.set_ty(p, KNOWN);
            self.set_value_number(p, vv);
        }
    }

    /// `mp_bilin3`: replaces the known `p` by `p*t+v*u+delta`, all known.
    fn bilin3(&mut self, p: NodeId, t: Number, v: Number, u: Number, delta_orig: Number) {
        let tmp = if !t.equal(self.math.c.unity_t) {
            self.math.take_scaled(self.value_number(p), t)
        } else {
            self.value_number(p)
        };
        let delta = delta_orig + tmp;
        if u.nonzero() {
            let ret = self.math.take_scaled(v, u);
            self.set_value_number(p, delta + ret);
        } else {
            self.set_value_number(p, delta);
        }
    }

    /// `mp_chop_path`: `subpath p of` the current path (`p` a pair node).
    fn chop_path(&mut self, p: NodeId) {
        let unity = self.math.c.unity_t;
        let l = self.path_length();
        let mut a = self.value_number(self.part(p, 0));
        let mut b = self.value_number(self.part(p, 1));
        let reversed = if a.lessequal(b) {
            false
        } else {
            std::mem::swap(&mut a, &mut b);
            true
        };
        let cur = self.cur_exp_knot();
        // Dispense with the cases a<0 and/or b>l.
        if a.negative() {
            if self.k(cur).left_type == ENDPOINT {
                a = self.math.zero();
                if b.negative() {
                    b = self.math.zero();
                }
            } else {
                loop {
                    a = a + l;
                    b = b + l;
                    if !a.negative() {
                        break;
                    }
                }
            }
        }
        if b.greater(l) {
            if self.k(cur).left_type == ENDPOINT {
                b = l;
                if a.greater(l) {
                    a = l;
                }
            } else {
                while a.greaterequal(l) {
                    a = a - l;
                    b = b - l;
                }
            }
        }
        let mut q = cur;
        while a.greaterequal(unity) {
            q = self.next_knot(q);
            a = a - unity;
            b = b - unity;
        }
        let (pp, mut qq);
        if b.equal(a) {
            // Construct a path from pp to qq of length zero.
            if a.positive() {
                self.split_cubic(q, a.scaled_to_fraction());
                q = self.next_knot(q);
            }
            pp = self.copy_knot(q);
            qq = pp;
        } else {
            // Construct a path from pp to qq of length ceil(b).
            let mut p0 = self.copy_knot(q);
            qq = p0;
            let mut rr;
            loop {
                q = self.next_knot(q);
                rr = qq;
                qq = self.copy_knot(q);
                self.km(rr).next = qq;
                b = b - unity;
                if !b.positive() {
                    break;
                }
            }
            if a.positive() {
                let ss = p0;
                self.split_cubic(ss, a.scaled_to_fraction());
                p0 = self.next_knot(ss);
                self.toss_knot(ss);
                if rr == ss {
                    b = self.math.make_scaled(b, unity - a);
                    rr = p0;
                }
            }
            if b.negative() {
                self.split_cubic(rr, (b + unity).scaled_to_fraction());
                self.toss_knot(qq);
                qq = self.next_knot(rr);
            }
            pp = p0;
        }
        self.km(pp).left_type = ENDPOINT;
        self.km(qq).right_type = ENDPOINT;
        self.km(qq).next = pp;
        self.toss_knot_list(cur);
        if reversed {
            let h = self.htap_ypoc(pp);
            let n = self.next_knot(h);
            self.set_cur_exp_knot(n);
            self.toss_knot_list(pp);
        } else {
            self.set_cur_exp_knot(pp);
        }
    }

    /// `mp_set_up_offset`: `penoffset p of` the current pen.
    fn set_up_offset(&mut self, p: NodeId) {
        let x = self.value_number(self.part(p, 0));
        let y = self.value_number(self.part(p, 1));
        let k = self.cur_exp_knot();
        self.find_offset(x, y, k);
        let (cx, cy) = (self.cur_x, self.cur_y);
        self.pair_value(cx, cy);
    }

    /// `mp_set_up_direction_time`: `directiontime p of` the current path.
    fn set_up_direction_time(&mut self, p: NodeId) {
        let x = self.value_number(self.part(p, 0));
        let y = self.value_number(self.part(p, 1));
        let k = self.cur_exp_knot();
        let n = self.find_direction_time(x, y, k);
        let v = self.value_of(n);
        self.flush_cur_exp(v);
    }

    /// The line join, line cap and miter limit of an envelope.
    fn envelope_params(&self) -> (u16, u16, Number) {
        let unity = self.math.c.unity_t;
        let lj = self.internal_value(LINEJOIN);
        let ljoin = if lj.greater(unity) {
            2
        } else if lj.positive() {
            1
        } else {
            0
        };
        let lc = self.internal_value(LINECAP);
        let lcap = if lc.greater(unity) {
            2
        } else if lc.positive() {
            1
        } else {
            0
        };
        let ml = self.internal_value(MITERLIMIT);
        let miterlim = if ml.less(unity) { unity } else { ml };
        (ljoin, lcap, miterlim)
    }

    /// `mp_set_up_envelope`: `envelope p of` the current path.
    fn set_up_envelope(&mut self, p: NodeId) {
        let k = self.cur_exp_knot();
        let q = self.copy_path(k);
        if self.pen_is_elliptical(self.value_knot(p)) {
            self.bad_envelope_pen();
            self.set_cur_exp_knot(q);
            self.cur_exp.ty = PATH_TYPE;
            return;
        }
        let (ljoin, lcap, miterlim) = self.envelope_params();
        let pen = self.value_knot(p);
        let e = self.make_envelope(q, pen, ljoin, lcap, miterlim);
        self.set_cur_exp_knot(e);
        self.cur_exp.ty = PATH_TYPE;
    }

    /// `mp_close_path_cycle` (`mp_link_knotpair`): links `p` to `q`.
    fn close_path_cycle(&mut self, p: KnotId, q: KnotId) {
        let one = self.math.from_double(1.0);
        let pk = self.km(p);
        pk.next = q;
        pk.right_y = one;
        if pk.right_type == ENDPOINT {
            pk.right_type = OPEN;
        }
        let qk = self.km(q);
        qk.left_y = one;
        if qk.left_type == ENDPOINT {
            qk.left_type = OPEN;
        }
    }

    /// `mp_set_up_boundingpath`: `boundingpath p of` the current path.
    fn set_up_boundingpath(&mut self, p: NodeId) {
        let k = self.cur_exp_knot();
        let q = self.copy_path(k);
        let mut pen = self.value_knot(p);
        // Elliptical pens are made polygonal (eight knots) by make_path.
        if self.pen_is_elliptical(pen) {
            pen = self.copy_pen(pen);
            self.make_path(pen);
            let mut kq = pen;
            let mut kp;
            loop {
                kp = kq;
                kq = self.next_knot(kq);
                self.km(kq).prev = kp;
                if kq == pen {
                    break;
                }
            }
            self.close_path_cycle(kp, pen);
        }
        let (ljoin, lcap, miterlim) = self.envelope_params();
        let qq = self.make_envelope(q, pen, ljoin, lcap, miterlim);
        self.set_cur_exp_knot(qq);
        self.cur_exp.ty = PATH_TYPE;
        if !self.get_cur_bbox() {
            self.bad_binary(p, BOUNDINGPATH_OF);
            self.set_cur_exp_knot(q);
            self.cur_exp.ty = PATH_TYPE;
            return;
        }
        let ll = self.new_knot();
        let lr = self.new_knot();
        let ur = self.new_knot();
        let ul = self.new_knot();
        let (minx, miny) = (self.bbmin[X_CODE], self.bbmin[Y_CODE]);
        let (maxx, maxy) = (self.bbmax[X_CODE], self.bbmax[Y_CODE]);
        for (k, x, y) in [
            (ll, minx, miny),
            (lr, maxx, miny),
            (ur, maxx, maxy),
            (ul, minx, maxy),
        ] {
            let kk = self.km(k);
            kk.originator = PROGRAM_CODE;
            kk.x_coord = x;
            kk.y_coord = y;
        }
        self.km(ll).left_type = ENDPOINT;
        self.km(ll).right_type = ENDPOINT;
        self.km(ll).next = lr;
        self.km(lr).next = ur;
        self.km(ur).next = ul;
        self.close_path_cycle(ul, ll);
        self.make_path(ll);
        self.cur_exp.ty = PATH_TYPE;
        self.set_cur_exp_knot(ll);
        self.toss_knot_list(qq);
    }

    /// `mp_set_up_glyph_infont`: `glyph p of` the current font name.
    fn set_up_glyph_infont(&mut self, p: NodeId) {
        let mut h = None;
        let n = self.cur_exp_str();
        let ff = self.find_font(&n);
        if let Some(f) = self.ps_font_parse(ff) {
            if self.ty(p) == KNOWN {
                let v = self.value_number(p).round_unscaled();
                if !(0..=255).contains(&v) {
                    let msg = format!("glyph index too high ({v})");
                    self.error(&msg, &[], true);
                } else {
                    h = self.ps_font_charstring(&f, v);
                }
            } else {
                let n = self.value_str(p).unwrap_or_else(|| (&b""[..]).into());
                h = self.ps_do_font_charstring(&f, &n);
            }
            self.ps_font_free(f);
        }
        if let Some(h) = h {
            let e = self.gr_import(h);
            self.set_cur_exp_node(e);
        } else {
            let e = self.get_edge_header_node();
            self.set_cur_exp_node(e);
            self.init_edges(e);
        }
        self.cur_exp.ty = PICTURE_TYPE;
    }

    /// `mp_find_point`: `point`, `precontrol` or `postcontrol` `v_orig of`
    /// the current path.
    fn find_point(&mut self, v_orig: Number, c: u16) {
        let unity = self.math.c.unity_t;
        let mut v = v_orig;
        let start = self.cur_exp_knot();
        let mut p = start;
        let mut n = if self.k(p).left_type == ENDPOINT {
            -unity
        } else {
            self.math.zero()
        };
        loop {
            p = self.next_knot(p);
            n = n + unity;
            if p == start {
                break;
            }
        }
        if n.is_zero() {
            v = self.math.zero();
        } else if v.negative() {
            if self.k(p).left_type == ENDPOINT {
                v = self.math.zero();
            } else {
                // v = n - 1 - ((-v - 1) % n) == - ((-v - 1) % n) - 1 + n
                v = -v;
                v = v.add_scaled(-1);
                v = v.modulo(n);
                v = -v;
                v = v.add_scaled(-1);
                v = v + n;
            }
        } else if v.greater(n) {
            if self.k(p).left_type == ENDPOINT {
                v = n;
            } else {
                v = v.modulo(n);
            }
        }
        p = start;
        while v.greaterequal(unity) {
            p = self.next_knot(p);
            v = v - unity;
        }
        if v.nonzero() {
            // Insert a fractional node by splitting the cubic.
            self.split_cubic(p, v.scaled_to_fraction());
            p = self.next_knot(p);
        }
        // Set the current expression to the desired path coordinates.
        let k = self.k(p).clone();
        match c {
            POINT_OF => self.pair_value(k.x_coord, k.y_coord),
            PRECONTROL_OF => {
                if k.left_type == ENDPOINT {
                    self.pair_value(k.x_coord, k.y_coord);
                } else {
                    self.pair_value(k.left_x, k.left_y);
                }
            }
            _ => {
                if k.right_type == ENDPOINT {
                    self.pair_value(k.x_coord, k.y_coord);
                } else {
                    self.pair_value(k.right_x, k.right_y);
                }
            }
        }
    }

    /// `mp_do_infont`: `p infont` the current font name.
    fn do_infont(&mut self, p: NodeId) {
        let mut v = self.new_value();
        let q = self.get_edge_header_node();
        self.init_edges(q);
        let f = self.cur_exp_str();
        let s = self.value_str(p).unwrap_or_else(|| (&b""[..]).into());
        let t = self.new_text_node(&f, s);
        let tail = self.obj_tail(q);
        self.set_link(tail, t);
        let l = self.link(tail);
        self.ehm(q).obj_tail = l;
        self.free_value_node(p);
        v.data.node = q;
        self.flush_cur_exp(v);
        self.cur_exp.ty = PICTURE_TYPE;
    }

    // ------------------------------------------------------------------
    // To be provided by the lead: the font tables ("Reading font metric
    // data", "Shipping pictures out") and the PostScript fonts of `glyph`
    // (psout.w and `mp_gr_import`).

    /// `mp->char_exists[c]`: whether character `c` has been shipped out.
    fn char_exists(&self, c: i32) -> bool {
        let _ = c;
        todo!("char_exists")
    }

    /// `mp->font_dsize[f]`: the design size of font `f`, scaled by 16.
    fn font_dsize(&self, f: i32) -> i32 {
        let _ = f;
        todo!("font_dsize")
    }

    /// `mp_ps_font_parse`.
    fn ps_font_parse(&mut self, f: i32) -> Option<PsFont> {
        let _ = f;
        todo!("ps_font_parse")
    }

    /// `mp_ps_font_charstring`: glyph number `c` of `f`.
    fn ps_font_charstring(&mut self, f: &PsFont, c: i32) -> Option<EdgeObject> {
        let _ = (f, c);
        todo!("ps_font_charstring")
    }

    /// `mp_ps_do_font_charstring`: the glyph named `n` of `f`.
    fn ps_do_font_charstring(&mut self, f: &PsFont, n: &[u8]) -> Option<EdgeObject> {
        let _ = (f, n);
        todo!("ps_do_font_charstring")
    }

    /// `mp_ps_font_free`.
    fn ps_font_free(&mut self, f: PsFont) {
        let _ = f;
        todo!("ps_font_free")
    }

    /// `mp_gr_import`: an exported picture as an edge structure.
    fn gr_import(&mut self, h: EdgeObject) -> NodeId {
        let _ = h;
        todo!("gr_import")
    }
}

/// `mp_ps_font` (placeholder, to be provided by the lead).
#[derive(Debug)]
pub struct PsFont;

/// `mp_edge_object` (placeholder, to be provided by the lead).
#[derive(Debug)]
pub struct EdgeObject;

#[cfg(test)]
mod tests {
    //! The expected values were observed with mpost 2.11 (`mpost` and
    //! `mpost -numbersystem=double`, Ubuntu's build), as `show` prints
    //! them.

    use super::*;
    use crate::number::Mode;
    use crate::values::type_string;

    pub(crate) fn setup(mode: Mode) -> Mp {
        let mut mp = Mp::new(mode);
        mp.math.fused = true; // the oracle is Ubuntu's mpost
        mp.temp_head = mp.get_symbolic_node();
        mp.init_deps();
        mp.temp_val = mp.get_value_node();
        mp.set_name_type(mp.temp_val, CAPSULE);
        mp.null_dash = mp.get_dash_node();
        mp.log_opened = true;
        mp.selector = LOG_ONLY;
        // plain.mp's settings.
        let (one, ten) = (num(&mp, 1.0), num(&mp, 10.0));
        mp.set_internal(LINEJOIN, one);
        mp.set_internal(LINECAP, one);
        mp.set_internal(MITERLIMIT, ten);
        mp
    }

    /// A decimal constant as `mpost` scans it.
    pub(crate) fn num(mp: &Mp, v: f64) -> Number {
        match mp.math.mode {
            Mode::Scaled => Number::S((v * 65536.0).round() as i64),
            Mode::Double => Number::D(v + 0.0),
        }
    }

    pub(crate) fn known(mp: &mut Mp, v: f64) {
        let n = num(mp, v);
        let v = mp.value_of(n);
        mp.flush_cur_exp(v);
    }

    /// A known pair, color or cmykcolor.
    pub(crate) fn big(mp: &mut Mp, v: &[f64]) {
        let p = mp.get_value_node();
        mp.set_name_type(p, CAPSULE);
        match v.len() {
            2 => mp.init_pair_node(p),
            3 => mp.init_color_node(p),
            _ => mp.init_cmykcolor_node(p),
        }
        let q = mp.value_node(p);
        for (i, &x) in v.iter().enumerate() {
            let r = mp.part(q, i);
            let n = num(mp, x);
            mp.set_ty(r, KNOWN);
            mp.set_value_number(r, n);
        }
        let v = mp.new_value();
        mp.flush_cur_exp(v);
        mp.cur_exp.ty = mp.ty(p);
        mp.set_cur_exp_node(p);
    }

    pub(crate) fn string(mp: &mut Mp, s: &str) {
        let v = mp.new_value();
        mp.flush_cur_exp(v);
        mp.cur_exp.ty = STRING_TYPE;
        mp.set_cur_exp_str(s.as_bytes().into());
    }

    pub(crate) fn boolean(mp: &mut Mp, b: bool) {
        let v = mp.new_value();
        mp.flush_cur_exp(v);
        mp.cur_exp.ty = BOOLEAN_TYPE;
        mp.boolean_reset(b);
    }

    /// The current expression as `show` prints it (`print_exp` with
    /// verbosity 2), on one line.
    pub(crate) fn show(mp: &mut Mp) -> String {
        let old = mp.selector;
        mp.selector = NEW_STRING;
        mp.print_exp(NodeId::NULL, 2);
        let s = mp.make_string();
        mp.selector = old;
        String::from_utf8_lossy(&s).into_owned()
    }

    /// `a c b`: the current expression is `b` when `do_binary` is called.
    pub(crate) fn bin(mp: &mut Mp, a: impl FnOnce(&mut Mp), c: u16, b: impl FnOnce(&mut Mp)) {
        a(mp);
        let p = mp.stash_cur_exp();
        b(mp);
        mp.do_binary(p, c);
    }

    /// The identity transform, as the current expression.
    fn identity(mp: &mut Mp) {
        let t = mp.id_transform();
        let v = mp.new_value();
        mp.flush_cur_exp(v);
        mp.cur_exp.ty = TRANSFORM_TYPE;
        mp.set_cur_exp_node(t);
    }

    /// `identity rotated 30 shifted (1,2) xscaled 3`.
    fn t(mp: &mut Mp) {
        bin(mp, identity, ROTATED_BY, |mp| known(mp, 30.0));
        bin(mp, |_| {}, SHIFTED_BY, |mp| big(mp, &[1.0, 2.0]));
        bin(mp, |_| {}, X_SCALED, |mp| known(mp, 3.0));
    }

    /// `identity slanted 2 scaled 1.5 shifted (-3,4)`.
    fn u(mp: &mut Mp) {
        bin(mp, identity, SLANTED_BY, |mp| known(mp, 2.0));
        bin(mp, |_| {}, SCALED_BY, |mp| known(mp, 1.5));
        bin(mp, |_| {}, SHIFTED_BY, |mp| big(mp, &[-3.0, 4.0]));
    }

    fn check(got: &[String], want: &str) {
        let want: Vec<String> = want
            .lines()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .map(|l| l.strip_prefix(">> ").unwrap_or(l).to_string())
            .collect();
        for (i, (g, w)) in got.iter().zip(want.iter()).enumerate() {
            assert_eq!(g, w, "value {i}");
        }
        assert_eq!(got.len(), want.len(), "{got:#?}");
    }

    #[allow(clippy::approx_constant)]
    fn numeric_values(mode: Mode) -> Vec<String> {
        let mut mp = setup(mode);
        let mp = &mut mp;
        let mut out = Vec::new();
        let seed = num(mp, 1.0).to_scaled();
        mp.math.init_randoms(seed);
        macro_rules! un {
            ($c:expr, $e:expr) => {{
                $e(&mut *mp);
                mp.do_unary($c);
                out.push(show(mp));
            }};
        }
        macro_rules! bi {
            ($a:expr, $c:expr, $b:expr) => {{
                bin(&mut *mp, $a, $c, $b);
                out.push(show(mp));
            }};
        }
        let k = |v: f64| move |mp: &mut Mp| known(mp, v);
        let b2 = |x: f64, y: f64| move |mp: &mut Mp| big(mp, &[x, y]);
        let b3 = |x: f64, y: f64, z: f64| move |mp: &mut Mp| big(mp, &[x, y, z]);
        let s = |v: &'static str| move |mp: &mut Mp| string(mp, v);
        un!(SQRT_OP, k(2.0));
        un!(SQRT_OP, k(10.0));
        un!(M_EXP_OP, k(3.0));
        un!(M_LOG_OP, k(7.0));
        un!(SIN_D_OP, k(30.0));
        un!(COS_D_OP, k(30.0));
        un!(SIN_D_OP, k(390.0));
        un!(COS_D_OP, k(-60.0));
        un!(FLOOR_OP, k(-2.5));
        un!(FLOOR_OP, k(3.7));
        un!(UNIFORM_DEVIATE, k(10.0));
        un!(UNIFORM_DEVIATE, k(-3.0));
        // The double system's init_randoms halves the seed below
        // fraction_one, 4096.0 there: number.rs uses 2^28 for both systems,
        // which makes norm_rand loop.
        if mode == Mode::Scaled {
            mp.do_nullary(NORMAL_DEVIATE);
            out.push(show(mp));
            mp.do_nullary(NORMAL_DEVIATE);
            out.push(show(mp));
        }
        un!(ODD_OP, k(3.0));
        un!(ODD_OP, k(-2.0));
        un!(ODD_OP, k(2.5));
        un!(NOT_OP, |mp: &mut Mp| boolean(mp, true));
        un!(MINUS, k(3.0));
        un!(MINUS, b2(1.0, 2.0));
        un!(MINUS, b3(1.0, 2.0, 3.0));
        un!(MINUS, |mp: &mut Mp| big(mp, &[1.0, 2.0, 3.0, 4.0]));
        un!(ANGLE_OP, b2(1.0, 1.0));
        un!(ANGLE_OP, b2(-1.0, 0.0));
        un!(ANGLE_OP, b2(3.0, -4.0));
        un!(LENGTH_OP, b2(3.0, 4.0));
        un!(LENGTH_OP, k(-5.0));
        un!(LENGTH_OP, s("hello"));
        bi!(b2(3.0, 4.0), ROTATED_BY, k(30.0));
        bi!(b2(3.0, 4.0), SCALED_BY, k(2.0));
        bi!(b2(3.0, 4.0), SHIFTED_BY, b2(1.0, 2.0));
        bi!(b2(3.0, 4.0), SLANTED_BY, k(0.5));
        bi!(b2(3.0, 4.0), X_SCALED, k(3.0));
        bi!(b2(3.0, 4.0), Y_SCALED, k(-2.0));
        bi!(b2(3.0, 4.0), Z_SCALED, b2(1.0, 2.0));
        un!(DECIMAL, k(3.14159));
        un!(DECIMAL, k(-7.0));
        un!(CHAR_OP, k(65.0));
        un!(CHAR_OP, k(321.0));
        un!(CHAR_OP, k(-191.0));
        un!(ASCII_OP, s("abc"));
        un!(ASCII_OP, s(""));
        un!(HEX_OP, s("ff"));
        un!(OCT_OP, s("777"));
        un!(HEX_OP, s("1A"));
        bi!(s("abc"), CONCATENATE, s("de"));
        bi!(b2(1.0, 3.0), SUBSTRING_OF, s("hello"));
        bi!(b2(4.0, 1.0), SUBSTRING_OF, s("hello"));
        bi!(b2(-2.0, 10.0), SUBSTRING_OF, s("hello"));
        bi!(b2(1.0, 2.0), PLUS, b2(3.0, 4.0));
        bi!(b2(1.0, 2.0), MINUS, b2(3.0, 4.0));
        bi!(b3(1.0, 2.0, 3.0), PLUS, b3(4.0, 5.0, 6.0));
        bi!(k(3.0), TIMES, k(4.0));
        bi!(k(2.5), TIMES, b2(1.0, 2.0));
        bi!(b2(1.0, 2.0), TIMES, k(3.0));
        bi!(k(7.0), OVER, k(2.0));
        bi!(b2(1.0, 2.0), OVER, k(4.0));
        bi!(k(3.0), PYTHAG_ADD, k(4.0));
        bi!(k(5.0), PYTHAG_SUB, k(3.0));
        // 1/3*(6,9) and (2/3)*(1,2).
        let (one, two, three) = (num(mp, 1.0), num(mp, 2.0), num(mp, 3.0));
        let third = |mp: &mut Mp, a, b| {
            let r = mp.math.make_scaled(a, b);
            let v = mp.value_of(r);
            mp.flush_cur_exp(v);
        };
        bi!(|mp: &mut Mp| third(mp, one, three), TIMES, b2(6.0, 9.0));
        bi!(|mp: &mut Mp| third(mp, two, three), TIMES, b2(1.0, 2.0));
        bi!(k(1.0), LESS_THAN, k(2.0));
        bi!(k(2.0), LESS_OR_EQUAL, k(1.0));
        bi!(b2(1.0, 2.0), EQUAL_TO, b2(1.0, 2.0));
        bi!(b2(1.0, 2.0), LESS_THAN, b2(1.0, 3.0));
        bi!(s("abc"), LESS_THAN, s("abd"));
        bi!(s("ab"), GREATER_THAN, s("abc"));
        let bt = |v: bool| move |mp: &mut Mp| boolean(mp, v);
        bi!(bt(true), EQUAL_TO, bt(false));
        bi!(bt(true), UNEQUAL_TO, bt(false));
        bi!(b3(1.0, 2.0, 3.0), GREATER_THAN, b3(1.0, 2.0, 2.0));
        bi!(bt(true), AND_OP, bt(false));
        bi!(bt(true), OR_OP, bt(false));
        un!(KNOWN_OP, k(3.0));
        un!(UNKNOWN_OP, b2(1.0, 2.0));
        un!(BOOLEAN_TYPE, bt(true));
        un!(NUMERIC_TYPE, k(3.0));
        un!(PAIR_TYPE, b2(1.0, 2.0));
        un!(STRING_TYPE, k(3.0));
        un!(COLOR_TYPE, b3(1.0, 2.0, 3.0));
        un!(TRANSFORM_TYPE, b2(1.0, 2.0));
        un!(PATH_TYPE, b2(1.0, 2.0));
        un!(PEN_TYPE, |mp: &mut Mp| mp.do_nullary(PEN_CIRCLE));
        mp.do_nullary(VERSION);
        out.push(show(mp));
        bi!(|mp: &mut Mp| third(mp, one, three), TIMES, k(7.0));
        bi!(
            |mp: &mut Mp| third(mp, one, three),
            TIMES,
            b3(1.0, 2.0, 3.0)
        );
        bi!(k(7.0), TIMES, |mp: &mut Mp| third(mp, one, three));
        bi!(k(3.0), TIMES, b3(1.0, 2.0, 3.0));
        // 1/3(6,9) and 2/3(1,2,3): frac_mult.
        big(mp, &[6.0, 9.0]);
        mp.frac_mult(one, three);
        out.push(show(mp));
        big(mp, &[1.0, 2.0, 3.0]);
        mp.frac_mult(two, three);
        out.push(show(mp));
        out
    }

    #[test]
    fn numeric_scaled() {
        // observed with mpost 2.11
        check(
            &numeric_values(Mode::Scaled),
            r#"1.41422 3.16228 1.01178 498.153 0.5 0.86603 0.5 0.5 -3 3
            2.51729 -1.1855 1.03772 -1.48009 true false true false -3 (-1,-2)
            (-1,-2,-3) (-1,-2,-3,-4) 45 180 -53.1301 5 5 5
            (0.59808,4.96411) (6,8) (4,6) (5,4) (9,4) (3,-8) (-5,10)
            "3.14159" "-7" "A" "A" "A" 97 -1 255 511 26
            "abcde" "el" "lle" "hello" (4,6) (-2,-2) (5,7,9) 12 (2.5,5) (3,6)
            3.5 (0.25,0.5) 5 4 (1.99997,2.99995) (0.66667,1.33334)
            true false true true true false false true true false true
            true false true true true false true false false true "2.11"
            2.3333 (0.33333,0.66666,0.99998) 2.3333 (3,6,9) (2,3)
            (0.66667,1.33333,2)"#
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("\n")
                .as_str(),
        );
    }

    #[test]
    fn numeric_double() {
        // observed with mpost 2.11 -numbersystem=double
        check(
            &numeric_values(Mode::Double),
            r#"1.4142135623730951 3.1622776601683795 1.0117876835593316
            498.15299815816019 0.49999999999999994 0.86602540378443871
            0.49999999999999956 0.50000000000000011 -3 3
            0.50922626629471779 -0.32868206407874823 true false true false -3 (-1,-2) (-1,-2,-3)
            (-1,-2,-3,-4) 45 180 -53.13010235415598 5 5 5
            (0.59807621135331623,4.9641016151377544) (6,8) (4,6) (5,4) (9,4)
            (3,-8) (-5,10) "3.1415899999999999" "-7" "A" "A" "A" 97 -1 255
            511 26 "abcde" "el" "lle" "hello" (4,6) (-2,-2) (5,7,9) 12
            (2.5,5) (3,6) 3.5 (0.25,0.5) 5 4 (2,3)
            (0.66666666666666663,1.3333333333333333) true false true true
            true false false true true false true true false true true true
            false true false false true "2.11" 2.333333333333333
            (0.33333333333333331,0.66666666666666663,1) 2.333333333333333
            (3,6,9) (2,3) (0.66666666666666663,1.3333333333333333,2)"#
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("\n")
                .as_str(),
        );
    }

    fn transform_values(mode: Mode) -> Vec<String> {
        let mut mp = setup(mode);
        let mp = &mut mp;
        let mut out = Vec::new();
        macro_rules! push {
            ($e:expr) => {{
                $e;
                out.push(show(mp));
            }};
        }
        push!(t(mp));
        push!(u(mp));
        push!(bin(mp, t, TRANSFORMED_BY, u));
        push!(bin(mp, |mp| big(mp, &[5.0, 6.0]), TRANSFORMED_BY, t));
        push!(bin(mp, t, ROTATED_BY, |mp| known(mp, 45.0)));
        push!(bin(mp, u, Z_SCALED, |mp| big(mp, &[1.0, 1.0])));
        for c in [X_PART, Y_PART, XX_PART, XY_PART, YX_PART, YY_PART] {
            t(mp);
            push!(mp.do_unary(c));
        }
        for (c, v) in [
            (RED_PART, &[1.0, 2.0, 3.0][..]),
            (BLUE_PART, &[1.0, 2.0, 3.0]),
            (BLACK_PART, &[1.0, 2.0, 3.0, 4.0]),
            (YELLOW_PART, &[1.0, 2.0, 3.0, 4.0]),
            (GREEN_PART, &[1.0, 2.0, 3.0]),
            (CYAN_PART, &[0.1, 0.2, 0.3, 0.4]),
        ] {
            big(mp, v);
            push!(mp.do_unary(c));
        }
        push!(bin(mp, t, EQUAL_TO, u));
        push!(bin(mp, t, UNEQUAL_TO, u));
        push!(bin(mp, t, EQUAL_TO, t));
        t(mp);
        push!(mp.do_unary(KNOWN_OP));
        out
    }

    #[test]
    fn transforms_scaled() {
        // observed with mpost 2.11
        check(
            &transform_values(Mode::Scaled),
            "(3,2,2.59808,-1.5,0.5,0.86603)
            (-3,4,1.5,3,0,1.5)
            (7.5,7,5.39713,0.34808,0.75,1.29904)
            (6.99042,9.69617)
            (0.7071,3.53554,1.48357,-1.67305,2.19069,-0.44829)
            (-7,1,1.5,1.5,1.5,4.5)
            3 2 2.59808 -1.5 0.5 0.86603 1 3 4 3 2 0.1
            false true true true"
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("\n")
                .as_str(),
        );
    }

    #[test]
    fn transforms_double() {
        // observed with mpost 2.11 -numbersystem=double
        check(
            &transform_values(Mode::Double),
            "(3,2,2.598076211353316,-1.4999999999999998,0.49999999999999994,0.86602540378443871)
            (-3,4,1.5,3,0,1.5)
            (7.5,7,5.397114317029974,0.34807621135331646,0.74999999999999989,1.299038105676658)
            (6.9903810567665818,9.696152422706632)
            (0.70710678118654791,3.5355339059327378,1.4835639164941101,-1.6730326074756157,2.1906706976806571,-0.44828773608402639)
            (-7,1,1.5,1.5,1.5,4.5)
            3 2 2.598076211353316 -1.4999999999999998 0.49999999999999994
            0.86602540378443871 1 3 4 3 2 0.10000000000000001
            false true true true"
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("\n")
                .as_str(),
        );
    }

    /// `z0..z1..` (`..cycle` if `cyclic`), its controls chosen as
    /// `scan_path` and `make_choices` do.
    pub(crate) fn curve(mp: &mut Mp, pts: &[(f64, f64)], cyclic: bool) -> KnotId {
        let u = mp.math.c.unity_t;
        let ks: Vec<KnotId> = pts.iter().map(|_| mp.new_knot()).collect();
        for (i, &(x, y)) in pts.iter().enumerate() {
            let (x, y) = (num(mp, x), num(mp, y));
            let next = ks[(i + 1) % ks.len()];
            let k = mp.km(ks[i]);
            k.x_coord = x;
            k.y_coord = y;
            k.left_type = OPEN;
            k.right_type = OPEN;
            k.left_y = u;
            k.right_y = u;
            k.originator = METAPOST_USER;
            k.next = next;
        }
        if !cyclic {
            let (f, l) = (ks[0], ks[ks.len() - 1]);
            let fk = mp.km(f);
            fk.left_type = ENDPOINT;
            fk.right_type = CURL;
            fk.right_x = u;
            let lk = mp.km(l);
            lk.right_type = ENDPOINT;
            lk.left_type = CURL;
            lk.left_x = u;
        }
        mp.make_choices(ks[0]);
        ks[0]
    }

    pub(crate) fn path_exp(mp: &mut Mp, k: KnotId) {
        let v = mp.new_value();
        mp.flush_cur_exp(v);
        mp.cur_exp.ty = PATH_TYPE;
        mp.set_cur_exp_knot(k);
    }

    /// `show` output without diagnostic headers and white space.
    fn squeeze(s: &str) -> String {
        let mut s = s.to_string();
        for h in ["Path at line ", "Pen at line "] {
            while let Some(i) = s.find(h) {
                let j = i + s[i..].find(':').unwrap();
                s.replace_range(i..=j, "");
            }
        }
        s.split_whitespace().collect()
    }

    /// The values shown in an `mpost` transcript.
    fn shown_values(log: &str) -> Vec<String> {
        let log = log.trim_end();
        let log = log.strip_suffix(" )").unwrap_or(log);
        log.split("\n>> ").skip(1).map(squeeze).collect()
    }

    fn path_values(mode: Mode) -> Vec<String> {
        let mut mp = setup(mode);
        let mp = &mut mp;
        let mut out = Vec::new();
        let p = |mp: &mut Mp| {
            let k = curve(mp, &[(0.0, 0.0), (10.0, 10.0), (20.0, 0.0)], false);
            path_exp(mp, k);
        };
        let q = |mp: &mut Mp| {
            let k = curve(mp, &[(0.0, 10.0), (10.0, 0.0), (20.0, 10.0)], false);
            path_exp(mp, k);
        };
        let pencircle = |mp: &mut Mp| mp.do_nullary(PEN_CIRCLE);
        let c = |mp: &mut Mp| {
            bin(
                mp,
                |mp| {
                    mp.do_nullary(PEN_CIRCLE);
                    mp.do_unary(MAKE_PATH_OP);
                },
                SCALED_BY,
                |mp| known(mp, 10.0),
            );
        };
        let tri = |mp: &mut Mp| {
            let k = curve(mp, &[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)], true);
            path_exp(mp, k);
            mp.do_unary(MAKE_PEN_OP);
        };
        let k = |v: f64| move |mp: &mut Mp| known(mp, v);
        let b2 = |x: f64, y: f64| move |mp: &mut Mp| big(mp, &[x, y]);
        macro_rules! un {
            ($c:expr, $e:expr) => {{
                $e(&mut *mp);
                mp.do_unary($c);
                out.push(squeeze(&show(mp)));
            }};
        }
        macro_rules! bi {
            ($a:expr, $c:expr, $b:expr) => {{
                bin(&mut *mp, $a, $c, $b);
                out.push(squeeze(&show(mp)));
            }};
        }
        un!(LENGTH_OP, p);
        un!(LENGTH_OP, c);
        bi!(k(1.5), POINT_OF, p);
        bi!(k(1.0), PRECONTROL_OF, p);
        bi!(k(0.5), POSTCONTROL_OF, p);
        bi!(k(-1.0), POINT_OF, c);
        bi!(k(9.3), POINT_OF, c);
        bi!(k(5.0), POINT_OF, p);
        bi!(k(-2.5), POINT_OF, c);
        bi!(b2(0.5, 1.7), SUBPATH_OF, p);
        bi!(b2(1.5, 0.2), SUBPATH_OF, p);
        bi!(b2(-1.0, 2.5), SUBPATH_OF, c);
        bi!(b2(1.0, 1.0), SUBPATH_OF, p);
        bi!(b2(0.5, 0.5), SUBPATH_OF, p);
        un!(REVERSE, p);
        un!(ARC_LENGTH, p);
        bi!(k(10.0), ARC_TIME_OF, p);
        bi!(b2(1.0, 0.0), DIRECTION_TIME_OF, p);
        bi!(b2(0.0, -1.0), DIRECTION_TIME_OF, c);
        bi!(p, INTERSECT, q);
        un!(TURNING_OP, c);
        un!(TURNING_OP, |mp: &mut Mp| {
            c(mp);
            mp.do_unary(REVERSE);
        });
        un!(TURNING_OP, |mp: &mut Mp| {
            let pts = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (5.0, -5.0)];
            let k = curve(mp, &pts, true);
            path_exp(mp, k);
        });
        un!(CYCLE_OP, p);
        un!(CYCLE_OP, c);
        un!(LL_CORNER_OP, p);
        un!(UR_CORNER_OP, c);
        un!(LR_CORNER_OP, pencircle);
        un!(UL_CORNER_OP, tri);
        bi!(b2(1.0, 1.0), PEN_OFFSET_OF, tri);
        bi!(b2(1.0, 0.0), PEN_OFFSET_OF, |mp: &mut Mp| bin(
            mp,
            pencircle,
            SCALED_BY,
            k(3.0)
        ));
        tri(mp);
        out.push(squeeze(&show(mp)));
        un!(MAKE_PATH_OP, tri);
        un!(MAKE_PATH_OP, |mp: &mut Mp| bin(
            mp,
            pencircle,
            X_SCALED,
            k(2.0)
        ));
        bin(mp, p, SCALED_BY, k(2.0));
        bi!(|_: &mut Mp| {}, ROTATED_BY, k(10.0));
        bin(mp, pencircle, X_SCALED, k(3.0));
        bi!(|_: &mut Mp| {}, ROTATED_BY, k(20.0));
        bi!(tri, SLANTED_BY, k(1.0));
        bi!(tri, ENVELOPE_OF, p);
        bi!(pencircle, BOUNDINGPATH_OF, p);
        bi!(tri, BOUNDINGPATH_OF, q);
        bi!(b2(3.0, 4.0), INTERSECT, p);
        un!(ARC_LENGTH, b2(3.0, 4.0));
        un!(REVERSE, b2(3.0, 4.0));
        un!(LENGTH_OP, |mp: &mut Mp| bin(
            mp,
            b2(2.0, 1.0),
            SUBPATH_OF,
            c
        ));
        out
    }

    #[test]
    fn paths_scaled() {
        let want = shown_values(include_str!("testdata/ops_paths.mplog"));
        let got = path_values(Mode::Scaled);
        for (i, (g, w)) in got.iter().zip(want.iter()).enumerate() {
            assert_eq!(g, w, "value {i}");
        }
        assert_eq!(got.len(), want.len());
    }

    #[test]
    fn paths_double() {
        let want = shown_values(include_str!("testdata/ops_paths_double.mplog"));
        let got = path_values(Mode::Double);
        for (i, (g, w)) in got.iter().zip(want.iter()).enumerate() {
            assert_eq!(g, w, "value {i}");
        }
        assert_eq!(got.len(), want.len());
    }

    fn dependency_values(mode: Mode) -> Vec<String> {
        let mut mp = setup(mode);
        let mp = &mut mp;
        let mut out = Vec::new();
        let x = mp.get_value_node();
        mp.new_indep(x);
        let cx = move |mp: &mut Mp| {
            let v = mp.new_value();
            mp.flush_cur_exp(v);
            mp.make_exp_copy(x);
        };
        let k = |v: f64| move |mp: &mut Mp| known(mp, v);
        // (x,y) with x the variable x.
        let px = move |y: f64| {
            move |mp: &mut Mp| {
                big(mp, &[0.0, y]);
                let q = mp.value_node(mp.cur_exp_node());
                mp.install(mp.part(q, 0), x);
            }
        };
        macro_rules! push {
            ($e:expr) => {{
                $e;
                out.push(show(mp));
            }};
        }
        push!(bin(mp, |mp| bin(mp, cx, PLUS, k(3.0)), MINUS, cx));
        push!(bin(
            mp,
            |mp| bin(mp, |mp| bin(mp, k(2.0), TIMES, cx), MINUS, cx),
            MINUS,
            cx
        ));
        push!({
            bin(mp, px(2.0), ROTATED_BY, k(90.0));
            mp.do_unary(X_PART);
        });
        push!(bin(
            mp,
            |mp| {
                bin(mp, px(2.0), ROTATED_BY, k(90.0));
                mp.do_unary(Y_PART);
            },
            EQUAL_TO,
            cx
        ));
        push!(bin(mp, cx, LESS_THAN, |mp| bin(mp, cx, PLUS, k(1.0))));
        push!(bin(
            mp,
            |mp| {
                bin(mp, cx, TIMES, |mp| big(mp, &[1.0, 2.0]));
                mp.do_unary(Y_PART);
            },
            MINUS,
            |mp| bin(mp, k(2.0), TIMES, cx)
        ));
        push!(bin(
            mp,
            |mp| {
                bin(mp, px(2.0), OVER, k(2.0));
                mp.do_unary(X_PART);
                bin(mp, |_| {}, TIMES, k(2.0));
            },
            MINUS,
            cx
        ));
        push!(bin(
            mp,
            |mp| {
                cx(mp);
                let (one, three) = (num(mp, 1.0), num(mp, 3.0));
                mp.frac_mult(one, three);
                bin(mp, |_| {}, TIMES, k(3.0));
            },
            MINUS,
            cx
        ));
        push!(bin(
            mp,
            |mp| bin(mp, px(2.0), TIMES, k(0.3)),
            MINUS,
            |mp| bin(mp, px(2.0), TIMES, k(0.3))
        ));
        push!(bin(
            mp,
            |mp| {
                bin(mp, px(1.0), TRANSFORMED_BY, |mp| {
                    bin(mp, identity, ROTATED_BY, k(30.0));
                    bin(mp, |_| {}, SHIFTED_BY, |mp| big(mp, &[1.0, 2.0]));
                })
            },
            MINUS,
            |mp| {
                bin(mp, px(1.0), ROTATED_BY, k(30.0));
                bin(mp, |_| {}, SHIFTED_BY, |mp| big(mp, &[1.0, 2.0]));
            }
        ));
        push!(bin(mp, px(7.0), EQUAL_TO, px(7.0)));
        push!(bin(
            mp,
            |mp| {
                cx(mp);
                mp.do_unary(MINUS);
            },
            PLUS,
            cx
        ));
        out
    }

    #[test]
    fn dependencies() {
        // observed with mpost 2.11 on testdata/ops_deps.mp, both number
        // systems
        let want = "3 0 -2 true true 0 0 0 (0,0) (0,0) true 0";
        for mode in [Mode::Scaled, Mode::Double] {
            let got = dependency_values(mode);
            check(&got, &want.split(' ').collect::<Vec<_>>().join("\n"));
        }
    }

    /// The current expression's path or pen, the expression made vacuous.
    fn take_knot(mp: &mut Mp) -> KnotId {
        let k = mp.cur_exp_knot();
        mp.cur_exp.ty = VACUOUS;
        k
    }

    /// `nullpicture` with `contour fullcircle scaled 10 withcolor (1,0,0)`
    /// and `doublepath (0,0)..(10,10)..(20,0) withpen pencircle scaled 2
    /// withcolor (0.1,0.2,0.3,0.4)` added.
    fn picture(mp: &mut Mp) {
        let h = mp.get_edge_header_node();
        mp.init_edges(h);
        bin(
            mp,
            |mp| {
                mp.do_nullary(PEN_CIRCLE);
                mp.do_unary(MAKE_PATH_OP);
            },
            SCALED_BY,
            |mp| known(mp, 10.0),
        );
        let c = take_knot(mp);
        let f = mp.new_fill_node(c);
        let one = num(mp, 1.0);
        let g = mp.grm(f);
        g.color_model = RGB_MODEL;
        g.red = one;
        let t = mp.obj_tail(h);
        mp.set_link(t, f);
        mp.ehm(h).obj_tail = f;
        let p = curve(mp, &[(0.0, 0.0), (10.0, 10.0), (20.0, 0.0)], false);
        let s = mp.new_stroked_node(p);
        bin(
            mp,
            |mp| mp.do_nullary(PEN_CIRCLE),
            SCALED_BY,
            |mp| known(mp, 2.0),
        );
        let pen = take_knot(mp);
        let cmyk = [0.1, 0.2, 0.3, 0.4].map(|v| num(mp, v));
        let g = mp.grm(s);
        g.pen_p = pen;
        g.color_model = CMYK_MODEL;
        g.red = cmyk[0];
        g.green = cmyk[1];
        g.blue = cmyk[2];
        g.black = cmyk[3];
        mp.set_link(f, s);
        mp.ehm(h).obj_tail = s;
        let v = mp.new_value();
        mp.flush_cur_exp(v);
        mp.cur_exp.ty = PICTURE_TYPE;
        mp.set_cur_exp_node(h);
    }

    fn picture_values(mode: Mode) -> Vec<String> {
        let mut mp = setup(mode);
        let mp = &mut mp;
        let mut out = Vec::new();
        let k = |v: f64| move |mp: &mut Mp| known(mp, v);
        let b2 = |x: f64, y: f64| move |mp: &mut Mp| big(mp, &[x, y]);
        for c in [
            LL_CORNER_OP,
            UR_CORNER_OP,
            LENGTH_OP,
            FILLED_OP,
            STROKED_OP,
            TEXTUAL_OP,
            RED_PART,
            COLOR_MODEL_PART,
            GREEN_PART,
            PATH_PART,
            PEN_PART,
            TEXT_PART,
            PRESCRIPT_PART,
            X_PART,
        ] {
            picture(mp);
            mp.do_unary(c);
            out.push(squeeze(&show(mp)));
        }
        macro_rules! un {
            ($c:expr, $e:expr) => {{
                $e(&mut *mp);
                mp.do_unary($c);
                out.push(squeeze(&show(mp)));
            }};
        }
        un!(LL_CORNER_OP, |mp: &mut Mp| bin(
            mp,
            picture,
            SHIFTED_BY,
            b2(1.0, 2.0)
        ));
        un!(UR_CORNER_OP, |mp: &mut Mp| bin(
            mp,
            picture,
            ROTATED_BY,
            k(90.0)
        ));
        un!(LL_CORNER_OP, |mp: &mut Mp| bin(
            mp,
            picture,
            SCALED_BY,
            k(2.0)
        ));
        un!(UR_CORNER_OP, |mp: &mut Mp| bin(
            mp,
            picture,
            SLANTED_BY,
            k(1.0)
        ));
        un!(LENGTH_OP, |mp: &mut Mp| bin(
            mp,
            picture,
            SHIFTED_BY,
            b2(1.0, 2.0)
        ));
        un!(LR_CORNER_OP, |mp: &mut Mp| bin(
            mp,
            picture,
            X_SCALED,
            k(-1.0)
        ));
        un!(UL_CORNER_OP, |mp: &mut Mp| {
            bin(mp, picture, Y_SCALED, k(-2.0));
            bin(mp, |_| {}, SHIFTED_BY, b2(3.0, 0.0));
        });
        un!(PATH_PART, |mp: &mut Mp| bin(
            mp,
            picture,
            Z_SCALED,
            b2(1.0, 1.0)
        ));
        for c in [LENGTH_OP, LL_CORNER_OP, PATH_PART, PEN_PART] {
            un!(c, |mp: &mut Mp| mp.do_nullary(NULL_PICTURE_CODE));
        }
        out
    }

    #[test]
    fn pictures_scaled() {
        let want = shown_values(include_str!("testdata/ops_pictures.mplog"));
        check(&picture_values(Mode::Scaled), &want.join("\n"));
    }

    #[test]
    fn pictures_double() {
        let want = shown_values(include_str!("testdata/ops_pictures_double.mplog"));
        check(&picture_values(Mode::Double), &want.join("\n"));
    }

    #[test]
    fn readfrom() {
        // observed with mpost 2.11: "first", "", "third", EOF, "first",
        // and "first" again after closefrom; EOF for a missing file.
        let path = std::env::temp_dir().join(format!("retex_mp_ops_{}.txt", std::process::id()));
        std::fs::write(&path, "first\n\nthird\n").unwrap();
        let name = path.to_str().unwrap().to_string();
        let mut mp = setup(Mode::Scaled);
        let read = |mp: &mut Mp, n: &str, c: u16| {
            string(mp, n);
            mp.do_unary(c);
            if mp.cur_exp.ty == STRING_TYPE {
                String::from_utf8_lossy(&mp.cur_exp_str()).into_owned()
            } else {
                type_string(mp.cur_exp.ty)
            }
        };
        let got: Vec<String> = [
            (name.as_str(), READ_FROM_OP),
            (&name, READ_FROM_OP),
            (&name, READ_FROM_OP),
            (&name, READ_FROM_OP),
            (&name, READ_FROM_OP),
            (&name, CLOSE_FROM_OP),
            (&name, READ_FROM_OP),
            ("/nonexistent/retex.txt", READ_FROM_OP),
        ]
        .iter()
        .map(|&(n, c)| read(&mut mp, n, c))
        .collect();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            got,
            [
                "first", "", "third", "\0", "first", "vacuous", "first", "\0"
            ]
        );
        assert_eq!(mp.in_open, crate::input::FILE_BOTTOM as usize);
    }
}
