//! Expansions that never end.
//!
//! TeX expands a macro whose replacement text is the macro itself
//! (`\def\a{\a}`, an expl3 quark such as `\q_no_value`) forever, without
//! a message: nothing changes from one expansion to the next. retex stops
//! such loops in two ways.
//!
//! * A parameterless macro whose replacement text is a single control
//!   sequence, which leads back to the macro through at most
//!   [`CYCLE_LENGTH`] such macros, is reported as an error where its
//!   expansion would be expanded again (not under `\expandafter` or Lua's
//!   `token.expand`, which expand once): the expansion provably repeats.
//!   The macro is then ignored, as an undefined control sequence is.
//! * A watchdog counts macro expansions. When [`Engine::max_expansions`]
//!   of them happen without main control executing a command (every
//!   assignment, box and character goes through it) and without a line
//!   of input being read, the run stops with a fatal error that names the
//!   macros expanded most often in the last [`SAMPLE`] expansions (as
//!   many as the limit, if it is lower).
//!
//! When a format is dumped, [`Engine::job_start_loops`] looks for such a
//! macro in the token lists a job starts with (`\everyjob`, `\everypar`,
//! ...): LaTeX puts into `\everyjob` what `\file_get:nnN` read when the
//! format was built, and `\q_no_value` when the file was not found. The
//! files looked for and not found while the format was built are in
//! [`Engine::missing_files`], for the message.
//!
//! The watchdog costs an increment and a comparison per macro call; every
//! [`WATCH_INTERVAL`] calls it also flushes the log, so that a run that
//! is killed leaves its log up to that point.

use std::collections::HashMap;

use crate::Engine;
use crate::hash::CsId;
use crate::input::{Level, TokKind};
use crate::token::Token;

/// The default of [`Engine::max_expansions`]: about 5 to 20 seconds of
/// expansion. The longest stretch without progress in the documents
/// retex is tested on is under 1.2 million expansions
/// (docs/design/cli-ux.md, section 14).
pub const DEFAULT_MAX_EXPANSIONS: u64 = 100_000_000;

/// How many macros a cycle of single-token replacement texts may have.
pub const CYCLE_LENGTH: usize = 8;

/// The expansions between two checks of the watchdog.
const WATCH_INTERVAL: u64 = 1 << 20;

/// The expansions counted by macro, once the limit is reached, before the
/// run stops.
const SAMPLE: u64 = 100_000;

/// The watchdog's state.
#[derive(Debug, Default)]
pub(crate) struct Watchdog {
    /// Macro calls so far.
    pub(crate) expansions: u64,
    /// The value of `expansions` at the last command or input line.
    pub(crate) progress: u64,
    /// The value of `expansions` at which [`Engine::expansion_watch`]
    /// runs next.
    pub(crate) next: u64,
    /// The macros expanded since the limit was reached, and when the
    /// counting started.
    sample: Option<(u64, HashMap<CsId, u32>)>,
    /// The longest stretch without progress seen by a check (within
    /// [`WATCH_INTERVAL`] of the longest there was), for
    /// `RETEX_DEBUG_EXPANSIONS`.
    longest: u64,
}

impl Watchdog {
    /// Main control executed a command, or a line was read.
    #[inline]
    pub(crate) fn progress(&mut self) {
        self.progress = self.expansions;
    }
}

impl TokKind {
    /// The token list parameter a list of this kind comes from
    /// (`everypar` for [`TokKind::EveryParText`]), if any.
    pub(crate) fn param_name(self) -> Option<&'static str> {
        Some(match self {
            TokKind::OutputText => "output",
            TokKind::EveryParText => "everypar",
            TokKind::EveryMathText => "everymath",
            TokKind::EveryDisplayText => "everydisplay",
            TokKind::EveryHboxText => "everyhbox",
            TokKind::EveryVboxText => "everyvbox",
            TokKind::EveryJobText => "everyjob",
            TokKind::EveryCrText => "everycr",
            TokKind::EveryEofText => "everyeof",
            TokKind::MarkText => "mark",
            TokKind::WriteText => "write",
            _ => return None,
        })
    }
}

