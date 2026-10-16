//! Helpers for the integration tests: font lookup, PDF normalization and
//! raster comparison with `pdftoppm`.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// Finds a TeX Live file with `kpsewhich`.
pub fn kpsewhich(name: &str) -> Option<PathBuf> {
    let out = Command::new("kpsewhich").arg(name).output().ok()?;
    let s = String::from_utf8(out.stdout).ok()?;
    let p = s.trim();
    (!p.is_empty()).then(|| PathBuf::from(p))
}

/// Returns the data of table `tag` of an sfnt (OpenType) font.
pub fn sfnt_table<'a>(font: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let n = u16::from_be_bytes([*font.get(4)?, *font.get(5)?]) as usize;
    for i in 0..n {
        let rec = font.get(12 + 16 * i..28 + 16 * i)?;
        if &rec[..4] == tag {
            let off = u32::from_be_bytes([rec[8], rec[9], rec[10], rec[11]]) as usize;
            let len = u32::from_be_bytes([rec[12], rec[13], rec[14], rec[15]]) as usize;
            return font.get(off..off + len);
        }
    }
    None
}

/// Normalizes a PDF for comparison: the data of font program streams
/// (`/CIDFontType0C`) and their length, the cross-reference offsets, the
/// `startxref` value and the `/ID` are blanked.
pub fn normalize(pdf: &[u8]) -> String {
    let s = String::from_utf8_lossy(pdf).into_owned();
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(i) = rest.find("stream\n") {
        let (head, tail) = rest.split_at(i + 7);
        let Some(end) = tail.find("\nendstream") else {
            break;
        };
        let dict_start = head.rfind("<<").unwrap_or(0);
        if head[dict_start..].contains("/CIDFontType0C") {
            let mut h = head.to_string();
            if let Some(l) = h.rfind("/Length ") {
                let num_end = h[l + 8..].find(' ').map_or(h.len(), |e| l + 8 + e);
                h.replace_range(l + 8..num_end, "N");
                // The padding depends on the length too.
                let pad_start = h[..h.len() - 8].rfind(">>").map_or(h.len(), |p| p + 2);
                h.replace_range(pad_start..h.len() - 8, "");
            }
            out.push_str(&h);
            out.push_str("[BINARY STREAM]");
        } else {
            out.push_str(head);
            out.push_str(&tail[..end]);
        }
        out.push_str("\nendstream");
        rest = &tail[end + 10..];
    }
    out.push_str(rest);
    // Cross-reference offsets.
    let mut lines: Vec<String> = Vec::new();
    let mut after_startxref = false;
    for line in out.split('\n') {
        if after_startxref {
            lines.push("OFFSET".into());
            after_startxref = false;
            continue;
        }
        if line.len() == 19 && line.as_bytes()[10] == b' ' && line.ends_with(" n ") {
            lines.push("OFFSET 00000 n ".into());
            continue;
        }
        if line == "startxref" {
            after_startxref = true;
        }
        let line = match (line.find(" /ID [ <"), line.find("> ] ")) {
            (Some(a), Some(b)) if b > a => format!("{}{}", &line[..a], &line[b + 3..]),
            _ => line.to_string(),
        };
        lines.push(line);
    }
    lines.join("\n")
}

/// Renders page 1 of `pdf` at 300 dpi with `pdftoppm`; returns the PNG path,
/// or `None` if `pdftoppm` is not available.
pub fn render(pdf: &Path, out_prefix: &Path) -> Option<PathBuf> {
    let status = Command::new("pdftoppm")
        .args(["-r", "300", "-png", "-singlefile"])
        .arg(pdf)
        .arg(out_prefix)
        .status()
        .ok()?;
    status.success().then(|| out_prefix.with_extension("png"))
}

/// Renders page `page` of `pdf` at 300 dpi with `pdftoppm`.
pub fn render_page(pdf: &Path, page: u32, out_prefix: &Path) -> Option<PathBuf> {
    let p = page.to_string();
    let status = Command::new("pdftoppm")
        .args(["-r", "300", "-png", "-singlefile", "-f", &p, "-l", &p])
        .arg(pdf)
        .arg(out_prefix)
        .status()
        .ok()?;
    status.success().then(|| out_prefix.with_extension("png"))
}

/// A decoded image: width, height, bytes per pixel and pixel data.
pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub channels: usize,
    pub data: Vec<u8>,
}

/// Decodes a PNG file.
pub fn read_png(path: &Path) -> Raster {
    let file = std::fs::File::open(path).expect("open png");
    let decoder = png::Decoder::new(std::io::BufReader::new(file));
    let mut reader = decoder.read_info().expect("png header");
    let mut data = vec![0; reader.output_buffer_size().expect("png size")];
    let info = reader.next_frame(&mut data).expect("png data");
    data.truncate(info.buffer_size());
    Raster {
        width: info.width,
        height: info.height,
        channels: info.color_type.samples(),
        data,
    }
}

/// Number of pixels that differ between two rasters (`None` if their sizes
/// differ).
pub fn differing_pixels(a: &Raster, b: &Raster) -> Option<usize> {
    if (a.width, a.height, a.channels) != (b.width, b.height, b.channels) {
        return None;
    }
    Some(
        a.data
            .chunks(a.channels)
            .zip(b.data.chunks(b.channels))
            .filter(|(x, y)| x != y)
            .count(),
    )
}
