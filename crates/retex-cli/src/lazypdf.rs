//! The PDF backend of a job, made when the first page is shipped.

use crate::convert::intermediate_pdf;
use crate::pdfout;
use retex_engine::Engine;
use retex_engine::shipout::{Backend, Resume};

/// Creates the PDF backend at the first page, when the job name is known.
#[derive(Default)]
pub(crate) struct LazyPdf {
    pub(crate) inner: Option<pdfout::PdfBackend>,
    /// The directory of the PDF file if not the output directory (the
    /// current one when auxiliary files go under `.retex/`).
    pub(crate) pdf_dir: Option<std::path::PathBuf>,
    /// Small corrections to the PDF, outside the compatibility mode.
    pub(crate) tidy: bool,
    /// The PDF is converted (SVG, OpenDocument, HTML, Markdown): written
    /// to a scratch file ([`intermediate_pdf`]), so that a PDF of an
    /// earlier build stays as it is.
    pub(crate) converted: bool,
    /// The PDF is for a conversion that reads the fonts' files.
    pub(crate) font_list: bool,
}

impl LazyPdf {
    pub(crate) fn get(&mut self, engine: &Engine) -> &mut pdfout::PdfBackend {
        self.inner.get_or_insert_with(|| {
            let job = String::from_utf8_lossy(engine.job_name.as_deref().unwrap_or(b"texput"))
                .into_owned();
            let name = format!("{job}.pdf");
            let mut path = match (&self.pdf_dir, &engine.files.output_dir) {
                (Some(d), _) | (None, Some(d)) => d.join(&name),
                (None, None) => std::path::PathBuf::from(&name),
            };
            // The one that the `find_output_file` callback gave.
            if let Some(p) = &engine.files.output_file {
                path.clone_from(p);
            }
            // `-draftmode`: write to a scratch file, removed at the end, so
            // that an existing PDF stays as it is.
            if engine
                .eqtb
                .int(retex_engine::primitives_gen::assign_int::DRAFTMODE)
                > 0
            {
                path.set_extension("pdf.draft");
            } else if self.converted {
                path = intermediate_pdf(&path);
            }
            let mut b = pdfout::PdfBackend::new(path, name);
            b.tidy = self.tidy;
            b.colour_glyphs = self.tidy;
            b.font_list = self.font_list;
            b
        })
    }
}

impl Resume for LazyPdf {
    fn fingerprint(&mut self) -> u64 {
        self.inner.as_mut().map_or(0, |b| b.fingerprint())
    }
    fn suspend(&mut self) -> std::io::Result<()> {
        self.inner.as_mut().map_or(Ok(()), |b| b.suspend())
    }
    fn prefix(&mut self) -> Option<Vec<u8>> {
        self.inner.as_mut().and_then(|b| b.prefix())
    }
    fn output_file(&self) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
        self.inner.as_ref().and_then(|b| b.output_file())
    }
    fn divert(&mut self, to: &std::path::Path) -> std::io::Result<()> {
        match self.inner.as_mut() {
            Some(b) => b.divert(to),
            None => Err(std::io::Error::other("no output")),
        }
    }
    fn splice(
        &mut self,
        prefix: &[u8],
        from: &std::path::Path,
        saved: &[u8],
        cut: u64,
        to: &std::path::Path,
    ) -> std::io::Result<()> {
        match self.inner.as_mut() {
            Some(b) => b.splice(prefix, from, saved, cut, to),
            None => Err(std::io::Error::other("no output")),
        }
    }
    fn resumable(&self) -> bool {
        self.inner.as_ref().is_none_or(|b| b.resumable())
    }
    fn resume(&mut self) -> std::io::Result<()> {
        self.inner.as_mut().map_or(Ok(()), |b| b.resume())
    }
}

