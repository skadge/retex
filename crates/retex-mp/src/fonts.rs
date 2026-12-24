//! Font metric data: the TFM-oriented commands and the writing of a TFM
//! file at the end of a job (`mp.w`, "Writing font metric data"), and the
//! reading of TFM files for the bounding boxes of text (`mp.w`, "Reading
//! font metric data", and `tfmin.w`).
//!
//! The library keeps the TFM file it writes in memory: like the files of
//! `write`, it goes to [`Mp::written_files`], named after the job
//! (`jobname.tfm`).

use crate::Mp;
use crate::codes::*;
use crate::mp::*;
use crate::node::NodeId;
use crate::number::{Math, Number};

/// `no_tag`: a vanilla character.
pub const NO_TAG: i32 = 0;
/// `lig_tag`: the character has a ligature/kerning program.
pub const LIG_TAG: i32 = 1;
/// `list_tag`: the character has a successor in a charlist.
pub const LIST_TAG: i32 = 2;
/// `ext_tag`: the character is extensible.
pub const EXT_TAG: i32 = 3;

/// `stop_flag`: `STOP` in a lig/kern program.
const STOP_FLAG: u8 = 128;
/// `kern_flag`: the op code of a kern step.
const KERN_FLAG_OP: i32 = 128;
/// `max_tfm_int`.
const MAX_TFM_INT: i32 = 32510;
/// `undefined_label`: an undefined local label.
const UNDEFINED_LABEL: i32 = MAX_TFM_INT;
/// `TFM_ITEMS`.
const TFM_ITEMS: usize = 257;
/// `three_bytes`: 2^24.
const THREE_BYTES: i64 = 0o100000000;
/// `max_integer`.
const MAX_INTEGER: i32 = 0x7FFF_FFFF;

/// `char_list_code`.
const CHAR_LIST_CODE: i32 = 0;
/// `lig_table_code`.
const LIG_TABLE_CODE: i32 = 1;
/// `extensible_code`.
const EXTENSIBLE_CODE: i32 = 2;
/// `header_byte_code`.
const HEADER_BYTE_CODE: i32 = 3;

/// `null_font`: the font with no characters.
pub const NULL_FONT: i32 = 0;

/// A font read from a TFM file (its entries in `font_info` and the
/// arrays indexed by `font_number`).
#[derive(Clone, Debug, Default)]
pub struct Font {
    /// `font_name`: the name given to `infont`.
    pub name: Vec<u8>,
    /// `font_ps_name`: the PostScript name.
    pub ps_name: Vec<u8>,
    /// `font_enc_name`: the encoding name, if any.
    pub enc_name: Option<Vec<u8>>,
    /// `font_ps_name_fixed`.
    pub ps_name_fixed: bool,
    /// `font_dsize`: 16 times the design size in PostScript points.
    pub dsize: i32,
    /// `font_bc`: the first character code.
    pub bc: i32,
    /// `font_ec`: the last character code.
    pub ec: i32,
    /// `font_sizes`.
    pub sizes: NodeId,
    /// The `char_info` words from `bc` on: width, height and depth
    /// indices (`b0`, `b1`, `b2`).
    pub char_info: Vec<[u8; 3]>,
    /// The width, height and depth tables, one after the other (scaled
    /// PostScript points).
    pub dims: Vec<i32>,
    /// `height_base`, relative to the width table.
    pub height_base: usize,
    /// `depth_base`, relative to the width table.
    pub depth_base: usize,
}

impl Font {
    /// `char_mp_info(f,c)`: the `char_info` word of `c`, or zeros.
    pub(crate) fn info(&self, c: i32) -> [u8; 3] {
        if c < self.bc || c > self.ec {
            return [0; 3];
        }
        self.char_info
            .get((c - self.bc) as usize)
            .copied()
            .unwrap_or([0; 3])
    }

    fn dim(&self, i: usize) -> i32 {
        self.dims.get(i).copied().unwrap_or(0)
    }

    /// `char_width(f,cc)`.
    pub(crate) fn char_width(&self, cc: [u8; 3]) -> i32 {
        self.dim(cc[0] as usize)
    }

    /// `char_height(f,cc)`.
    pub(crate) fn char_height(&self, cc: [u8; 3]) -> i32 {
        self.dim(self.height_base + cc[1] as usize)
    }

    /// `char_depth(f,cc)`.
    pub(crate) fn char_depth(&self, cc: [u8; 3]) -> i32 {
        self.dim(self.depth_base + cc[2] as usize)
    }
}

/// The globals of the font metric parts of `mp.w`.
#[derive(Clone, Debug)]
pub struct State {
    /// The fonts read so far, by `font_number` (`last_fnum` is the last).
    pub fonts: Vec<Font>,
    /// `bc`: the smallest character code shipped out.
    pub bc: i32,
    /// `ec`: the largest.
    pub ec: i32,
    /// `tfm_width`: the `charwd` values (value nodes).
    pub tfm_width: [NodeId; TFM_ITEMS],
    /// `tfm_height`.
    pub tfm_height: [NodeId; TFM_ITEMS],
    /// `tfm_depth`.
    pub tfm_depth: [NodeId; TFM_ITEMS],
    /// `tfm_ital_corr`.
    pub tfm_ital_corr: [NodeId; TFM_ITEMS],
    /// `char_exists`: has this code been shipped out?
    pub char_exists: [bool; TFM_ITEMS],
    /// `char_tag`: the `remainder` category.
    pub char_tag: [i32; TFM_ITEMS],
    /// `char_remainder`: the `remainder` byte.
    pub char_remainder: [i32; TFM_ITEMS],
    /// `header_byte`: the bytes of the TFM header.
    pub header_byte: Vec<u8>,
    /// `header_last`: the last initialized header byte.
    pub header_last: i32,
    /// `lig_kern`: the ligature/kern table.
    pub lig_kern: Vec<[u8; 4]>,
    /// `nl`: the number of ligature/kern steps so far.
    pub nl: i32,
    /// `kern`: the distinct kerning amounts.
    pub kern: Vec<Number>,
    /// `nk`.
    pub nk: i32,
    /// `exten`: the extensible character recipes.
    pub exten: [[u8; 4]; TFM_ITEMS],
    /// `ne`.
    pub ne: i32,
    /// `param`: the `fontdimen` parameters (from 1).
    pub param: Vec<Number>,
    /// `np`: the largest parameter specified so far.
    pub np: i32,
    /// `nw`, `nh`, `nd`, `ni`: the sizes of the dimension subtables.
    pub nw: i32,
    /// `nh`.
    pub nh: i32,
    /// `nd`.
    pub nd: i32,
    /// `ni`.
    pub ni: i32,
    /// `skip_table`: the local label status.
    pub skip_table: [i32; TFM_ITEMS],
    /// `lk_started`: has there been a lig/kern step in this command?
    pub lk_started: bool,
    /// `bchar`: the right boundary character.
    pub bchar: i32,
    /// `bch_label`: the left boundary starting location.
    pub bch_label: i32,
    /// `ll`: a register of lig/kern processing.
    pub ll: i32,
    /// `lll`.
    pub lll: i32,
    /// `label_loc`: the lig/kern starting addresses.
    pub label_loc: [i32; TFM_ITEMS],
    /// `label_char`: the characters of `label_loc`.
    pub label_char: [u8; TFM_ITEMS],
    /// `label_ptr`: the highest position occupied in `label_loc`.
    pub label_ptr: usize,
    /// `perturbation`: the quantity related to TFM rounding.
    pub perturbation: Number,
    /// `excess`: the list is this much too long.
    pub excess: i32,
    /// `dimen_head`: the lists of TFM dimensions.
    pub dimen_head: [NodeId; 5],
    /// `max_tfm_dimen`: the bound on widths, heights, kerns, etc.
    pub max_tfm_dimen: Number,
    /// `tfm_changed`: the number of entries that were out of bounds.
    pub tfm_changed: i32,
}

