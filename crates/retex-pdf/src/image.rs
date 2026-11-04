//! Image XObjects: JPEG, JPEG 2000 and JBIG2 data copied as is, PNG
//! data copied with PNG predictors when possible, decoded rasters (with
//! an alpha mask) otherwise, compressed with Flate or, for images that
//! were lossy already (WebP), as JPEG.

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
    /// A JPEG 2000 file, embedded unchanged (`/JPXDecode`: the file gives
    /// the colour space and the depth).
    Jpx {
        /// The file.
        data: &'a [u8],
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
    },
    /// A page of a JBIG2 file (`/JBIG2Decode`), with the file's globals
    /// stream if it needs one.
    Jbig2 {
        /// The page.
        page: &'a retex_image::jbig2::Page,
        /// The `/JBIG2Globals` stream, written already.
        globals: Option<ObjRef>,
    },
    /// A PNG whose compressed data is copied.
    PngCopy(&'a Copy),
    /// Decoded pixels.
    Raster(&'a Raster),
    /// Decoded pixels, already compressed (see [`CompressedRaster`]).
    CompressedRaster(&'a CompressedRaster),
}

/// A decoded image whose samples (and alpha channel) are compressed as
/// [`PdfWriter::compress`] compresses them, or whose samples are a JPEG
/// ([`jpeg`](Self::jpeg)): what a [`Raster`] becomes in the PDF, ready to
/// be cached between runs (decoding and compressing are the costly part
/// of embedding such images).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompressedRaster {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Colour components per pixel: 1 or 3.
    pub components: u8,
    /// Bits per component: 8 or 16.
    pub bits: u8,
    /// The compressed samples: Flate data, or a JPEG file if `dct`.
    pub data: Vec<u8>,
    /// Whether `data` is a JPEG file (`/DCTDecode`).
    pub dct: bool,
    /// The compressed alpha channel (Flate), if any.
    pub alpha: Option<Vec<u8>>,
}

const CACHE_MAGIC: &[u8; 8] = b"RTXIMG2\n";

/// The JPEG quality of [`CompressedRaster::jpeg`]. At 90 the encoder
/// keeps the colour at full resolution (no chroma subsampling), and the
/// magazine sample's two lossy WebP photographs (1024 × 1536 pixels)
/// become JPEG files of 600 to 650 KB that differ from the decoded WebP
/// by 39.5 to 39.8 dB PSNR, at most 28 levels in a pixel. At 85 (with
/// subsampled colour, the encoder's default below 90) they would be about
/// 30% smaller and lose detail in red and blue edges; at 95, 35% larger
/// for 3 dB.
pub const JPEG_QUALITY: u8 = 90;

impl CompressedRaster {
    /// Compresses `r` for `w`; `None` if `w` does not compress streams.
    pub fn new<W: Write>(r: &Raster, w: &PdfWriter<W>) -> Result<Option<Self>, Error> {
        let Some(data) = w.compress(&r.data)? else {
            return Ok(None);
        };
        let alpha = match &r.alpha {
            Some(a) => match w.compress(a)? {
                Some(c) => Some(c),
                None => return Ok(None),
            },
            None => None,
        };
        Ok(Some(CompressedRaster {
            width: r.width,
            height: r.height,
            components: r.components,
            bits: r.bits,
            data,
            dct: false,
            alpha,
        }))
    }

    /// `r` as a JPEG at [`JPEG_QUALITY`], its alpha channel compressed for
    /// `w`; `None` if `w` does not compress streams, or `r` is not 8-bit
    /// grey or RGB or is too large for JPEG (65535 pixels a side).
    pub fn jpeg<W: Write>(r: &Raster, w: &PdfWriter<W>) -> Result<Option<Self>, Error> {
        let color = match (r.components, r.bits) {
            (1, 8) => jpeg_encoder::ColorType::Luma,
            (3, 8) => jpeg_encoder::ColorType::Rgb,
            _ => return Ok(None),
        };
        let (Ok(width), Ok(height)) = (u16::try_from(r.width), u16::try_from(r.height)) else {
            return Ok(None);
        };
        if w.compress_level() == 0 {
            return Ok(None);
        }
        let alpha = match &r.alpha {
            Some(a) => w.compress(a)?,
            None => None,
        };
        let mut data = Vec::new();
        let mut e = jpeg_encoder::Encoder::new(&mut data, JPEG_QUALITY);
        e.set_optimized_huffman_tables(true);
        if e.encode(&r.data, width, height, color).is_err() {
            return Ok(None);
        }
        Ok(Some(CompressedRaster {
            width: r.width,
            height: r.height,
            components: r.components,
            bits: r.bits,
            data,
            dct: true,
            alpha,
        }))
    }

    /// Serializes the image (for a cache file).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = CACHE_MAGIC.to_vec();
        out.extend_from_slice(&self.width.to_le_bytes());
        out.extend_from_slice(&self.height.to_le_bytes());
        out.push(self.components);
        out.push(self.bits);
        out.push(u8::from(self.dct));
        out.extend_from_slice(&(self.data.len() as u64).to_le_bytes());
        out.extend_from_slice(&self.data);
        if let Some(a) = &self.alpha {
            out.extend_from_slice(&(a.len() as u64).to_le_bytes());
            out.extend_from_slice(a);
        }
        out
    }

    /// Reads an image written by [`to_bytes`](Self::to_bytes).
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let b = b.strip_prefix(CACHE_MAGIC.as_slice())?;
        let u32_at = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
        let len_at =
            |i: usize| usize::try_from(u64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?)).ok();
        let (width, height) = (u32_at(0)?, u32_at(4)?);
        let (components, bits) = (*b.get(8)?, *b.get(9)?);
        let dct = match *b.get(10)? {
            0 => false,
            1 => true,
            _ => return None,
        };
        let n = len_at(11)?;
        let data = b.get(19..19 + n)?.to_vec();
        let rest = &b[19 + n..];
        let alpha = if rest.is_empty() {
            None
        } else {
            let m = usize::try_from(u64::from_le_bytes(rest.get(..8)?.try_into().ok()?)).ok()?;
            let a = rest.get(8..8 + m)?;
            if rest.len() != 8 + m {
                return None;
            }
            Some(a.to_vec())
        };
        Some(CompressedRaster {
            width,
            height,
            components,
            bits,
            data,
            dct,
            alpha,
        })
    }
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
        // Observed: none.
        ImageData::Jpx { .. } | ImageData::Jbig2 { .. } => 0,
        ImageData::PngCopy(c) if c.palette.is_some() => PROCSET_C | PROCSET_I,
        ImageData::PngCopy(c) => grey_or_colour(c.colors),
        ImageData::Raster(r) => grey_or_colour(r.components),
        ImageData::CompressedRaster(r) => grey_or_colour(r.components),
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
        ImageData::Jpx {
            data,
            width,
            height,
        } => {
            let entries = format!(
                "/Type /XObject /Subtype /Image /Width {width} /Height {height}{attr} \
                 /Filter /JPXDecode"
            );
            w.write_stream(r, entries.as_bytes(), data, false)
        }
        ImageData::Jbig2 { page, globals } => {
            let parms = match globals {
                Some(g) => format!(" /DecodeParms [ << /JBIG2Globals {g} >> ]"),
                None => String::new(),
            };
            let entries = format!(
                "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray \
                 /BitsPerComponent 1{attr} /Filter [ /JBIG2Decode ]{parms}",
                page.width, page.height
            );
            w.write_stream(r, entries.as_bytes(), &page.stream, false)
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
        ImageData::CompressedRaster(ras) => {
            // As for `Raster`, with the compression already done.
            let smask = match &ras.alpha {
                Some(alpha) => {
                    let m = w.alloc();
                    let entries = format!(
                        "/Type /XObject /Subtype /Image /Width {} /Height {} \
                         /BitsPerComponent {} /ColorSpace /DeviceGray",
                        ras.width, ras.height, ras.bits
                    );
                    w.write_stream_compressed(m, entries.as_bytes(), alpha)?;
                    format!(" /SMask {m}")
                }
                None => String::new(),
            };
            let filter = if ras.dct { " /Filter /DCTDecode" } else { "" };
            let entries = format!(
                "/Type /XObject /Subtype /Image /Width {} /Height {} /BitsPerComponent {} \
                 /ColorSpace {}{smask}{attr}{filter}",
                ras.width,
                ras.height,
                ras.bits,
                color_space(ras.components)
            );
            if ras.dct {
                w.write_stream(r, entries.as_bytes(), &ras.data, false)
            } else {
                w.write_stream_compressed(r, entries.as_bytes(), &ras.data)
            }
        }
    }
}

