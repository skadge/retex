//! `\the`, `\unexpanded`, `\detokenize`, conversion commands (`\number`,
//! `\string`, `\meaning`, …) and the `\show` family (*TeX: The Program*
//! §464–§472, §1293–§1298, e-TeX and LuaTeX additions).

use std::rc::Rc;

use crate::Callback;
use crate::Engine;
use crate::cmd::Cmd;
use crate::error::Interaction;
use crate::hash::NO_CS;
use crate::input::ScannerStatus;
use crate::primitives_gen as pg;
use crate::print::Selector;
use crate::scan::ValLevel;
use crate::token::{Token, TokenList};

/// `convert` modifiers (LuaTeX numbering).
#[allow(missing_docs)]
pub mod conv {
    pub const NUMBER: u32 = 0;
    pub const DIRECTLUA: u32 = 1;
    pub const LUAFUNCTION: u32 = 2;
    pub const LUABYTECODE: u32 = 3;
    pub const EXPANDED: u32 = 4;
    pub const IMMEDIATE_ASSIGNMENT: u32 = 5;
    pub const IMMEDIATE_ASSIGNED: u32 = 6;
    pub const MATH_STYLE: u32 = 7;
    pub const STRING: u32 = 8;
    pub const CSSTRING: u32 = 9;
    pub const ROMAN_NUMERAL: u32 = 10;
    pub const MEANING: u32 = 11;
    pub const UCHAR: u32 = 12;
    pub const LUA_ESCAPE_STRING: u32 = 13;
    pub const FONT_ID: u32 = 14;
    pub const FONT_NAME: u32 = 15;
    pub const LEFT_MARGIN_KERN: u32 = 16;
    pub const RIGHT_MARGIN_KERN: u32 = 17;
    pub const UNIFORM_DEVIATE: u32 = 18;
    pub const NORMAL_DEVIATE: u32 = 19;
    pub const UMATHCHARCLASS: u32 = 20;
    pub const UMATHCHARFAM: u32 = 21;
    pub const UMATHCHARSLOT: u32 = 22;
    pub const INSERT_HT: u32 = 23;
    pub const JOB_NAME: u32 = 24;
    pub const FORMAT_NAME: u32 = 25;
    pub const LUATEX_BANNER: u32 = 26;
    pub const LUATEX_REVISION: u32 = 27;
    pub const ETEX_VERSION: u32 = 28;
    pub const ETEX_REVISION: u32 = 29;
    /// `\pdftexrevision` and `\pdftexbanner` (pdfTeX identity only).
    pub const PDFTEX_REVISION: u32 = 100;
    pub const PDFTEX_BANNER: u32 = 101;
    /// pdfTeX's expandable utilities (pdfTeX identity only).
    pub const PDF_STRCMP: u32 = 102;
    pub const PDF_ESCAPE_STRING: u32 = 103;
    pub const PDF_ESCAPE_NAME: u32 = 104;
    pub const PDF_ESCAPE_HEX: u32 = 105;
    pub const PDF_UNESCAPE_HEX: u32 = 106;
    pub const PDF_MDFIVESUM: u32 = 107;
    pub const PDF_FILESIZE: u32 = 108;
    pub const PDF_FILEMODDATE: u32 = 109;
    pub const PDF_CREATIONDATE: u32 = 110;
    /// `\pdfmatch` and `\pdflastmatch` (pdfTeX identity only).
    pub const PDF_MATCH: u32 = 111;
    pub const PDF_LAST_MATCH: u32 = 112;
    /// `\pdffiledump` and `\pdfximagebbox` (pdfTeX identity only).
    pub const PDF_FILEDUMP: u32 = 113;
    pub const PDF_XIMAGEBBOX: u32 = 114;
}

/// `xray` modifiers.
#[allow(missing_docs)]
pub mod xray {
    pub const SHOW: u32 = 0;
    pub const SHOW_BOX: u32 = 1;
    pub const SHOW_THE: u32 = 2;
    pub const SHOW_LISTS: u32 = 3;
    pub const SHOW_GROUPS: u32 = 4;
    pub const SHOW_TOKENS: u32 = 5;
    pub const SHOW_IFS: u32 = 6;
}