impl State {
    /// The initial state, in the number system of `math`
    /// (`@<Set initial values@>`).
    pub(crate) fn new(math: &Math) -> State {
        let z = math.zero();
        let nullfont = Font {
            name: b"nullfont".to_vec(),
            bc: 1,
            ec: 0,
            ..Font::default()
        };
        let mut label_loc = [0; TFM_ITEMS];
        label_loc[0] = -1;
        State {
            fonts: vec![nullfont],
            bc: 255,
            ec: 0,
            tfm_width: [NodeId::NULL; TFM_ITEMS],
            tfm_height: [NodeId::NULL; TFM_ITEMS],
            tfm_depth: [NodeId::NULL; TFM_ITEMS],
            tfm_ital_corr: [NodeId::NULL; TFM_ITEMS],
            char_exists: [false; TFM_ITEMS],
            char_tag: [NO_TAG; TFM_ITEMS],
            char_remainder: [0; TFM_ITEMS],
            header_byte: vec![0; 128],
            header_last: 7,
            lig_kern: Vec::new(),
            nl: 0,
            kern: Vec::new(),
            nk: 0,
            exten: [[0; 4]; TFM_ITEMS],
            ne: 0,
            param: Vec::new(),
            np: 0,
            nw: 0,
            nh: 0,
            nd: 0,
            ni: 0,
            skip_table: [UNDEFINED_LABEL; TFM_ITEMS],
            lk_started: false,
            bchar: 0,
            bch_label: UNDEFINED_LABEL,
            ll: 0,
            lll: 0,
            label_loc,
            label_char: [0; TFM_ITEMS],
            label_ptr: 0,
            perturbation: z,
            excess: 0,
            dimen_head: [NodeId::NULL; 5],
            max_tfm_dimen: z,
            tfm_changed: 0,
        }
    }

    /// The lig/kern step `i`, the table growing as needed.
    fn lk(&mut self, i: i32) -> &mut [u8; 4] {
        let i = i as usize;
        if self.lig_kern.len() <= i {
            self.lig_kern.resize(i + 1, [0; 4]);
        }
        &mut self.lig_kern[i]
    }

    /// `skip_byte(i)`.
    fn skip_byte(&self, i: i32) -> u8 {
        self.lig_kern.get(i as usize).map_or(0, |s| s[0])
    }
}

/// The bytes of a TFM file being read (`tfget`).
struct TfmIn<'a> {
    data: &'a [u8],
    pos: usize,
}

impl TfmIn<'_> {
    /// `tfget`: the next byte, `None` at the end of the file.
    fn get(&mut self) -> Option<i32> {
        let b = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(b as i32)
    }

    /// `tfget; read_two`: `None` if the first byte exceeds 127.
    fn two(&mut self) -> Option<i32> {
        let a = self.get()?;
        if a > 127 {
            return None;
        }
        Some(a * 0o400 + self.get()?)
    }

    /// `tf_ignore`.
    fn ignore(&mut self, n: i32) -> Option<()> {
        for _ in 0..n {
            self.get()?;
        }
        Some(())
    }
}

impl Mp {
    /// `@<Initialize table entries@>` of the font metric parts: `inf_val`,
    /// `zero_val`, and the initial `boundarychar`.
    pub(crate) fn init_tfm_tables(&mut self) {
        self.inf_val = self.get_value_node();
        let f4 = self.math.c.fraction_four_t;
        self.set_value_number(self.inf_val, f4);
        self.zero_val = self.get_value_node();
        let z = self.math.zero();
        self.set_value_number(self.zero_val, z);
        let u = self.math.c.unity_t;
        self.set_internal(BOUNDARY_CHAR, u.negate());
    }

    /// `mp_tfm_check`: the value of internal `m` in a value node, reduced
    /// if it is enormous.
    fn tfm_check(&mut self, m: u16) -> NodeId {
        let p = self.get_value_node();
        let absm = self.internal_value(m).abs();
        if absm.greaterequal(self.math.c.fraction_half_t) {
            let name = String::from_utf8_lossy(&self.internal[m as usize].name).into_owned();
            let msg = format!("Enormous {name} has been reduced");
            self.back_error(
                &msg,
                &["Font metric dimensions must be less than 2048pt."],
                true,
            );
            self.get_x_next();
            let h = self.math.c.fraction_half_t;
            let v = if self.internal_value(m).positive() {
                h.add_scaled(-1)
            } else {
                h.negate().add_scaled(1)
            };
            self.set_value_number(p, v);
        } else {
            let v = self.internal_value(m);
            self.set_value_number(p, v);
        }
        p
    }

