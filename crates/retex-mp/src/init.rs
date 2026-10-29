//! Initialization, the library's entry points, and printing commands
//! (`mp.w`, "The main program", `mp_initialize`, `mp_execute`,
//! `mp_finish`, `mp_print_cmd_mod`, `mp_print_op`).

use crate::Mp;
use crate::cmds::*;
use crate::codes::*;
use crate::edges::{CMYK_MODEL, GREY_MODEL, NO_MODEL, RGB_MODEL, UNINITIALIZED_MODEL};
use crate::expand::*;
use crate::files::Host;
use crate::input::*;
use crate::mp::*;
use crate::node::NodeId;
use crate::number::Mode;
use crate::sym::SymId;
use crate::vars::*;

/// The options of a new instance (`MP_options`).
pub struct Options {
    /// The number system.
    pub mode: Mode,
    /// The random seed; 0 for one from the date and time.
    pub random_seed: i32,
    /// `job_name` (`mpout` by default).
    pub job_name: Option<String>,
    /// `interaction`.
    pub interaction: i32,
    /// Whether characters 128 to 255 are letters (`utf8_mode`).
    pub utf8_mode: bool,
    /// The date and time: year, month, day, minutes since midnight. By
    /// default, from `SOURCE_DATE_EPOCH` or the clock (in UTC).
    pub date: Option<(i32, i32, i32, i32)>,
    /// The host's callbacks.
    pub host: Box<dyn Host>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            mode: Mode::Scaled,
            random_seed: 0,
            job_name: None,
            interaction: ERROR_STOP_MODE,
            utf8_mode: false,
            date: None,
            host: Box::new(crate::files::LocalHost),
        }
    }
}

/// What `execute` and `finish` return (mplib's result table).
#[derive(Clone, Debug, Default)]
pub struct RunResult {
    /// `status`: 0 good, 1 warning, 2 errors, 3 fatal error.
    pub status: i32,
    /// What went to the log.
    pub log: Vec<u8>,
    /// What went to the terminal.
    pub term: Vec<u8>,
    /// What went to the error stream.
    pub error: Vec<u8>,
    /// The figures shipped out.
    pub figures: Vec<crate::export::Figure>,
}