/// A PDF string's escapes, as `\pdfescapestring` writes them: `(`, `)`
/// and `\` after a backslash, other bytes outside 32 to 126 in octal.
fn pdf_escape_string(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for &b in s {
        match b {
            b'(' | b')' | b'\\' => out.extend([b'\\', b]),
            32..=126 => out.push(b),
            _ => out.extend(format!("\\{b:03o}").bytes()),
        }
    }
    out
}

/// A PDF name's escapes, as `\pdfescapename` writes them: `#XX` for bytes
/// outside 33 to 126 and for PDF's delimiters and `#`.
fn pdf_escape_name(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for &b in s {
        if !(33..=126).contains(&b) || b"#%()/<>[]{}".contains(&b) {
            out.extend(format!("#{b:02X}").bytes());
        } else {
            out.push(b);
        }
    }
    out
}

/// Two uppercase hexadecimal digits per byte (`\pdfescapehex`).
fn hex_upper(s: &[u8]) -> Vec<u8> {
    s.iter()
        .flat_map(|b| format!("{b:02X}").into_bytes())
        .collect()
}

/// The bytes of pairs of hexadecimal digits (`\pdfunescapehex`): other
/// characters are skipped, a last single digit is the high one.
fn unescape_hex(s: &[u8]) -> Vec<u8> {
    let digits: Vec<u8> = s
        .iter()
        .filter_map(|&c| (c as char).to_digit(16).map(|d| d as u8))
        .collect();
    digits
        .chunks(2)
        .map(|p| (p[0] << 4) | p.get(1).copied().unwrap_or(0))
        .collect()
}

/// Converts a string to character tokens: spaces become space tokens,
/// everything else category 12 (`str_toks`).
pub fn str_toks(s: &[u8]) -> Vec<Token> {
    crate::utf8x::chars(s)
        .into_iter()
        .map(|c| {
            if c == ' ' as u32 {
                Token::SPACE
            } else {
                Token::other(c)
            }
        })
        .collect()
}

/// State of pdfTeX's own primitives in the pdfTeX identity.
#[derive(Debug)]
pub struct PdftexState {
    /// The table `\pdfmatch` fills: for each entry, the position and the
    /// text of the (sub)match, `None` for a group that took no part.
    pub matches: Vec<Option<(usize, Vec<u8>)>>,
    /// Where `\pdfelapsedtime` counts from: the start of the run, or the
    /// last `\pdfresettimer`.
    timer: std::time::Instant,
    /// The texts of `\pdftrailerid`, concatenated: the PDF's `/ID` is
    /// their MD5, and there is none when they are empty.
    pub trailer_id: Option<Vec<u8>>,
    /// The fonts given to `\pdfnobuiltintounicode` (kept, without effect).
    pub(crate) no_builtin_tounicode: std::collections::BTreeSet<u32>,
}

impl Default for PdftexState {
    fn default() -> Self {
        PdftexState {
            matches: Vec::new(),
            timer: std::time::Instant::now(),
            trailer_id: None,
            no_builtin_tounicode: Default::default(),
        }
    }
}

impl PdftexState {
    /// `\pdfelapsedtime`: the time since the start of the run (or the
    /// last `\pdfresettimer`) in units of 1/65536 s, at most 2^31 - 1.
    pub(crate) fn elapsed_time(&self) -> i32 {
        let t = self.timer.elapsed().as_secs_f64() * 65536.0;
        t.min(f64::from(i32::MAX)) as i32
    }

    /// `\pdfresettimer`.
    pub(crate) fn reset_timer(&mut self) {
        self.timer = std::time::Instant::now();
    }
}

impl Engine {
    /// Prints a warning as pdfTeX does for its primitives: after an empty
    /// line, `pdfTeX warning: pdftex: \name: text` on a line of its own
    /// (observed with `\pdfmatch`).
    pub(crate) fn pdftex_warning(&mut self, name: &str, text: &str) {
        self.printer.print_ln();
        self.printer.print_ln();
        self.printer.print_str("pdfTeX warning: pdftex: \\");
        self.printer.print_str(name);
        self.printer.print_str(": ");
        self.printer.print_str(text);
        self.printer.print_ln();
    }