    /// `@<Store the width information for character code~|c|@>`, as
    /// `shipout` does for `charcode` `c` (0 to 255).
    pub fn store_width_info(&mut self, c: i32) {
        let cu = c as usize;
        let t = &mut self.tfm;
        if c < t.bc {
            t.bc = c;
        }
        if c > t.ec {
            t.ec = c;
        }
        t.char_exists[cu] = true;
        let old = self.tfm.tfm_width[cu];
        self.free_value_node(old);
        self.tfm.tfm_width[cu] = self.tfm_check(CHAR_WD);
        let old = self.tfm.tfm_height[cu];
        self.free_value_node(old);
        self.tfm.tfm_height[cu] = self.tfm_check(CHAR_HT);
        let old = self.tfm.tfm_depth[cu];
        self.free_value_node(old);
        self.tfm.tfm_depth[cu] = self.tfm_check(CHAR_DP);
        let old = self.tfm.tfm_ital_corr[cu];
        self.free_value_node(old);
        self.tfm.tfm_ital_corr[cu] = self.tfm_check(CHAR_IC);
    }

    /// `mp_get_code`: scans a character code value.
    fn get_code(&mut self) -> i32 {
        self.get_x_next();
        self.scan_expression();
        if self.cur_exp.ty == KNOWN {
            let c = self.cur_exp_value_number().round_unscaled();
            if (0..256).contains(&c) {
                return c;
            }
        } else if self.cur_exp.ty == STRING_TYPE {
            let s = self.cur_exp_str();
            if s.len() == 1 {
                return s[0] as i32;
            }
        }
        self.disp_err(NodeId::NULL);
        let v = self.new_value();
        self.back_error(
            "Invalid code has been replaced by 0",
            &[
                "I was looking for a number between 0 and 255, or for a",
                "string of length 1. Didn't find it; will use 0 instead.",
            ],
            true,
        );
        self.get_x_next();
        self.flush_cur_exp(v);
        0
    }

    /// `mp_set_tag`.
    fn set_tag(&mut self, c: i32, t: i32, r: i32) {
        let cu = c as usize;
        if self.tfm.char_tag[cu] == NO_TAG {
            self.tfm.char_tag[cu] = t;
            self.tfm.char_remainder[cu] = r;
            if t == LIG_TAG {
                self.tfm.label_ptr += 1;
                let lp = self.tfm.label_ptr;
                self.tfm.label_loc[lp] = r;
                self.tfm.label_char[lp] = c as u8;
            }
        } else {
            // Complain about a character tag conflict.
            let xtra = match self.tfm.char_tag[cu] {
                LIG_TAG => "in a ligtable",
                LIST_TAG => "in a charlist",
                EXT_TAG => "extensible",
                _ => "",
            };
            let msg = if c > b' ' as i32 && c < 127 {
                format!("Character {} is already {xtra}", c as u8 as char)
            } else if c == 256 {
                format!("Character || is already {xtra}")
            } else {
                format!("Character code {c} is already {xtra}")
            };
            self.back_error(
                &msg,
                &[
                    "It's not legal to label a character more than once.",
                    "So I'll not change anything just now.",
                ],
                true,
            );
            self.get_x_next();
        }
    }

    /// `mp_do_tfm_command`: `charlist`, `ligtable`, `extensible`,
    /// `headerbyte` and `fontdimen`.
    pub(crate) fn do_tfm_command(&mut self) {
        match self.cur_mod() {
            CHAR_LIST_CODE => {
                let mut c = self.get_code();
                while self.cur_cmd == COLON {
                    let cc = self.get_code();
                    self.set_tag(c, LIST_TAG, cc);
                    c = cc;
                }
            }
            LIG_TABLE_CODE => self.store_lig_kern_steps(),
            EXTENSIBLE_CODE => self.define_extensible_recipe(),
            c => {
                // `header_byte_code` and `font_dimen_code`.
                self.get_x_next();
                self.scan_expression();
                if self.cur_exp.ty != KNOWN
                    || self.cur_exp_value_number().less(self.math.c.half_unit_t)
                {
                    self.disp_err(NodeId::NULL);
                    self.back_error(
                        "Improper location",
                        &[
                            "I was looking for a known, positive number.",
                            "For safety's sake I'll ignore the present command.",
                        ],
                        true,
                    );
                    self.get_x_next();
                } else {
                    let j = self.cur_exp_value_number().round_unscaled();
                    if self.cur_cmd != COLON {
                        self.back_error(
                            "Missing `:' has been inserted",
                            &["A colon should follow a headerbyte or fontinfo location."],
                            true,
                        );
                    }
                    if c == HEADER_BYTE_CODE {
                        self.store_header_bytes(j);
                    } else {
                        self.store_font_dimens(j);
                    }
                }
            }
        }
    }

    /// `cancel_skips`.
    fn cancel_skips(&mut self, a: i32) {
        self.tfm.ll = a;
        loop {
            let ll = self.tfm.ll;
            self.tfm.lll = self.tfm.skip_byte(ll) as i32;
            self.tfm.lk(ll)[0] = STOP_FLAG;
            self.tfm.ll = ll - self.tfm.lll;
            if self.tfm.lll == 0 {
                break;
            }
        }
    }

    /// `skip_error`.
    fn skip_error(&mut self, a: i32) {
        self.error(
            "Too far to skip",
            &["At most 127 lig/kern steps can separate skipto1 from 1::."],
            true,
        );
        self.cancel_skips(a);
    }

    /// `@<Store a list of ligature/kern steps@>`.
    fn store_lig_kern_steps(&mut self) {
        self.tfm.lk_started = false;
        loop {
            // `CONTINUE:`
            self.get_x_next();
            if self.cur_cmd == SKIP_TO && self.tfm.lk_started {
                // Process a `skip_to` command and `goto done`.
                let c = self.get_code() as usize;
                let nl = self.tfm.nl;
                if nl - self.tfm.skip_table[c] > 128 {
                    let s = self.tfm.skip_table[c];
                    self.skip_error(s);
                    self.tfm.skip_table[c] = UNDEFINED_LABEL;
                }
                let s = self.tfm.skip_table[c];
                self.tfm.lk(nl - 1)[0] = if s == UNDEFINED_LABEL {
                    0
                } else {
                    (nl - s - 1) as u8
                };
                self.tfm.skip_table[c] = nl - 1;
                return;
            }
            let c = if self.cur_cmd == BCHAR_LABEL {
                self.cur_cmd = COLON;
                256
            } else {
                self.back_input();
                self.get_code()
            };
            if self.cur_cmd == COLON || self.cur_cmd == DOUBLE_COLON {
                // Record a label in a lig/kern subprogram and `goto
                // continue`.
                let cu = c as usize;
                let nl = self.tfm.nl;
                if self.cur_cmd == COLON {
                    if c == 256 {
                        self.tfm.bch_label = nl;
                    } else {
                        self.set_tag(c, LIG_TAG, nl);
                    }
                } else if self.tfm.skip_table[cu] < UNDEFINED_LABEL {
                    self.tfm.ll = self.tfm.skip_table[cu];
                    self.tfm.skip_table[cu] = UNDEFINED_LABEL;
                    loop {
                        let ll = self.tfm.ll;
                        self.tfm.lll = self.tfm.skip_byte(ll) as i32;
                        if nl - ll > 128 {
                            self.skip_error(ll);
                            break;
                        }
                        self.tfm.lk(ll)[0] = (nl - ll - 1) as u8;
                        self.tfm.ll = ll - self.tfm.lll;
                        if self.tfm.lll == 0 {
                            break;
                        }
                    }
                }
                continue;
            }
            let nl = self.tfm.nl;
            if self.cur_cmd == LIG_KERN_TOKEN {
                self.compile_lig_kern(c);
            } else {
                self.back_error(
                    "Illegal ligtable step",
                    &["I was looking for `=:' or `kern' here."],
                    true,
                );
                // An unconditional stop.
                *self.tfm.lk(nl) = [STOP_FLAG + 1, 0, 0, 0];
            }
            if self.tfm.nl == MAX_TFM_INT {
                self.fatal_error("ligtable too large");
            }
            self.tfm.nl += 1;
            if self.cur_cmd == COMMA {
                continue;
            }
            let nl = self.tfm.nl;
            if self.tfm.skip_byte(nl - 1) < STOP_FLAG {
                self.tfm.lk(nl - 1)[0] = STOP_FLAG;
            }
            return;
        }
    }

