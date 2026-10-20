//! Converts a PDF file into one SVG document: `pdf2svg IN.pdf OUT.svg`.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output] = args.as_slice() else {
        eprintln!("usage: pdf2svg IN.pdf OUT.svg");
        std::process::exit(2);
    };
    let pdf = match retex_image::pdf::PdfFile::open(std::path::Path::new(input)) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{input}: {e}");
            std::process::exit(1);
        }
    };
    let c = retex_svg::convert(&pdf);
    for w in &c.warnings {
        eprintln!("warning: {w}");
    }
    if let Err(e) = std::fs::write(output, c.svg) {
        eprintln!("{output}: {e}");
        std::process::exit(1);
    }
}
