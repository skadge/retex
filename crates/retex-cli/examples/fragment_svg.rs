//! Typesets one formula and writes it as an SVG and a PNG file, with the
//! metrics that place it on the baseline of a line of text.
//!
//! ```text
//! cargo run -p retex --example fragment_svg -- '\int_0^1 x^2\,dx = \frac13' formula
//! ```
//!
//! writes `formula.svg` and `formula.png` (300 dpi, transparent) and
//! prints the box's width, height and depth, and an HTML `<img>` element
//! that lowers the picture by its depth. `--inline` typesets the formula
//! in text style (`$...$`) instead of display style.

use retex::fragments::{Batch, DiagnosticRef, Fragment, FragmentMode};
use retex::{RenderOptions, Retex, Severity};

/// TeX points (1/72.27 inch) to PDF points (1/72 inch, CSS's `pt`).
fn bp(pt: f32) -> f32 {
    pt * 72.0 / 72.27
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let inline = args.iter().any(|a| a == "--inline");
    args.retain(|a| a != "--inline");
    let [source, out] = match args.as_slice() {
        [s] => [s.clone(), "formula".to_owned()],
        [s, o] => [s.clone(), o.clone()],
        _ => {
            eprintln!("usage: fragment_svg [--inline] LATEX-MATH [OUTPUT-NAME]");
            std::process::exit(2);
        }
    };
    let mode = if inline {
        FragmentMode::InlineMath
    } else {
        FragmentMode::DisplayMath
    };
    let batch = Batch::new(
        "\\documentclass{article}\n\\usepackage{amsmath,amssymb}",
        &[Fragment {
            id: 0,
            source,
            mode,
        }],
    );
    let job = batch.file_name().trim_end_matches(".tex");
    let doc = Retex::new().passes(1).job_name(job).compile(batch.text())?;
    let places: Vec<DiagnosticRef> = doc
        .diagnostics()
        .iter()
        .map(|d| DiagnosticRef::new(d.file.as_deref(), d.line, d.severity == Severity::Error))
        .collect();
    let result = batch.results(doc.log(), doc.pages(), &places).remove(0);
    let Some(page) = result.page else {
        for f in &result.diagnostics {
            let d = &doc.diagnostics()[f.index];
            eprintln!("line {}: {}", f.line, d.message);
        }
        if let Some(why) = result.refused {
            eprintln!("{why}");
        }
        std::process::exit(1);
    };
    std::fs::write(format!("{out}.svg"), doc.page_to_svg(page)?)?;
    let image = doc.render_with(page, &RenderOptions::new().dpi(300.0).transparent(true))?;
    std::fs::write(format!("{out}.png"), image.to_png()?)?;
    let (w, h, d) = (result.width_pt, result.height_pt, result.depth_pt);
    println!("width {w:.3} pt, height {h:.3} pt, depth {d:.3} pt (TeX points)");
    println!(
        "{out}.png: {} x {} pixels, baseline {:.1} pixels below the top",
        image.width,
        image.height,
        h * 300.0 / 72.27
    );
    println!(
        "<img src=\"{out}.svg\" style=\"vertical-align: -{:.3}pt; height: {:.3}pt\">",
        bp(d),
        bp(h + d)
    );
    Ok(())
}