    /// `@<Compile a ligature/kern command@>`.
    fn compile_lig_kern(&mut self, c: i32) {
        let nl = self.tfm.nl;
        {
            let s = self.tfm.lk(nl);
            s[1] = c as u8;
            s[0] = 0;
        }
        let m = self.cur_mod();
        if m < 128 {
            // A ligature op.
            self.tfm.lk(nl)[2] = m as u8;
            let r = self.get_code();
            self.tfm.lk(nl)[3] = r as u8;
        } else {
            self.get_x_next();
            self.scan_expression();
            if self.cur_exp.ty != KNOWN {
                self.disp_err(NodeId::NULL);
                let v = self.new_value();
                self.back_error(
                    "Improper kern",
                    &[
                        "The amount of kern should be a known numeric value.",
                        "I'm zeroing this one. Proceed, with fingers crossed.",
                    ],
                    true,
                );
                self.get_x_next();
                self.flush_cur_exp(v);
            }
            let x = self.cur_exp_value_number();
            let nk = self.tfm.nk as usize;
            if self.tfm.kern.len() <= nk {
                self.tfm.kern.resize(nk + 1, x);
            }
            self.tfm.kern[nk] = x;
            let mut k = 0;
            while !self.tfm.kern[k].equal(x) {
                k += 1;
            }
            if k == nk {
                if self.tfm.nk == MAX_TFM_INT {
                    self.fatal_error("too many TFM kerns");
                }
                self.tfm.nk += 1;
            }
            let s = self.tfm.lk(nl);
            s[2] = (KERN_FLAG_OP + (k as i32 / 256)) as u8;
            s[3] = (k % 256) as u8;
        }
        self.tfm.lk_started = true;
    }

    /// `missing_extensible_punctuation`.
    fn missing_extensible_punctuation(&mut self, a: &str) {
        let msg = format!("Missing {a} has been inserted");
        self.back_error(&msg, &["I'm processing `extensible c: t,m,b,r'."], true);
    }

    /// `@<Define an extensible recipe@>`.
    fn define_extensible_recipe(&mut self) {
        if self.tfm.ne == 256 {
            self.fatal_error("too many extensible recipes");
        }
        let c = self.get_code();
        let ne = self.tfm.ne;
        self.set_tag(c, EXT_TAG, ne);
        let ne = ne as usize;
        if self.cur_cmd != COLON {
            self.missing_extensible_punctuation(":");
        }
        self.tfm.exten[ne][0] = self.get_code() as u8;
        for i in 1..4 {
            if self.cur_cmd != COMMA {
                self.missing_extensible_punctuation(",");
            }
            self.tfm.exten[ne][i] = self.get_code() as u8;
        }
        self.tfm.ne += 1;
    }

    /// `@<Store a list of header bytes@>`, from location `j`.
    fn store_header_bytes(&mut self, j: i32) {
        let mut j = j - 1;
        if self.tfm.header_last < j {
            self.tfm.header_last = j;
        }
        loop {
            let size = self.tfm.header_byte.len();
            if j as usize >= size {
                let l = (size + size / 4).max(j as usize + 1);
                self.tfm.header_byte.resize(l, 0);
            }
            let b = self.get_code();
            self.tfm.header_byte[j as usize] = b as u8;
            if self.tfm.header_last < j {
                self.tfm.header_last += 1;
            }
            j += 1;
            if self.cur_cmd != COMMA {
                break;
            }
        }
    }

    /// `@<Store a list of font dimensions@>`, from parameter `j`.
    fn store_font_dimens(&mut self, j: i32) {
        let mut j = j;
        loop {
            if j > MAX_TFM_INT {
                self.fatal_error("too many fontdimens");
            }
            let z = self.math.zero();
            if self.tfm.param.len() <= j as usize {
                self.tfm.param.resize(j as usize + 1, z);
            }
            while j > self.tfm.np {
                self.tfm.np += 1;
                let np = self.tfm.np as usize;
                self.tfm.param[np] = z;
            }
            self.get_x_next();
            self.scan_expression();
            if self.cur_exp.ty != KNOWN {
                self.disp_err(NodeId::NULL);
                let v = self.new_value();
                self.back_error(
                    "Improper font parameter",
                    &["I'm zeroing this one. Proceed, with fingers crossed."],
                    true,
                );
                self.get_x_next();
                self.flush_cur_exp(v);
            }
            self.tfm.param[j as usize] = self.cur_exp_value_number();
            j += 1;
            if self.cur_cmd != COMMA {
                break;
            }
        }
    }

    // ------------------------------------------------------------------
    // Writing the TFM file.

    /// `clear_the_list`.
    fn clear_the_list(&mut self) {
        let iv = self.inf_val;
        self.set_link(self.temp_head, iv);
    }

