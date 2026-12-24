//! Colour spaces: PDF colour components to sRGB.

use retex_pdf_reader::PdfFile;
use retex_pdf_reader::object::Object;

use crate::fonts::decode_name;
use crate::function::Function;

/// A colour space.
#[derive(Clone, Debug)]
pub enum ColorSpace {
    /// `DeviceGray`, `CalGray`, a one-component ICC profile.
    Gray,
    /// `DeviceRGB`, `CalRGB`, a three-component ICC profile.
    Rgb,
    /// `DeviceCMYK`, a four-component ICC profile.
    Cmyk,
    /// `Lab` with its white point.
    Lab([f64; 3]),
    /// `Indexed`: the base space and the palette.
    Indexed(Box<ColorSpace>, Vec<u8>),
    /// `Separation` and `DeviceN`: components, alternate space and tint
    /// transform.
    Tint(usize, Box<ColorSpace>, Function),
    /// `Pattern`, with the space of an uncoloured pattern's colour.
    Pattern(Option<Box<ColorSpace>>),
}

fn resolve(pdf: &PdfFile, o: &Object) -> Option<Object> {
    match o {
        Object::Ref(..) => pdf.resolve(o).map(|r| r.as_ref().clone()),
        o => Some(o.clone()),
    }
}

impl ColorSpace {
    /// Reads a colour space: a name (looked up in `named`, the
    /// resources' `/ColorSpace` dictionary) or an array.
    pub fn parse(
        pdf: &PdfFile,
        o: &Object,
        named: &dyn Fn(&[u8]) -> Option<Object>,
    ) -> Option<ColorSpace> {
        let o = resolve(pdf, o)?;
        match &o {
            Object::Name(n) => match decode_name(n).as_slice() {
                b"DeviceGray" | b"G" | b"CalGray" => Some(ColorSpace::Gray),
                b"DeviceRGB" | b"RGB" | b"CalRGB" => Some(ColorSpace::Rgb),
                b"DeviceCMYK" | b"CMYK" => Some(ColorSpace::Cmyk),
                b"Pattern" => Some(ColorSpace::Pattern(None)),
                other => {
                    let def = named(other)?;
                    ColorSpace::parse(pdf, &def, &|_| None)
                }
            },
            Object::Array(a) => {
                let kind = match a.first()? {
                    Object::Name(n) => decode_name(n),
                    _ => return None,
                };
                match kind.as_slice() {
                    b"CalGray" => Some(ColorSpace::Gray),
                    b"CalRGB" => Some(ColorSpace::Rgb),
                    b"ICCBased" => {
                        let n = match resolve(pdf, a.get(1)?)? {
                            Object::Stream(s) => {
                                s.dict.get(b"N").and_then(|v| v.as_i64()).unwrap_or(3)
                            }
                            _ => 3,
                        };
                        Some(match n {
                            1 => ColorSpace::Gray,
                            4 => ColorSpace::Cmyk,
                            _ => ColorSpace::Rgb,
                        })
                    }
                    b"Lab" => {
                        let wp = a
                            .get(1)
                            .and_then(|d| resolve(pdf, d))
                            .and_then(|d| match d {
                                Object::Dict(d) => d.get(b"WhitePoint").map(crate::nums),
                                _ => None,
                            })
                            .unwrap_or_else(|| vec![0.9505, 1.0, 1.089]);
                        Some(ColorSpace::Lab([
                            wp[0],
                            wp.get(1).copied().unwrap_or(1.0),
                            wp.get(2).copied().unwrap_or(1.089),
                        ]))
                    }
                    b"Indexed" | b"I" => {
                        let base = ColorSpace::parse(pdf, a.get(1)?, named)?;
                        let lookup = match resolve(pdf, a.get(3)?)? {
                            Object::String(s) => crate::content::string_bytes(&s),
                            Object::Stream(s) => pdf.decode_stream(&s).ok()?,
                            _ => return None,
                        };
                        Some(ColorSpace::Indexed(Box::new(base), lookup))
                    }
                    b"Separation" => {
                        let alt = ColorSpace::parse(pdf, a.get(2)?, named)?;
                        let f = Function::parse(pdf, a.get(3)?)?;
                        Some(ColorSpace::Tint(1, Box::new(alt), f))
                    }
                    b"DeviceN" => {
                        let n = match resolve(pdf, a.get(1)?)? {
                            Object::Array(names) => names.len(),
                            _ => 1,
                        };
                        let alt = ColorSpace::parse(pdf, a.get(2)?, named)?;
                        let f = Function::parse(pdf, a.get(3)?)?;
                        Some(ColorSpace::Tint(n, Box::new(alt), f))
                    }
                    b"Pattern" => Some(ColorSpace::Pattern(
                        a.get(1)
                            .and_then(|b| ColorSpace::parse(pdf, b, named))
                            .map(Box::new),
                    )),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The number of components.
    pub fn components(&self) -> usize {
        match self {
            ColorSpace::Gray | ColorSpace::Indexed(..) => 1,
            ColorSpace::Rgb | ColorSpace::Lab(_) => 3,
            ColorSpace::Cmyk => 4,
            ColorSpace::Tint(n, ..) => *n,
            ColorSpace::Pattern(b) => b.as_ref().map_or(0, |b| b.components()),
        }
    }

    /// The initial colour (black, or the first palette entry).
    pub fn initial(&self) -> Vec<f64> {
        match self {
            ColorSpace::Cmyk => vec![0.0, 0.0, 0.0, 1.0],
            ColorSpace::Tint(n, ..) => vec![1.0; *n],
            ColorSpace::Lab(_) => vec![0.0, 0.0, 0.0],
            s => vec![0.0; s.components()],
        }
    }

    /// The sRGB colour of the components `c`, each from 0 to 1.
    pub fn to_rgb(&self, c: &[f64]) -> [f64; 3] {
        let g = |i: usize| c.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        match self {
            ColorSpace::Gray => [g(0); 3],
            ColorSpace::Rgb => [g(0), g(1), g(2)],
            ColorSpace::Cmyk => {
                let k = g(3);
                [
                    (1.0 - g(0)) * (1.0 - k),
                    (1.0 - g(1)) * (1.0 - k),
                    (1.0 - g(2)) * (1.0 - k),
                ]
            }
            ColorSpace::Lab(wp) => lab_to_rgb(
                c.first().copied().unwrap_or(0.0),
                c.get(1).copied().unwrap_or(0.0),
                c.get(2).copied().unwrap_or(0.0),
                *wp,
            ),
            ColorSpace::Indexed(base, lookup) => {
                let i = c.first().copied().unwrap_or(0.0).max(0.0) as usize;
                let n = base.components();
                let comps: Vec<f64> = (0..n)
                    .map(|k| f64::from(lookup.get(i * n + k).copied().unwrap_or(0)) / 255.0)
                    .collect();
                base.to_rgb(&comps)
            }
            ColorSpace::Tint(_, alt, f) => alt.to_rgb(&f.eval(c)),
            ColorSpace::Pattern(b) => b.as_ref().map_or([0.0; 3], |b| b.to_rgb(c)),
        }
    }
}

fn lab_to_rgb(l: f64, a: f64, b: f64, wp: [f64; 3]) -> [f64; 3] {
    let fy = (l + 16.0) / 116.0;
    let fx = fy + a / 500.0;
    let fz = fy - b / 200.0;
    let g = |t: f64| {
        if t > 6.0 / 29.0 {
            t * t * t
        } else {
            3.0 * (6.0f64 / 29.0).powi(2) * (t - 4.0 / 29.0)
        }
    };
    let (x, y, z) = (wp[0] * g(fx), wp[1] * g(fy), wp[2] * g(fz));
    let lin = [
        3.2406 * x - 1.5372 * y - 0.4986 * z,
        -0.9689 * x + 1.8758 * y + 0.0415 * z,
        0.0557 * x - 0.2040 * y + 1.0570 * z,
    ];
    lin.map(|v| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.003_130_8 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        }
    })
}

/// An sRGB colour as `#rrggbb`.
pub fn hex(c: [f64; 3]) -> String {
    let b = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
}
