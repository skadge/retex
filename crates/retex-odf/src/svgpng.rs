//! SVG pictures in Office Open XML packages: each is stored with a PNG
//! image of it, for programs that do not draw SVG.

use resvg::{tiny_skia, usvg};

/// The URI of DrawingML's extension that holds an SVG picture beside its
/// PNG image ([MS-ODRAWXML], `asvg:svgBlip`).
pub const SVG_EXT: &str = "{96DAC541-7B7A-43D3-8B79-37D633B846F1}";

/// SVG pictures are drawn as PNG images of this many pixels per inch.
const DPI: f64 = 192.0;

/// The longest side of such an image, in pixels.
const MAX_SIDE: f64 = 4096.0;

/// An SVG picture as a PNG image (on a transparent background) of [`DPI`]
/// pixels per inch when shown `width` points wide.
pub fn svg_png(svg: &[u8], width: f64) -> Option<Vec<u8>> {
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?;
    let size = tree.size();
    let (w, h) = (f64::from(size.width()), f64::from(size.height()));
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let mut scale = DPI / 72.0 * width.max(1.0) / w;
    scale = scale.min(MAX_SIDE / w.max(h)).max(0.01);
    let (pw, ph) = (
        (w * scale).ceil().max(1.0) as u32,
        (h * scale).ceil().max(1.0) as u32,
    );
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale as f32, scale as f32),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().ok()
}