    /// `mp_sort_in`: the node of value `v` in the sorted list, inserted if
    /// needed.
    fn sort_in(&mut self, v: Number) -> NodeId {
        let mut p = self.temp_head;
        let mut q;
        loop {
            q = self.link(p);
            if v.lessequal(self.value_number(q)) {
                break;
            }
            p = q;
        }
        if v.less(self.value_number(q)) {
            let r = self.get_value_node();
            self.set_value_number(r, v);
            self.set_link(r, q);
            self.set_link(p, r);
        }
        self.link(p)
    }

    /// `mp_min_cover`: the minimum number of intervals of width `d` that
    /// cover the current list.
    fn min_cover(&mut self, d: Number) -> i32 {
        let mut m = 0;
        let mut p = self.link(self.temp_head);
        self.tfm.perturbation = self.math.c.inf_t;
        while p != self.inf_val {
            m += 1;
            let l = self.value_number(p);
            loop {
                p = self.link(p);
                if !self.value_number(p).lessequal(l + d) {
                    break;
                }
            }
            let test = self.value_number(p) - l;
            if test.less(self.tfm.perturbation) {
                self.tfm.perturbation = test;
            }
        }
        m
    }

    /// `mp_threshold`: the smallest `d` such that the list can be covered
    /// with `m` intervals of width `d`.
    fn threshold(&mut self, m: i32) -> Number {
        let z = self.math.zero();
        self.tfm.excess = self.min_cover(z) - m;
        if self.tfm.excess <= 0 {
            z
        } else {
            let mut d;
            loop {
                d = self.tfm.perturbation;
                if self.min_cover(d + d) <= m {
                    break;
                }
            }
            while self.min_cover(d) > m {
                d = self.tfm.perturbation;
            }
            d
        }
    }

    /// `mp_skimp`: reduces the current list to at most `m` entries.
    fn skimp(&mut self, m: i32) -> i32 {
        let mut d = self.threshold(m);
        self.tfm.perturbation = self.math.zero();
        let mut q = self.temp_head;
        let mut m = 0;
        let mut p = self.link(self.temp_head);
        while p != self.inf_val {
            m += 1;
            let l = self.value_number(p);
            self.set_indep_value(p, m);
            let mut l_d = l + d;
            if self.value_number(self.link(p)).lessequal(l_d) {
                // Replace an interval of values by its midpoint.
                loop {
                    p = self.link(p);
                    self.set_indep_value(p, m);
                    self.tfm.excess -= 1;
                    if self.tfm.excess == 0 {
                        l_d = l;
                        d = self.math.zero();
                    }
                    if !self.value_number(self.link(p)).lessequal(l_d) {
                        break;
                    }
                }
                let v = l + (self.value_number(p) - l).halfp();
                let test = self.value_number(p) - v;
                if test.greater(self.tfm.perturbation) {
                    self.tfm.perturbation = test;
                }
                let mut r = q;
                loop {
                    r = self.link(r);
                    self.set_value_number(r, v);
                    if r == p {
                        break;
                    }
                }
                self.set_link(q, p);
            }
            q = p;
            p = self.link(p);
        }
        m
    }

    /// `mp_tfm_warning`.
    fn tfm_warning(&mut self, m: u16) {
        self.print_nl("(some ");
        let name = self.internal[m as usize].name.clone();
        self.print_str(&name);
        self.print(" values had to be adjusted by as much as ");
        let p = self.tfm.perturbation;
        self.print_number(p);
        self.print("pt)");
    }

    /// `@<Massage the \.{TFM} widths@>`.
    fn massage_tfm_widths(&mut self) {
        self.clear_the_list();
        for k in self.tfm.bc..=self.tfm.ec {
            let k = k as usize;
            if self.tfm.char_exists[k] {
                let v = self.value_number(self.tfm.tfm_width[k]);
                self.tfm.tfm_width[k] = self.sort_in(v);
            }
        }
        self.tfm.nw = self.skimp(255) + 1;
        self.tfm.dimen_head[1] = self.link(self.temp_head);
        if self
            .tfm
            .perturbation
            .greaterequal(self.math.c.tfm_warn_threshold_t)
        {
            self.tfm_warning(CHAR_WD);
        }
    }

    /// One list of `@<Massage the \.{TFM} heights, depths, and italic
    /// corrections@>`: the dimension `which` (2, 3 or 4) of internal `m`.
    fn massage_tfm_dimens(&mut self, which: usize, m: u16, max: i32) {
        fn table(t: &mut State, which: usize) -> &mut [NodeId; TFM_ITEMS] {
            match which {
                2 => &mut t.tfm_height,
                3 => &mut t.tfm_depth,
                _ => &mut t.tfm_ital_corr,
            }
        }
        self.clear_the_list();
        for k in self.tfm.bc..=self.tfm.ec {
            let k = k as usize;
            if self.tfm.char_exists[k] {
                let p = table(&mut self.tfm, which)[k];
                let v = self.value_number(p);
                let n = if v.is_zero() {
                    self.zero_val
                } else {
                    self.sort_in(v)
                };
                table(&mut self.tfm, which)[k] = n;
            }
        }
        let n = self.skimp(max) + 1;
        match which {
            2 => self.tfm.nh = n,
            3 => self.tfm.nd = n,
            _ => self.tfm.ni = n,
        }
        self.tfm.dimen_head[which] = self.link(self.temp_head);
        if self
            .tfm
            .perturbation
            .greaterequal(self.math.c.tfm_warn_threshold_t)
        {
            self.tfm_warning(m);
        }
    }

    /// `mp_fix_design_size`.
    fn fix_design_size(&mut self) {
        let mut d = self.internal_value(DESIGN_SIZE);
        if d.less(self.math.c.unity_t) || d.greaterequal(self.math.c.fraction_half_t) {
            if !d.is_zero() {
                self.print_nl("(illegal design size has been changed to 128pt)");
            }
            d = self.math.from_scaled(0o40000000);
            self.set_internal(DESIGN_SIZE, d);
        }
        let h = &mut self.tfm.header_byte;
        if h[4] == 0 && h[5] == 0 && h[6] == 0 && h[7] == 0 {
            let dd = d.to_scaled();
            h[4] = (dd / 0o4000000) as u8;
            h[5] = ((dd / 4096) % 256) as u8;
            h[6] = ((dd / 16) % 256) as u8;
            h[7] = ((dd % 16) * 16) as u8;
        }
        // `max_tfm_dimen = 16*designsize - 1 - designsize/2^21`.
        let ds = self.internal_value(DESIGN_SIZE);
        let secondpart = ds.divide_int(0o10000000);
        self.tfm.max_tfm_dimen = ds.multiply_int(16).add_scaled(-1) - secondpart;
        if self
            .tfm
            .max_tfm_dimen
            .greaterequal(self.math.c.fraction_half_t)
        {
            self.tfm.max_tfm_dimen = self.math.c.fraction_half_t.add_scaled(-1);
        }
    }

