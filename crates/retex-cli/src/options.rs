//! The options of a build that the library ([`crate::Retex`]) and the
//! worker share: how they are written in a worker's request, how they are
//! read from one, and the command-line options they stand for.
//!
//! The three conversions name every field, without `..`: an option added
//! to [`BuildOptions`] does not compile until each of them has it.

use serde_json::Value;

use crate::ShellEscape;
use crate::embed::{Identity, PdfX};

/// The options of a build, wherever it runs.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BuildOptions {
    pub(crate) identity: Identity,
    pub(crate) synctex: bool,
    pub(crate) symbols: bool,
    pub(crate) halt_on_error: bool,
    pub(crate) draft_images: bool,
    /// The most passes; `None`: retex's own limit.
    pub(crate) passes: Option<u32>,
    pub(crate) shell: ShellEscape,
    /// The PDF/X asked for. The three options after it apply only with it.
    pub(crate) pdfx: Option<PdfX>,
    pub(crate) bleed_mm: Option<f32>,
    pub(crate) crop_marks: bool,
    pub(crate) output_intent: Option<String>,
    /// TeX's search path, as `TEXINPUTS`.
    pub(crate) texinputs: Option<String>,
}

impl BuildOptions {
    /// The `options` of a worker's build request.
    pub(crate) fn to_json(&self) -> Value {
        let BuildOptions {
            identity,
            synctex,
            symbols,
            halt_on_error,
            draft_images,
            passes,
            shell,
            pdfx,
            bleed_mm,
            crop_marks,
            output_intent,
            texinputs,
        } = self;
        serde_json::json!({
            "identity": identity.name(),
            "synctex": synctex,
            "symbols": symbols,
            "halt_on_error": halt_on_error,
            "draft_images": draft_images,
            "passes": passes,
            "shell": shell.name(),
            // For a worker of an earlier version, which reads only this.
            "shell_escape": *shell == ShellEscape::On,
            "pdfx": pdfx.map(PdfX::name),
            "bleed_mm": bleed_mm,
            "crop_marks": crop_marks,
            "output_intent": output_intent,
            "texinputs": texinputs,
        })
    }

    /// The options of a build request, which any program may have written:
    /// one that is missing, or not of its type, has its default.
    pub(crate) fn from_json(v: &Value) -> BuildOptions {
        let on = |k: &str| v[k].as_bool() == Some(true);
        let text = |k: &str| v[k].as_str().map(str::to_owned);
        BuildOptions {
            identity: v["identity"]
                .as_str()
                .and_then(Identity::from_name)
                .unwrap_or_default(),
            synctex: on("synctex"),
            symbols: on("symbols"),
            halt_on_error: on("halt_on_error"),
            draft_images: on("draft_images"),
            passes: v["passes"]
                .as_u64()
                .map(|n| u32::try_from(n).unwrap_or(u32::MAX).max(1)),
            shell: shell_from_json(v),
            pdfx: v["pdfx"].as_str().and_then(PdfX::from_name),
            bleed_mm: v["bleed_mm"].as_f64().map(|b| b as f32),
            crop_marks: on("crop_marks"),
            output_intent: text("output_intent"),
            texinputs: text("texinputs"),
        }
    }

    /// The command-line options.
    pub(crate) fn arguments(&self) -> Vec<String> {
        let BuildOptions {
            identity,
            synctex,
            symbols,
            halt_on_error,
            draft_images,
            passes,
            shell,
            pdfx,
            bleed_mm,
            crop_marks,
            output_intent,
            texinputs,
        } = self;
        let mut out = Vec::new();
        match identity {
            Identity::Auto => {}
            Identity::LuaLatex | Identity::PdfLatex => {
                out.push(format!("--compat={}", identity.name()));
            }
        }
        for (on, option) in [
            (synctex, "-synctex=-1"),
            (symbols, "--symbols"),
            (halt_on_error, "-halt-on-error"),
            (draft_images, "--draft-images"),
        ] {
            if *on {
                out.push(option.to_owned());
            }
        }
        if let Some(n) = passes {
            out.push(format!("--passes={n}"));
        }
        out.push(shell.option().to_owned());
        if let Some(v) = pdfx {
            out.push(format!("-output-format=pdf,{}", v.name()));
            if let Some(b) = bleed_mm {
                out.push(format!("--bleed={b}mm"));
            }
            if *crop_marks {
                out.push("--crop-marks".to_owned());
            }
            if let Some(i) = output_intent {
                out.push(format!("--output-intent={i}"));
            }
        }
        if let Some(p) = texinputs {
            out.push(format!("--texinputs={p}"));
        }
        out
    }
}