impl Engine {
    /// The macros through which the parameterless macro `cs`, whose
    /// replacement text is the single control sequence `next`, leads
    /// back to itself, if it does: empty when `next` is `cs`. Every macro
    /// of the cycle after the first must not be `\protected`, since an
    /// `\edef` stops at it.
    pub(crate) fn expansion_cycle(&self, cs: CsId, mut next: CsId) -> Option<Vec<CsId>> {
        let mut through = Vec::new();
        loop {
            if next == cs {
                return Some(through);
            }
            if through.len() + 1 >= CYCLE_LENGTH {
                return None;
            }
            let mac = self.eqtb.meaning(next).mac.as_ref()?;
            let t = &mac.tokens;
            if mac.protected || t.len() != 2 || t[0] != Token::END_MATCH || !t[1].is_cs() {
                return None;
            }
            through.push(next);
            next = t[1].cs_id();
        }
    }

    /// The macros of the token lists a job starts with whose expansion
    /// would never end, in words (`\everyjob holds \x, whose replacement
    /// text is \q_no_value, which expands to itself`), for the warning
    /// of a format build.
    pub fn job_start_loops(&mut self) -> Vec<String> {
        use crate::primitives_gen::assign_toks as t;
        let lists = [
            (t::EVERYJOB, "everyjob"),
            (t::EVERYPAR, "everypar"),
            (t::EVERYMATH, "everymath"),
            (t::EVERYDISPLAY, "everydisplay"),
            (t::EVERYHBOX, "everyhbox"),
            (t::EVERYVBOX, "everyvbox"),
            (t::EVERYCR, "everycr"),
            (t::EVERYEOF, "everyeof"),
            (t::OUTPUT, "output"),
        ];
        let mut found = Vec::new();
        for (param, name) in lists {
            let toks = self.eqtb.toks_param(param).clone();
            let mut seen = Vec::new();
            for tok in toks.iter().filter(|t| t.is_cs()) {
                let cs = tok.cs_id();
                if seen.contains(&cs) {
                    continue;
                }
                seen.push(cs);
                if let Some(path) = self.loop_path(cs) {
                    found.push(self.describe_loop(name, &path));
                }
            }
        }
        found
    }

    /// The macros from `cs` along replacement texts of a single control
    /// sequence to one that expands to itself (directly or through a
    /// cycle), which ends the path; `None` if there is none within
    /// [`CYCLE_LENGTH`] steps.
    fn loop_path(&self, cs: CsId) -> Option<Vec<CsId>> {
        let mut path = vec![cs];
        let mut cur = cs;
        for _ in 0..CYCLE_LENGTH {
            let mac = self.eqtb.meaning(cur).mac.as_ref()?;
            let t = &mac.tokens;
            if t.len() != 2 || t[0] != Token::END_MATCH || !t[1].is_cs() {
                return None;
            }
            if self.expansion_cycle(cur, t[1].cs_id()).is_some() {
                return Some(path);
            }
            cur = t[1].cs_id();
            path.push(cur);
        }
        None
    }

    /// The finding of [`job_start_loops`](Self::job_start_loops) for
    /// list `list` and the path of [`loop_path`](Self::loop_path).
    fn describe_loop(&mut self, list: &str, path: &[CsId]) -> String {
        let names: Vec<String> = path.iter().map(|&c| self.cs_text(c)).collect();
        let last = path[path.len() - 1];
        let quark = names.last().cloned().unwrap_or_default();
        let mut s = format!("\\{list} holds {}", names[0]);
        for n in &names[1..] {
            s.push_str(&format!(", whose replacement text is {n}"));
        }
        s.push_str(", which expands to itself");
        if self.hash.name(last) == b"q_no_value" {
            s.push_str(&format!(
                " ({quark} is what expl3 stores for a lookup that failed, such as \
                 \\file_get:nnN of a file that is not found)"
            ));
        }
        s
    }