    /// `mp_dimen_out`: `x` as a `fix_word` relative to the design size.
    fn dimen_out(&mut self, x_orig: Number) -> i32 {
        let mut x = x_orig;
        if x.abs().greater(self.tfm.max_tfm_dimen) {
            self.tfm.tfm_changed += 1;
            x = if x.positive() {
                self.tfm.max_tfm_dimen
            } else {
                self.tfm.max_tfm_dimen.negate()
            };
        }
        let ds = self.internal_value(DESIGN_SIZE);
        let x = self.math.make_scaled(x.multiply_int(16), ds);
        x.to_scaled()
    }

    /// `mp_fix_check_sum`.
    fn fix_check_sum(&mut self) {
        let h = &self.tfm.header_byte;
        if h[0] == 0 && h[1] == 0 && h[2] == 0 && h[3] == 0 {
            // Compute a check sum in `(b1,b2,b3,b4)`.
            let (bc, ec) = (self.tfm.bc, self.tfm.ec);
            let (mut b1, mut b2, mut b3, mut b4) = (bc as u8, ec as u8, bc as u8, ec as u8);
            self.tfm.tfm_changed = 0;
            for k in bc..=ec {
                if self.tfm.char_exists[k as usize] {
                    let w = self.value_number(self.tfm.tfm_width[k as usize]);
                    let x = self.dimen_out(w) as i64 + (k as i64 + 4) * 0o20000000;
                    b1 = ((b1 as i64 * 2 + x) % 255) as u8;
                    b2 = ((b2 as i64 * 2 + x) % 253) as u8;
                    b3 = ((b3 as i64 * 2 + x) % 251) as u8;
                    b4 = ((b4 as i64 * 2 + x) % 247) as u8;
                }
            }
            let h = &mut self.tfm.header_byte;
            h[0] = b1;
            h[1] = b2;
            h[2] = b3;
            h[3] = b4;
        }
    }

    /// `@<Do all the finishing work on the \.{TFM} file@>`, if
    /// `fontmaking` is positive.
    pub(crate) fn finish_tfm_work(&mut self) {
        if self.internal_value(FONTMAKING).positive() {
            self.massage_tfm_widths();
            self.fix_design_size();
            self.fix_check_sum();
            self.massage_tfm_dimens(2, CHAR_HT, 15);
            self.massage_tfm_dimens(3, CHAR_DP, 15);
            self.massage_tfm_dimens(4, CHAR_IC, 63);
            let z = self.math.zero();
            self.set_internal(FONTMAKING, z);
            self.finish_tfm_file();
        }
    }

    /// `@<Finish the \.{TFM} file@>`: the file goes to
    /// [`Mp::written_files`].
    fn finish_tfm_file(&mut self) {
        if self.job_name.is_none() {
            self.open_log_file();
        }
        self.pack_job_name(".tfm");
        let metric_file_name = self.name_of_file.clone();
        let mut out = TfmOut(Vec::new());

        // Output the subfile sizes and header bytes.
        let lh = (self.tfm.header_last + 4) / 4;
        if self.tfm.bc > self.tfm.ec {
            self.tfm.bc = 1;
        }
        let lk_offset = self.lig_kern_offset();
        let t = &self.tfm;
        out.two(
            6 + lh
                + (t.ec - t.bc + 1)
                + t.nw
                + t.nh
                + t.nd
                + t.ni
                + t.nl
                + lk_offset
                + t.nk
                + t.ne
                + t.np,
        );
        for x in [
            lh,
            t.bc,
            t.ec,
            t.nw,
            t.nh,
            t.nd,
            t.ni,
            t.nl + lk_offset,
            t.nk,
            t.ne,
            t.np,
        ] {
            out.two(x);
        }
        for k in 0..4 * lh as usize {
            out.out(t.header_byte.get(k).copied().unwrap_or(0) as i32);
        }

        // Output the character information bytes, then output the
        // dimensions themselves.
        for k in t.bc..=t.ec {
            let k = k as usize;
            if !t.char_exists[k] {
                out.four(0);
            } else {
                out.out(self.indep_value(t.tfm_width[k]));
                out.out(self.indep_value(t.tfm_height[k]) * 16 + self.indep_value(t.tfm_depth[k]));
                out.out(self.indep_value(t.tfm_ital_corr[k]) * 4 + t.char_tag[k]);
                out.out(t.char_remainder[k]);
            }
        }
        self.tfm.tfm_changed = 0;
        for k in 1..=4 {
            out.four(0);
            let mut p = self.tfm.dimen_head[k];
            while p != self.inf_val {
                let v = self.value_number(p);
                let d = self.dimen_out(v);
                out.four(d);
                p = self.link(p);
            }
        }

        // Output the ligature/kern program.
        for k in 0..=255 {
            if self.tfm.skip_table[k] < UNDEFINED_LABEL {
                self.print_nl("(local label ");
                self.print_int(k as i64);
                self.print(":: was missing)");
                let s = self.tfm.skip_table[k];
                self.cancel_skips(s);
            }
        }
        if self.tfm.lk_started {
            // `lk_offset=1` for the special `bchar`.
            out.out(255);
            out.out(self.tfm.bchar);
            out.two(0);
        } else {
            for _ in 1..=lk_offset {
                let t = &mut self.tfm;
                t.ll = t.label_loc[t.label_ptr];
                if t.bchar < 0 {
                    out.out(254);
                    out.out(0);
                } else {
                    out.out(255);
                    out.out(t.bchar);
                }
                out.two(t.ll + lk_offset);
                loop {
                    t.label_ptr -= 1;
                    if t.label_loc[t.label_ptr] < t.ll {
                        break;
                    }
                }
            }
        }
        for k in 0..self.tfm.nl {
            let s = *self.tfm.lk(k);
            out.qqqq(s);
        }
        for k in 0..self.tfm.nk as usize {
            let v = self.tfm.kern[k];
            let d = self.dimen_out(v);
            out.four(d);
        }

        // Output the extensible character recipes and the font metric
        // parameters.
        for k in 0..self.tfm.ne as usize {
            out.qqqq(self.tfm.exten[k]);
        }
        for k in 1..=self.tfm.np as usize {
            let v = self.tfm.param[k];
            if k == 1 {
                if v.abs().less(self.math.c.fraction_half_t) {
                    out.four(v.to_scaled().wrapping_mul(16));
                } else {
                    self.tfm.tfm_changed += 1;
                    out.four(if v.positive() {
                        MAX_INTEGER
                    } else {
                        -MAX_INTEGER
                    });
                }
            } else {
                let d = self.dimen_out(v);
                out.four(d);
            }
        }
        if self.tfm.tfm_changed > 0 {
            if self.tfm.tfm_changed == 1 {
                self.print_nl("(a font metric dimension");
            } else {
                self.print_nl("(");
                let n = self.tfm.tfm_changed;
                self.print_int(n as i64);
                self.print(" font metric dimensions");
            }
            self.print(" had to be decreased)");
        }

        if self.internal_value(TRACING_STATS).positive() {
            // Log the subfile sizes of the TFM file.
            self.log_out.extend_from_slice(b"\n ");
            if self.tfm.bch_label < UNDEFINED_LABEL {
                self.tfm.nl -= 1;
            }
            let t = &self.tfm;
            let s = format!(
                "\n(You used {}w,{}h,{}d,{}i,{}l,{}k,{}e,{}p metric file positions)",
                t.nw, t.nh, t.nd, t.ni, t.nl, t.nk, t.ne, t.np
            );
            self.log_out.extend_from_slice(s.as_bytes());
        }
        self.print_nl("Font metrics written on ");
        self.print(&metric_file_name);
        self.print_char(b'.');
        self.store_written_file(metric_file_name, out.0, crate::files::FILETYPE_METRICS);
    }

