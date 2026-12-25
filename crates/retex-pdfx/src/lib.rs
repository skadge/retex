//! A part of [retex](https://docs.rs/retex) without a stable API: its
//! items may change in any release. Programs use the
//! [`retex`](https://docs.rs/retex) crate.
//!
//! PDF/X for retex: a finished PDF rewritten as a PDF/X (ISO 15930), the
//! restricted PDF that printers ask for.
//!
//! [`conform`] reads the PDF retex wrote, gives it what identifies a
//! PDF/X (the version in the XMP metadata and the Info dictionary,
//! `Trapped`, an output intent with its ICC profile, TrimBoxes), and for
//! PDF/X-4 tags its RGB colour with an ICC profile; for PDF/X-1a it
//! flattens the transparency and converts the colour to CMYK. The file
//! is written again whole, with a classic cross-reference table.

mod boxes;
pub mod check;
mod cmyk;
mod content;
mod edges;
mod flatten;
mod fonts;
mod meta;
mod overprint;
mod press;
mod render;
mod rgb;
mod state;
pub mod table;
mod units;
mod validate;

pub use boxes::{MM, Placed};
pub use validate::{Rule, problems, report};

use retex_pdf_reader::PdfFile;

/// The PDF/X variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// PDF/X-1a:2001: CMYK and spot colours only, no transparency.
    X1a,
    /// PDF/X-4: ICC-based colour and live transparency allowed.
    X4,
}

impl Variant {
    /// The variant named `s` (`x-1a`, `x-4`, case and hyphens ignored).
    pub fn parse(s: &str) -> Option<Variant> {
        match s.to_ascii_lowercase().replace(['-', '/'], "").as_str() {
            "x1a" | "pdfx1a" => Some(Variant::X1a),
            "x4" | "pdfx4" => Some(Variant::X4),
            _ => None,
        }
    }

    /// The variant's name, as printers know it.
    pub fn name(self) -> &'static str {
        match self {
            Variant::X1a => "PDF/X-1a",
            Variant::X4 => "PDF/X-4",
        }
    }

    /// The standard that defines the variant.
    pub fn standard(self) -> &'static str {
        match self {
            Variant::X1a => "ISO 15930-1",
            Variant::X4 => "ISO 15930-7",
        }
    }
}

/// What a PDF/X is made with.
#[derive(Clone, Debug)]
pub struct Options {
    /// The variant to make.
    pub variant: Variant,
    /// The title, for a document that has none (the job name).
    pub title: String,
    /// The output intent's ICC profile (CMYK).
    pub output_profile: Vec<u8>,
    /// The printing condition, for people (`FOGRA39L Coated`).
    pub output_condition: String,
    /// The printing condition's identifier in the ICC registry
    /// (`FOGRA39`).
    pub output_condition_id: String,
    /// The ICC profile that device RGB is taken as (sRGB).
    pub rgb_profile: Vec<u8>,
    /// The resolution of flattened transparency (PDF/X-1a), in dots per
    /// inch.
    pub dpi: f64,
    /// Whether the file follows the Ghent Workgroup's specification
    /// (GWG 2022) on top of ISO's, as most printers check: for PDF/X-4,
    /// colour other than images in CMYK and transparency blended in CMYK
    /// (images keep their RGB, tagged as sRGB); for both, gray drawn
    /// with black ink. Without it a PDF/X-4 keeps its RGB, tagged as
    /// sRGB, as the standard allows (and PDF/X-6 will build on).
    pub gwg: bool,
    /// The bleed, in points: the page as designed becomes the TrimBox,
    /// the BleedBox is the trim enlarged by it (0: the boxes as the
    /// document sets them).
    pub bleed: f64,
    /// Whether to draw crop marks, outside the BleedBox.
    pub crop_marks: bool,
    /// Whether text under 12 pt and lines under 2 pt in black ink alone
    /// (DeviceCMYK) are set to overprint, in overprint mode 1, as GWG 2022
    /// asks, so that they print over the inks below without a white gap
    /// around them when the inks misregister.
    pub black_overprint: bool,
}

/// The rewritten file and what happened to it.
#[derive(Debug)]
pub struct Outcome {
    /// The PDF/X file.
    pub pdf: Vec<u8>,
    /// What was replaced on the way (the document's own metadata), what
    /// was flattened.
    pub notes: Vec<String>,
    /// What could not be made conforming: the file is not a PDF/X.
    pub problems: Vec<String>,
    /// With a bleed or crop marks: what each page's boxes became, and how
    /// far its content moved.
    pub pages: Vec<Placed>,
}