impl Backend for LazyPdf {
    fn take_log_notes(&mut self) -> Vec<String> {
        self.inner
            .as_mut()
            .map_or_else(Vec::new, |b| b.take_log_notes())
    }
    fn begin_page(&mut self, engine: &Engine, width: i32, height: i32) {
        self.get(engine).begin_page(engine, width, height);
    }
    fn write_image(&mut self, engine: &Engine, index: u32) {
        self.get(engine).write_image(engine, index);
    }
    fn begin_box_form(
        &mut self,
        engine: &Engine,
        index: u32,
        size: (i32, i32, i32),
        attr: &[u8],
        resources: &[u8],
    ) {
        self.get(engine)
            .begin_box_form(engine, index, size, attr, resources);
    }
    fn end_box_form(&mut self, engine: &Engine) {
        self.get(engine).end_box_form(engine);
    }
    fn close_box_form_resources(&mut self, engine: &Engine) {
        self.get(engine).close_box_form_resources(engine);
    }
    fn close_page_resources(&mut self, engine: &Engine) {
        self.get(engine).close_page_resources(engine);
    }
    fn written_images(&mut self) -> Option<Vec<u32>> {
        match self.inner.as_mut() {
            Some(b) => b.written_images(),
            None => Some(Vec::new()),
        }
    }
    fn box_form(&mut self, engine: &Engine, index: u32, x: i32, y: i32, width: i32, height: i32) {
        self.get(engine)
            .box_form(engine, index, x, y, width, height);
    }
    fn image(&mut self, engine: &Engine, index: u32, x: i32, y: i32, width: i32, height: i32) {
        self.get(engine).image(engine, index, x, y, width, height);
    }
    fn glyph(&mut self, engine: &Engine, font: u32, chr: u32, x: i32, y: i32) {
        self.get(engine).glyph(engine, font, chr, x, y);
    }
    fn glyph_expanded(&mut self, engine: &Engine, font: u32, chr: u32, x: i32, y: i32, ef: i32) {
        self.get(engine).glyph_expanded(engine, font, chr, x, y, ef);
    }
    fn rule(&mut self, x: i32, y: i32, width: i32, height: i32) {
        if let Some(b) = self.inner.as_mut() {
            b.rule(x, y, width, height);
        }
    }
    fn literal(&mut self, mode: u8, data: &[u8], x: i32, y: i32) {
        if let Some(b) = self.inner.as_mut() {
            b.literal(mode, data, x, y);
        }
    }
    fn print(&mut self, mode: u8, data: &[u8], x: i32, y: i32) {
        if let Some(b) = self.inner.as_mut() {
            b.print(mode, data, x, y);
        }
    }
    fn page_order_index(&mut self, index: i64) {
        if let Some(b) = self.inner.as_mut() {
            b.page_order_index(index);
        }
    }
    fn end_page(&mut self, engine: &Engine) {
        self.get(engine).end_page(engine);
    }
    fn current_page_object(&self) -> Option<i32> {
        self.inner.as_ref()?.current_page_object()
    }
    fn abandon(&mut self, remove: bool) {
        if let Some(b) = self.inner.as_mut() {
            b.abandon(remove);
        }
    }
    fn begin_object(&mut self, engine: &Engine) {
        self.get(engine).begin_object(engine);
    }
    fn close_page_contents(&mut self, engine: &Engine, items: &retex_engine::pdfext::PageItems) {
        self.get(engine).close_page_contents(engine, items);
    }
    fn page_items(&mut self, engine: &Engine, items: &retex_engine::pdfext::PageItems) {
        self.get(engine).page_items(engine, items);
    }
    fn write_object(&mut self, engine: &Engine, obj: &retex_engine::pdfext::PdfObject) {
        self.get(engine).write_object(engine, obj);
    }
    fn save(&mut self, x: i32, y: i32) {
        if let Some(b) = self.inner.as_mut() {
            b.save(x, y);
        }
    }
    fn restore(&mut self, x: i32, y: i32) {
        if let Some(b) = self.inner.as_mut() {
            b.restore(x, y);
        }
    }
    fn set_matrix(&mut self, x: i32, y: i32, matrix: &[u8]) {
        if let Some(b) = self.inner.as_mut() {
            b.set_matrix(x, y, matrix);
        }
    }
    fn finish(&mut self, engine: &mut Engine) -> Option<retex_engine::shipout::Finished> {
        self.inner.as_mut()?.finish(engine)
    }
}