#[cfg(test)]
mod cache_tests {
    use super::CompressedRaster;

    #[test]
    fn compressed_rasters_round_trip() {
        for (alpha, dct) in [(None, false), (Some(vec![9, 8, 7]), false), (None, true)] {
            let c = CompressedRaster {
                width: 3,
                height: 2,
                components: 3,
                bits: 8,
                data: vec![1, 2, 3, 4],
                dct,
                alpha,
            };
            let b = c.to_bytes();
            assert_eq!(CompressedRaster::from_bytes(&b), Some(c));
            assert_eq!(CompressedRaster::from_bytes(&b[..b.len() - 1]), None);
        }
        assert_eq!(CompressedRaster::from_bytes(b"RTXIMG0\n"), None);
    }

    #[test]
    fn rasters_as_jpeg() {
        use crate::writer::{PdfWriter, WriterOptions};
        let raster = |components: u8, bits: u8, alpha: bool| retex_image::png::Raster {
            width: 16,
            height: 8,
            components,
            bits,
            data: (0..16 * 8 * usize::from(components) * usize::from(bits / 8))
                .map(|i| (i * 7) as u8)
                .collect(),
            alpha: alpha.then(|| vec![128; 16 * 8]),
        };
        let w = PdfWriter::new(Vec::new(), WriterOptions::default()).unwrap();
        let c = CompressedRaster::jpeg(&raster(3, 8, true), &w)
            .unwrap()
            .unwrap();
        assert!(c.dct && c.data.starts_with(&[0xFF, 0xD8]));
        assert!(c.alpha.is_some());
        let c = CompressedRaster::jpeg(&raster(1, 8, false), &w)
            .unwrap()
            .unwrap();
        assert!(c.dct && c.alpha.is_none());
        // 16 bits: not as JPEG.
        assert!(
            CompressedRaster::jpeg(&raster(3, 16, false), &w)
                .unwrap()
                .is_none()
        );
        // Streams not compressed: not as JPEG either.
        let opts = WriterOptions {
            compress_level: 0,
            ..WriterOptions::default()
        };
        let w0 = PdfWriter::new(Vec::new(), opts).unwrap();
        assert!(
            CompressedRaster::jpeg(&raster(3, 8, false), &w0)
                .unwrap()
                .is_none()
        );
    }
}
