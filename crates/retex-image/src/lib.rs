//! A part of [retex](https://docs.rs/retex) without a stable API: its
//! items may change in any release. Programs use the
//! [`retex`](https://docs.rs/retex) crate.
//!
//! Image inclusion: what `\saveimageresource` needs to know about PNG,
//! JPEG, JPEG 2000, JBIG2, PDF and SVG files (LuaTeX's formats) and GIF,
//! WebP, TIFF and JPEG XL files, and the data the PDF backend embeds. An
//! SVG file is converted into a one-page PDF file ([`svg`]) and from then
//! on is a PDF page; GIF, WebP, TIFF and JPEG XL files are decoded
//! ([`raster`], [`jxl`]).
//!
//! [`probe`] reads an image's size and resolution (or a PDF page's box);
//! [`natural_size`] turns them into TeX dimensions the way LuaTeX does.
//! The behaviour was established black-box against LuaTeX 1.22: images
//! without a usable resolution count as 72 dpi; PNG resolutions are
//! rounded to whole dpi; JPEG JFIF densities in dots per centimetre are
//! truncated to whole dpi; an Exif resolution takes precedence over JFIF.

pub mod jbig2;
pub mod jpeg;
pub mod jpx;
pub mod jxl;
pub mod pdf;
pub mod png;
pub mod raster;
mod rgba;
pub mod svg;

pub use rgba::{Rgba8, decode_rgba8};

/// The most pixels a decoded image may have (2^27, a square of 11585
/// pixels, 49 cm at 600 dpi): the size of a damaged or hostile file's
/// header is not trusted beyond that, since decoding allocates the whole
/// image up front.
pub const MAX_PIXELS: u64 = 1 << 27;

