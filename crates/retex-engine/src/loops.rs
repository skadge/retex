//! Expansions that never end.
//!
//! TeX expands a macro whose replacement text is the macro itself
//! (`\def\a{\a}`, an expl3 quark such as `\q_no_value`) forever, without
//! a message: nothing changes from one expansion to the next. A
//! parameterless macro whose replacement text is a single control
//! sequence, which leads back to the macro through at most
//! [`CYCLE_LENGTH`] such macros, is reported as an error where its
//! expansion would be expanded again (not under `\expandafter` or Lua's
//! `token.expand`, which expand once): the expansion provably repeats.
//! The macro is then ignored, as an undefined control sequence is.

use crate::Engine;
use crate::hash::CsId;
use crate::input::{Level, TokKind};
use crate::token::Token;

/// How many macros a cycle of single-token replacement texts may have.
pub const CYCLE_LENGTH: usize = 8;

impl TokKind {
    /// The token list parameter a list of this kind comes from
    /// (`everypar` for [`TokKind::EveryParText`]), if any.
    pub fn param_name(self) -> Option<&'static str> {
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
}
