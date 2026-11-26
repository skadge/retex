//! A part of [retex](https://docs.rs/retex) without a stable API: its
//! items may change in any release. Programs use the
//! [`retex`](https://docs.rs/retex) crate.
//!
//! PDF backend for retex.
//!
//! This crate turns shipped-out pages into a PDF file the way LuaTeX 1.22's
//! backend does, so that the output renders identically and, in
//! uncompressed mode, matches LuaTeX's file object for object (the pgf test
//! suite compares normalized uncompressed PDFs). Every layout rule here was
//! established by black-box tests: running `lualatex` on test documents and
//! reading the resulting PDFs. No LuaTeX code was consulted.
//!
//! # Usage
//!
//! ```
//! use std::collections::HashMap;
//! use retex_pdf::{Document, FontDescriptor, FontKind, FontProgram, FontSpec, GlyphInfo, Options};
//!
//! let mut doc = Document::new(Vec::new(), Options::default())?;
//! let mut glyphs = HashMap::new();
//! glyphs.insert(0x3e, GlyphInfo { width10: 7500, advance: 750, unicode: "H".into() });
//! let font = doc.add_font(FontSpec {
//!     kind: FontKind::CidCff,
//!     ps_name: "LMRoman10-Regular".into(),
//!     descriptor: FontDescriptor {
//!         flags: 4, bbox: [-430, -290, 1417, 1127], italic_angle: 0, ascent: 1127,
//!         descent: -290, cap_height: 683, x_height: 431, stem_v: 93,
//!     },
//!     glyphs,
//!     units_per_em: 1000,
//!     position_by_widths: false,
//!     vertical: false,
//! });
//! doc.define_font(15, font, 10 * 65536)?; // TeX font 15 at 10pt
//! doc.begin_page(39158276, 55380990)?; // A4 in sp
//! doc.glyph(15, 0x3e, 9782559, 46515935)?;
//! doc.rule(9782559, 46000000, 655360, 26214)?;
//! doc.end_page()?;
//! let pdf = doc.finish(|_, _, _| Ok(FontProgram { tag: None, data: Vec::new() }))?;
//! assert!(pdf.starts_with(b"%PDF-1.7\n"));
//! # Ok::<(), retex_pdf::Error>(())
//! ```
//!
//! # Modules
//!
//! * [`num`]: sp → bp conversion, `decimaldigits`, number formatting.
//! * [`object`]: PDF objects in LuaTeX's textual layout.
//! * [`writer`]: object numbering, streams, object streams, cross-reference
//!   table or stream, trailer.
//! * [`content`]: the page content state machine (text, `TJ` positioning,
//!   rules, literals, the origin), with the rounding rules.
//! * [`font`]: `Type0`/`CIDFontType0` embedding, `/W`, `CIDSet`,
//!   `ToUnicode`.
//! * [`import`]: pages of PDF files as form XObjects.
//! * [`info`]: the Info dictionary, dates and `/ID`.
//! * [`document`]: the high-level API used by the engine.

#![forbid(unsafe_code)]

pub mod content;
pub mod document;
pub mod font;
pub mod image;
pub mod import;
pub mod info;
pub mod interactive;
pub mod md5;
pub mod num;
pub mod object;
pub mod pk;
pub mod tidy;
pub mod type1;
pub mod writer;

pub use content::{Content, LiteralMode};
pub use document::{DocExtras, Document, FontId, FontNote, Options, Prefix, RawObject};
pub use font::{FontDescriptor, FontKind, FontProgram, FontSpec, GlyphInfo};
pub use image::ImageData;
pub use info::InfoOptions;
pub use interactive::{DestView, LinkAction, OutlineItem};
pub use num::{DecimalDigits, Sp};
pub use object::{Obj, ObjRef};
pub use writer::{ObjCounter, PdfWriter, Trailer, WriterOptions};

/// Errors of the PDF backend.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Writing the output failed.
    #[error("cannot write the PDF file: {0}")]
    Io(#[from] std::io::Error),
    /// An object number was used that is not allocated or already written.
    #[error("PDF object {0} is not allocated or was already written")]
    BadObject(u32),
    /// A page operation was called while no page was open.
    #[error("no page is open")]
    NoPage,
    /// A page is still open (`begin_page` twice, or `finish` inside a page).
    #[error("a page is still open")]
    PageOpen,
    /// The document has no pages (LuaTeX: "No pages of output.").
    #[error("no pages of output")]
    NoPages,
    /// A TeX font was used that was not defined.
    #[error("font {0} is not defined in the PDF backend")]
    UnknownFont(u32),
    /// A glyph was used that the font spec does not describe.
    #[error("font {font} has no glyph with CID {cid}")]
    UnknownGlyph {
        /// The TeX font number.
        font: u32,
        /// The CID.
        cid: u16,
    },
    /// An included PDF file could not be read; the message is LuaTeX's
    /// (for example "required page '5' does not exist").
    #[error("{0}")]
    Import(String),
    /// A feature that is not implemented yet.
    #[error("not supported yet: {0}")]
    Unsupported(&'static str),
    /// The font program provider failed.
    #[error("cannot embed font {font}: {msg}")]
    FontProgram {
        /// The PostScript name of the font.
        font: String,
        /// The provider's message.
        msg: String,
    },
}