    /// `@<Compute the ligature/kern program offset and implant the left
    /// boundary label@>`: `lk_offset`.
    fn lig_kern_offset(&mut self) -> i32 {
        let bchar = self.internal_value(BOUNDARY_CHAR).round_unscaled();
        let t = &mut self.tfm;
        t.bchar = bchar;
        let mut lk_offset;
        if !(0..=255).contains(&t.bchar) {
            t.bchar = -1;
            t.lk_started = false;
            lk_offset = 0;
        } else {
            t.lk_started = true;
            lk_offset = 1;
        }
        // Find the minimum `lk_offset` and adjust all remainders.
        let mut k = t.label_ptr;
        if t.label_loc[k] + lk_offset > 255 {
            lk_offset = 0;
            // Location 0 can do double duty.
            t.lk_started = false;
            loop {
                t.char_remainder[t.label_char[k] as usize] = lk_offset;
                while t.label_loc[k - 1] == t.label_loc[k] {
                    k -= 1;
                    t.char_remainder[t.label_char[k] as usize] = lk_offset;
                }
                lk_offset += 1;
                k -= 1;
                // N.B.: `lk_offset=256` satisfies this when `k=0`.
                if lk_offset + t.label_loc[k] < 256 {
                    break;
                }
            }
        }
        if lk_offset > 0 {
            while k > 0 {
                t.char_remainder[t.label_char[k] as usize] += lk_offset;
                k -= 1;
            }
        }
        if t.bch_label < UNDEFINED_LABEL {
            let nl = t.nl;
            let b = t.bch_label + lk_offset;
            *t.lk(nl) = [255, 0, (b / 256) as u8, (b % 256) as u8];
            t.nl += 1;
        }
        lk_offset
    }

    // ------------------------------------------------------------------
    // Reading font metric data.

    /// `mp_read_font_info`: reads TFM file `fname`; the new font's number,
    /// or [`NULL_FONT`] after an error.
    pub(crate) fn read_font_info(&mut self, fname: &[u8]) -> i32 {
        // Open `tfm_infile` for input.
        self.str_scan_file(fname);
        if self.cur_ext.is_empty() {
            self.cur_ext = ".tfm".into();
        }
        let (n, a, e) = (
            self.cur_name.clone(),
            self.cur_area.clone(),
            self.cur_ext.clone(),
        );
        self.pack_file_name(&n, &a, &e);
        let name = self.name_of_file.clone();
        let data = self
            .host
            .find_file(&name, "r", crate::files::FILETYPE_METRICS)
            .and_then(|path| self.host.read_file(&path));
        let file_opened = data.is_some();
        let mut n = NULL_FONT;
        let ok = match &data {
            Some(d) => self.read_tfm_data(d, &mut n).is_some(),
            None => false,
        };
        if !ok {
            // Complain that the TFM file is bad.
            let msg = format!(
                "Font {} not usable: TFM file {}",
                String::from_utf8_lossy(fname),
                if file_opened { "is bad" } else { "not found" }
            );
            let msg: String = msg.chars().take(255).collect();
            self.error(
                &msg,
                &[
                    "I wasn't able to read the size data for this font so this",
                    "`infont' operation won't produce anything. If the font name",
                    if file_opened {
                        "is right, try asking an expert to fix the TFM file"
                    } else {
                        "is right, you might ask an expert to make a TFM file"
                    },
                ],
                true,
            );
        }
        if n != NULL_FONT {
            let f = &mut self.tfm.fonts[n as usize];
            f.ps_name = fname.to_vec();
            f.name = fname.to_vec();
        }
        n
    }

    /// `@<Read data from |tfm_infile|...@>`: `None` for `goto bad_tfm`.
    /// The font is allocated (`n` set) once the size fields are read.
    fn read_tfm_data(&mut self, data: &[u8], n: &mut i32) -> Option<()> {
        let mut tf = TfmIn { data, pos: 0 };
        // Read the TFM size fields.
        let lf = tf.two()?;
        let tfm_lh = tf.two()?;
        let bc = tf.two()?;
        let ec = tf.two()?;
        if bc > 1 + ec || ec > 255 {
            return None;
        }
        let nw = tf.two()?;
        let nh = tf.two()?;
        let nd = tf.two()?;
        let whd_size = (ec + 1 - bc) + nw + nh + nd;
        if lf < 6 + tfm_lh + whd_size {
            return None;
        }
        tf.ignore(10)?;
        // Use the size fields to allocate space for the font.
        self.tfm.fonts.push(Font {
            bc,
            ec,
            char_info: vec![[0; 3]; (ec + 1 - bc) as usize],
            dims: vec![0; (nw + nh + nd) as usize],
            height_base: nw as usize,
            depth_base: (nw + nh) as usize,
            ..Font::default()
        });
        *n = self.tfm.fonts.len() as i32 - 1;
        let fi = *n as usize;
        // Read the TFM header.
        if tfm_lh < 2 {
            return None;
        }
        tf.ignore(4)?;
        let mut z = tf.two()?;
        z = z * 0o400 + tf.get()?;
        z = z * 0o400 + tf.get()?; // now `z` is 16 times the design size
        // Times 72/72.27 2^28, to convert from TeX points.
        let dsize = crate::scaled::take_fraction(z, 267432584, &mut self.math.arith_error);
        self.tfm.fonts[fi].dsize = dsize;
        tf.ignore(4 * (tfm_lh - 2))?;
        // Read the character data and the width, height, and depth
        // tables.
        for i in 0..(ec + 1 - bc) as usize {
            let b0 = tf.get()? as u8;
            let h_and_d = tf.get()?;
            self.tfm.fonts[fi].char_info[i] = [b0, (h_and_d / 16) as u8, (h_and_d % 16) as u8];
            tf.get()?;
            tf.get()?;
        }
        for i in 0..(nw + nh + nd) as usize {
            // Read a four byte dimension, scale it by the design size.
            let mut d = tf.get()?;
            if d >= 0o200 {
                d -= 0o400;
            }
            d = d * 0o400 + tf.get()?;
            d = d * 0o400 + tf.get()?;
            d = d.wrapping_mul(0o400).wrapping_add(tf.get()?);
            self.tfm.fonts[fi].dims[i] =
                crate::scaled::take_fraction(d.wrapping_mul(16), dsize, &mut self.math.arith_error);
        }
        Some(())
    }

