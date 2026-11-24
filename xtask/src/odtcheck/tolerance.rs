//! The tolerances of `cargo xtask odt-check`, in one place.
//!
//! The PDF that retex writes is the reference; the other side is
//! LibreOffice's PDF of the ODT (or DOCX). LibreOffice breaks lines and
//! pages again with its own rules, so the checks compare what a reader
//! sees at the scale of the page: which text is there, in which zone of
//! the page (head, body, footnotes, foot), and where short lines and
//! pictures sit relative to the text block. The values below were set on
//! the documents of the reported ODT issues (`tests/odt/issues/`): the
//! fixed ones pass, the open ones fail for the reason reported.
//!
//! Lengths relative to the text block are fractions of `\textwidth` or
//! `\textheight` as TeX reports them for the document.

/// Text: the words of both PDFs (heads and feet aside), compared as
/// sequences of normalised words (lower case, letters and digits only,
/// ligatures expanded, words broken at a line end joined).
/// Text missing from LibreOffice's PDF, as a fraction of the characters
/// of retex's PDF, beyond which the text check fails.
pub const TEXT_MISSING: f64 = 0.02;
/// Text in LibreOffice's PDF only (duplicated or invented), as a
/// fraction of the characters of retex's PDF.
pub const TEXT_EXTRA: f64 = 0.02;
/// Text present on both sides but out of order (found by matching the
/// words left over by the sequence alignment), as a fraction.
pub const TEXT_MOVED: f64 = 0.15;
/// Absolute allowance in characters for each of the three measures,
/// so that a stray marker or digit does not fail a short document.
pub const TEXT_SLACK_CHARS: usize = 6;

/// Zones: a word or picture is in the head when its centre is above the
/// text block (by more than this many points), in the foot when below
/// it by more than [`FOOT_MIN`] (or this fraction of `\footskip`,
/// whichever is less).
pub const HEAD_SLACK: f64 = 1.0;
/// See [`HEAD_SLACK`]: the foot starts this far below the text block at
/// most, in points.
pub const FOOT_MIN: f64 = 10.0;
/// See [`HEAD_SLACK`]: the foot starts this fraction of `\footskip`
/// below the text block, when that is less than [`FOOT_MIN`].
pub const FOOT_SKIP_FRACTION: f64 = 0.35;
/// Footnote area: the lines at the bottom of the text block whose words
/// are smaller than this fraction of the document's main text size.
pub const FOOTNOTE_SIZE: f64 = 0.92;
/// The footnote area must end within this fraction of `\textheight`
/// from the bottom of the text block (notes put just after the text,
/// higher on the page, are not at the foot).
pub const FOOTNOTE_BOTTOM: f64 = 0.15;
/// The footnote area must be separated from the text above by at least
/// this fraction of the main text size (the space above the note rule).
pub const FOOTNOTE_GAP: f64 = 0.2;
/// Footnotes are told by their size only in documents with at least
/// this many characters of the main text size.
pub const FOOTNOTE_MIN_TEXT: usize = 100;
/// The footnote area is one block: its lines are less than this many
/// times the main text size apart.
pub const FOOTNOTE_GAP_MAX: f64 = 1.5;
/// Footnote text found in LibreOffice's footnote area, as a fraction of
/// that in retex's (and conversely), below which the zone check fails.
pub const FOOTNOTE_RECALL: f64 = 0.9;
/// Running heads and feet: the share of pages that have one may differ
/// by this much (pages with a head in one PDF but not in the other).
pub const RUNNING_PAGES: f64 = 0.15;
/// Running heads and feet: the distinct words of all heads (feet) of
/// both PDFs, Jaccard index below which the zone check fails.
pub const RUNNING_WORDS: f64 = 0.5;

/// Horizontal placement of pictures and short lines (lines shorter than
/// [`SHORT_LINE`] of the text width on both sides, with the same text):
/// the nearest of the left edges, centres or right edges may differ by
/// this fraction of the text width.
pub const HORIZONTAL: f64 = 0.05;
/// See [`HORIZONTAL`].
pub const SHORT_LINE: f64 = 0.85;

/// Vertical placement, for documents of at most [`VERTICAL_PAGES`]
/// pages with as many pages on both sides: the centres of pictures and
/// of lines set off by space (headings, `\vspace`, the first line of a
/// page) may differ by this fraction of the text height.
pub const VERTICAL: f64 = 0.08;
/// See [`VERTICAL`].
pub const VERTICAL_PAGES: usize = 2;
/// A line is set off when the space above it is at least this many times
/// the main text size.
pub const VERTICAL_GAP: f64 = 1.5;

/// Pictures: inked regions of the page (at [`RASTER_DPI`]) outside the
/// words, at least this many points wide and high, and inked over at
/// least [`FIGURE_DENSITY`] of their bounding box by ink more than two
/// pixels thick both ways (so that frames and table rules are not
/// pictures).
pub const FIGURE_MIN: f64 = 22.0;
/// See [`FIGURE_MIN`].
pub const FIGURE_DENSITY: f64 = 0.2;
/// Pictures that touch are one region, so pictures are counted by area:
/// LibreOffice's must cover at least this fraction of retex's.
pub const FIGURE_AREA: f64 = 0.7;
/// Two pictures correspond when their widths and heights are within this
/// ratio of each other.
pub const FIGURE_SIZE_RATIO: f64 = 1.45;

/// Pages: LibreOffice's page count over retex's must be in this range
/// (or differ by one page, for documents of at least three pages).
pub const PAGE_RATIO: (f64, f64) = (0.75, 1.34);
/// Page size: width and height may differ by this fraction.
pub const PAGE_SIZE: f64 = 0.02;

/// Resolution of the page images (thumbnails, pictures, the score).
pub const RASTER_DPI: u32 = 40;
/// The soft score compares the page images reduced by this factor and
/// blurred, so that only the layout counts.
pub const SCORE_REDUCTION: usize = 4;
