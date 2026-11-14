//! JPEG XL images, which LuaTeX does not read and PDF cannot embed as
//! they are (a JPEG XL filter for PDF is proposed, not yet part of the
//! standard). They are decoded with jxl-oxide (the documented API):
//!
//! * a file made from a JPEG (with JPEG bitstream reconstruction data)
//!   gives back that JPEG, embedded as it is ([`reconstructed_jpeg`]);
//! * the others are decoded into a [`Raster`]: the first frame of an
//!   animation, with the orientation applied, in sRGB (or gray, or
//!   CMYK as ink amounts), with
//!   transparency as a soft mask; lossy ones (XYB-encoded) are then
//!   written as JPEG, as lossy WebP images are, lossless ones as Flate
//!   data.
//!
//! JPEG XL has no resolution of its own: the size is taken at 72 dpi,
//! as for GIF.
//!
//! Decoding is the crate feature `jxl` (the `retex` program's default);
//! without it, JPEG XL files are recognized and refused.

/// A bare codestream's signature.
const CODESTREAM: &[u8] = &[0xFF, 0x0A];
/// The ISO BMFF container's signature box.
const CONTAINER: &[u8] = &[
    0x00, 0x00, 0x00, 0x0C, b'J', b'X', b'L', b' ', 0x0D, 0x0A, 0x87, 0x0A,
];

/// Whether `data` starts like a JPEG XL file (a bare codestream or the
/// container).
pub fn is_jxl(data: &[u8]) -> bool {
    data.starts_with(CODESTREAM) || data.starts_with(CONTAINER)
}

#[cfg(feature = "jxl")]
pub use imp::{decode, is_lossy, probe, reconstructed_jpeg};
#[cfg(not(feature = "jxl"))]
pub use stub::{decode, is_lossy, probe, reconstructed_jpeg};

#[cfg(not(feature = "jxl"))]
mod stub {
    use crate::png::Raster;
    use crate::{Error, Info};

    fn unsupported() -> Error {
        Error::Malformed("JPEG XL: this retex is built without JPEG XL support".to_owned())
    }

    /// Refused: decoding is the feature `jxl`.
    pub fn probe(_data: &[u8]) -> Result<Info, Error> {
        Err(unsupported())
    }

    /// None without the feature `jxl`.
    pub fn reconstructed_jpeg(_data: &[u8]) -> Option<Vec<u8>> {
        None
    }

    /// False without the feature `jxl`.
    pub fn is_lossy(_data: &[u8]) -> bool {
        false
    }

    /// Refused: decoding is the feature `jxl`.
    pub fn decode(_data: &[u8]) -> Result<Raster, Error> {
        Err(unsupported())
    }
}

#[cfg(feature = "jxl")]
mod imp {
    use std::io::Cursor;

    use jxl_oxide::{EnumColourEncoding, JpegReconstructionStatus, JxlImage, PixelFormat};

    use crate::png::Raster;
    use crate::{Error, Info, Kind};

    fn err(e: &dyn std::fmt::Display) -> Error {
        Error::Malformed(format!("JPEG XL: {e}"))
    }

    fn open(data: &[u8]) -> Result<JxlImage, Error> {
        let image = JxlImage::builder()
            .read(Cursor::new(data))
            .map_err(|e| err(&e))?;
        if u64::from(image.width()) * u64::from(image.height()) > crate::MAX_PIXELS {
            return Err(err(&"image too large"));
        }
        Ok(image)
    }

    /// The size of a JPEG XL image (with its orientation applied).
    pub fn probe(data: &[u8]) -> Result<Info, Error> {
        let image = open(data)?;
        Ok(Info {
            kind: Kind::Jxl,
            width_px: image.width(),
            height_px: image.height(),
            x_dpi: 0,
            y_dpi: 0,
            pages: 1,
            bbox: None,
            warnings: Vec::new(),
            rotate: 0,
            pdf_version: None,
        })
    }

    /// The JPEG a JPEG XL file was made from, when the file keeps what
    /// rebuilds it bit for bit (and no orientation to apply on top of it).
    pub fn reconstructed_jpeg(data: &[u8]) -> Option<Vec<u8>> {
        let image = open(data).ok()?;
        if image.jpeg_reconstruction_status() != JpegReconstructionStatus::Available
            || image.image_header().metadata.orientation != 1
        {
            return None;
        }
        let mut jpeg = Vec::new();
        image.reconstruct_jpeg(&mut jpeg).ok()?;
        jpeg.starts_with(&[0xFF, 0xD8]).then_some(jpeg)
    }

    /// Whether the image is lossy (XYB-encoded): such an image is written as
    /// a JPEG.
    pub fn is_lossy(data: &[u8]) -> bool {
        open(data).is_ok_and(|i| i.image_header().metadata.xyb_encoded)
    }