    /// `mp_find_font`: the number of font `f`, read if needed.
    pub(crate) fn find_font(&mut self, f: &[u8]) -> i32 {
        if let Some(n) = self.tfm.fonts.iter().position(|x| x.name == f) {
            return n as i32;
        }
        self.read_font_info(f)
    }

    /// `font_name[f]`.
    pub(crate) fn font_name(&self, f: i32) -> Vec<u8> {
        self.tfm.fonts[f as usize].name.clone()
    }

    /// `font_dsize[f]`: the design size of font `f`, scaled by 16.
    pub(crate) fn font_dsize(&self, f: i32) -> i32 {
        self.tfm.fonts[f as usize].dsize
    }

    /// `char_exists[c]`: whether character `c` has been shipped out.
    pub(crate) fn char_exists(&self, c: i32) -> bool {
        self.tfm.char_exists[c as usize]
    }

    /// `mp_get_char_dimension`: the width (`t` is `w`), height (`h`) or
    /// depth (`d`) of character `c` of the font named `fname`, in TeX
    /// points; 0 if the font has not been read or has no such character.
    pub fn get_char_dimension(&self, fname: &[u8], c: i32, t: u8) -> f64 {
        let f = match self.tfm.fonts.iter().position(|x| x.name == fname) {
            Some(f) if f != 0 => &self.tfm.fonts[f],
            _ => return 0.0,
        };
        let cc = f.info(c);
        if cc[0] == 0 {
            return 0.0;
        }
        let w = match t {
            b'w' => f.char_width(cc) as f64,
            b'h' => f.char_height(cc) as f64,
            b'd' => f.char_depth(cc) as f64,
            _ => -1.0,
        };
        w / 655.35 * (72.27 / 72.0)
    }

    /// `mp_lost_warning`: character `k` is not in font `f`.
    fn lost_warning(&mut self, f: i32, k: i32) {
        if self.internal_value(TRACING_LOST_CHARS).positive() {
            self.begin_diagnostic();
            if self.selector == LOG_ONLY {
                self.selector += 1;
            }
            self.print_nl("Missing character: There is no ");
            self.print_int(k as i64);
            self.print(" in font ");
            let name = self.font_name(f);
            self.print_str(&name);
            self.print_char(b'!');
            self.end_diagnostic(false);
        }
    }

    /// `mp_set_text_box`: the width, height and depth of text node `p`,
    /// from its font.
    pub(crate) fn set_text_box(&mut self, p: NodeId) {
        let minus_inf = self.math.c.inf_t.negate();
        let f = self.gr(p).font_n;
        let text = self
            .gr(p)
            .text_p
            .clone()
            .unwrap_or_else(|| (&b""[..]).into());
        let mut width = self.math.zero();
        let mut height = minus_inf;
        let mut depth = minus_inf;
        let (bc, ec) = {
            let ft = &self.tfm.fonts[f as usize];
            (ft.bc, ft.ec)
        };
        for &ch in text.iter() {
            let ch = ch as i32;
            if ch < bc || ch > ec {
                self.lost_warning(f, ch);
                continue;
            }
            let ft = &self.tfm.fonts[f as usize];
            let cc = ft.info(ch);
            if cc[0] == 0 {
                self.lost_warning(f, ch);
            } else {
                let (w, h, d) = (ft.char_width(cc), ft.char_height(cc), ft.char_depth(cc));
                width = self.math.from_scaled(width.to_scaled().wrapping_add(w));
                let h = self.math.from_scaled(h);
                let d = self.math.from_scaled(d);
                if h.greater(height) {
                    height = h;
                }
                if d.greater(depth) {
                    depth = d;
                }
            }
        }
        // Set the height and depth to zero if the bounding box is empty.
        if (height.equal(depth) && height.equal(minus_inf))
            || (height.to_scaled() as i64) < -(depth.to_scaled() as i64)
        {
            height = self.math.zero();
            depth = self.math.zero();
        }
        let g = self.grm(p);
        g.width = width;
        g.height = height;
        g.depth = depth;
    }
}

/// The bytes of the TFM file being written (`tfm_out` and friends).
struct TfmOut(Vec<u8>);

impl TfmOut {
    /// `tfm_out`: one byte.
    fn out(&mut self, a: i32) {
        self.0.push(a as u8);
    }

    /// `mp_tfm_two`.
    fn two(&mut self, x: i32) {
        self.out(x / 256);
        self.out(x % 256);
    }

    /// `mp_tfm_four`.
    fn four(&mut self, x: i32) {
        let mut x = x as i64;
        if x >= 0 {
            self.out((x / THREE_BYTES) as i32);
        } else {
            // Two's complement for negative values.
            x += 0o10000000000;
            x += 0o10000000000;
            self.out((x / THREE_BYTES) as i32 + 128);
        }
        x %= THREE_BYTES;
        self.out((x / 65536) as i32);
        x %= 65536;
        self.out((x / 0o400) as i32);
        self.out((x % 0o400) as i32);
    }

    /// `mp_tfm_qqqq`.
    fn qqqq(&mut self, x: [u8; 4]) {
        self.0.extend_from_slice(&x);
    }
}
