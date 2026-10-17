//! Image XObjects: JPEG data copied as is, PNG data copied with PNG
//! predictors when possible, decoded rasters (with an alpha mask)
//! otherwise.

use std::io::Write;

use retex_image::jpeg::Header;
use retex_image::png::{Copy, Raster};

use crate::Error;
use crate::object::ObjRef;
use crate::writer::PdfWriter;

/// Image data to embed.
#[derive(Clone, Copy, Debug)]
pub enum ImageData<'a> {
    /// A JPEG file, embedded unchanged (`/DCTDecode`).
    Jpeg {
        /// The file.
        data: &'a [u8],
        /// Its parsed header.
        header: Header,
    },
    /// A PNG whose compressed data is copied.
    PngCopy(&'a Copy),
    /// Decoded pixels.
    Raster(&'a Raster),
}

fn color_space(components: u8) -> &'static str {
    match components {
        1 => "/DeviceGray",
        4 => "/DeviceCMYK",
        _ => "/DeviceRGB",
    }
}

/// The `/ProcSet` entries a page using `img` gets (observed: `/ImageB`
/// for grey images, `/ImageC` for colour ones, both `/ImageC` and
/// `/ImageI` for indexed ones; the soft mask adds nothing).
pub fn procset(img: &ImageData<'_>) -> u8 {
    use crate::document::{PROCSET_B, PROCSET_C, PROCSET_I};
    let grey_or_colour = |components: u8| {
        if components == 1 {
            PROCSET_B
        } else {
            PROCSET_C
        }
    };
    match img {
        ImageData::Jpeg { header, .. } => grey_or_colour(header.components),
        ImageData::PngCopy(c) if c.palette.is_some() => PROCSET_C | PROCSET_I,
        ImageData::PngCopy(c) => grey_or_colour(c.colors),
        ImageData::Raster(r) => grey_or_colour(r.components),
    }
}

/// Writes `img` as object `r`; `attr` holds extra dictionary entries
/// (`\saveimageresource attr {…}`).
pub fn write_image<W: Write>(
    w: &mut PdfWriter<W>,
    r: ObjRef,
    img: ImageData<'_>,
    attr: &[u8],
) -> Result<(), Error> {
    let attr = String::from_utf8_lossy(attr);
    let attr = if attr.trim().is_empty() {
        String::new()
    } else {
        format!(" {}", attr.trim())
    };
    match img {
        ImageData::Jpeg { data, header } => {
            let decode = if header.components == 4 && header.adobe {
                " /Decode [ 1 0 1 0 1 0 1 0 ]"
            } else {
                ""
            };
            let entries = format!(
                "/Type /XObject /Subtype /Image /Width {} /Height {} /BitsPerComponent {} \
                 /ColorSpace {}{decode}{attr} /Filter /DCTDecode",
                header.width,
                header.height,
                header.bits,
                color_space(header.components)
            );
            w.write_stream(r, entries.as_bytes(), data, false)
        }
        ImageData::PngCopy(c) => {
            let cs = match &c.palette {
                Some(p) => {
                    let mut hex = String::with_capacity(p.len() * 2);
                    for b in p {
                        hex.push_str(&format!("{b:02X}"));
                    }
                    format!("[ /Indexed /DeviceRGB {} <{hex}> ]", p.len() / 3 - 1)
                }
                None => color_space(c.colors).to_owned(),
            };
            let entries = format!(
                "/Type /XObject /Subtype /Image /Width {} /Height {} /BitsPerComponent {} \
                 /ColorSpace {cs}{attr} /Filter /FlateDecode /DecodeParms << /Predictor 15 \
                 /Colors {} /BitsPerComponent {} /Columns {} >>",
                c.width, c.height, c.bits, c.colors, c.bits, c.width
            );
            w.write_stream(r, entries.as_bytes(), &c.idat, false)
        }
        ImageData::Raster(ras) => {
            let smask = match &ras.alpha {
                Some(alpha) => {
                    let m = w.alloc();
                    let entries = format!(
                        "/Type /XObject /Subtype /Image /Width {} /Height {} \
                         /BitsPerComponent {} /ColorSpace /DeviceGray",
                        ras.width, ras.height, ras.bits
                    );
                    w.write_stream(m, entries.as_bytes(), alpha, true)?;
                    format!(" /SMask {m}")
                }
                None => String::new(),
            };
            let entries = format!(
                "/Type /XObject /Subtype /Image /Width {} /Height {} /BitsPerComponent {} \
                 /ColorSpace {}{smask}{attr}",
                ras.width,
                ras.height,
                ras.bits,
                color_space(ras.components)
            );
            w.write_stream(r, entries.as_bytes(), &ras.data, true)
        }
    }
}
