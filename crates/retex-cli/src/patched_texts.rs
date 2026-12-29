//! The texts that Lua gave to the characters of a font
//! (`luaotfload.patch_font`), for the PDF's ToUnicode CMaps.

use std::collections::BTreeMap;
use std::io::{Seek, Write};

use retex_engine::fonts::FontInfo;
use retex_pdf::{Document, FontId};

/// The texts of the glyphs shown whose `tounicode` Lua changed.
#[derive(Default)]
pub(crate) struct PatchedTexts(BTreeMap<(FontId, u16), Vec<u32>>);

impl PatchedTexts {
    /// Notes the text of character `chr`, shown as `glyph`, if Lua gave
    /// it one. The first character shown with a glyph names it.
    pub(crate) fn shown(&mut self, font: &FontInfo, chr: u32, glyph: (FontId, u16)) {
        if let Some(text) = font.tounicode.as_ref().and_then(|t| t.get(&chr)) {
            self.0.entry(glyph).or_insert_with(|| text.clone());
        }
    }

    /// Puts the texts in the document's fonts, before they are written.
    pub(crate) fn write<W: Write + Seek>(&self, doc: &mut Document<W>) {
        for (&(id, gid), text) in &self.0 {
            let text = text.iter().filter_map(|&c| char::from_u32(c)).collect();
            doc.set_glyph_unicode(id, gid, text);
        }
    }
}