/// The shell escape of a build request: `shell` (`off`, `in-process`,
/// `restricted`, `on`), else a client's `shell_escape` of an earlier
/// version (`true`: on, `false`: off), else the default, in process.
fn shell_from_json(v: &Value) -> ShellEscape {
    if let Some(m) = v["shell"].as_str().and_then(ShellEscape::from_name) {
        return m;
    }
    match v["shell_escape"].as_bool() {
        Some(true) => ShellEscape::On,
        Some(false) => ShellEscape::Off,
        None => ShellEscape::default(),
    }
}

impl Identity {
    /// The name in a build request and, but for `auto`, of `--compat`.
    fn name(self) -> &'static str {
        match self {
            Identity::Auto => "auto",
            Identity::LuaLatex => "lualatex",
            Identity::PdfLatex => "pdflatex",
        }
    }

    fn from_name(name: &str) -> Option<Identity> {
        [Identity::Auto, Identity::LuaLatex, Identity::PdfLatex]
            .into_iter()
            .find(|i| i.name() == name)
    }
}

impl PdfX {
    /// The name in a build request and of `--output-format`.
    fn name(self) -> &'static str {
        match self {
            PdfX::X4 => "pdf-x4",
            PdfX::X1a => "pdf-x1a",
        }
    }

    fn from_name(name: &str) -> Option<PdfX> {
        [PdfX::X4, PdfX::X1a].into_iter().find(|v| v.name() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Options that all differ from their defaults (no `..`: a new option
    /// is added here too).
    fn all() -> BuildOptions {
        BuildOptions {
            identity: Identity::PdfLatex,
            synctex: true,
            symbols: true,
            halt_on_error: true,
            draft_images: true,
            passes: Some(3),
            shell: ShellEscape::Restricted,
            pdfx: Some(PdfX::X1a),
            bleed_mm: Some(3.3),
            crop_marks: true,
            output_intent: Some("FOGRA39".to_owned()),
            texinputs: Some("/a dir//:".to_owned()),
        }
    }

    #[test]
    fn a_request_gives_the_options_back() {
        for o in [all(), BuildOptions::default()] {
            let line = o.to_json().to_string();
            let read = serde_json::from_str(&line).unwrap();
            assert_eq!(BuildOptions::from_json(&read), o);
        }
        for identity in [Identity::Auto, Identity::LuaLatex, Identity::PdfLatex] {
            for shell in [
                ShellEscape::Off,
                ShellEscape::InProcess,
                ShellEscape::Restricted,
                ShellEscape::On,
            ] {
                for pdfx in [None, Some(PdfX::X4), Some(PdfX::X1a)] {
                    let o = BuildOptions {
                        identity,
                        shell,
                        pdfx,
                        ..BuildOptions::default()
                    };
                    assert_eq!(BuildOptions::from_json(&o.to_json()), o);
                }
            }
        }
    }

    #[test]
    fn the_command_line_of_all_options() {
        assert_eq!(
            all().arguments(),
            [
                "--compat=pdflatex",
                "-synctex=-1",
                "--symbols",
                "-halt-on-error",
                "--draft-images",
                "--passes=3",
                "--shell-restricted",
                "-output-format=pdf,pdf-x1a",
                "--bleed=3.3mm",
                "--crop-marks",
                "--output-intent=FOGRA39",
                "--texinputs=/a dir//:",
            ]
        );
        assert_eq!(BuildOptions::default().arguments(), ["--shell-in-process"]);
        // Every argument is one the command line knows.
        let args = crate::cmdline::parse_args(all().arguments().into_iter()).unwrap();
        assert!(args.warnings.is_empty(), "{:?}", args.warnings);
    }

    #[test]
    fn requests_of_other_programs() {
        let read = |s: &str| BuildOptions::from_json(&serde_json::from_str(s).unwrap());
        assert_eq!(read("null"), BuildOptions::default());
        // Values of other types and unknown names.
        let odd = r#"{"identity": "tex", "synctex": 1, "passes": "2", "pdfx": "pdf",
            "shell": "all", "texinputs": [], "other": true}"#;
        assert_eq!(read(odd), BuildOptions::default());
        assert_eq!(read(r#"{"passes": 0}"#).passes, Some(1));
        // The clients of before `shell`.
        assert_eq!(read(r#"{"shell_escape": true}"#).shell, ShellEscape::On);
        assert_eq!(read(r#"{"shell_escape": false}"#).shell, ShellEscape::Off);
        let both = r#"{"shell": "restricted", "shell_escape": false}"#;
        assert_eq!(read(both).shell, ShellEscape::Restricted);
    }
}
