//! Pages as images ([`retex::Document::render`]). A test program of their
//! own: a build changes the process's current directory while it runs,
//! which a test of `embed.rs` checks.

use retex::{Error, RenderOptions, Retex};

#[test]
fn renders_pages_to_images() {
    let doc = Retex::new()
        .passes(1)
        .compile(
            "\\documentclass[a4paper]{article}\\pagestyle{empty}\n\\begin{document}\n\
             \\[ \\int_0^1 x^2\\,dx = \\frac13 \\]\n\\newpage\nSecond page.\n\\end{document}\n",
        )
        .expect("build");
    assert_eq!(doc.pages(), 2);
    // A4 (595.28 × 841.89 points) at 72 dpi, rounded up.
    let img = doc.render(0, 72.0).expect("render");
    assert_eq!((img.width, img.height), (596, 842));
    assert_eq!(img.rgba.len(), 596 * 842 * 4);
    assert_eq!(&img.rgba[..4], &[255, 255, 255, 255], "white background");
    let dark = img
        .rgba
        .chunks_exact(4)
        .filter(|p| p[0] < 100 && p[1] < 100 && p[2] < 100)
        .count();
    assert!(dark > 20, "{dark} dark pixels");
    assert_eq!(img.rgb().len(), 596 * 842 * 3);
    // At twice the resolution, twice the size.
    let big = doc.render(1, 144.0).expect("render");
    assert_eq!((big.width, big.height), (1191, 1684));
    // Transparent where nothing is painted, opaque ink.
    let options = RenderOptions::new().dpi(72.0);
    let alpha = doc
        .render_with(0, &options.transparent(true))
        .expect("render");
    assert_eq!(alpha.rgba[3], 0);
    assert!(alpha.rgba.chunks_exact(4).any(|p| p[3] > 200));
    // Cropped: the formula and a margin of 2 points.
    let crop = doc.render_with(0, &options.crop(true)).expect("render");
    assert!(
        crop.width < 200 && crop.height < 60 && crop.width > crop.height,
        "{crop:?}"
    );
    assert_eq!(&crop.rgba[..4], &[255, 255, 255, 255], "the margin");
    // PNG files.
    let png = doc.to_png(0, 36.0).expect("png");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(alpha.to_png().expect("png").starts_with(b"\x89PNG"));
    // Every page, and the errors.
    let all = doc.render_all(&options.dpi(36.0)).expect("pages");
    assert_eq!(all.len(), 2);
    assert_eq!(all[1].width, 298);
    assert!(matches!(
        doc.render(2, 72.0),
        Err(Error::NoSuchPage { page: 2, pages: 2 })
    ));
    assert!(matches!(doc.render(0, 0.0), Err(Error::InvalidArgument(_))));
    assert!(matches!(doc.render(0, 1e6), Err(Error::InvalidArgument(_))));
    // One page as an SVG document of its own, A4 in points.
    let svg = doc.page_to_svg(1).expect("svg");
    assert!(svg.contains("<svg"), "{svg:.300}");
    assert!(svg.contains("viewBox=\"0 0 595."), "{svg:.300}");
    let pages = doc.pages_to_svg().expect("svg");
    assert_eq!(pages.len(), 2);
    assert!(pages[1].contains("viewBox=\"0 0 595."));
    assert!(matches!(
        doc.page_to_svg(2),
        Err(Error::NoSuchPage { page: 2, pages: 2 })
    ));
    // The ids an SVG defines start with the page's number, and with the
    // prefix asked for: SVGs inlined in one HTML page do not clash.
    let ids = |svg: &str| -> Vec<String> {
        svg.split(" id=\"")
            .skip(1)
            .map(|s| s[..s.find('"').unwrap()].to_owned())
            .collect()
    };
    let first = ids(&pages[0]);
    assert!(!first.is_empty(), "{:.400}", pages[0]);
    assert!(first.iter().all(|id| id.starts_with("p1-")), "{first:?}");
    assert!(ids(&pages[1]).iter().all(|id| id.starts_with("p2-")));
    assert_eq!(ids(&svg), ids(&pages[1]));
    let options = retex::SvgOptions::new().id_prefix("eq7-");
    let mine = ids(&doc.page_to_svg_with(0, &options).expect("svg"));
    assert!(mine.iter().all(|id| id.starts_with("eq7-p1-")), "{mine:?}");
    let all = doc.pages_to_svg_with(&options).expect("svg");
    assert!(ids(&all[1]).iter().all(|id| id.starts_with("eq7-p2-")));
    // Every reference is to an id the document defines.
    for page in &all {
        let defined = ids(page);
        for r in page
            .split("url(#")
            .skip(1)
            .chain(page.split("href=\"#").skip(1))
        {
            let r = &r[..r.find([')', '"']).unwrap()];
            assert!(defined.iter().any(|d| d == r), "{r} is not defined");
        }
    }
    let odd = retex::SvgOptions::new().id_prefix("7 eq");
    let odd = ids(&doc.page_to_svg_with(0, &odd).expect("svg"));
    assert!(odd.iter().all(|id| id.starts_with("_7_eqp1-")), "{odd:?}");
}

/// PNG and JPEG images are drawn (mwe's example images: grey fields).
#[test]
fn renders_raster_images() {
    let doc = Retex::new()
        .passes(1)
        .compile(
            "\\documentclass{article}\\usepackage{graphicx}\\pagestyle{empty}\n\
             \\begin{document}\n\\includegraphics[width=6cm]{example-image-a.png}\n\
             \\newpage\n\\includegraphics[width=6cm]{example-image.jpg}\n\\end{document}\n",
        )
        .expect("build");
    for page in 0..2 {
        let img = doc.render(page, 72.0).expect("render");
        let grey = img
            .rgba
            .chunks_exact(4)
            .filter(|p| (60..235).contains(&p[0]) && p[0].abs_diff(p[2]) < 40)
            .count();
        assert!(grey > 5000, "page {page}: {grey} grey pixels");
    }
}