/// Year, month, day and minutes of a time in seconds since the epoch, in
/// UTC (`gmtime`).
fn civil_from_epoch(t: i64) -> (i32, i32, i32, i32, i32, i32) {
    let days = t.div_euclid(86400);
    let secs = t.rem_euclid(86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (
        y as i32,
        m as i32,
        d as i32,
        (secs / 3600) as i32,
        ((secs % 3600) / 60) as i32,
        0,
    )
}

impl Mp {
    /// `mp_initialize`: an instance ready to execute MetaPost code.
    pub fn initialize(opts: Options) -> Mp {
        let mut mp = Mp::new(opts.mode);
        mp.host = opts.host;
        mp.utf8_mode = opts.utf8_mode;
        mp.interaction = opts.interaction;
        mp.job_name = opts.job_name;
        mp.random_seed = opts.random_seed;
        mp.reallocate_paths(1000);
        mp.history = FATAL_ERROR_STOP;
        mp.set_initial();
        mp.init_tab();
        let ns: &[u8] = match opts.mode {
            Mode::Scaled => b"scaled",
            Mode::Double => b"double",
        };
        mp.internal[NUMBER_SYSTEM as usize].s = Some(ns.into());
        mp.init_prim();
        mp.fix_date_and_time(opts.date);
        mp.history = SPOTLESS;
        mp
    }

    /// `@<Set initial values of key variables@>`: the character classes.
    fn set_initial(&mut self) {
        let c = &mut self.char_class;
        for k in b'0'..=b'9' {
            c[k as usize] = DIGIT_CLASS;
        }
        c[b'.' as usize] = PERIOD_CLASS;
        c[b' ' as usize] = SPACE_CLASS;
        c[b'%' as usize] = PERCENT_CLASS;
        c[b'"' as usize] = STRING_CLASS;
        c[b',' as usize] = 5;
        c[b';' as usize] = 6;
        c[b'(' as usize] = 7;
        c[b')' as usize] = RIGHT_PAREN_CLASS;
        for k in b'A'..=b'Z' {
            c[k as usize] = LETTER_CLASS;
        }
        for k in b'a'..=b'z' {
            c[k as usize] = LETTER_CLASS;
        }
        c[b'_' as usize] = LETTER_CLASS;
        for &(ch, cl) in &[
            (b'<', 10),
            (b'=', 10),
            (b'>', 10),
            (b':', 10),
            (b'|', 10),
            (b'`', 11),
            (b'\'', 11),
            (b'+', 12),
            (b'-', 12),
            (b'/', 13),
            (b'*', 13),
            (b'\\', 13),
            (b'!', 14),
            (b'?', 14),
            (b'#', 15),
            (b'&', 15),
            (b'@', 15),
            (b'$', 15),
            (b'^', 16),
            (b'~', 16),
            (b'[', LEFT_BRACKET_CLASS),
            (b']', RIGHT_BRACKET_CLASS),
            (b'{', 19),
            (b'}', 19),
        ] {
            c[ch as usize] = cl;
        }
        for k in 0..b' ' {
            c[k as usize] = INVALID_CLASS;
        }
        c[b'\t' as usize] = SPACE_CLASS;
        c[0x0c] = SPACE_CLASS;
        let high = if self.utf8_mode {
            LETTER_CLASS
        } else {
            INVALID_CLASS
        };
        c[127..].fill(high);
    }

    /// `mp_init_tab`: `@<Initialize table entries@>`.
    fn init_tab(&mut self) {
        self.spec_head = self.get_symbolic_node();
        self.last_pending = self.spec_head;
        self.temp_head = self.get_symbolic_node();
        self.hold_head = self.get_symbolic_node();
        let u = self.math.c.unity_t;
        let s = |v: &[u8]| -> Option<crate::node::Str> { Some(v.into()) };
        self.internal[DEFAULT_COLOR_MODEL as usize].n = u.multiply_int(RGB_MODEL);
        self.internal[RESTORE_CLIP_COLOR as usize].n = u;
        self.internal[HPPP as usize].n = u;
        self.internal[VPPP as usize].n = u;
        self.internal[OUTPUT_TEMPLATE as usize].s = s(b"%j.%c");
        self.internal[OUTPUT_FILENAME as usize].s = s(b"");
        self.internal[OUTPUT_FORMAT as usize].s = s(b"eps");
        self.internal[OUTPUT_FORMAT_OPTIONS as usize].s = s(b"");
        self.internal[NUMBER_SYSTEM as usize].s = s(b"scaled");
        self.internal[NUMBER_PRECISION as usize].n = self.math.c.precision_default;
        self.internal[TEXSCRIPTMODE as usize].n = u;
        self.internal[JOB_NAME as usize].s = s(b"");
        for (i, name) in [
            (TRACING_TITLES, "tracingtitles"),
            (TRACING_EQUATIONS, "tracingequations"),
            (TRACING_CAPSULES, "tracingcapsules"),
            (TRACING_CHOICES, "tracingchoices"),
            (TRACING_SPECS, "tracingspecs"),
            (TRACING_COMMANDS, "tracingcommands"),
            (TRACING_RESTORES, "tracingrestores"),
            (TRACING_MACROS, "tracingmacros"),
            (TRACING_OUTPUT, "tracingoutput"),
            (TRACING_STATS, "tracingstats"),
            (TRACING_LOST_CHARS, "tracinglostchars"),
            (TRACING_ONLINE, "tracingonline"),
            (YEAR, "year"),
            (MONTH, "month"),
            (DAY, "day"),
            (TIME, "time"),
            (HOUR, "hour"),
            (MINUTE, "minute"),
            (CHAR_CODE, "charcode"),
            (CHAR_EXT, "charext"),
            (CHAR_WD, "charwd"),
            (CHAR_HT, "charht"),
            (CHAR_DP, "chardp"),
            (CHAR_IC, "charic"),
            (DESIGN_SIZE, "designsize"),
            (PAUSING, "pausing"),
            (SHOWSTOPPING, "showstopping"),
            (FONTMAKING, "fontmaking"),
            (TEXSCRIPTMODE, "texscriptmode"),
            (LINEJOIN, "linejoin"),
            (LINECAP, "linecap"),
            (MITERLIMIT, "miterlimit"),
            (WARNING_CHECK, "warningcheck"),
            (BOUNDARY_CHAR, "boundarychar"),
            (PROLOGUES, "prologues"),
            (TRUE_CORNERS, "truecorners"),
            (DEFAULT_COLOR_MODEL, "defaultcolormodel"),
            (PROCSET, "mpprocset"),
            (GTROFFMODE, "troffmode"),
            (RESTORE_CLIP_COLOR, "restoreclipcolor"),
            (OUTPUT_TEMPLATE, "outputtemplate"),
            (OUTPUT_FILENAME, "outputfilename"),
            (OUTPUT_FORMAT, "outputformat"),
            (OUTPUT_FORMAT_OPTIONS, "outputformatoptions"),
            (JOB_NAME, "jobname"),
            (NUMBER_SYSTEM, "numbersystem"),
            (NUMBER_PRECISION, "numberprecision"),
            (HPPP, "hppp"),
            (VPPP, "vppp"),
        ] {
            self.internal[i as usize].name = name.as_bytes().to_vec();
        }
        self.syms.st_count = 0;
        self.frozen_bad_vardef = self.frozen_primitive(b"a bad variable", TAG_TOKEN, 0);
        self.frozen_right_delimiter = self.frozen_primitive(b")", RIGHT_DELIMITER, 0);
        self.frozen_inaccessible = self.frozen_primitive(b" INACCESSIBLE", TAG_TOKEN, 0);
        self.frozen_undefined = self.frozen_primitive(b" UNDEFINED", TAG_TOKEN, 0);
        let e = self.get_attr_node();
        self.set_hashloc(e, END_ATTR_HASHLOC);
        self.set_parent(e, NodeId::NULL);
        self.end_attr = e;
        self.null_dash = self.get_dash_node();
        self.init_deps();
        let b = self.get_value_node();
        self.set_name_type(b, ROOT);
        let fbv = self.frozen_bad_vardef;
        self.set_value_sym(b, fbv);
        self.bad_vardef = b;
        self.frozen_repeat_loop = self.frozen_primitive(b" ENDFOR", REPEAT_LOOP + OUTER_TAG, 0);
        let t = self.get_value_node();
        self.set_name_type(t, CAPSULE);
        self.temp_val = t;
    }

    /// `mp_primitive`.
    fn primitive(&mut self, name: &[u8], c: u16, o: i32) {
        let s = self.syms.lookup(name, true);
        self.cur_sym = s;
        self.set_eq_type(s, c);
        self.set_equiv(s, o);
    }

    /// `mp_frozen_primitive`.
    fn frozen_primitive(&mut self, name: &[u8], c: u16, o: i32) -> SymId {
        let s = self.syms.frozen_lookup(name, true);
        self.syms[s].ty = c;
        self.syms[s].data.indep.serial = o;
        s
    }

    /// `mp_init_prim`: `@<Put each of MetaPost's primitives into the hash
    /// table@>`.
    fn init_prim(&mut self) {
        self.primitive(b"tracingtitles", INTERNAL_QUANTITY, TRACING_TITLES as i32);
        self.primitive(
            b"tracingequations",
            INTERNAL_QUANTITY,
            TRACING_EQUATIONS as i32,
        );
        self.primitive(
            b"tracingcapsules",
            INTERNAL_QUANTITY,
            TRACING_CAPSULES as i32,
        );
        self.primitive(b"tracingchoices", INTERNAL_QUANTITY, TRACING_CHOICES as i32);
        self.primitive(b"tracingspecs", INTERNAL_QUANTITY, TRACING_SPECS as i32);
        self.primitive(
            b"tracingcommands",
            INTERNAL_QUANTITY,
            TRACING_COMMANDS as i32,
        );
        self.primitive(
            b"tracingrestores",
            INTERNAL_QUANTITY,
            TRACING_RESTORES as i32,
        );
        self.primitive(b"tracingmacros", INTERNAL_QUANTITY, TRACING_MACROS as i32);
        self.primitive(b"tracingoutput", INTERNAL_QUANTITY, TRACING_OUTPUT as i32);
        self.primitive(b"tracingstats", INTERNAL_QUANTITY, TRACING_STATS as i32);
        self.primitive(
            b"tracinglostchars",
            INTERNAL_QUANTITY,
            TRACING_LOST_CHARS as i32,
        );
        self.primitive(b"tracingonline", INTERNAL_QUANTITY, TRACING_ONLINE as i32);
        self.primitive(b"year", INTERNAL_QUANTITY, YEAR as i32);
        self.primitive(b"month", INTERNAL_QUANTITY, MONTH as i32);
        self.primitive(b"day", INTERNAL_QUANTITY, DAY as i32);
        self.primitive(b"time", INTERNAL_QUANTITY, TIME as i32);
        self.primitive(b"hour", INTERNAL_QUANTITY, HOUR as i32);
        self.primitive(b"minute", INTERNAL_QUANTITY, MINUTE as i32);
        self.primitive(b"charcode", INTERNAL_QUANTITY, CHAR_CODE as i32);
        self.primitive(b"charext", INTERNAL_QUANTITY, CHAR_EXT as i32);
        self.primitive(b"charwd", INTERNAL_QUANTITY, CHAR_WD as i32);
        self.primitive(b"charht", INTERNAL_QUANTITY, CHAR_HT as i32);
        self.primitive(b"chardp", INTERNAL_QUANTITY, CHAR_DP as i32);
        self.primitive(b"charic", INTERNAL_QUANTITY, CHAR_IC as i32);
        self.primitive(b"designsize", INTERNAL_QUANTITY, DESIGN_SIZE as i32);
        self.primitive(b"pausing", INTERNAL_QUANTITY, PAUSING as i32);
        self.primitive(b"showstopping", INTERNAL_QUANTITY, SHOWSTOPPING as i32);
        self.primitive(b"fontmaking", INTERNAL_QUANTITY, FONTMAKING as i32);
        self.primitive(b"texscriptmode", INTERNAL_QUANTITY, TEXSCRIPTMODE as i32);
        self.primitive(b"linejoin", INTERNAL_QUANTITY, LINEJOIN as i32);
        self.primitive(b"linecap", INTERNAL_QUANTITY, LINECAP as i32);
        self.primitive(b"miterlimit", INTERNAL_QUANTITY, MITERLIMIT as i32);
        self.primitive(b"warningcheck", INTERNAL_QUANTITY, WARNING_CHECK as i32);
        self.primitive(b"boundarychar", INTERNAL_QUANTITY, BOUNDARY_CHAR as i32);
        self.primitive(b"prologues", INTERNAL_QUANTITY, PROLOGUES as i32);
        self.primitive(b"truecorners", INTERNAL_QUANTITY, TRUE_CORNERS as i32);
        self.primitive(b"mpprocset", INTERNAL_QUANTITY, PROCSET as i32);
        self.primitive(b"troffmode", INTERNAL_QUANTITY, GTROFFMODE as i32);
        self.primitive(
            b"defaultcolormodel",
            INTERNAL_QUANTITY,
            DEFAULT_COLOR_MODEL as i32,
        );
        self.primitive(
            b"restoreclipcolor",
            INTERNAL_QUANTITY,
            RESTORE_CLIP_COLOR as i32,
        );
        self.primitive(b"outputtemplate", INTERNAL_QUANTITY, OUTPUT_TEMPLATE as i32);
        self.primitive(b"outputfilename", INTERNAL_QUANTITY, OUTPUT_FILENAME as i32);
        self.primitive(b"numbersystem", INTERNAL_QUANTITY, NUMBER_SYSTEM as i32);
        self.primitive(
            b"numberprecision",
            INTERNAL_QUANTITY,
            NUMBER_PRECISION as i32,
        );
        self.primitive(b"outputformat", INTERNAL_QUANTITY, OUTPUT_FORMAT as i32);
        self.primitive(
            b"outputformatoptions",
            INTERNAL_QUANTITY,
            OUTPUT_FORMAT_OPTIONS as i32,
        );
        self.primitive(b"jobname", INTERNAL_QUANTITY, JOB_NAME as i32);
        self.primitive(b"hppp", INTERNAL_QUANTITY, HPPP as i32);
        self.primitive(b"vppp", INTERNAL_QUANTITY, VPPP as i32);
        self.primitive(b"..", PATH_JOIN, 0);
        self.primitive(b"[", LEFT_BRACKET, 0);
        self.frozen_left_bracket = self.frozen_primitive(b"[", LEFT_BRACKET, 0);
        self.primitive(b"]", RIGHT_BRACKET, 0);
        self.primitive(b"}", RIGHT_BRACE, 0);
        self.primitive(b"{", LEFT_BRACE, 0);
        self.primitive(b":", COLON, 0);
        self.frozen_colon = self.frozen_primitive(b":", COLON, 0);
        self.primitive(b"::", DOUBLE_COLON, 0);
        self.primitive(b"||:", BCHAR_LABEL, 0);
        self.primitive(b":=", ASSIGNMENT, 0);
        self.primitive(b",", COMMA, 0);
        self.primitive(b";", SEMICOLON, 0);
        self.frozen_semicolon = self.frozen_primitive(b";", SEMICOLON, 0);
        self.primitive(b"\\", RELAX, 0);
        self.primitive(b"addto", ADD_TO_COMMAND, 0);
        self.primitive(b"atleast", AT_LEAST, 0);
        self.primitive(b"begingroup", BEGIN_GROUP, 0);
        self.bg_loc = self.cur_sym;
        self.primitive(b"controls", CONTROLS, 0);
        self.primitive(b"curl", CURL_COMMAND, 0);
        self.primitive(b"delimiters", DELIMITERS, 0);
        self.primitive(b"endgroup", END_GROUP, 0);
        self.eg_loc = self.cur_sym;
        self.frozen_end_group = self.frozen_primitive(b"endgroup", END_GROUP, 0);
        self.primitive(b"everyjob", EVERY_JOB_COMMAND, 0);
        self.primitive(b"exitif", EXIT_TEST, 0);
        self.primitive(b"expandafter", EXPAND_AFTER, 0);
        self.primitive(b"interim", INTERIM_COMMAND, 0);
        self.primitive(b"let", LET_COMMAND, 0);
        self.primitive(b"newinternal", NEW_INTERNAL, 0);
        self.primitive(b"of", OF_TOKEN, 0);
        self.primitive(b"randomseed", RANDOM_SEED, 0);
        self.primitive(b"save", SAVE_COMMAND, 0);
        self.primitive(b"scantokens", SCAN_TOKENS, 0);
        self.primitive(b"runscript", RUNSCRIPT, 0);
        self.primitive(b"maketext", MAKETEXT, 0);
        self.primitive(b"shipout", SHIP_OUT_COMMAND, 0);
        self.primitive(b"skipto", SKIP_TO, 0);
        self.primitive(b"special", SPECIAL_COMMAND, 0);
        self.primitive(b"fontmapfile", SPECIAL_COMMAND, 1);
        self.primitive(b"fontmapline", SPECIAL_COMMAND, 2);
        self.primitive(b"step", STEP_TOKEN, 0);
        self.primitive(b"str", STR_OP, 0);
        self.primitive(b"void", VOID_OP, 0);
        self.primitive(b"tension", TENSION, 0);
        self.primitive(b"to", TO_TOKEN, 0);
        self.primitive(b"until", UNTIL_TOKEN, 0);
        self.primitive(b"within", WITHIN_TOKEN, 0);
        self.primitive(b"write", WRITE_COMMAND, 0);
        self.primitive(b"btex", START_TEX, BTEX_CODE);
        self.primitive(b"verbatimtex", START_TEX, VERBATIM_CODE);
        self.primitive(b"etex", ETEX_MARKER, 0);
        self.frozen_etex = self.frozen_primitive(b"etex", ETEX_MARKER, 0);
        self.primitive(b"mpxbreak", MPX_BREAK, 0);
        self.frozen_mpx_break = self.frozen_primitive(b"mpxbreak", MPX_BREAK, 0);
        self.primitive(b"def", MACRO_DEF, START_DEF);
        self.primitive(b"vardef", MACRO_DEF, VAR_DEF);
        self.primitive(b"primarydef", MACRO_DEF, SECONDARY_PRIMARY_MACRO as i32);
        self.primitive(b"secondarydef", MACRO_DEF, TERTIARY_SECONDARY_MACRO as i32);
        self.primitive(b"tertiarydef", MACRO_DEF, EXPRESSION_TERTIARY_MACRO as i32);
        self.primitive(b"enddef", MACRO_DEF, END_DEF);
        self.frozen_end_def = self.frozen_primitive(b"enddef", MACRO_DEF, END_DEF);
        self.primitive(b"for", ITERATION, START_FOR);
        self.primitive(b"forsuffixes", ITERATION, START_FORSUFFIXES);
        self.primitive(b"forever", ITERATION, START_FOREVER);
        self.primitive(b"endfor", ITERATION, END_FOR);
        self.frozen_end_for = self.frozen_primitive(b"endfor", ITERATION, END_FOR);
        self.primitive(b"quote", MACRO_SPECIAL, QUOTE);
        self.primitive(b"#@", MACRO_SPECIAL, MACRO_PREFIX);
        self.primitive(b"@", MACRO_SPECIAL, MACRO_AT);
        self.primitive(b"@#", MACRO_SPECIAL, MACRO_SUFFIX);
        self.primitive(b"expr", PARAM_TYPE, EXPR_PARAM);
        self.primitive(b"suffix", PARAM_TYPE, SUFFIX_PARAM);
        self.primitive(b"text", PARAM_TYPE, TEXT_PARAM);
        self.primitive(b"primary", PARAM_TYPE, PRIMARY_MACRO);
        self.primitive(b"secondary", PARAM_TYPE, SECONDARY_MACRO);
        self.primitive(b"tertiary", PARAM_TYPE, TERTIARY_MACRO);
        self.primitive(b"input", INPUT, 0);
        self.primitive(b"endinput", INPUT, 1);
        self.primitive(b"if", IF_TEST, IF_CODE);
        self.primitive(b"fi", FI_OR_ELSE, FI_CODE);
        self.frozen_fi = self.frozen_primitive(b"fi", FI_OR_ELSE, FI_CODE);
        self.primitive(b"else", FI_OR_ELSE, ELSE_CODE);
        self.primitive(b"elseif", FI_OR_ELSE, ELSE_IF_CODE);
        self.primitive(b"true", NULLARY, TRUE_CODE as i32);
        self.primitive(b"false", NULLARY, FALSE_CODE as i32);
        self.primitive(b"nullpicture", NULLARY, NULL_PICTURE_CODE as i32);
        self.primitive(b"nullpen", NULLARY, NULL_PEN_CODE as i32);
        self.primitive(b"readstring", NULLARY, READ_STRING_OP as i32);
        self.primitive(b"pencircle", NULLARY, PEN_CIRCLE as i32);
        self.primitive(b"normaldeviate", NULLARY, NORMAL_DEVIATE as i32);
        self.primitive(b"readfrom", UNARY, READ_FROM_OP as i32);
        self.primitive(b"closefrom", UNARY, CLOSE_FROM_OP as i32);
        self.primitive(b"odd", UNARY, ODD_OP as i32);
        self.primitive(b"known", UNARY, KNOWN_OP as i32);
        self.primitive(b"unknown", UNARY, UNKNOWN_OP as i32);
        self.primitive(b"not", UNARY, NOT_OP as i32);
        self.primitive(b"decimal", UNARY, DECIMAL as i32);
        self.primitive(b"reverse", UNARY, REVERSE as i32);
        self.primitive(b"makepath", UNARY, MAKE_PATH_OP as i32);
        self.primitive(b"makepen", UNARY, MAKE_PEN_OP as i32);
        self.primitive(b"oct", UNARY, OCT_OP as i32);
        self.primitive(b"hex", UNARY, HEX_OP as i32);
        self.primitive(b"ASCII", UNARY, ASCII_OP as i32);
        self.primitive(b"char", UNARY, CHAR_OP as i32);
        self.primitive(b"length", UNARY, LENGTH_OP as i32);
        self.primitive(b"turningnumber", UNARY, TURNING_OP as i32);
        self.primitive(b"xpart", UNARY, X_PART as i32);
        self.primitive(b"ypart", UNARY, Y_PART as i32);
        self.primitive(b"xxpart", UNARY, XX_PART as i32);
        self.primitive(b"xypart", UNARY, XY_PART as i32);
        self.primitive(b"yxpart", UNARY, YX_PART as i32);
        self.primitive(b"yypart", UNARY, YY_PART as i32);
        self.primitive(b"redpart", UNARY, RED_PART as i32);
        self.primitive(b"greenpart", UNARY, GREEN_PART as i32);
        self.primitive(b"bluepart", UNARY, BLUE_PART as i32);
        self.primitive(b"cyanpart", UNARY, CYAN_PART as i32);
        self.primitive(b"magentapart", UNARY, MAGENTA_PART as i32);
        self.primitive(b"yellowpart", UNARY, YELLOW_PART as i32);
        self.primitive(b"blackpart", UNARY, BLACK_PART as i32);
        self.primitive(b"greypart", UNARY, GREY_PART as i32);
        self.primitive(b"colormodel", UNARY, COLOR_MODEL_PART as i32);
        self.primitive(b"fontpart", UNARY, FONT_PART as i32);
        self.primitive(b"textpart", UNARY, TEXT_PART as i32);
        self.primitive(b"prescriptpart", UNARY, PRESCRIPT_PART as i32);
        self.primitive(b"postscriptpart", UNARY, POSTSCRIPT_PART as i32);
        self.primitive(b"pathpart", UNARY, PATH_PART as i32);
        self.primitive(b"penpart", UNARY, PEN_PART as i32);
        self.primitive(b"dashpart", UNARY, DASH_PART as i32);
        self.primitive(b"sqrt", UNARY, SQRT_OP as i32);
        self.primitive(b"mexp", UNARY, M_EXP_OP as i32);
        self.primitive(b"mlog", UNARY, M_LOG_OP as i32);
        self.primitive(b"sind", UNARY, SIN_D_OP as i32);
        self.primitive(b"cosd", UNARY, COS_D_OP as i32);
        self.primitive(b"floor", UNARY, FLOOR_OP as i32);
        self.primitive(b"uniformdeviate", UNARY, UNIFORM_DEVIATE as i32);
        self.primitive(b"charexists", UNARY, CHAR_EXISTS_OP as i32);
        self.primitive(b"fontsize", UNARY, FONT_SIZE as i32);
        self.primitive(b"llcorner", UNARY, LL_CORNER_OP as i32);
        self.primitive(b"lrcorner", UNARY, LR_CORNER_OP as i32);
        self.primitive(b"ulcorner", UNARY, UL_CORNER_OP as i32);
        self.primitive(b"urcorner", UNARY, UR_CORNER_OP as i32);
        self.primitive(b"arclength", UNARY, ARC_LENGTH as i32);
        self.primitive(b"angle", UNARY, ANGLE_OP as i32);
        self.primitive(b"cycle", CYCLE, CYCLE_OP as i32);
        self.primitive(b"stroked", UNARY, STROKED_OP as i32);
        self.primitive(b"filled", UNARY, FILLED_OP as i32);
        self.primitive(b"textual", UNARY, TEXTUAL_OP as i32);
        self.primitive(b"clipped", UNARY, CLIPPED_OP as i32);
        self.primitive(b"bounded", UNARY, BOUNDED_OP as i32);
        self.primitive(b"+", PLUS_OR_MINUS, PLUS as i32);
        self.primitive(b"-", PLUS_OR_MINUS, MINUS as i32);
        self.primitive(b"*", SECONDARY_BINARY, TIMES as i32);
        self.primitive(b"/", SLASH, OVER as i32);
        self.frozen_slash = self.frozen_primitive(b"/", SLASH, OVER as i32);
        self.primitive(b"++", TERTIARY_BINARY, PYTHAG_ADD as i32);
        self.primitive(b"+-+", TERTIARY_BINARY, PYTHAG_SUB as i32);
        self.primitive(b"or", TERTIARY_BINARY, OR_OP as i32);
        self.primitive(b"and", AND_COMMAND, AND_OP as i32);
        self.primitive(b"<", EXPRESSION_BINARY, LESS_THAN as i32);
        self.primitive(b"<=", EXPRESSION_BINARY, LESS_OR_EQUAL as i32);
        self.primitive(b">", EXPRESSION_BINARY, GREATER_THAN as i32);
        self.primitive(b">=", EXPRESSION_BINARY, GREATER_OR_EQUAL as i32);
        self.primitive(b"=", EQUALS, EQUAL_TO as i32);
        self.primitive(b"<>", EXPRESSION_BINARY, UNEQUAL_TO as i32);
        self.primitive(b"substring", PRIMARY_BINARY, SUBSTRING_OF as i32);
        self.primitive(b"subpath", PRIMARY_BINARY, SUBPATH_OF as i32);
        self.primitive(b"directiontime", PRIMARY_BINARY, DIRECTION_TIME_OF as i32);
        self.primitive(b"point", PRIMARY_BINARY, POINT_OF as i32);
        self.primitive(b"precontrol", PRIMARY_BINARY, PRECONTROL_OF as i32);
        self.primitive(b"postcontrol", PRIMARY_BINARY, POSTCONTROL_OF as i32);
        self.primitive(b"penoffset", PRIMARY_BINARY, PEN_OFFSET_OF as i32);
        self.primitive(b"arctime", PRIMARY_BINARY, ARC_TIME_OF as i32);
        self.primitive(b"mpversion", NULLARY, VERSION as i32);
        self.primitive(b"&", AMPERSAND, CONCATENATE as i32);
        self.primitive(b"rotated", SECONDARY_BINARY, ROTATED_BY as i32);
        self.primitive(b"slanted", SECONDARY_BINARY, SLANTED_BY as i32);
        self.primitive(b"scaled", SECONDARY_BINARY, SCALED_BY as i32);
        self.primitive(b"shifted", SECONDARY_BINARY, SHIFTED_BY as i32);
        self.primitive(b"transformed", SECONDARY_BINARY, TRANSFORMED_BY as i32);
        self.primitive(b"xscaled", SECONDARY_BINARY, X_SCALED as i32);
        self.primitive(b"yscaled", SECONDARY_BINARY, Y_SCALED as i32);
        self.primitive(b"zscaled", SECONDARY_BINARY, Z_SCALED as i32);
        self.primitive(b"infont", SECONDARY_BINARY, IN_FONT as i32);
        self.primitive(b"intersectiontimes", TERTIARY_BINARY, INTERSECT as i32);
        self.primitive(b"envelope", PRIMARY_BINARY, ENVELOPE_OF as i32);
        self.primitive(b"boundingpath", PRIMARY_BINARY, BOUNDINGPATH_OF as i32);
        self.primitive(b"glyph", PRIMARY_BINARY, GLYPH_INFONT as i32);
        self.primitive(
            b"interval_get_left_endpoint",
            UNARY,
            M_GET_LEFT_ENDPOINT_OP as i32,
        );
        self.primitive(
            b"interval_get_right_endpoint",
            UNARY,
            M_GET_RIGHT_ENDPOINT_OP as i32,
        );
        self.primitive(b"interval_set", UNARY, INTERVAL_SET_OP as i32);
        self.primitive(b"numeric", TYPE_NAME, NUMERIC_TYPE as i32);
        self.primitive(b"string", TYPE_NAME, STRING_TYPE as i32);
        self.primitive(b"boolean", TYPE_NAME, BOOLEAN_TYPE as i32);
        self.primitive(b"path", TYPE_NAME, PATH_TYPE as i32);
        self.primitive(b"pen", TYPE_NAME, PEN_TYPE as i32);
        self.primitive(b"picture", TYPE_NAME, PICTURE_TYPE as i32);
        self.primitive(b"transform", TYPE_NAME, TRANSFORM_TYPE as i32);
        self.primitive(b"color", TYPE_NAME, COLOR_TYPE as i32);
        self.primitive(b"rgbcolor", TYPE_NAME, COLOR_TYPE as i32);
        self.primitive(b"cmykcolor", TYPE_NAME, CMYKCOLOR_TYPE as i32);
        self.primitive(b"pair", TYPE_NAME, PAIR_TYPE as i32);
        self.primitive(b"end", STOP, 0);
        self.primitive(b"dump", STOP, 1);
        self.frozen_dump = self.frozen_primitive(b"dump", STOP, 1);
        self.primitive(b"batchmode", MODE_COMMAND, BATCH_MODE);
        self.primitive(b"nonstopmode", MODE_COMMAND, NONSTOP_MODE);
        self.primitive(b"scrollmode", MODE_COMMAND, SCROLL_MODE);
        self.primitive(b"errorstopmode", MODE_COMMAND, ERROR_STOP_MODE);
        self.primitive(b"inner", PROTECTION_COMMAND, 0);
        self.primitive(b"outer", PROTECTION_COMMAND, 1);
        self.primitive(b"showtoken", SHOW_COMMAND, SHOW_TOKEN_CODE);
        self.primitive(b"showstats", SHOW_COMMAND, SHOW_STATS_CODE);
        self.primitive(b"show", SHOW_COMMAND, SHOW_CODE);
        self.primitive(b"showvariable", SHOW_COMMAND, SHOW_VAR_CODE);
        self.primitive(b"showdependencies", SHOW_COMMAND, SHOW_DEPENDENCIES_CODE);
        self.primitive(b"doublepath", THING_TO_ADD, DOUBLE_PATH_CODE);
        self.primitive(b"contour", THING_TO_ADD, CONTOUR_CODE);
        self.primitive(b"also", THING_TO_ADD, ALSO_CODE);
        self.primitive(b"withpen", WITH_OPTION, PEN_TYPE as i32);
        self.primitive(b"dashed", WITH_OPTION, PICTURE_TYPE as i32);
        self.primitive(b"withprescript", WITH_OPTION, WITH_PRE_SCRIPT as i32);
        self.primitive(b"withpostscript", WITH_OPTION, WITH_POST_SCRIPT as i32);
        self.primitive(b"withoutcolor", WITH_OPTION, NO_MODEL);
        self.primitive(b"withgreyscale", WITH_OPTION, GREY_MODEL);
        self.primitive(b"withcolor", WITH_OPTION, UNINITIALIZED_MODEL);
        self.primitive(b"withrgbcolor", WITH_OPTION, RGB_MODEL);
        self.primitive(b"withcmykcolor", WITH_OPTION, CMYK_MODEL);
        self.primitive(b"clip", BOUNDS_COMMAND, START_CLIP_NODE_TYPE as i32);
        self.primitive(b"setbounds", BOUNDS_COMMAND, START_BOUNDS_NODE_TYPE as i32);
        self.primitive(b"message", MESSAGE_COMMAND, MESSAGE_CODE);
        self.primitive(b"errmessage", MESSAGE_COMMAND, ERR_MESSAGE_CODE);
        self.primitive(b"errhelp", MESSAGE_COMMAND, ERR_HELP_CODE);
        self.primitive(b"filenametemplate", MESSAGE_COMMAND, FILENAME_TEMPLATE_CODE);
        self.primitive(b"charlist", TFM_COMMAND, 0);
        self.primitive(b"ligtable", TFM_COMMAND, 1);
        self.primitive(b"extensible", TFM_COMMAND, 2);
        self.primitive(b"headerbyte", TFM_COMMAND, 3);
        self.primitive(b"fontdimen", TFM_COMMAND, 4);
        self.primitive(b"=:", LIG_KERN_TOKEN, 0);
        self.primitive(b"=:|", LIG_KERN_TOKEN, 1);
        self.primitive(b"=:|>", LIG_KERN_TOKEN, 5);
        self.primitive(b"|=:", LIG_KERN_TOKEN, 2);
        self.primitive(b"|=:>", LIG_KERN_TOKEN, 6);
        self.primitive(b"|=:|", LIG_KERN_TOKEN, 3);
        self.primitive(b"|=:|>", LIG_KERN_TOKEN, 7);
        self.primitive(b"|=:|>>", LIG_KERN_TOKEN, 11);
        self.primitive(b"kern", LIG_KERN_TOKEN, KERN_FLAG as i32);
    }

    /// `mp_fix_date_and_time`.
    fn fix_date_and_time(&mut self, date: Option<(i32, i32, i32, i32)>) {
        let (y, mo, d, minutes) = date.unwrap_or_else(|| {
            let t = std::env::var("SOURCE_DATE_EPOCH")
                .ok()
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or_else(|| {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0)
                });
            let (y, m, d, h, mi, _) = civil_from_epoch(t);
            (y, m, d, h * 60 + mi)
        });
        let u = self.math.c.unity_t;
        self.internal[TIME as usize].n = u.multiply_int(minutes);
        self.internal[HOUR as usize].n = u.multiply_int(minutes / 60);
        self.internal[MINUTE as usize].n = u.multiply_int(minutes % 60);
        self.internal[DAY as usize].n = u.multiply_int(d);
        self.internal[MONTH as usize].n = u.multiply_int(mo);
        self.internal[YEAR as usize].n = u.multiply_int(y);
    }

    /// `@<Start non-interactive work@>`.
    fn start_noninteractive(&mut self) {
        self.selector = TERM_ONLY;
        self.tally = 0;
        self.term_offset = 0;
        self.file_offset = 0;
        self.input_stack.clear();
        self.in_open = FILE_BOTTOM as usize;
        self.open_parens = 0;
        self.max_buf_stack = 0;
        self.param_stack.clear();
        self.cur_input = InState {
            index: FILE_BOTTOM,
            name: Name::Term,
            ..Default::default()
        };
        self.first = 0;
        self.line_stack[FILE_BOTTOM as usize] = 0;
        self.mpx_name[FILE_BOTTOM as usize] = MpxName::Absent;
        self.force_eof = false;
        self.last = 0;
        self.scanner_status = NORMAL;
        if self.random_seed == 0 {
            self.random_seed = self.internal_value(TIME).to_scaled()
                / self.math.c.unity_t.to_scaled()
                + self.internal_value(DAY).to_scaled();
        }
        let seed = self.random_seed;
        self.math.init_randoms(seed);
        self.selector = if self.interaction == BATCH_MODE {
            NO_PRINT
        } else {
            TERM_ONLY
        };
        self.open_log_file();
        self.history = SPOTLESS;
        self.fix_up_job_name();
        if !self.start_sym.is_null() {
            self.cur_sym = self.start_sym;
            self.back_input();
        }
    }

    /// Runs `f`, catching the jumps out of the interpreter.
    fn run_guarded(&mut self, f: impl FnOnce(&mut Mp)) {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(self)));
        if let Err(e) = r
            && !e.is::<JumpOut>()
            && !e.is::<ChunkDone>()
        {
            std::panic::resume_unwind(e);
        }
    }

    fn take_result(&mut self) -> RunResult {
        RunResult {
            status: self.history,
            log: std::mem::take(&mut self.log_out),
            term: std::mem::take(&mut self.term_out),
            error: std::mem::take(&mut self.err_out),
            figures: std::mem::take(&mut self.shipped),
        }
    }

    /// `mp_execute`: runs a chunk of MetaPost code.
    pub fn execute(&mut self, s: &[u8]) -> RunResult {
        if self.finished || self.history >= FATAL_ERROR_STOP {
            return self.take_result();
        }
        self.run_guarded(|mp| {
            mp.tally = 0;
            mp.term_offset = 0;
            mp.file_offset = 0;
            mp.term_in = InFile {
                data: s.to_vec(),
                pos: 0,
            };
            if mp.run_state == 0 {
                mp.start_noninteractive();
            }
            mp.run_state = 1;
            let mut f = std::mem::take(&mut mp.term_in);
            let _ = mp.input_ln(&mut f);
            mp.term_in = f;
            mp.firm_up_the_line();
            let limit = mp.cur_input.limit;
            mp.buffer_room(limit);
            mp.buffer[limit] = b'%';
            mp.first = limit + 1;
            mp.cur_input.loc = mp.cur_input.start;
            loop {
                mp.do_statement();
                if mp.cur_cmd == STOP {
                    break;
                }
            }
            mp.final_cleanup();
            mp.close_files_and_terminate();
        });
        self.take_result()
    }

    /// `mp_finish`.
    pub fn finish(&mut self) -> RunResult {
        if !self.finished && self.history < FATAL_ERROR_STOP {
            self.run_guarded(|mp| {
                mp.final_cleanup();
                mp.close_files_and_terminate();
            });
        }
        self.take_result()
    }

    /// `mp_final_cleanup`.
    pub fn final_cleanup(&mut self) {
        if self.job_name.is_none() {
            self.open_log_file();
        }
        while !self.input_stack.is_empty() {
            if self.token_state() {
                self.end_token_list();
            } else {
                self.end_file_reading();
            }
        }
        while !self.loop_stack.is_empty() {
            self.stop_iteration();
        }
        while self.open_parens > 0 {
            self.print(" )");
            self.open_parens -= 1;
        }
        while !self.cond_ptr.is_null() {
            self.print_nl("(end occurred when ");
            let c = self.cur_if;
            self.print_cmd_mod(FI_OR_ELSE as i32, c);
            if self.if_line != 0 {
                self.print(" on line ");
                self.print_int(self.if_line as i64);
            }
            self.print(" was incomplete)");
            self.if_line = self.if_line_field(self.cond_ptr);
            self.cur_if = self.name_type(self.cond_ptr) as i32;
            self.cond_ptr = self.link(self.cond_ptr);
        }
        if self.history != SPOTLESS
            && (self.history == WARNING_ISSUED || self.interaction < ERROR_STOP_MODE)
            && self.selector == TERM_AND_LOG
        {
            self.selector = TERM_ONLY;
            self.print_nl("(see the transcript file for additional information)");
            self.selector = TERM_AND_LOG;
        }
    }

    /// `mp_close_files_and_terminate`.
    pub fn close_files_and_terminate(&mut self) {
        if self.finished {
            return;
        }
        for n in 0..self.wr_fname.len() {
            self.close_write_file(n);
        }
        self.print_ln();
        self.finished = true;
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

    /// `mp_print_cmd_mod`: a command and its modifier, symbolically.
    pub fn print_cmd_mod(&mut self, c: i32, m: i32) {
        let c = c as u16;
        let s: &str = match c {
            ADD_TO_COMMAND => "addto",
            ASSIGNMENT => ":=",
            AT_LEAST => "atleast",
            BCHAR_LABEL => "||:",
            BEGIN_GROUP => "begingroup",
            COLON => ":",
            COMMA => ",",
            CONTROLS => "controls",
            CURL_COMMAND => "curl",
            DELIMITERS => "delimiters",
            DOUBLE_COLON => "::",
            END_GROUP => "endgroup",
            EVERY_JOB_COMMAND => "everyjob",
            EXIT_TEST => "exitif",
            EXPAND_AFTER => "expandafter",
            INTERIM_COMMAND => "interim",
            LEFT_BRACE => "{",
            LEFT_BRACKET => "[",
            LET_COMMAND => "let",
            NEW_INTERNAL => "newinternal",
            OF_TOKEN => "of",
            PATH_JOIN => "..",
            RANDOM_SEED => "randomseed",
            RELAX => "\\",
            RIGHT_BRACE => "}",
            RIGHT_BRACKET => "]",
            SAVE_COMMAND => "save",
            SCAN_TOKENS => "scantokens",
            RUNSCRIPT => "runscript",
            MAKETEXT => "maketext",
            SEMICOLON => ";",
            SHIP_OUT_COMMAND => "shipout",
            SKIP_TO => "skipto",
            SPECIAL_COMMAND => match m {
                2 => "fontmapline",
                1 => "fontmapfile",
                _ => "special",
            },
            STEP_TOKEN => "step",
            STR_OP => "str",
            VOID_OP => "void",
            TENSION => "tension",
            TO_TOKEN => "to",
            UNTIL_TOKEN => "until",
            WITHIN_TOKEN => "within",
            WRITE_COMMAND => "write",
            START_TEX => {
                if m == BTEX_CODE {
                    "btex"
                } else {
                    "verbatimtex"
                }
            }
            ETEX_MARKER => "etex",
            MPX_BREAK => "mpxbreak",
            MACRO_DEF => {
                if m <= VAR_DEF {
                    if m == START_DEF {
                        "def"
                    } else if m < START_DEF {
                        "enddef"
                    } else {
                        "vardef"
                    }
                } else if m == SECONDARY_PRIMARY_MACRO as i32 {
                    "primarydef"
                } else if m == TERTIARY_SECONDARY_MACRO as i32 {
                    "secondarydef"
                } else {
                    "tertiarydef"
                }
            }
            ITERATION => match m {
                START_FOREVER => "forever",
                END_FOR => "endfor",
                START_FOR => "for",
                _ => "forsuffixes",
            },
            MACRO_SPECIAL => match m {
                MACRO_PREFIX => "#@",
                MACRO_AT => "@",
                MACRO_SUFFIX => "@#",
                _ => "quote",
            },
            PARAM_TYPE => match m {
                EXPR_PARAM => "expr",
                SUFFIX_PARAM => "suffix",
                TEXT_PARAM => "text",
                PRIMARY_MACRO => "primary",
                SECONDARY_MACRO => "secondary",
                _ => "tertiary",
            },
            INPUT => {
                if m == 0 {
                    "input"
                } else {
                    "endinput"
                }
            }
            IF_TEST | FI_OR_ELSE => match m {
                IF_CODE => "if",
                FI_CODE => "fi",
                ELSE_CODE => "else",
                _ => "elseif",
            },
            NULLARY | UNARY | PRIMARY_BINARY | SECONDARY_BINARY | TERTIARY_BINARY
            | EXPRESSION_BINARY | CYCLE | PLUS_OR_MINUS | SLASH | AMPERSAND | EQUALS
            | AND_COMMAND => {
                self.print_op(m as u16);
                return;
            }
            TYPE_NAME => {
                self.print_type(m as u16);
                return;
            }
            STOP => {
                if self.cur_mod() == 0 {
                    "end"
                } else {
                    "dump"
                }
            }
            MODE_COMMAND => match m {
                BATCH_MODE => "batchmode",
                NONSTOP_MODE => "nonstopmode",
                SCROLL_MODE => "scrollmode",
                _ => "errorstopmode",
            },
            PROTECTION_COMMAND => {
                if m == 0 {
                    "inner"
                } else {
                    "outer"
                }
            }
            SHOW_COMMAND => match m {
                SHOW_TOKEN_CODE => "showtoken",
                SHOW_STATS_CODE => "showstats",
                SHOW_CODE => "show",
                SHOW_VAR_CODE => "showvariable",
                _ => "showdependencies",
            },
            LEFT_DELIMITER | RIGHT_DELIMITER => {
                self.print(if c == LEFT_DELIMITER { "left" } else { "right" });
                " delimiter"
            }
            TAG_TOKEN => {
                if m == 0 {
                    "tag"
                } else {
                    "variable"
                }
            }
            DEFINED_MACRO => "macro:",
            SECONDARY_PRIMARY_MACRO | TERTIARY_SECONDARY_MACRO | EXPRESSION_TERTIARY_MACRO => {
                self.print_cmd_mod(MACRO_DEF as i32, c as i32);
                self.print("'d macro:");
                self.print_ln();
                let n = self.link(self.link(self.cur_mod_node));
                self.show_token_list(n, NodeId::NULL, 1000, 0);
                return;
            }
            REPEAT_LOOP => "[repeat the loop]",
            INTERNAL_QUANTITY => {
                let n = self
                    .internal
                    .get(m as usize)
                    .map(|i| i.name.clone())
                    .unwrap_or_default();
                self.print_str(&n);
                return;
            }
            THING_TO_ADD => match m {
                CONTOUR_CODE => "contour",
                DOUBLE_PATH_CODE => "doublepath",
                _ => "also",
            },
            WITH_OPTION => {
                if m == PEN_TYPE as i32 {
                    "withpen"
                } else if m == WITH_PRE_SCRIPT as i32 {
                    "withprescript"
                } else if m == WITH_POST_SCRIPT as i32 {
                    "withpostscript"
                } else if m == NO_MODEL {
                    "withoutcolor"
                } else if m == RGB_MODEL {
                    "withrgbcolor"
                } else if m == UNINITIALIZED_MODEL {
                    "withcolor"
                } else if m == CMYK_MODEL {
                    "withcmykcolor"
                } else if m == GREY_MODEL {
                    "withgreyscale"
                } else {
                    "dashed"
                }
            }
            BOUNDS_COMMAND => {
                if m == START_CLIP_NODE_TYPE as i32 {
                    "clip"
                } else {
                    "setbounds"
                }
            }
            MESSAGE_COMMAND => {
                if m < ERR_MESSAGE_CODE {
                    "message"
                } else if m == ERR_MESSAGE_CODE {
                    "errmessage"
                } else if m == FILENAME_TEMPLATE_CODE {
                    "filenametemplate"
                } else {
                    "errhelp"
                }
            }
            TFM_COMMAND => match m {
                0 => "charlist",
                1 => "ligtable",
                2 => "extensible",
                3 => "headerbyte",
                _ => "fontdimen",
            },
            LIG_KERN_TOKEN => match m {
                0 => "=:",
                1 => "=:|",
                2 => "|=:",
                3 => "|=:|",
                5 => "=:|>",
                6 => "|=:>",
                7 => "|=:|>",
                11 => "|=:|>>",
                _ => "kern",
            },
            _ => "[unknown command code!]",
        };
        self.print(s);
    }
}
