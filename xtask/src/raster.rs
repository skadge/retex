//! Rasterization with `pdftoppm` and pixel-by-pixel comparison.

use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::util::Result;

/// Resolution used for raster comparison, in dots per inch.
pub const DPI: u32 = 300;

/// An 8-bit RGB image.
pub struct Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Row-major RGB triples.
    pub rgb: Vec<u8>,
}

/// Renders every page of `pdf` to `<dir>/<stem>-<page>.png` at [`DPI`] and
/// returns the page images in page order.
pub fn rasterize(pdf: &Path, dir: &Path, stem: &str) -> Result<Vec<PathBuf>> {
    rasterize_at(pdf, dir, stem, DPI)
}

/// Renders every page of `pdf` to `<dir>/<stem>-<page>.png` at `dpi` and
/// returns the page images in page order.
pub fn rasterize_at(pdf: &Path, dir: &Path, stem: &str, dpi: u32) -> Result<Vec<PathBuf>> {
    let prefix = dir.join(stem);
    let status = Command::new("pdftoppm")
        .args(["-r", &dpi.to_string(), "-png"])
        .arg(pdf)
        .arg(&prefix)
        .status()
        .map_err(|e| format!("cannot run pdftoppm: {e}"))?;
    if !status.success() {
        return Err(format!("pdftoppm failed on {}", pdf.display()));
    }
    let mut pages: Vec<(u32, PathBuf)> = fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let num = name
                .strip_prefix(stem)?
                .strip_prefix('-')?
                .strip_suffix(".png")?
                .parse()
                .ok()?;
            Some((num, e.path()))
        })
        .collect();
    pages.sort();
    Ok(pages.into_iter().map(|(_, p)| p).collect())
}

/// Decodes a PNG file into 8-bit RGB.
pub fn load_png(path: &Path) -> Result<Image> {
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let file = fs::File::open(path).map_err(|e| err(&e))?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|e| err(&e))?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| err(&"image too large"))?;
    let mut buf = vec![0; size];
    let info = reader.next_frame(&mut buf).map_err(|e| err(&e))?;
    buf.truncate(info.buffer_size());
    let channels = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err(err(&"unexpanded palette image")),
    };
    let rgb = if channels == 3 {
        buf
    } else {
        buf.chunks_exact(channels)
            .flat_map(|px| match channels {
                1 | 2 => [px[0], px[0], px[0]],
                _ => [px[0], px[1], px[2]],
            })
            .collect()
    };
    Ok(Image {
        width: info.width,
        height: info.height,
        rgb,
    })
}

/// Counts the pixels that differ between two images of the same size.
pub fn count_differences(a: &Image, b: &Image) -> u64 {
    a.rgb
        .chunks_exact(3)
        .zip(b.rgb.chunks_exact(3))
        .filter(|(x, y)| x != y)
        .count() as u64
}

/// Writes a diff image: identical pixels are drawn as a faded copy of the
/// reference, differing pixels in red (reference ink) or blue (candidate ink).
pub fn write_diff_png(reference: &Image, candidate: &Image, path: &Path) -> Result<()> {
    let mut out = Vec::with_capacity(reference.rgb.len());
    for (r, c) in reference
        .rgb
        .chunks_exact(3)
        .zip(candidate.rgb.chunks_exact(3))
    {
        if r == c {
            out.extend(r.iter().map(|&v| 191 + v / 4));
        } else {
            let lum = |p: &[u8]| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
            if lum(r) <= lum(c) {
                out.extend([220, 0, 0]);
            } else {
                out.extend([0, 0, 220]);
            }
        }
    }
    let file = fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(
        std::io::BufWriter::new(file),
        reference.width,
        reference.height,
    );
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut w| w.write_image_data(&out))
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_roundtrip_and_diff() {
        let dir = std::env::temp_dir().join(format!("retex-xtask-raster-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let a = Image {
            width: 2,
            height: 1,
            rgb: vec![255, 255, 255, 0, 0, 0],
        };
        let b = Image {
            width: 2,
            height: 1,
            rgb: vec![255, 255, 255, 255, 255, 255],
        };
        assert_eq!(count_differences(&a, &b), 1);
        let path = dir.join("diff.png");
        write_diff_png(&a, &b, &path).unwrap();
        let d = load_png(&path).unwrap();
        assert_eq!((d.width, d.height), (2, 1));
        assert_eq!(&d.rgb[3..], &[220, 0, 0]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