/// Why a PDF could not be made a PDF/X.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The file could not be parsed.
    #[error("the PDF cannot be read: {0}")]
    Read(String),
    /// The file lacks something every PDF has.
    #[error("the PDF is malformed: {0}")]
    Malformed(&'static str),
    /// What retex cannot do yet.
    #[error("{0} is not supported yet")]
    Unsupported(&'static str),
}

/// `pdf` as a PDF/X of `opts.variant`.
pub fn conform(pdf: &[u8], opts: &Options) -> Result<Outcome, Error> {
    let file = PdfFile::parse(pdf).map_err(|e| Error::Read(e.to_string()))?;
    let mut t = table::Table::read(&file)?;
    let mut notes = Vec::new();
    let mut problems = Vec::new();
    // Interactive content first: what prints of it is drawn into the
    // pages, and converted and flattened with them.
    notes.extend(press::clean(&mut t, opts.variant));
    // The bleed before the colour and the transparency: what they draw
    // in the bleed is converted and flattened with the page.
    let mut pages = Vec::new();
    if opts.bleed > 0.0 || opts.crop_marks {
        let (p, note) = boxes::apply(&mut t, opts.bleed, opts.crop_marks);
        pages = p;
        notes.extend(note);
    }
    match opts.variant {
        Variant::X4 => {
            if opts.gwg {
                let cmm = cmyk::Cmm::new(&opts.rgb_profile, &opts.output_profile)
                    .map_err(|e| Error::Read(format!("colour profiles: {e}")))?;
                let conv = cmyk::Conversion {
                    images: false,
                    gray_to_black: true,
                    keep_groups: true,
                };
                // What is left in RGB is still a PDF/X-4 (tagged as sRGB
                // below), only not what the Ghent Workgroup asks.
                for p in cmyk::convert(&mut t, &cmm, conv) {
                    notes.push(format!(
                        "kept in RGB (the Ghent Workgroup asks for CMYK): {p}"
                    ));
                }
            }
            rgb::tag(&mut t, &opts.rgb_profile);
        }
        Variant::X1a => {
            let cmm = cmyk::Cmm::new(&opts.rgb_profile, &opts.output_profile)
                .map_err(|e| Error::Read(format!("colour profiles: {e}")))?;
            // Transparency first, drawn from the file as it was; then
            // the colour of what remains.
            let mut flat = 0;
            for (i, (n, page)) in t.pages().into_iter().enumerate() {
                match flatten::flatten_page(&mut t, &file, i as u32 + 1, n, &page, &cmm, opts.dpi) {
                    Ok(f) => flat += f.regions,
                    Err(e) => problems.push(e),
                }
            }
            if flat > 0 {
                notes.push(format!(
                    "transparency flattened: {flat} region{} drawn as images at {} dpi",
                    if flat == 1 { "" } else { "s" },
                    opts.dpi
                ));
            }
            flatten::neutralize(&mut t);
            t.collect_garbage();
            let conv = cmyk::Conversion {
                images: true,
                gray_to_black: opts.gwg,
                keep_groups: false,
            };
            problems.extend(cmyk::convert(&mut t, &cmm, conv));
        }
    }
    // Before the overprint, which takes the size of text as set.
    let n = units::true_sizes(&mut t);
    if n > 0 {
        notes.push(format!(
            "text set at the size it is drawn at, in fonts written with the FontMatrix of their units per em: {n} font{}",
            if n == 1 { "" } else { "s" }
        ));
    }
    if opts.black_overprint {
        let n = overprint::black(&mut t);
        if n > 0 {
            notes.push(format!(
                "black text under {} pt and black lines under {} pt set to overprint: {n} object{}",
                overprint::TEXT,
                overprint::LINE,
                if n == 1 { "" } else { "s" }
            ));
        }
    }
    notes.extend(meta::identify(&mut t, opts));
    t.collect_garbage();
    let version = match opts.variant {
        Variant::X1a => (1, 3),
        Variant::X4 => (1, 6),
    };
    Ok(Outcome {
        pdf: t.write(version),
        notes,
        problems,
        pages,
    })
}