    /// Decodes the first frame: 8-bit samples, or 16-bit (big-endian) for
    /// images of more than 8 bits per sample.
    pub fn decode(data: &[u8]) -> Result<Raster, Error> {
        let mut image = open(data)?;
        let format = image.pixel_format();
        let cmyk = format.has_black();
        let gray = format.is_grayscale();
        // Rendered in sRGB (or sRGB's gray), which needs no colour management
        // for the colour encodings JPEG XL describes itself; an image with an
        // ICC profile of its own is rendered in its colour space.
        if image.original_icc().is_none() && !cmyk {
            image.request_color_encoding(if gray {
                EnumColourEncoding::gray_srgb(jxl_oxide::RenderingIntent::Relative)
            } else {
                EnumColourEncoding::srgb(jxl_oxide::RenderingIntent::Relative)
            });
        }
        let bits = image.image_header().metadata.bit_depth.bits_per_sample();
        let render = image.render_frame(0).map_err(|e| err(&e))?;
        let mut stream = render.stream();
        let (width, height) = (stream.width(), stream.height());
        let channels = stream.channels() as usize;
        let alpha = matches!(
            format,
            PixelFormat::Graya | PixelFormat::Rgba | PixelFormat::Cmyka
        );
        let components = if gray {
            1
        } else if cmyk {
            4
        } else {
            3
        };
        if channels != components + usize::from(alpha) {
            return Err(err(&format!("unexpected {channels} channels")));
        }
        let samples = width as usize * height as usize * channels;
        let (buf, bytes) = if bits > 8 {
            let mut buf = vec![0u16; samples];
            stream.write_to_buffer(&mut buf);
            (
                buf.iter()
                    .flat_map(|s| s.to_be_bytes())
                    .collect::<Vec<u8>>(),
                2,
            )
        } else {
            let mut buf = vec![0u8; samples];
            stream.write_to_buffer(&mut buf);
            (buf, 1)
        };
        // JPEG XL's CMYK samples are inverted, 1 for no ink (as Adobe's
        // CMYK JPEGs; observed: all 1 renders white, cyan is (0, 1, 1, 1)
        // through the profile): turned into ink amounts for DeviceCMYK.
        // With alpha, the channels are C, M, Y, K and alpha.
        let mut buf = buf;
        if cmyk {
            let px = (components + usize::from(alpha)) * bytes;
            for p in buf.chunks_exact_mut(px) {
                for b in &mut p[..components * bytes] {
                    *b = 255 - *b;
                }
            }
        }
        let (data, alpha) = if alpha {
            crate::raster::split_alpha(&buf, components, bytes)
        } else {
            (buf, None)
        };
        Ok(Raster {
            width,
            height,
            components: components as u8,
            bits: (bytes * 8) as u8,
            data,
            alpha,
        })
    }
}

#[cfg(all(test, feature = "jxl"))]
mod tests {
    use super::*;
    use crate::Kind;

    // Synthetic images encoded with libjxl (tests/data/jxl/README.md).
    const RGB: &[u8] = include_bytes!("../tests/data/jxl/rgb-lossless.jxl");
    const RGBA: &[u8] = include_bytes!("../tests/data/jxl/rgba.jxl");
    const GRAY: &[u8] = include_bytes!("../tests/data/jxl/gray.jxl");
    const LOSSY: &[u8] = include_bytes!("../tests/data/jxl/rgb-lossy.jxl");

    #[test]
    fn signatures_and_sizes() {
        for data in [RGB, RGBA, GRAY, LOSSY] {
            assert!(is_jxl(data));
            assert_eq!(crate::kind_of(data), Some(Kind::Jxl));
            let i = probe(data).unwrap();
            assert_eq!((i.width_px, i.height_px), (64, 40));
        }
        assert!(!is_jxl(b"\x89PNG\r\n\x1a\n"));
    }

    #[test]
    fn lossless_pixels_are_exact() {
        let r = decode(RGB).unwrap();
        assert_eq!((r.components, r.bits, r.alpha.is_none()), (3, 8, true));
        // The image is (x·4, y·6, 128) at (x, y).
        let px = |x: usize, y: usize| &r.data[(y * 64 + x) * 3..][..3];
        assert_eq!(px(0, 0), [0, 0, 128]);
        assert_eq!(px(10, 5), [40, 30, 128]);
        assert_eq!(px(63, 39), [252, 234, 128]);
        assert!(!is_lossy(RGB) && is_lossy(LOSSY));
    }

    #[test]
    fn a_transcoded_jpeg_comes_back_as_it_was() {
        let jxl = include_bytes!("../tests/data/jxl/dpcm-jpeg.jxl");
        let jpeg = include_bytes!("../tests/data/dpcm.jpg");
        assert_eq!(reconstructed_jpeg(jxl).as_deref(), Some(&jpeg[..]));
        assert_eq!(reconstructed_jpeg(RGB), None);
    }

    #[test]
    fn cmyk_as_ink() {
        // Stored (4x, 6y, 128, 2x) at (x, y), JPEG XL's inverted samples,
        // with a CMYK profile (tests/data/jxl/README.md).
        let r = decode(include_bytes!("../tests/data/jxl/cmyk.jxl")).unwrap();
        assert_eq!((r.components, r.bits, r.alpha.is_none()), (4, 8, true));
        let px = |x: usize, y: usize| &r.data[(y * 64 + x) * 4..][..4];
        assert_eq!(px(0, 0), [255, 255, 127, 255]);
        assert_eq!(px(10, 5), [215, 225, 127, 235]);
    }

    #[test]
    fn alpha_and_gray() {
        let r = decode(RGBA).unwrap();
        let a = r.alpha.unwrap();
        assert_eq!((a[0], a[10], a[63]), (0, 40, 252));
        let g = decode(GRAY).unwrap();
        assert_eq!((g.components, g.data.len()), (1, 64 * 40));
    }
}
