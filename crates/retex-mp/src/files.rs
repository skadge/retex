//! File names, the transcript, and `input` (`mp.w`, "File names").

use crate::Mp;
use crate::codes::*;
use crate::input::*;
use crate::mp::*;

/// File types passed to [`Host::find_file`] (`mp_filetype`).
pub const FILETYPE_PROGRAM: i32 = 2;
/// A TeX font metric file.
pub const FILETYPE_METRICS: i32 = 7;
/// The first file of `readfrom` and `write`.
pub const FILETYPE_TEXT: i32 = 11;

/// What the instance asks of its host: finding and reading files, and the
/// scripts of `runscript` and `btex` (mplib's `find_file`, `run_script`
/// and `make_text` callbacks).
pub trait Host {
    /// The full name of file `name` opened in `mode` (`"r"` or `"w"`) as
    /// a file of type `ftype`, or `None`.
    fn find_file(&mut self, name: &str, mode: &str, ftype: i32) -> Option<String>;

    /// The contents of a file found by [`Host::find_file`].
    fn read_file(&mut self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(path).ok()
    }

    /// Writes a file the job wrote (with `write` or the TFM commands)
    /// where [`Host::find_file`] put it; by default nothing is written,
    /// and the file is only in [`Mp::written_files`].
    fn write_file(&mut self, path: &str, data: &[u8]) {
        let _ = (path, data);
    }

    /// The result of `runscript`, read as MetaPost input. The script may
    /// read the instance's variables through `mp` ([`Mp::get_numeric_value`]
    /// and the others).
    fn run_script(&mut self, mp: &Mp, code: &[u8]) -> Option<Vec<u8>> {
        let _ = mp;
        Some(code.to_vec())
    }

    /// The result of `btex ... etex` (`mode` 0), `verbatimtex` (1) or
    /// `maketext`, read as MetaPost input.
    fn make_text(&mut self, text: &[u8], mode: i32) -> Option<Vec<u8>> {
        let _ = mode;
        Some(text.to_vec())
    }
}

/// A host that finds files in the current directory only, as MetaPost's
/// default `find_file`.
#[derive(Debug, Default)]
pub struct LocalHost;

impl Host for LocalHost {
    fn find_file(&mut self, name: &str, mode: &str, _ftype: i32) -> Option<String> {
        if !mode.starts_with('r') || std::path::Path::new(name).exists() {
            Some(name.to_string())
        } else {
            None
        }
    }
}

const MONTHS: &[u8] = b"JANFEBMARAPRMAYJUNJULAUGSEPOCTNOVDEC";

impl Mp {
    /// `mp_begin_name`.
    pub fn begin_name(&mut self) {
        self.cur_name.clear();
        self.cur_area.clear();
        self.cur_ext.clear();
        self.area_delimiter = -1;
        self.ext_delimiter = -1;
        self.quoted_filename = false;
        self.cur_string.clear();
    }

    /// `mp_more_name`: adds `c` to the name; `false` at its end.
    pub fn more_name(&mut self, c: u8) -> bool {
        if c == b'"' {
            self.quoted_filename = !self.quoted_filename;
        } else if (c == b' ' || c == b'\t') && !self.quoted_filename {
            return false;
        } else {
            if c == b'/' || c == b'\\' {
                self.area_delimiter = self.cur_string.len() as i32;
                self.ext_delimiter = -1;
            } else if c == b'.' {
                self.ext_delimiter = self.cur_string.len() as i32;
            }
            self.cur_string.push(c);
        }
        true
    }

    /// `mp_end_name`.
    pub fn end_name(&mut self) {
        let s = std::mem::take(&mut self.cur_string);
        let mut start = 0;
        if self.area_delimiter >= 0 {
            let len = self.area_delimiter as usize + 1;
            self.cur_area = String::from_utf8_lossy(&s[..len]).into_owned();
            start = len;
        }
        let end = if self.ext_delimiter < 0 {
            s.len()
        } else {
            self.cur_ext = String::from_utf8_lossy(&s[self.ext_delimiter as usize..]).into_owned();
            self.ext_delimiter as usize
        };
        self.cur_name = String::from_utf8_lossy(&s[start..end]).into_owned();
    }

    /// `mp_print_file_name`.
    pub fn print_file_name(&mut self, n: &str, a: &str, e: &str) {
        let must_quote = a.contains(' ') || n.contains(' ') || e.contains(' ');
        if must_quote {
            self.print_char(b'"');
        }
        self.print(a);
        self.print(n);
        self.print(e);
        if must_quote {
            self.print_char(b'"');
        }
    }

    /// `mp_pack_file_name`.
    pub fn pack_file_name(&mut self, n: &str, a: &str, e: &str) {
        self.name_of_file = format!("{a}{n}{e}");
    }

    /// `mp_scan_file_name`: a file name from the input buffer.
    pub fn scan_file_name(&mut self) {
        self.begin_name();
        while self.buffer[self.cur_input.loc] == b' ' {
            self.cur_input.loc += 1;
        }
        loop {
            let c = self.buffer[self.cur_input.loc];
            if c == b';' || c == b'%' {
                break;
            }
            if !self.more_name(c) {
                break;
            }
            self.cur_input.loc += 1;
        }
        self.end_name();
    }

    /// `mp_ptr_scan_file` (also `mp_str_scan_file`).
    pub fn str_scan_file(&mut self, s: &[u8]) {
        self.begin_name();
        for &c in s {
            if !self.more_name(c) {
                break;
            }
        }
        self.end_name();
    }

