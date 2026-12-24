//! Unmatched braces and runaway arguments.

use super::source::{Pos, line_of, locate, open_braces};
use super::{Context, State, rewrite};
use retex_engine::diag::Diagnostic;

/// Unmatched `}`.
pub(super) fn unmatched_braces(d: &mut Diagnostic, _: &Context, _: &mut State) -> bool {
    match d.message.as_str() {
        "Too many }'s" | "Extra }, or forgotten \\endgroup" => {
            rewrite(d, "unmatched `}`");
            d.notes
                .push("this `}` closes a group that was never opened".to_owned());
            d.help.push(
                "remove it, add the `{` it is meant to close, or write \\} for a brace in the text"
                    .to_owned(),
            );
            true
        }
        "Extra }, or forgotten $" => {
            rewrite(d, "unmatched `}` in a formula");
            d.notes.push(
                "this `}` closes a group opened before the formula began, or the formula's \
                 closing `$` is missing"
                    .to_owned(),
            );
            d.help
                .push("check the braces and `$` of this formula".to_owned());
            true
        }
        // A group ended (by an \end, a `$`, \endgroup) while a group
        // opened inside it is still open: TeX closed that one first.
        "Missing } inserted" => {
            rewrite(d, "missing `}`");
            d.notes.push(
                "a `{` opened earlier is still open where this group or environment ends"
                    .to_owned(),
            );
            d.help.push(
                "add the `}` where the braced text ends (check the braces of the commands' \
                 arguments before this point)"
                    .to_owned(),
            );
            true
        }
        "Missing \\endgroup inserted" => {
            rewrite(d, "missing \\endgroup");
            d.notes.push(
                "a \\begingroup opened earlier is still open where this group ends".to_owned(),
            );
            d.help
                .push("add the \\endgroup that closes it before this point".to_owned());
            true
        }
        "Missing \\right. inserted" => {
            rewrite(d, "\\left without \\right");
            d.notes.push(
                "a \\left in this formula has no matching \\right before the formula ends"
                    .to_owned(),
            );
            d.help.push(
                "add the \\right delimiter (or \\right. for none) in the same formula, \
                 and in the same line of an alignment"
                    .to_owned(),
            );
            true
        }
        "Extra \\endgroup" | "Extra \\right." | "Extra \\right" => {
            let what = d
                .message
                .trim_start_matches("Extra ")
                .trim_end_matches('.')
                .to_owned();
            rewrite(d, format!("unmatched {what}"));
            let opener = if what == "\\endgroup" {
                "\\begingroup"
            } else {
                "\\left"
            };
            d.notes
                .push(format!("this {what} has no {opener} before it"));
            d.help.push(format!(
                "remove it, or add the {opener} it is meant to close"
            ));
            true
        }
        _ => false,
    }
}

/// "File ended while scanning use of \x", "Paragraph ended before \x was
/// complete": a missing `}`.
pub(super) fn runaway_argument(d: &mut Diagnostic, ctx: &Context, st: &mut State) -> bool {
    let (command, file_end) =
        if let Some(rest) = d.message.strip_prefix("File ended while scanning ") {
            let cmd = rest.rsplit_once(" of ").map(|(_, c)| c.to_owned());
            (cmd, true)
        } else if let Some(rest) = d.message.strip_prefix("Paragraph ended before ") {
            (rest.strip_suffix(" was complete").map(str::to_owned), false)
        } else {
            return false;
        };
    st.runaway = true;
    st.runaway_par = !file_end;
    let mut definition = d.message.contains("scanning definition of");
    let file = d.file.clone().or_else(|| ctx.main_file());
    let until = if file_end {
        None
    } else {
        d.line.map(|l| Pos {
            line: l,
            col: d.column.unwrap_or(0),
        })
    };
    let opens = file
        .as_ref()
        .and_then(|f| ctx.source(f))
        .map(|t| open_braces(&t, until))
        .unwrap_or_default();
    let public = command.as_deref().filter(|c| !c.contains('@'));
    let found = opens
        .iter()
        .rev()
        .find(|o| public.is_some() && o.command.as_deref() == public)
        .or_else(|| opens.first());
    let mut shown = found
        .and_then(|o| o.command.clone())
        .or_else(|| public.map(str::to_owned));
    // The body of \newcommand{\x}{…}: name the command defined.
    if let (Some(o), Some(f)) = (found, &file)
        && matches!(
            o.command.as_deref(),
            Some(
                "\\newcommand"
                    | "\\renewcommand"
                    | "\\providecommand"
                    | "\\newcommand*"
                    | "\\renewcommand*"
                    | "\\newenvironment"
                    | "\\renewenvironment"
            )
        )
        && let Some(text) = ctx.source(f)
        && let Some(src) = line_of(&text, o.at.line)
    {
        let before: String = src.chars().take(o.at.col).collect();
        let name = before
            .rsplit_once("command{")
            .or_else(|| before.rsplit_once("command*{"))
            .or_else(|| before.rsplit_once("environment{"))
            .and_then(|(_, r)| r.split_once('}'))
            .map(|(n, _)| n.to_owned());
        if let Some(n) = name {
            shown = Some(n);
            definition = true;
        }
    }
    rewrite(
        d,
        match &shown {
            Some(c) if definition => format!("missing `}}` in the definition of {c}"),
            Some(c) => format!("missing `}}` after the argument of {c}"),
            None => "missing `}`".to_owned(),
        },
    );
    if let (Some(o), Some(f)) = (found, &file) {
        locate(d, ctx, f, o.at.line, o.at.col + 1);
        d.notes.push("this `{` is never closed".to_owned());
    }
    if file_end {
        d.notes
            .push("TeX read to the end of the file looking for the `}`".to_owned());
    } else {
        d.notes.push(
            "the paragraph ended (at a blank line or \\par) inside the argument, which this \
             command does not allow"
                .to_owned(),
        );
    }
    d.help.push(if definition {
        "add the `}` where the definition should end".to_owned()
    } else {
        "add the `}` where the argument should end".to_owned()
    });
    true
}
