//! Converts SVG files to PDF as `\includegraphics` does, for comparing
//! the conversion with other renderers: `svg2pdf IN.svg OUT.pdf
//! [FONTDIR...]`. Text finds its fonts in the font directories given;
//! with `RESVG_FAMILIES=1`, the generic families are those of resvg's
//! test suite (Noto Serif, Noto Sans, Noto Mono).

use std::path::{Path, PathBuf};
use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output, fonts @ ..] = args.as_slice() else {
        eprintln!("usage: svg2pdf IN.svg OUT.pdf [FONTDIR...]");
        std::process::exit(2);
    };
    let dirs: Vec<PathBuf> = fonts.iter().map(PathBuf::from).collect();
    let resvg = std::env::var_os("RESVG_FAMILIES").is_some();
    retex_image::svg::set_font_finder(Arc::new(move |family| {
        let family = match family {
            "DejaVu Serif" if resvg => "Noto Serif",
            "DejaVu Sans" if resvg => "Noto Sans",
            "DejaVu Sans Mono" if resvg => "Noto Mono",
            f => f,
        };
        retex_font::names::NameDatabase::shared(dirs.clone(), None)
            .family_files(family)
            .into_iter()
            .map(Path::to_path_buf)
            .collect()
    }));
    let data = std::fs::read(input).unwrap_or_else(|e| {
        eprintln!("{input}: {e}");
        std::process::exit(1)
    });
    match retex_image::svg::to_pdf(&data, Path::new(input).parent()) {
        Ok(c) => {
            for w in &c.warnings {
                eprintln!("warning: {w}");
            }
            if let Err(e) = std::fs::write(output, c.pdf) {
                eprintln!("{output}: {e}");
                std::process::exit(1);
            }
        }
        Err(e) => {
            eprintln!("{input}: {e}");
            std::process::exit(1);
        }
    }
}
