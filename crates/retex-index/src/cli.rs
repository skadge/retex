//! makeindex's command line.

use crate::{Error, Options};

/// A parsed makeindex command line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Invocation {
    /// The options, input files included.
    pub options: Options,
    /// `-i`: the entries come from the standard input (and the index goes
    /// to the standard output unless `-o` is given).
    pub stdin: bool,
}

impl Invocation {
    /// Parses the arguments after the program name. Options are single
    /// letters, which may be grouped (`-qc`); `-s`, `-o`, `-t` and `-p`
    /// take the next argument.
    pub fn parse<S: AsRef<str>>(args: &[S]) -> Result<Invocation, Error> {
        let mut inv = Invocation::default();
        let mut i = 0;
        while i < args.len() {
            let arg = args[i].as_ref();
            i += 1;
            let Some(flags) = arg.strip_prefix('-').filter(|f| !f.is_empty()) else {
                if arg == "-" {
                    inv.stdin = true;
                } else {
                    inv.options.inputs.push(arg.to_owned());
                }
                continue;
            };
            // Observed: `-s` and the like take the next argument wherever
            // they are in their group, which goes on (`-sq x.ist`).
            for c in flags.chars() {
                let mut value = |what: &str| -> Result<String, Error> {
                    if i >= args.len() {
                        return Err(Error::Usage(format!("Expected -{c} <{what}>")));
                    }
                    i += 1;
                    Ok(args[i - 1].as_ref().to_owned())
                };
                let o = &mut inv.options;
                match c {
                    'c' => o.compress_blanks = true,
                    'g' => o.german = true,
                    'i' => inv.stdin = true,
                    'l' => o.letter_ordering = true,
                    'q' => o.quiet = true,
                    'r' => o.no_ranges = true,
                    // Locale sorting and Thai support: not done.
                    'L' | 'T' => {}
                    's' => o.style = Some(value("stylefile")?),
                    'o' => o.output = Some(value("ind")?),
                    't' => o.transcript = Some(value("logfile")?),
                    'p' => o.start_page = Some(value("num")?),
                    _ => return Err(Error::Usage(format!("Unknown option -{c}."))),
                }
            }
        }
        Ok(inv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_and_inputs() {
        let inv =
            Invocation::parse(&["-qc", "-s", "gind.ist", "doc.idx", "-o", "doc.ind"]).unwrap();
        assert!(inv.options.quiet && inv.options.compress_blanks);
        assert_eq!(inv.options.style.as_deref(), Some("gind.ist"));
        assert_eq!(inv.options.output.as_deref(), Some("doc.ind"));
        assert_eq!(inv.options.inputs, ["doc.idx"]);
        assert!(Invocation::parse(&["-ss.ist"]).is_err());
        assert_eq!(
            Invocation::parse(&["-sq", "x.ist", "a"])
                .unwrap()
                .options
                .style
                .as_deref(),
            Some("x.ist")
        );
        assert!(Invocation::parse(&["-x"]).is_err());
    }
}