    /// `\pdfmatch [icase] [subcount n] {pattern}{string}`: 1 if the POSIX
    /// extended regular expression matches, 0 if not, -1 if it is invalid
    /// (with a warning, and the table of matches unchanged). Without a
    /// match the table is emptied; `subcount` (10 by default, also when
    /// negative) is the number of entries kept.
    fn pdf_match(&mut self) -> &'static [u8] {
        let icase = self.scan_keyword("icase");
        let size = if self.scan_keyword("subcount") {
            self.scan_int();
            usize::try_from(self.cur_val).unwrap_or(10)
        } else {
            10
        };
        let pattern = self.scan_expanded_string();
        let s = self.scan_expanded_string();
        let re = match crate::ere::Regex::new(&pattern, icase) {
            Ok(re) => re,
            Err(msg) => {
                self.pdftex_warning("pdfmatch", msg);
                return b"-1";
            }
        };
        match re.exec(&s) {
            Some(groups) => {
                self.pdftex_state.matches = groups
                    .iter()
                    .take(size)
                    .map(|g| g.map(|(a, b)| (a, s[a..b].to_vec())))
                    .collect();
                b"1"
            }
            None => {
                self.pdftex_state.matches.clear();
                b"0"
            }
        }
    }

    /// `\pdffiledump [offset n] [length n] {file}`: the bytes of the file
    /// in uppercase hexadecimal, none without a length.
    fn pdf_file_dump(&mut self) -> Vec<u8> {
        let bad = |e: &mut Engine, what: &str, help: &'static str| {
            let n = e.cur_val;
            if n < 0 {
                e.print_err(what);
                e.help(&[help, "I changed this one to zero."]);
                e.int_error(n);
                e.cur_val = 0;
            }
            e.cur_val as usize
        };
        let mut offset = 0;
        if self.scan_keyword("offset") {
            self.scan_int();
            offset = bad(
                self,
                "Bad file offset",
                "A file offset must be between 0 and 2^{31}-1,",
            );
        }
        let mut length = 0;
        if self.scan_keyword("length") {
            self.scan_int();
            length = bad(
                self,
                "Bad dump length",
                "A dump length must be between 0 and 2^{31}-1,",
            );
        }
        let name = self.scan_expanded_string();
        if length == 0 {
            return Vec::new();
        }
        let data = self
            .pdftex_file(&name)
            .and_then(|p| std::fs::read(p).ok())
            .unwrap_or_default();
        let end = offset.saturating_add(length).min(data.len());
        hex_upper(data.get(offset..end).unwrap_or_default())
    }

    /// `\pdfximagebbox image n`: coordinate `n` (1 to 4: lower left x
    /// and y, upper right x and y) of the page box of a PDF image, 0pt
    /// for other images; another `n` is a fatal error.
    fn pdf_ximage_bbox(&mut self) -> Vec<u8> {
        self.scan_int();
        let image = self.cur_val;
        self.scan_int();
        let n = self.cur_val;
        let bbox = u32::try_from(image)
            .ok()
            .and_then(|i| self.image(i))
            .map(|i| i.info.bbox);
        let Some(bbox) = bbox.filter(|_| (1..=4).contains(&n)) else {
            self.pdftex_error("pdfximagebbox", "invalid parameter");
        };
        // Observed: the coordinate goes through single precision.
        let v = bbox.map_or(0, |b| {
            (f64::from(b[n as usize - 1] as f32) * 65_781.76).round() as i32
        });
        self.print_to_string(|e| {
            e.printer.print_scaled(v);
            e.printer.print_str("pt");
        })
    }

    /// A fatal error as pdfTeX reports one, `! pdfTeX error (what): text.`
    /// with the context, which ends the run. In PDF mode there is no PDF
    /// and the log ends there (observed).
    pub(crate) fn pdftex_error(&mut self, what: &str, text: &str) -> ! {
        self.print_err(&format!("pdfTeX error ({what}): {text}"));
        self.help(&[]);
        if self.err.interaction == crate::error::Interaction::ErrorStop {
            self.err.interaction = crate::error::Interaction::Scroll;
        }
        if self.printer.log_opened() {
            self.error();
        }
        if self.eqtb.int(crate::primitives_gen::assign_int::OUTPUTMODE) > 0 {
            self.printer
                .print_nl("!  ==> Fatal error occurred, no output PDF file produced!");
            self.printer.update_terminal();
            self.pdf.fatal = true;
            self.err.history = crate::error::History::FatalErrorStop;
            let _ = std::fs::remove_file(self.output_path("pdf"));
            self.printer.close_log();
            std::panic::resume_unwind(Box::new(crate::error::JumpOut));
        }
        self.err.history = crate::error::History::FatalErrorStop;
        self.jump_out();
    }

    /// `\pdflastmatch n`: entry `n` of the table of `\pdfmatch`, as
    /// `position->text`, `-1->` for an empty one.
    fn pdf_last_match(&mut self) -> Vec<u8> {
        self.scan_int();
        let mut n = self.cur_val;
        if n < 0 {
            self.print_err("Bad match number");
            self.help(&[
                "Since I expected zero or a positive number,",
                "I changed this one to zero.",
            ]);
            self.int_error(n);
            n = 0;
        }
        match self.pdftex_state.matches.get(n as usize) {
            Some(Some((pos, text))) => {
                let mut out = format!("{pos}->").into_bytes();
                out.extend_from_slice(text);
                out
            }
            _ => b"-1->".to_vec(),
        }
    }

    /// A general text, expanded and made a string, as pdfTeX's utilities
    /// read their arguments (`\pdfstrcmp`).
    pub(crate) fn scan_expanded_string(&mut self) -> Vec<u8> {
        let toks = self.scan_toks_expanded();
        self.print_to_string(|e| e.show_token_list(&toks, 0, toks.len(), i64::MAX))
    }

    /// The file a pdfTeX utility names (`\pdffilesize`), as `\input`
    /// finds it. The lookup is recorded for the pass driver: LaTeX's
    /// `\IfFileExists` tests with `\pdffilesize` under pdfTeX, so a job
    /// file found missing (the first pass's `.aux`) and written by the
    /// pass calls for another, as with `kpse.find_file` under LuaTeX.
    fn pdftex_file(&mut self, name: &[u8]) -> Option<std::path::PathBuf> {
        let name = String::from_utf8_lossy(name).into_owned();
        let found = self.find_input_file(&name, retex_kpath::FileFormat::Tex);
        self.record_probe(&name, found.as_deref());
        found
    }

    /// Runs `f` with output going to a new string and returns the string.
    pub fn print_to_string(&mut self, f: impl FnOnce(&mut Engine)) -> Vec<u8> {
        let old = self.printer.selector;
        let old_string = std::mem::take(&mut self.printer.cur_string);
        self.printer.selector = Selector::NewString;
        f(self);
        self.printer.selector = old;
        std::mem::replace(&mut self.printer.cur_string, old_string)
    }

    /// Scans a general text `{…}` without expansion (e-TeX
    /// `scan_general_text`).
    pub fn scan_general_text(&mut self) -> TokenList {
        let s = self.input.scanner_status;
        let w = self.input.warning_index;
        let d = self.def_ref_cs;
        self.def_ref_cs = NO_CS;
        let toks = self.scan_toks(false, false);
        self.input.scanner_status = s;
        self.input.warning_index = w;
        self.def_ref_cs = d;
        Rc::from(toks)
    }

    /// The token list for `\the` and friends (`the_toks`).
    pub(crate) fn the_toks(&mut self) -> Vec<Token> {
        if self.cur_chr & 1 != 0 {
            // \unexpanded (1) or \detokenize (5)
            let c = self.cur_chr;
            let list = self.scan_general_text();
            if c == 1 {
                return list.to_vec();
            }
            let s = self.print_to_string(|e| {
                e.show_token_list(&list, 0, list.len(), 10_000_000);
            });
            return str_toks(&s);
        }
        self.get_x_token();
        if self.cur_cmd == Cmd::HyphData && self.cur_chr == crate::hyph::codes::HYPHENATION_MIN {
            // LuaTeX: `\the` shows the current language's value (-1 when
            // unset), although `\hyphenationmin` is no number elsewhere.
            let v = self
                .language(self.cur_lang())
                .map_or(-1, |l| l.settings.hyphenation_min);
            return str_toks(&self.print_to_string(|e| e.printer.print_int(v.into())));
        }
        self.scan_something_internal(ValLevel::Tok, false);
        match self.cur_val_level {
            ValLevel::Ident => {
                let f = self.cur_val as u32;
                vec![Token::cs(self.font_id_cs(f))]
            }
            ValLevel::Tok => self.cur_toks.take().map(|l| l.to_vec()).unwrap_or_default(),
            level => {
                let v = self.cur_val;
                let g = self.cur_glue;
                let s = self.print_to_string(|e| match level {
                    ValLevel::Int => e.printer.print_int(v.into()),
                    ValLevel::Dimen => {
                        e.printer.print_scaled(v);
                        e.printer.print_str("pt");
                    }
                    ValLevel::Glue => e.print_spec(&g, Some("pt")),
                    _ => e.print_spec(&g, Some("mu")),
                });
                str_toks(&s)
            }
        }
    }

    /// Inserts the result of `\the` into the input (`ins_the_toks`).
    pub(crate) fn ins_the_toks(&mut self) {
        let list = self.the_toks();
        self.ins_list(Rc::from(list));
    }

    /// Performs a conversion command (`conv_toks`).
    pub(crate) fn conv_toks(&mut self) {
        let c = self.cur_chr;
        let result: Vec<Token> = match c {
            conv::NUMBER | conv::ROMAN_NUMERAL => {
                self.scan_int();
                let v = self.cur_val;
                let s = self.print_to_string(|e| {
                    if c == conv::NUMBER {
                        e.printer.print_int(v.into());
                    } else {
                        e.printer.print_roman_int(v.into());
                    }
                });
                str_toks(&s)
            }
            conv::STRING | conv::CSSTRING | conv::MEANING => {
                let save = self.input.scanner_status;
                self.input.scanner_status = ScannerStatus::Normal;
                self.get_token();
                self.input.scanner_status = save;
                let s = self.print_to_string(|e| {
                    if c == conv::MEANING {
                        e.print_meaning();
                    } else if e.cur_cs != NO_CS {
                        if c == conv::CSSTRING {
                            let name = e.cs_print_name(e.cur_cs);
                            e.printer.print_bytes(&name);
                        } else {
                            e.sprint_cs(e.cur_cs);
                        }
                    } else {
                        e.printer.print_char(e.cur_chr);
                    }
                });
                str_toks(&s)
            }
            conv::FONT_NAME => {
                self.scan_font_ident();
                let f = self.cur_val as u32;
                let s = self.print_to_string(|e| e.print_font_name_and_size(f));
                str_toks(&s)
            }
            conv::FONT_ID => {
                self.scan_font_ident();
                let v = self.cur_val;
                str_toks(v.to_string().as_bytes())
            }
            conv::JOB_NAME => {
                if self.job_name.is_none() {
                    self.open_log_file();
                }
                let quoted = self.has_callback(Callback::ProcessJobname);
                let name = self.shown_job_name();
                // As TeX Live's engines (2018 and later): a job name with a space
                // is given in double quotes, so that `\jobname.aux` stays one
                // file name when LaTeX reads it back. In LuaTeX, the callback
                // that LaTeX's format registers adds them.
                if name.contains(&b' ') && !quoted {
                    str_toks(&[&b"\""[..], &name, b"\""].concat())
                } else {
                    str_toks(&name)
                }
            }
            conv::FORMAT_NAME => str_toks(self.format_name.clone().as_bytes()),
            conv::LUATEX_BANNER => str_toks(self.luatex_banner().as_bytes()),
            conv::LUATEX_REVISION => str_toks(crate::scan::LUATEX_REVISION.as_bytes()),
            conv::PDFTEX_REVISION => str_toks(self.pdftex_revision().as_bytes()),
            conv::PDFTEX_BANNER => str_toks(self.pdftex_banner().as_bytes()),
            conv::PDF_STRCMP => {
                let a = self.scan_expanded_string();
                let b = self.scan_expanded_string();
                str_toks(match a.cmp(&b) {
                    std::cmp::Ordering::Less => b"-1",
                    std::cmp::Ordering::Equal => b"0",
                    std::cmp::Ordering::Greater => b"1",
                })
            }
            conv::PDF_ESCAPE_STRING => {
                let s = self.scan_expanded_string();
                str_toks(&pdf_escape_string(&s))
            }
            conv::PDF_ESCAPE_NAME => {
                let s = self.scan_expanded_string();
                str_toks(&pdf_escape_name(&s))
            }
            conv::PDF_ESCAPE_HEX => {
                let s = self.scan_expanded_string();
                str_toks(&hex_upper(&s))
            }
            conv::PDF_UNESCAPE_HEX => {
                let s = self.scan_expanded_string();
                str_toks(&unescape_hex(&s))
            }
            conv::PDF_MDFIVESUM => {
                let data = if self.scan_keyword("file") {
                    let name = self.scan_expanded_string();
                    self.pdftex_file(&name).and_then(|p| std::fs::read(p).ok())
                } else {
                    Some(self.scan_expanded_string())
                };
                str_toks(
                    &data
                        .map(|d| hex_upper(&retex_pdf::md5::md5(&d)))
                        .unwrap_or_default(),
                )
            }
            conv::PDF_FILESIZE => {
                let name = self.scan_expanded_string();
                let size = self
                    .pdftex_file(&name)
                    .and_then(|p| std::fs::metadata(p).ok())
                    .map(|m| m.len().to_string());
                str_toks(size.unwrap_or_default().as_bytes())
            }
            conv::PDF_FILEMODDATE => {
                let name = self.scan_expanded_string();
                let date = self
                    .pdftex_file(&name)
                    .and_then(|p| std::fs::metadata(p).ok())
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| {
                        crate::clock::StartTime::new(Some(d.as_secs() as i64), false).pdf_date()
                    });
                str_toks(date.unwrap_or_default().as_bytes())
            }
            conv::PDF_CREATIONDATE => str_toks(self.pdf_creation_date().as_bytes()),
            conv::PDF_MATCH => str_toks(self.pdf_match()),
            conv::PDF_FILEDUMP => {
                let s = self.pdf_file_dump();
                str_toks(&s)
            }
            conv::PDF_XIMAGEBBOX => {
                let s = self.pdf_ximage_bbox();
                str_toks(&s)
            }
            conv::PDF_LAST_MATCH => {
                let s = self.pdf_last_match();
                str_toks(&s)
            }
            conv::ETEX_VERSION => {
                let (v, minor) = (crate::scan::ETEX_VERSION, self.etex_minor_version());
                str_toks(format!("{v}.{minor}").as_bytes())
            }
            conv::ETEX_REVISION => str_toks(format!(".{}", self.etex_minor_version()).as_bytes()),
            conv::EXPANDED => self.scan_toks_expanded(),
            conv::UCHAR => {
                self.scan_char_num();
                let ch = self.cur_val as u32;
                let cat = self.eqtb.catcode(ch);
                // LuaTeX: the character with its current category code,
                // with spaces and other non-character categories as other.
                let t = match cat {
                    1 | 2 | 3 | 4 | 6 | 7 | 8 | 10 | 11 | 12 => {
                        Token::char(Cmd::from_u8(cat), if cat == 10 { ' ' as u32 } else { ch })
                    }
                    _ => Token::other(ch),
                };
                vec![t]
            }
            conv::LUA_ESCAPE_STRING => {
                let toks = self.scan_toks_expanded();
                // Observed: unlike \directlua, a macro parameter character
                // comes out once.
                self.single_mac_param = true;
                let s = self.print_to_string(|e| e.show_token_list(&toks, 0, toks.len(), i64::MAX));
                self.single_mac_param = false;
                let escaped = lua_escape(&s);
                str_toks(&escaped)
            }
            conv::DIRECTLUA => {
                // A register number may come first, the Lua state of
                // older LuaTeX: LuaTeX scans it and ignores it, after
                // blanks and \relax (observed; texosquery has
                // \directlua0{…}).
                loop {
                    self.get_x_token();
                    if !matches!(self.cur_cmd, Cmd::Spacer | Cmd::Relax) {
                        break;
                    }
                }
                self.back_input();
                if self.cur_cmd != Cmd::LeftBrace {
                    self.scan_register_num();
                }
                let toks = self.scan_toks_expanded();
                let code = self.lua_code(&toks);
                self.run_lua(&code);
                return;
            }
            conv::UNIFORM_DEVIATE => {
                self.scan_int();
                let v = self.uniform_deviate(self.cur_val);
                str_toks(v.to_string().as_bytes())
            }
            conv::NORMAL_DEVIATE => {
                let v = self.normal_deviate();
                str_toks(v.to_string().as_bytes())
            }
            conv::UMATHCHARCLASS | conv::UMATHCHARFAM | conv::UMATHCHARSLOT => {
                self.scan_char_num();
                let code = self.eqtb.math.get(self.cur_val as u32);
                let v = match c {
                    conv::UMATHCHARCLASS => crate::codes::math_class(code),
                    conv::UMATHCHARFAM => crate::codes::math_fam(code),
                    _ => crate::codes::math_char(code),
                };
                str_toks(v.to_string().as_bytes())
            }
            conv::MATH_STYLE => {
                let v = self.cur_math_style();
                str_toks(v.to_string().as_bytes())
            }
            conv::INSERT_HT => {
                self.scan_register_num();
                let v = self.insert_height(self.cur_val as u32);
                let s = self.print_to_string(|e| {
                    e.printer.print_scaled(v);
                    e.printer.print_str("pt");
                });
                str_toks(&s)
            }
            conv::LEFT_MARGIN_KERN | conv::RIGHT_MARGIN_KERN => {
                self.scan_register_num();
                let v = self.margin_kern(self.cur_val as u32, c == conv::LEFT_MARGIN_KERN);
                let s = match v {
                    Some(v) => self.print_to_string(|e| {
                        e.printer.print_scaled(v);
                        e.printer.print_str("pt");
                    }),
                    None => b"0pt".to_vec(),
                };
                str_toks(&s)
            }
            conv::IMMEDIATE_ASSIGNMENT | conv::IMMEDIATE_ASSIGNED => {
                self.immediate_assignment(c == conv::IMMEDIATE_ASSIGNED);
                return;
            }
            conv::LUAFUNCTION | conv::LUABYTECODE => {
                self.scan_int();
                let n = self.cur_val;
                if c == conv::LUAFUNCTION {
                    self.call_lua_function(n);
                } else {
                    self.call_lua_bytecode(n);
                }
                return;
            }
            _ => Vec::new(),
        };
        self.ins_list(Rc::from(result));
    }

    /// Scans a general text with expansion as `\edef` does, without the
    /// enclosing braces.
    pub fn scan_toks_expanded(&mut self) -> Vec<Token> {
        let s = self.input.scanner_status;
        let w = self.input.warning_index;
        let d = self.def_ref_cs;
        self.def_ref_cs = NO_CS;
        let toks = self.scan_toks(false, true);
        self.input.scanner_status = s;
        self.input.warning_index = w;
        self.def_ref_cs = d;
        toks
    }

    /// The name of a control sequence as `\csstring` prints it.
    pub(crate) fn cs_print_name(&self, cs: crate::hash::CsId) -> Vec<u8> {
        match self.hash.kind(cs) {
            crate::hash::CsKind::Active(c) => crate::utf8x::encode(*c),
            _ => self.hash.name(cs).to_vec(),
        }
    }

    /// Implements `\show`, `\showbox`, `\showthe`, `\showlists`,
    /// `\showgroups`, `\showtokens`, `\showifs` (`show_whatever`).
    pub(crate) fn show_whatever(&mut self) {
        let mut long = true;
        // Default output mode: what is shown is a note, not an error (the
        // log is as TeX writes it).
        let note = self.diagnostics.is_some();
        let history = self.err.history;
        let mut name = String::new();
        if note {
            let n = self.print_to_string(|e| e.print_cmd_chr(e.cur_cmd, e.cur_chr));
            name = String::from_utf8_lossy(&n).into_owned();
        }
        let mut shown = format!("{name}: see the log");
        match self.cur_chr {
            xray::SHOW_LISTS => {
                self.begin_diagnostic();
                self.show_activities();
            }
            xray::SHOW_BOX => {
                self.scan_register_num();
                let n = self.cur_val;
                self.begin_diagnostic();
                self.printer.print_nl("> \\box");
                self.printer.print_int(n.into());
                self.printer.print_char('=' as u32);
                let b = self.eqtb.boxes[n as usize].val;
                if b.is_null() {
                    self.printer.print_str("void");
                } else {
                    self.show_box(b);
                }
            }
            xray::SHOW => {
                self.get_token();
                if note {
                    let text = self.print_to_string(|e| {
                        if e.cur_cs != NO_CS {
                            e.sprint_cs(e.cur_cs);
                            e.printer.print_char('=' as u32);
                        }
                        e.print_meaning();
                    });
                    shown = String::from_utf8_lossy(&text).into_owned();
                }
                self.printer.print_nl("> ");
                if self.cur_cs != NO_CS {
                    self.sprint_cs(self.cur_cs);
                    self.printer.print_char('=' as u32);
                }
                self.print_meaning();
                long = false;
            }
            xray::SHOW_GROUPS => {
                self.begin_diagnostic();
                self.show_save_groups();
            }
            xray::SHOW_IFS => {
                self.begin_diagnostic();
                self.printer.print_nl("");
                self.printer.print_ln();
                if self.cond.stack.is_empty() {
                    self.printer.print_nl("### ");
                    self.printer.print_str("no active conditionals");
                } else {
                    let mut n = self.cond.stack.len();
                    let mut cur_if = self.cond.cur_if;
                    let mut l = self.cond.if_line;
                    let mut m = self.cond.if_limit;
                    loop {
                        self.printer.print_nl("### level ");
                        self.printer.print_int(n as i64);
                        self.printer.print_str(": ");
                        self.print_cmd_chr(Cmd::IfTest, cur_if);
                        if m == crate::cond::FI_CODE {
                            self.print_esc_str("else");
                        }
                        if l != 0 {
                            self.printer.print_str(" entered on line ");
                            self.printer.print_int(l.into());
                        }
                        n -= 1;
                        if n == 0 {
                            break;
                        }
                        let r = self.cond.stack[n];
                        cur_if = r.cur_if;
                        l = r.if_line;
                        m = r.if_limit;
                    }
                }
            }
            _ => {
                // \showthe and \showtokens
                let list = if self.cur_chr == xray::SHOW_TOKENS {
                    self.scan_general_text().to_vec()
                } else {
                    self.the_toks()
                };
                if note {
                    let text = self
                        .print_to_string(|e| e.token_show_list(&list, 0, list.len(), 10_000_000));
                    shown = format!("{name}: {}", String::from_utf8_lossy(&text));
                }
                self.printer.print_nl("> ");
                self.token_show_list(&list, 0, list.len(), 10_000_000);
                long = false;
            }
        }
        if long {
            self.end_diagnostic(true);
            self.print_err("OK");
            if note {
                // Not recorded as an error.
                self.printer.capture = None;
            }
            let online = self.eqtb.int(pg::assign_int::TRACINGONLINE);
            if self.printer.selector == Selector::TermAndLog && online <= 0 {
                self.printer.selector = Selector::TermOnly;
                self.printer.print_str(" (see the transcript file)");
                self.printer.selector = Selector::TermAndLog;
            }
        }
        // common_ending:
        if self.err.interaction < Interaction::ErrorStop {
            self.help(&[]);
            self.err.error_count -= 1;
        } else if self.eqtb.int(pg::assign_int::TRACINGONLINE) > 0 {
            self.help(&[
                "This isn't an error message; I'm just \\showing something.",
                "Type `I\\show...' to show more (e.g., \\show\\cs,",
                "\\showthe\\count10, \\showbox255, \\showlists).",
            ]);
        } else {
            self.help(&[
                "This isn't an error message; I'm just \\showing something.",
                "Type `I\\show...' to show more (e.g., \\show\\cs,",
                "\\showthe\\count10, \\showbox255, \\showlists).",
                "And type `I\\tracingonline=1\\show...' to show boxes and",
                "lists on your terminal as well as in the transcript file.",
            ]);
        }
        if note {
            self.record_note(&shown);
        }
        self.error();
        if note {
            self.err.history = history;
        }
    }
}

/// Escapes a string for use inside a Lua string literal
/// (`\luaescapestring`): backslash, double quote, newline and carriage
/// return get backslash escapes. NUL stays as is, like in LuaTeX (an
/// escape `\0` would swallow following digits, as in `\01`).
pub(crate) fn lua_escape(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for &b in s {
        match b {
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'"' => out.extend_from_slice(b"\\\""),
            b'\'' => out.extend_from_slice(b"\\'"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            _ => out.push(b),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::lua_escape;

    #[test]
    fn lua_escapes() {
        // Values from LuaTeX 1.22: NUL and other control bytes stay raw.
        assert_eq!(
            lua_escape(b"a\x001\x01\t\"\\x'\r\n"),
            b"a\x001\x01\t\\\"\\\\x\\'\\r\\n".to_vec()
        );
    }
}