thread_local! {
    static CONTAINED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f`, a call into a library that may panic on a damaged or hostile
/// file (SVG parsing, through `usvg`): `None` if it panicked. A panic hook
/// asks [`panic_is_contained`] whether to stay quiet.
pub fn contained<T>(f: impl FnOnce() -> T) -> Option<T> {
    let before = CONTAINED.replace(true);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    CONTAINED.set(before);
    r.ok()
}

/// Whether this thread is inside [`contained`], whose panics are caught
/// and reported as errors in the file.
pub fn panic_is_contained() -> bool {
    CONTAINED.get()
}

/// Errors while reading an image.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The data is not a supported image format.
    #[error("unknown image format")]
    UnknownFormat,
    /// The file is damaged or uses an unsupported feature.
    #[error("{0}")]
    Malformed(String),
}

/// The kind of an image file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// PNG.
    Png,
    /// JPEG.
    Jpeg,
    /// JPEG 2000 (JP2 or JPX).
    Jpx,
    /// A page of a JBIG2 file.
    Jbig2,
    /// A page of a PDF file.
    Pdf,
    /// GIF (its first frame).
    Gif,
    /// WebP.
    Webp,
    /// TIFF (its first image).
    Tiff,
    /// JPEG XL (its first frame).
    Jxl,
}

/// Which box of a PDF page to use (`\saveimageresource mediabox …`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageBox {
    /// `/MediaBox`.
    Media,
    /// `/CropBox` (the default; falls back to the media box).
    #[default]
    Crop,
    /// `/BleedBox`.
    Bleed,
    /// `/TrimBox`.
    Trim,
    /// `/ArtBox`.
    Art,
}

/// What `\saveimageresource` learns from an image file.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    /// The format.
    pub kind: Kind,
    /// Width in pixels (raster images).
    pub width_px: u32,
    /// Height in pixels (raster images).
    pub height_px: u32,
    /// Horizontal resolution in dpi, 0 if unknown.
    pub x_dpi: u32,
    /// Vertical resolution in dpi, 0 if unknown.
    pub y_dpi: u32,
    /// Number of pages (1 for raster images).
    pub pages: u32,
    /// The selected PDF page box, in PostScript points
    /// (`[llx, lly, urx, ury]`).
    pub bbox: Option<[f64; 4]>,
    /// Warnings LuaTeX prints for this file, as (category, message).
    pub warnings: Vec<(String, String)>,
    /// The PDF page's `/Rotate` (0, 90, 180 or 270; 0 for raster images).
    /// The natural size of a page rotated by 90 or 270 degrees has width
    /// and height swapped.
    pub rotate: u32,
    /// The version in a PDF file's header, (major, minor); compare it with
    /// the output version with [`pdf::version_message`].
    pub pdf_version: Option<(u32, u32)>,
}

/// Scaled points per PostScript point (65536 × 72.27 / 72).
const SP_PER_BP: f64 = 65_781.76;

/// The size of the image in scaled points, (width, height), as LuaTeX
/// computes it.
pub fn natural_size(info: &Info) -> (i32, i32) {
    let round = |bp: f64| (bp * SP_PER_BP).round() as i32;
    if let Some([llx, lly, urx, ury]) = info.bbox {
        let (w, h) = (round(urx - llx), round(ury - lly));
        return if info.rotate % 180 == 90 {
            (h, w)
        } else {
            (w, h)
        };
    }
    let dim = |px: u32, dpi: u32| {
        let dpi = if dpi == 0 { 72 } else { dpi };
        round(f64::from(px) * 72.0 / f64::from(dpi))
    };
    (
        dim(info.width_px, info.x_dpi),
        dim(info.height_px, info.y_dpi),
    )
}

/// The kind of `data`, from its signature.
pub fn kind_of(data: &[u8]) -> Option<Kind> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Kind::Png)
    } else if data.starts_with(&[0xFF, 0xD8]) {
        Some(Kind::Jpeg)
    } else if data.starts_with(jpx::SIGNATURE) {
        Some(Kind::Jpx)
    } else if data.starts_with(jbig2::SIGNATURE) {
        Some(Kind::Jbig2)
    } else if raster::is_gif(data) {
        Some(Kind::Gif)
    } else if raster::is_webp(data) {
        Some(Kind::Webp)
    } else if raster::is_tiff(data) {
        Some(Kind::Tiff)
    } else if jxl::is_jxl(data) {
        Some(Kind::Jxl)
    } else if data.windows(5).take(1024).any(|w| w == b"%PDF-") {
        Some(Kind::Pdf)
    } else {
        None
    }
}

/// Reads what `\saveimageresource` needs: for a PDF, page `page`
/// (1-based) and its box `page_box`.
pub fn probe(data: &[u8], page: u32, page_box: PageBox) -> Result<Info, Error> {
    if svg::is_svg(data) {
        let c = svg::to_pdf(data, None)?;
        let mut f = pdf::PdfFile::from_vec(c.pdf)?;
        f.notes = c.warnings;
        return pdf_info(&f, page, page_box);
    }
    match kind_of(data).ok_or(Error::UnknownFormat)? {
        Kind::Png => png::probe(data),
        Kind::Jpeg => jpeg::probe(data),
        Kind::Jpx => jpx::probe(data),
        Kind::Jbig2 => jbig2::probe(data, page),
        Kind::Pdf => pdf_info(&pdf::PdfFile::parse(data)?, page, page_box),
        k @ (Kind::Gif | Kind::Webp | Kind::Tiff) => raster::probe(k, data),
        Kind::Jxl => jxl::probe(data),
    }
}

/// What `\saveimageresource` learns from page `page` of a parsed PDF file.
/// The errors carry LuaTeX's messages ("required page '5' does not
/// exist").
pub fn pdf_info(doc: &pdf::PdfFile, page: u32, page_box: PageBox) -> Result<Info, Error> {
    let p = doc.page(page)?;
    let mut warnings = Vec::new();
    if p.bad_rotate {
        warnings.push(("pdf inclusion".to_owned(), pdf::BAD_ROTATE.to_owned()));
    }
    for n in &doc.notes {
        warnings.push(("svg inclusion".to_owned(), n.clone()));
    }
    Ok(Info {
        kind: Kind::Pdf,
        width_px: 0,
        height_px: 0,
        x_dpi: 0,
        y_dpi: 0,
        pages: doc.page_count(),
        bbox: Some(p.bbox(page_box)),
        warnings,
        rotate: p.rotate,
        pdf_version: Some(doc.version()),
    })
}

/// Like [`probe`] for a file, reading only the start of PNG and JPEG
/// files (where their headers are) unless more is needed.
pub fn probe_file(path: &std::path::Path, page: u32, page_box: PageBox) -> Result<Info, Error> {
    use std::io::Read;
    let io = |e: std::io::Error| Error::Malformed(format!("{}: {e}", path.display()));
    let mut file = std::fs::File::open(path).map_err(io)?;
    let mut head = Vec::with_capacity(HEAD);
    file.by_ref()
        .take(HEAD as u64)
        .read_to_end(&mut head)
        .map_err(io)?;
    if kind_of(&head) == Some(Kind::Pdf) || svg::is_svg(&head) {
        // Parsed once per file (see `PdfFile::open_cached`).
        return pdf_info(&*pdf::PdfFile::open_cached(path)?, page, page_box);
    }
    if head.len() == HEAD
        && matches!(kind_of(&head), Some(Kind::Png | Kind::Jpeg))
        && let Ok(info) = probe(&head, page, page_box)
    {
        return Ok(info);
    }
    file.read_to_end(&mut head).map_err(io)?;
    probe(&head, page, page_box)
}

/// How much of a raster image [`probe_file`] reads first.
const HEAD: usize = 64 * 1024;

#[cfg(test)]
mod tests {
    use super::*;

    /// (file, width sp, height sp) observed with LuaTeX 1.22.
    const EXPECTED: &[(&str, i32, i32)] = &[
        ("rgb-72.png", 7893811, 5262541),
        ("rgb-300dpi.png", 1894515, 1263010),
        ("rgb-96x150dpi.png", 5920358, 2526020),
        ("gray.png", 2020816, 1515612),
        ("rgba.png", 3946906, 2631270),
        ("palette.png", 3289088, 3289088),
        ("gray16.png", 2105016, 1052508),
        ("q-72.jpg", 7893811, 5262541),
        ("q-200dpi.jpg", 2841772, 1894515),
        ("cmyk.jpg", 5920358, 4604723),
        ("gray.jpg", 5262541, 3946906),
        ("progressive.jpg", 5683544, 3789029),
        ("dpcm.jpg", 5627271, 3751514),
    ];

    #[test]
    fn sizes_match_luatex() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
        for &(name, w, h) in EXPECTED {
            let data = std::fs::read(dir.join(name)).unwrap();
            let info = probe(&data, 1, PageBox::Crop).unwrap();
            assert_eq!(natural_size(&info), (w, h), "{name}");
        }
    }

    #[test]
    fn contained_panics() {
        assert_eq!(super::contained(|| 1), Some(1));
        let r: Option<()> = super::contained(|| {
            assert!(super::panic_is_contained());
            panic!("a damaged file");
        });
        assert!(r.is_none());
        assert!(!super::panic_is_contained());
    }
}