    /// The name of control sequence `cs` as messages show it.
    pub(crate) fn cs_text(&mut self, cs: CsId) -> String {
        String::from_utf8_lossy(&self.print_to_string(|e| e.sprint_cs(cs))).into_owned()
    }

    /// Where the token read from input level `level` came from, for a
    /// help line: `\everyjob`, `the replacement text of \foo`; `None`
    /// for a file, whose line the context shows.
    fn level_source(&mut self, level: usize) -> Option<String> {
        let (kind, name) = match self.input.stack.get(level)? {
            Level::Tokens(t) => (t.kind, t.name),
            Level::Text(_) => return None,
        };
        if let Some(p) = kind.param_name() {
            let esc = self.print_to_string(|e| e.print_esc_str(p));
            return Some(String::from_utf8_lossy(&esc).into_owned());
        }
        match kind {
            TokKind::Macro => Some(format!("the replacement text of {}", self.cs_text(name))),
            TokKind::LocalText => Some("tokens given by Lua".to_owned()),
            _ => None,
        }
    }

    /// The macro whose replacement text is the token being expanded, the
    /// quark `cs`, and nothing else (an expl3 variable that holds it),
    /// with the input level it was read from.
    fn quark_holder(&self, cs: CsId) -> Option<(CsId, usize)> {
        let top = self.input.stack.len().checked_sub(1)?;
        let Level::Tokens(t) = &self.input.stack[top] else {
            return None;
        };
        let body = &self.eqtb.meaning(t.name).mac.as_ref()?.tokens;
        (t.kind == TokKind::Macro
            && body.len() == 2
            && body[0] == Token::END_MATCH
            && body[1] == Token::cs(cs))
        .then(|| (t.name, top.saturating_sub(1)))
    }

    /// Reports that macro `cs` expands to itself (through the macros
    /// `through`); the caller then ignores it.
    pub(crate) fn report_self_expanding(&mut self, cs: CsId, through: &[CsId]) {
        let name = self.cs_text(cs);
        let bare = self.hash.name(cs).to_vec();
        let quark = through.is_empty() && bare.starts_with(b"q_");
        let holder = if quark { self.quark_holder(cs) } else { None };
        let source = match holder {
            Some((_, level)) => self.level_source(level),
            None => self.level_source(self.input.stack.len().wrapping_sub(1)),
        };
        let holder = holder.map(|(h, _)| self.cs_text(h));
        self.print_err("Macro ");
        self.sprint_cs(cs);
        self.printer.print_str(" expands to itself");
        if !through.is_empty() {
            self.printer.print_str(" through ");
            for (i, &c) in through.iter().enumerate() {
                if i > 0 {
                    self.printer.print_str(", ");
                }
                self.sprint_cs(c);
            }
        }
        let mut help = Vec::new();
        if quark {
            help.push(format!(
                "{name} is an expl3 quark, a macro whose replacement"
            ));
            help.push("text is itself, so its expansion would never end; quarks".to_owned());
            help.push("are compared (\\quark_if_nil:NTF, \\ifx), not expanded.".to_owned());
            if bare == b"q_no_value" {
                help.push("expl3 stores \\q_no_value in a variable when a lookup fails".to_owned());
                help.push("(\\file_get:nnN of a file that is not found, \\prop_get:NnN".to_owned());
                help.push("of a key that is not there).".to_owned());
            }
            if let Some(h) = &holder {
                help.push(format!(
                    "The variable {h} holds {name} and was used as text."
                ));
            }
        } else if through.is_empty() {
            help.push(format!(
                "The replacement text of {name} is {name} alone, so its"
            ));
            help.push("expansion would never end.".to_owned());
        } else {
            help.push("The replacement text of each of these macros is the next".to_owned());
            help.push("one alone, and the last leads back to the first, so their".to_owned());
            help.push("expansion would never end.".to_owned());
        }
        if let Some(s) = source {
            help.push(format!("It was read from {s}."));
        }
        help.push("I'll ignore it.".to_owned());
        self.help_owned(help);
        self.error();
    }

