//! PDF/X for retex: a finished PDF rewritten as a PDF/X (ISO 15930), the
//! restricted PDF that printers ask for.
//!
//! [`conform`] reads the PDF retex wrote, gives it what identifies a
//! PDF/X (the version in the XMP metadata and the Info dictionary,
//! `Trapped`, an output intent with its ICC profile, TrimBoxes), and for
//! PDF/X-4 tags its RGB colour with an ICC profile. The file is written
//! again whole, with a classic cross-reference table.

mod meta;
mod rgb;
pub mod table;

use retex_image::pdf::PdfFile;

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
}

/// The rewritten file and what happened to it.
#[derive(Debug)]
pub struct Outcome {
    /// The PDF/X file.
    pub pdf: Vec<u8>,
    /// What was replaced on the way (the document's own metadata).
    pub notes: Vec<String>,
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
    if opts.variant == Variant::X1a {
        return Err(Error::Unsupported("PDF/X-1a (conversion to CMYK)"));
    }
    let file = PdfFile::parse(pdf).map_err(|e| Error::Read(e.to_string()))?;
    let mut t = table::Table::read(&file)?;
    let notes = meta::identify(&mut t, opts);
    if opts.variant == Variant::X4 {
        rgb::tag(&mut t, &opts.rgb_profile);
    }
    let version = match opts.variant {
        Variant::X1a => (1, 3),
        Variant::X4 => (1, 6),
    };
    Ok(Outcome {
        pdf: t.write(version),
        notes,
    })
}
