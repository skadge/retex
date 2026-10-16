//! Image inclusion: what `\saveimageresource` needs to know about PNG,
//! JPEG and PDF files, and the data the PDF backend embeds.
//!
//! [`probe`] reads an image's size and resolution (or a PDF page's box);
//! [`natural_size`] turns them into TeX dimensions the way LuaTeX does.
//! The behaviour was established black-box against LuaTeX 1.22: images
//! without a usable resolution count as 72 dpi; PNG resolutions are
//! rounded to whole dpi; JPEG JFIF densities in dots per centimetre are
//! truncated to whole dpi; an Exif resolution takes precedence over JFIF.

pub mod jpeg;
pub mod pdf;
pub mod png;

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
    /// A page of a PDF file.
    Pdf,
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
}

/// Scaled points per PostScript point (65536 × 72.27 / 72).
const SP_PER_BP: f64 = 65_781.76;

/// The size of the image in scaled points, (width, height), as LuaTeX
/// computes it.
pub fn natural_size(info: &Info) -> (i32, i32) {
    let round = |bp: f64| (bp * SP_PER_BP).round() as i32;
    if let Some([llx, lly, urx, ury]) = info.bbox {
        return (round(urx - llx), round(ury - lly));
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
    } else if data.windows(5).take(1024).any(|w| w == b"%PDF-") {
        Some(Kind::Pdf)
    } else {
        None
    }
}

/// Reads what `\saveimageresource` needs: for a PDF, page `page`
/// (1-based) and its box `page_box`.
pub fn probe(data: &[u8], page: u32, page_box: PageBox) -> Result<Info, Error> {
    match kind_of(data).ok_or(Error::UnknownFormat)? {
        Kind::Png => png::probe(data),
        Kind::Jpeg => jpeg::probe(data),
        Kind::Pdf => {
            let doc = pdf::PdfFile::parse(data)?;
            let pages = doc.page_count();
            let bbox = doc
                .page_box(page.clamp(1, pages.max(1)), page_box)
                .ok_or_else(|| Error::Malformed("PDF page has no media box".into()))?;
            Ok(Info {
                kind: Kind::Pdf,
                width_px: 0,
                height_px: 0,
                x_dpi: 0,
                y_dpi: 0,
                pages,
                bbox: Some(bbox),
                warnings: Vec::new(),
            })
        }
    }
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
}