    /// The watchdog's check, every [`WATCH_INTERVAL`] macro calls and at
    /// every call once the limit is reached.
    #[cold]
    #[inline(never)]
    pub(crate) fn expansion_watch(&mut self) {
        let sample = self.sample_size();
        let w = &mut self.watchdog;
        let since = w.expansions - w.progress;
        w.longest = w.longest.max(since);
        if self.max_expansions == 0 || since < self.max_expansions {
            w.sample = None;
            let left = if self.max_expansions == 0 {
                WATCH_INTERVAL
            } else {
                (self.max_expansions - since).min(WATCH_INTERVAL)
            };
            w.next = w.expansions + left;
            self.printer.flush_log();
            return;
        }
        let now = w.expansions;
        let (start, counts) = w.sample.get_or_insert_with(|| (now, HashMap::new()));
        if *start < w.progress {
            // Progress since the counting started: not the same loop.
            w.sample = None;
            w.next = now + 1;
            return;
        }
        *counts.entry(self.cur_cs).or_default() += 1;
        w.next = now + 1;
        if now - *start >= sample {
            self.expansion_loop_stop();
        }
    }

    /// The expansions counted by macro before the run stops: [`SAMPLE`],
    /// at most the limit.
    fn sample_size(&self) -> u64 {
        SAMPLE.min(self.max_expansions)
    }

    /// `RETEX_DEBUG_EXPANSIONS`: the run's macro expansions and its
    /// longest stretch of them without progress, on stderr (the
    /// calibration of [`DEFAULT_MAX_EXPANSIONS`]).
    pub(crate) fn report_expansions(&self) {
        if std::env::var_os("RETEX_DEBUG_EXPANSIONS").is_some() {
            let w = &self.watchdog;
            eprintln!(
                "[expansions] {} macro expansions, at most {} without progress (to within {})",
                w.expansions,
                w.longest.max(w.expansions - w.progress),
                WATCH_INTERVAL
            );
        }
    }

    /// Ends the run for an expansion loop.
    fn expansion_loop_stop(&mut self) -> ! {
        let counts = self
            .watchdog
            .sample
            .take()
            .map(|(_, c)| c)
            .unwrap_or_default();
        let mut top: Vec<(CsId, u32)> = counts.into_iter().collect();
        top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        top.truncate(5);
        let total = self.sample_size() as f64;
        let names: Vec<String> = top
            .iter()
            .map(|&(cs, n)| {
                format!(
                    "{} ({:.0}%)",
                    self.cs_text(cs),
                    (f64::from(n) * 100.0 / total).min(100.0)
                )
            })
            .collect();
        let limit = self.max_expansions;
        self.normalize_selector();
        self.print_err("Expansion loop (no command in ");
        self.printer.print_int(limit as i64);
        self.printer.print_str(" macro expansions)");
        let mut help = vec![
            format!("TeX expanded macros {limit} times without executing a"),
            "command or reading a line of input, as an endless loop does.".to_owned(),
        ];
        if !names.is_empty() {
            help.push(format!(
                "Expanded most often in the last {} expansions:",
                self.sample_size()
            ));
            for chunk in names.chunks(3) {
                help.push(format!("  {}", chunk.join(", ")));
            }
        }
        help.push("A document that needs more expansions raises the limit with".to_owned());
        help.push("--max-expansions=N or RETEX_MAX_EXPANSIONS (0: no limit).".to_owned());
        self.help_owned(help);
        self.succumb();
    }
}