    /// `mp_pack_job_name`.
    pub fn pack_job_name(&mut self, s: &str) {
        self.cur_name = self.job_name.clone().unwrap_or_default();
        self.cur_area.clear();
        self.cur_ext = s.to_string();
        let (n, a, e) = (
            self.cur_name.clone(),
            self.cur_area.clone(),
            self.cur_ext.clone(),
        );
        self.pack_file_name(&n, &a, &e);
    }

    /// `@<Fix up mp->internal[mp_job_name]@>`.
    pub fn fix_up_job_name(&mut self) {
        if let Some(j) = self.job_name.clone() {
            self.internal[JOB_NAME as usize].s = Some(j.as_bytes().into());
        }
    }

    /// `mp_prompt_file_name`: in the library, a fatal error.
    pub fn prompt_file_name(&mut self, s: &str, e: &str) {
        if s == "input file name" {
            self.print_err("I can't open file `");
        } else {
            self.print_err("I can't write on file `");
        }
        if s == "file name for output" {
            let n = self.name_of_file.clone();
            self.print(&n);
        } else {
            let (n, a, x) = (
                self.cur_name.clone(),
                self.cur_area.clone(),
                self.cur_ext.clone(),
            );
            self.print_file_name(&n, &a, &x);
        }
        self.print("'.");
        if e.is_empty() {
            self.show_context();
        }
        self.print_nl("Please type another ");
        self.print(s);
        self.fatal_error("*** (job aborted, file error in nonstop mode)");
    }

    /// `mp_open_log_file`: starts the transcript (mplib's `log` stream).
    pub fn open_log_file(&mut self) {
        if self.log_opened {
            return;
        }
        let old_setting = self.selector;
        if self.job_name.is_none() {
            self.job_name = Some("mpout".into());
            self.fix_up_job_name();
        }
        self.pack_job_name(".log");
        self.selector = LOG_ONLY;
        self.log_opened = true;
        let banner = self.banner.clone();
        self.log_out.extend_from_slice(banner.as_bytes());
        self.print("  ");
        let d = self.internal_value(DAY).round_unscaled();
        self.print_int(d as i64);
        self.print_char(b' ');
        let m = self.internal_value(MONTH).round_unscaled();
        if (1..=12).contains(&m) {
            for k in (3 * m - 3)..(3 * m) {
                self.log_out.push(MONTHS[k as usize]);
            }
        }
        self.print_char(b' ');
        let y = self.internal_value(YEAR).round_unscaled();
        self.print_int(y as i64);
        self.print_char(b' ');
        let h = self.internal_value(HOUR).round_unscaled();
        self.print_dd(h);
        self.print_char(b':');
        let mi = self.internal_value(MINUTE).round_unscaled();
        self.print_dd(mi);
        self.selector = old_setting + 2;
    }

    /// `mp_try_extension`: opens `cur_name` with extension `ext` in the
    /// current input level.
    fn try_extension(&mut self, ext: &str) -> bool {
        let (n, a) = (self.cur_name.clone(), self.cur_area.clone());
        self.pack_file_name(&n, &a, ext);
        if self.open_in_cur_file() {
            return true;
        }
        self.pack_file_name(&n, "", ext);
        self.open_in_cur_file()
    }

    /// Opens `name_of_file` as the current input file.
    fn open_in_cur_file(&mut self) -> bool {
        let name = self.name_of_file.clone();
        let Some(path) = self.host.find_file(&name, "r", FILETYPE_PROGRAM) else {
            return false;
        };
        let Some(data) = self.host.read_file(&path) else {
            return false;
        };
        if self.print_found_names {
            self.name_of_file = path;
        }
        let i = self.cur_input.index as usize;
        self.input_file[i] = Some(InFile { data, pos: 0 });
        true
    }

    /// `mp_start_input`: `input`.
    pub fn start_input(&mut self) {
        while self.token_state() && self.cur_input.nloc.is_null() {
            self.end_token_list();
        }
        if self.token_state() {
            self.error(
                "File names can't appear within macros",
                &[
                    "Sorry...I've converted what follows to tokens,",
                    "possibly garbaging the name you gave.",
                    "Please delete the tokens and insert the name again.",
                ],
                true,
            );
        }
        if self.file_state() {
            self.scan_file_name();
        } else {
            self.cur_name.clear();
            self.cur_ext.clear();
            self.cur_area.clear();
        }
        loop {
            self.begin_file_reading();
            if self.cur_ext.is_empty() {
                if self.try_extension(".mp") || self.try_extension("") || self.try_extension(".mf")
                {
                    break;
                }
            } else {
                let e = self.cur_ext.clone();
                if self.try_extension(&e) {
                    break;
                }
            }
            self.end_file_reading();
            self.prompt_file_name("input file name", "");
        }
        let fname = self.name_of_file.clone();
        if self.job_name.is_none() {
            self.job_name = Some(self.cur_name.clone());
            self.fix_up_job_name();
        }
        if !self.log_opened {
            self.open_log_file();
        }
        if self.term_offset as usize + fname.len() > self.max_print_line as usize - 2 {
            self.print_ln();
        } else if self.term_offset > 0 || self.file_offset > 0 {
            self.print_char(b' ');
        }
        self.print_char(b'(');
        self.open_parens += 1;
        self.print(&fname);
        self.cur_input.name = Name::Str(self.cur_name.as_bytes().into());
        // Read the first line of the new file.
        let i = self.cur_input.index as usize;
        self.line_stack[i] = 1;
        let mut f = self.input_file[i].take().unwrap_or_default();
        let _ = self.input_ln(&mut f);
        self.input_file[i] = Some(f);
        self.firm_up_the_line();
        let limit = self.cur_input.limit;
        self.buffer_room(limit);
        self.buffer[limit] = b'%';
        self.first = limit + 1;
        self.cur_input.loc = self.cur_input.start;
    }
}
