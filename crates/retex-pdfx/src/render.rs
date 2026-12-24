//! Pages drawn as pixels, with retex's own renderer: the page converted
//! to SVG (retex-svg) and rendered by resvg, on white. Used to flatten
//! transparency ([`crate::flatten`]) and to check the bleed
//! ([`crate::edges`]).

use resvg::tiny_skia::{Color, Pixmap, Transform};
use retex_pdf_reader::PdfFile;

/// A page made ready to render.
pub(crate) struct Drawn {
    tree: resvg::usvg::Tree,
    /// The page's width and height, in points (its CropBox, rotated).
    pub width: f64,
    pub height: f64,
    /// The transformation from PDF page space to the canvas (points, y
    /// down, from the top left corner of the CropBox).
    pub flip: [f64; 6],
}

impl Drawn {
    /// Page `number` (from 1) of `file`.
    pub fn page(file: &PdfFile, number: u32) -> Result<Drawn, String> {
        let (page, _) = retex_svg::convert_page(file, number)
            .ok_or_else(|| format!("page {number} could not be drawn"))?;
        Drawn::svg(&page).map_err(|e| format!("page {number}: {e}"))
    }

    /// A page converted to SVG.
    pub fn svg(page: &retex_svg::Page) -> Result<Drawn, String> {
        let tree = resvg::usvg::Tree::from_str(&page.svg, &resvg::usvg::Options::default())
            .map_err(|e| e.to_string())?;
        Ok(Drawn {
            tree,
            width: page.width,
            height: page.height,
            flip: page.flip,
        })
    }

    /// The part `[x0, y0, x1, y1]` of the canvas (points), drawn on white
    /// at `scale` pixels per point: its pixel `(i, j)` covers the canvas
    /// from `(x0 + i / scale, y0 + j / scale)`. `None` if it is empty,
    /// too large, or makes the renderer fail.
    pub fn render(&self, part: [f64; 4], scale: f64) -> Option<Pixmap> {
        let w = ((part[2] - part[0]) * scale).ceil();
        let h = ((part[3] - part[1]) * scale).ceil();
        if !(w >= 1.0 && h >= 1.0) {
            return None;
        }
        let mut pixmap = Pixmap::new(w as u32, h as u32)?;
        pixmap.fill(Color::WHITE);
        let size = self.tree.size();
        let sx = (self.width * scale) as f32 / size.width();
        let sy = (self.height * scale) as f32 / size.height();
        let t = Transform::from_scale(sx, sy)
            .post_translate((-part[0] * scale) as f32, (-part[1] * scale) as f32);
        // tiny-skia panics on some extreme geometry (from a damaged
        // included PDF file): the part is not drawn then.
        retex_image::contained(|| resvg::render(&self.tree, t, &mut pixmap.as_mut()))?;
        Some(pixmap)
    }
}
