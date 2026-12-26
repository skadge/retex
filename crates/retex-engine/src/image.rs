//! Image resources: `\saveimageresource`, `\useimageresource`,
//! `\lastsavedimageresourceindex` and `\lastsavedimageresourcepages`.
//!
//! Behaviour established black-box against LuaTeX 1.22:
//!
//! * `\saveimageresource` takes, in any order, `width`, `height`, `depth`
//!   (dimensions), `attr {…}`, `named {…}`, `page n`, `colorspace n`,
//!   `userpassword {…}`, `ownerpassword {…}` and a page box keyword
//!   (`mediabox`, `cropbox`, `bleedbox`, `trimbox`, `artbox`), then the file
//!   name in braces.
//! * A resource's index (`\lastsavedimageresourceindex`,
//!   `\lastsavedboxresourceindex`, the number `\useimageresource` and
//!   `\useboxresource` take) is the PDF object number reserved for it, so
//!   `\the\lastsavedboxresourceindex\space 0 R` refers to the form (pgf's
//!   soft masks rely on this). `pdf.getobjtype` reports `ximage` or `xform`
//!   for it.
//! * `\useimageresource [width…] [height…] [depth…] n` appends a rule node
//!   of subtype 2 (shown as `\image(h+d)xw`) in any mode.
//! * Sizes given to either command are completed from the image's natural
//!   aspect ratio: a width alone sets height = width × h₀ / w₀; a height
//!   (plus depth) alone sets width = (height + depth) × w₀ / h₀.
//! * The image is written to the PDF when it is first shipped out, or at
//!   once with `\immediate`. Its file name, as found, is printed as
//!   `<path>` then: at once with `\immediate`, otherwise at the end of the
//!   page (after the page's `\write`s), in the order of first use.

use std::path::PathBuf;

use retex_image::{Info, PageBox};

use crate::Callback;
use crate::Engine;
use crate::nodes::NodeRef;

/// Rule subtype of image nodes.
pub const IMAGE_RULE: u16 = 2;

/// A saved image resource.
#[derive(Clone, Debug)]
pub struct ImageResource {
    /// The file as found.
    pub path: PathBuf,
    /// The name as given (for messages).
    pub name: String,
    /// What the file says about itself.
    pub info: Info,
    /// The page (PDF), 1-based.
    pub page: u32,
    /// The page box (PDF).
    pub page_box: PageBox,
    /// Extra entries for the image dictionary (`attr {…}`).
    pub attr: Vec<u8>,
    /// Size as saved: width, height, depth.
    pub size: (i32, i32, i32),
    /// Natural size: width, height.
    pub natural: (i32, i32),
    /// The PDF object number reserved for the image.
    pub obj: i32,
    /// Whether it has been written (and its name printed).
    pub written: bool,
    /// The input file and line that saved it (`\includegraphics`), for
    /// messages about the image in the PDF.
    pub source: Option<(String, u32)>,
}

/// An image file found, and what it says about itself.
#[derive(Clone, Debug)]
pub struct FoundImage {
    /// The file as found.
    pub path: PathBuf,
    /// The name as given.
    pub name: String,
    /// What the file says about itself.
    pub info: Info,
    /// The page (PDF), 1-based.
    pub page: u32,
    /// The page box (PDF).
    pub page_box: PageBox,
    /// Natural size: width, height.
    pub natural: (i32, i32),
}

/// The bits per colour component of an image file, as pdfTeX's
/// `\pdflastximagecolordepth` reports them: a PNG's bit depth, a JPEG's
/// sample precision, 1 for JBIG2, 0 for other files (PDF).
pub fn color_depth(path: &std::path::Path) -> i32 {
    let Ok(data) = std::fs::read(path) else {
        return 0;
    };
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return data.get(24).map_or(0, |&d| i32::from(d));
    }
    if data.starts_with(&[0xFF, 0xD8]) {
        // The markers up to the first start of frame (SOF0 to SOF15, not
        // DHT, JPG or DAC), whose first byte is the precision.
        let mut i = 2;
        while i + 4 < data.len() && data[i] == 0xFF {
            let m = data[i + 1];
            if (0xC0..=0xCF).contains(&m) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
                return i32::from(data[i + 4]);
            }
            let len = usize::from(u16::from_be_bytes([data[i + 2], data[i + 3]]));
            i += 2 + len;
        }
        return 0;
    }
    if data.starts_with(b"\x97JB2\r\n\x1a\n") {
        return 1;
    }
    0
}

/// Explicit dimensions of `\saveimageresource`/`\useimageresource`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Dims {
    /// The given width, if any.
    pub width: Option<i32>,
    /// The given height, if any.
    pub height: Option<i32>,
    /// The given depth, if any.
    pub depth: Option<i32>,
}

/// `a × b / c` rounded, without overflow.
fn scale(a: i32, b: i32, c: i32) -> i32 {
    if c == 0 {
        return 0;
    }
    let (a, b, c) = (i64::from(a), i64::from(b), i64::from(c));
    ((a * b + c / 2) / c) as i32
}

/// Completes `d` from the natural size `(w0, h0)`.
pub fn complete(d: Dims, (w0, h0): (i32, i32)) -> (i32, i32, i32) {
    let depth = d.depth.unwrap_or(0);
    match (d.width, d.height, d.depth) {
        (None, None, None) => (w0, h0, 0),
        (Some(w), Some(h), _) => (w, h, depth),
        (Some(w), None, _) => (w, scale(w, h0, w0) - depth, depth),
        (None, Some(h), _) => (scale(h + depth, w0, h0), h, depth),
        (None, None, Some(dp)) => (w0, h0 - dp, dp),
    }
}

impl Engine {
    /// Scans `width`/`height`/`depth` keywords.
    fn scan_image_dims(&mut self, d: &mut Dims) -> bool {
        if self.scan_keyword("width") {
            self.scan_normal_dimen();
            d.width = Some(self.cur_val);
        } else if self.scan_keyword("height") {
            self.scan_normal_dimen();
            d.height = Some(self.cur_val);
        } else if self.scan_keyword("depth") {
            self.scan_normal_dimen();
            d.depth = Some(self.cur_val);
        } else {
            return false;
        }
        true
    }

    /// `\saveimageresource` (`immediate`: write the image at once).
    pub(crate) fn save_image_resource(&mut self, immediate: bool) {
        self.work_begin(crate::profile::Work::Images);
        self.save_image_resource_inner(immediate);
        self.work_end();
    }

    fn save_image_resource_inner(&mut self, immediate: bool) {
        let mut dims = Dims::default();
        let mut attr = Vec::new();
        let mut page = 1u32;
        let mut page_box = PageBox::Crop;
        loop {
            if self.scan_image_dims(&mut dims) {
                continue;
            }
            if self.scan_keyword("attr") {
                let toks = self.scan_toks_expanded();
                attr = self.print_to_string(|e| e.show_token_list(&toks, 0, toks.len(), i64::MAX));
            } else if self.scan_keyword("named") {
                // Named destinations of the PDF are not supported; LuaTeX
                // takes the page by name. Read and ignore it.
                let _ = self.scan_toks_expanded();
            } else if self.scan_keyword("page") {
                self.scan_int();
                page = self.cur_val.max(1) as u32;
            } else if self.scan_keyword("colorspace") {
                self.scan_int();
            } else if self.scan_keyword("userpassword") || self.scan_keyword("ownerpassword") {
                let _ = self.scan_toks_expanded();
            } else if self.scan_keyword("mediabox") {
                page_box = PageBox::Media;
            } else if self.scan_keyword("cropbox") {
                page_box = PageBox::Crop;
            } else if self.scan_keyword("bleedbox") {
                page_box = PageBox::Bleed;
            } else if self.scan_keyword("trimbox") {
                page_box = PageBox::Trim;
            } else if self.scan_keyword("artbox") {
                page_box = PageBox::Art;
            } else {
                break;
            }
        }
        let toks = self.scan_toks_expanded();
        let name_bytes =
            self.print_to_string(|e| e.show_token_list(&toks, 0, toks.len(), i64::MAX));
        if let Some(found) = self.find_image(&name_bytes, page, page_box) {
            self.add_image(found, dims, attr, immediate);
        }
    }

    /// Finds image file `name_bytes` and reads what it says about itself
    /// (with LuaTeX's warnings); an error and `None` if that fails.
    pub fn find_image(
        &mut self,
        name_bytes: &[u8],
        page: u32,
        page_box: PageBox,
    ) -> Option<FoundImage> {
        let name = String::from_utf8_lossy(name_bytes).into_owned();
        let arg = [crate::CallbackArg::Str(name_bytes.to_vec())];
        let found = match self.file_callback(Callback::FindImageFile, &arg) {
            None => self.find_input_file(&name, retex_kpath::FileFormat::Tex),
            Some(given) => given
                .filter(|n| self.name_ok(n, retex_kpath::Access::Read))
                .and_then(|n| self.find_input_file(&n, retex_kpath::FileFormat::Tex)),
        };
        if found.is_some() {
            self.set_svg_font_finder();
        }
        let mut info = found
            .as_ref()
            .map(|p| retex_image::probe_file(p, page, page_box));
        // pdfTeX takes a JPEG's JFIF resolution before its Exif one, and
        // warns about neither.
        if self.pdftex
            && let (Some(p), Some(Ok(i))) = (&found, &mut info)
            && i.kind == retex_image::Kind::Jpeg
            && let Some(data) = jpeg_head(p)
            && let Some((x, y)) = retex_image::jpeg::pdftex_resolution(&data)
        {
            i.x_dpi = x;
            i.y_dpi = y;
            i.warnings.clear();
        }
        if let Some(p) = &found
            && !self.files.watched.contains(p)
        {
            self.files.watched.push(p.clone());
        }
        let (path, info) = match (found, info) {
            (Some(p), Some(Ok(i))) => (p, i),
            (Some(p), Some(Err(e))) if e.to_string().contains("does not exist") => {
                // Observed: a page that the PDF file does not have stops
                // LuaTeX, after its version warning (found by fuzzing,
                // \includegraphics[page=3]).
                if let Ok(i) = retex_image::probe_file(&p, 1, page_box) {
                    self.image_version_check(&name, &i);
                }
                let category = format!("file {name}) (pdf inclusion");
                let msg = format!("required page '{page}' does not exist");
                if self.eqtb.int(crate::primitives_gen::assign_int::OUTPUTMODE) > 0 {
                    self.pdf_fatal_in(&category, &msg);
                }
                self.luatex_fatal(&category, &msg);
            }
            (_, Some(Err(e))) => {
                // Observed: by the suffix, not by the content.
                let known = [".pdf", ".png", ".jpg", ".jpeg", ".jp2", ".jbig2", ".jb2"]
                    .iter()
                    .any(|s| name.to_lowercase().ends_with(s));
                let why = if known {
                    "reading image file failed"
                } else {
                    "internal error: unknown image type"
                };
                self.image_unreadable(&name, why, &e.to_string());
                return None;
            }
            _ => {
                let why = format!("cannot find image file '{name}'");
                self.image_unreadable(&name, &why, "file not found");
                return None;
            }
        };
        if !self.image_version_check(&name, &info) {
            return None;
        }
        for (cat, msg) in &info.warnings {
            self.luatex_warning(&format!("file {name}) ({cat}"), msg);
            // The SVG converter's warnings have no LuaTeX counterpart and
            // are shown in the default output mode too.
            if cat == "svg inclusion" {
                let mut d = crate::diag::Diagnostic::new(
                    crate::diag::Severity::Warning,
                    format!("{name}: {msg}"),
                );
                if let Some((file, line, _, _)) = self.source_location() {
                    d.file = Some(file);
                    d.line = Some(line);
                }
                if let Some(list) = self.diagnostics.as_mut() {
                    list.push(d);
                }
            }
        }

        let natural = retex_image::natural_size(&info);
        Some(FoundImage {
            path,
            name,
            info,
            page,
            page_box,
            natural,
        })
    }

    /// Makes `found` an image resource and returns its index. A size not in
    /// `dims` follows from the others.
    pub fn add_image(
        &mut self,
        found: FoundImage,
        dims: Dims,
        attr: Vec<u8>,
        immediate: bool,
    ) -> i32 {
        let FoundImage {
            path,
            name,
            info,
            page,
            page_box,
            natural,
        } = found;
        let size = complete(dims, natural);
        let obj = self.pdf_alloc_obj(crate::pdfext::ObjKind::Ximage);
        self.last_image_pages = info.pages as i32;
        let source = self.source_location().map(|(f, l, _, _)| (f, l));
        self.images.push(ImageResource {
            path,
            name,
            info,
            page,
            page_box,
            attr,
            size,
            natural,
            obj,
            written: false,
            source,
        });
        self.last_image_index = obj;
        if immediate {
            self.write_image_now(obj as u32);
        }
        obj
    }

    /// Writes image `n` to the PDF file, if it is not there yet.
    pub fn write_image_now(&mut self, n: u32) {
        if self.image(n).is_none_or(|i| i.written) {
            return;
        }
        if let Some(mut be) = self.backend.take() {
            be.write_image(self, n);
            self.backend = Some(be);
            self.mark_image_written(n);
            self.print_image_name(n);
            self.pdf.stream_written = true;
        }
    }

    /// LuaTeX compares the file's header version with the output's: a
    /// warning, or an error with `\pdfvariable inclusionerrorlevel` > 0
    /// (then `false`).
    fn image_version_check(&mut self, name: &str, info: &retex_image::Info) -> bool {
        if let Some(found) = info.pdf_version {
            let int = |i: u32| self.eqtb.int(i).max(0) as u32;
            let allowed = (
                int(crate::backend::MAJOR_VERSION),
                int(crate::backend::MINOR_VERSION),
            );
            if let Some(msg) = retex_image::pdf::version_message(found, allowed) {
                if self.eqtb.int(145) > 0 {
                    self.image_error(name, &msg);
                    return false;
                }
                self.luatex_warning(&format!("file {name}) (pdf inclusion"), &msg);
            }
        }
        true
    }

    /// An image that cannot be read stops LuaTeX when it writes a PDF file,
    /// and is ignored otherwise. retex goes on after an error message,
    /// unless it stands in for LuaTeX (`--compat`): packages may loop on
    /// what no LuaTeX goes on to (pdfpages does, on a file of unknown
    /// length). `why` is LuaTeX's reason, `error` retex's.
    fn image_unreadable(&mut self, name: &str, why: &str, error: &str) {
        if self.diagnostics.is_some() || self.pdftex {
            self.image_error(name, error);
        } else if self.eqtb.int(crate::primitives_gen::assign_int::OUTPUTMODE) > 0 {
            self.pdf_fatal_in(&format!("file {name}) (pdf backend"), why);
        }
    }

    fn image_error(&mut self, name: &str, why: &str) {
        self.print_err("Image file `");
        self.printer.print_str(name);
        self.printer.print_str("': ");
        self.printer.print_str(why);
        self.help(&["The image could not be read, so nothing was saved."]);
        self.error();
    }

    /// `\useimageresource`: appends an image node.
    pub(crate) fn use_image_resource(&mut self) {
        let mut dims = Dims::default();
        while self.scan_image_dims(&mut dims) {}
        self.scan_int();
        let n = self.cur_val;
        let Some(img) = self.image(n as u32) else {
            self.print_err("Invalid image resource index ");
            self.printer.print_int(i64::from(n));
            self.help(&["\\useimageresource needs a number from \\lastsavedimageresourceindex."]);
            self.error();
            return;
        };
        let (w, h, d) = if dims.width.is_none() && dims.height.is_none() && dims.depth.is_none() {
            img.size
        } else {
            complete(dims, img.natural)
        };
        let p = self.image_node(n, (w, h, d));
        self.tail_append(p);
    }

    /// A node that places image resource `n` with width, height and depth
    /// `size`.
    pub fn image_node(&mut self, n: i32, (w, h, d): (i32, i32, i32)) -> NodeRef {
        let p = self.nodes.new_rule(w, h, d);
        self.nodes.get_mut(p).subtype = IMAGE_RULE;
        if self.eqtb.attrs_in_use {
            let a = self.cur_attr();
            self.nodes.set_attr(p, a);
        }
        if let crate::nodes::NodeData::Rule { index, .. } = &mut self.nodes.get_mut(p).data {
            *index = n;
        }
        p
    }

    /// Whether node `p` is an image.
    pub fn is_image(&self, p: NodeRef) -> bool {
        let n = self.nodes.get(p);
        n.subtype == IMAGE_RULE && matches!(n.data, crate::nodes::NodeData::Rule { .. })
    }

    /// The image resource with index (object number) `n`.
    pub fn image(&self, n: u32) -> Option<&ImageResource> {
        // Object numbers grow, so the list is sorted by them.
        let i = self
            .images
            .binary_search_by_key(&(n as i32), |r| r.obj)
            .ok()?;
        self.images.get(i)
    }

    /// Records that image `n` is written; true the first time.
    pub(crate) fn mark_image_written(&mut self, n: u32) -> bool {
        let Ok(i) = self.images.binary_search_by_key(&(n as i32), |r| r.obj) else {
            return false;
        };
        !std::mem::replace(&mut self.images[i].written, true)
    }

    /// Prints `<path>` for image `n`, as when it is written.
    pub(crate) fn print_image_name(&mut self, n: u32) {
        let Some(path) = self.image(n).map(|i| i.path.to_string_lossy().into_owned()) else {
            return;
        };
        // Printed like a C string (log lines may reach 80 characters);
        // pdfTeX puts a space before it (observed: `{…/pdftex.map}
        // <…/example-image-b.pdf>]`), with lines of 79 characters.
        let mut text = if self.pdftex {
            b" <".to_vec()
        } else {
            b"<".to_vec()
        };
        text.extend_from_slice(path.as_bytes());
        if self.has_file_callbacks() {
            self.file_started(3, &text);
            self.file_stopped(3, b">");
            return;
        }
        text.push(b'>');
        if self.pdftex {
            self.printer.print_bytes(&text);
        } else {
            self.printer.print_lua_bytes(&text);
        }
    }

    /// The resource number of image `n` (`/Im<k>`: the k-th image saved).
    pub fn image_name(&self, n: u32) -> u32 {
        self.images
            .binary_search_by_key(&(n as i32), |r| r.obj)
            .map_or(n, |i| i as u32 + 1)
    }

    /// The box resource with index (object number) `n` and its resource
    /// number (`/Fm<k>`: the k-th box resource saved).
    pub fn box_resource(&self, n: u32) -> Option<(&BoxResource, u32)> {
        let i = self.box_resource_slot(n)?;
        Some((&self.box_resources[i], i as u32 + 1))
    }

    /// The position in [`Engine::box_resources`] of the box resource with
    /// index (object number) `n`.
    pub(crate) fn box_resource_slot(&self, n: u32) -> Option<usize> {
        self.box_resources
            .binary_search_by_key(&(n as i32), |r| r.obj)
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completing_sizes() {
        let nat = (26312704, 19734528); // 401.5pt x 301.125pt
        let d = |w, h, dp| Dims {
            width: w,
            height: h,
            depth: dp,
        };
        // LuaTeX: width 2cm → 56.9055pt x 42.67912pt.
        assert_eq!(
            complete(d(Some(3729359), None, None), nat),
            (3729359, 2797019, 0)
        );
        // height 5pt depth 1pt → 8pt wide.
        assert_eq!(
            complete(d(None, Some(327680), Some(65536)), nat),
            (524288, 327680, 65536)
        );
    }
}

/// Rule subtype of box-resource nodes (`\useboxresource`).
pub const BOX_RESOURCE_RULE: u16 = 1;

/// A saved box resource (`\saveboxresource`): a TeX box written as a PDF
/// form XObject when first used (or at once with `\immediate`).
#[derive(Clone, Debug)]
pub struct BoxResource {
    /// The box (taken from its register).
    pub list: NodeRef,
    /// Width, height and depth of the box.
    pub size: (i32, i32, i32),
    /// Extra entries for the form dictionary (`attr {…}`).
    pub attr: Vec<u8>,
    /// Extra entries for the form's resources (`resources {…}`).
    pub resources: Vec<u8>,
    /// Whether the form has been written.
    pub written: bool,
    /// The PDF object number reserved for the form (also its index).
    pub obj: i32,
}

impl Engine {
    /// `\saveboxresource [attr {…}] [resources {…}] <register>`
    /// (`immediate`: write the form at once).
    pub fn save_box_resource(&mut self, immediate: bool) {
        let mut attr = Vec::new();
        let mut resources = Vec::new();
        loop {
            if self.scan_keyword("attr") {
                let toks = self.scan_toks_expanded();
                attr = self.print_to_string(|e| e.show_token_list(&toks, 0, toks.len(), i64::MAX));
            } else if self.scan_keyword("resources") {
                let toks = self.scan_toks_expanded();
                resources =
                    self.print_to_string(|e| e.show_token_list(&toks, 0, toks.len(), i64::MAX));
            } else if self.scan_keyword("type") {
                self.scan_int();
            } else if self.scan_keyword("margin") {
                self.scan_normal_dimen();
            } else {
                break;
            }
        }
        self.scan_register_num();
        let n = self.cur_val as usize;
        let list = self.eqtb.boxes[n].val;
        if list.is_null() {
            self.print_err("Invalid \\box");
            self.help(&["\\saveboxresource needs a box register that is not void."]);
            self.error();
            return;
        }
        self.eqtb.boxes[n].val = NodeRef::NULL;
        self.store_box_resource(list, attr, resources, immediate);
    }

    /// Saves box `list` as a box resource (`immediate`: writes the form at
    /// once) and gives its index.
    pub fn store_box_resource(
        &mut self,
        list: NodeRef,
        attr: Vec<u8>,
        resources: Vec<u8>,
        immediate: bool,
    ) -> i32 {
        let obj = self.pdf_alloc_obj(crate::pdfext::ObjKind::Xform);
        let size = self
            .nodes
            .box_data(list)
            .map_or((0, 0, 0), |b| (b.width, b.height, b.depth));
        self.box_resources.push(BoxResource {
            list,
            size,
            attr,
            resources,
            written: false,
            obj,
        });
        self.last_box_index = obj;
        if immediate && let Some(be) = self.backend.take() {
            let be = self.write_box_resource(be, obj as u32);
            self.pdf.stream_written = true;
            self.backend = Some(be);
        }
        obj
    }

    /// `\useboxresource [width…] [height…] [depth…] n`.
    pub fn use_box_resource(&mut self) {
        let mut dims = Dims::default();
        while self.scan_image_dims(&mut dims) {}
        self.scan_int();
        let n = self.cur_val;
        let Some((p, _)) = self.box_resource_node(n, dims) else {
            self.print_err("Invalid box resource index ");
            self.printer.print_int(i64::from(n));
            self.help(&["\\useboxresource needs a number from \\lastsavedboxresourceindex."]);
            self.error();
            return;
        };
        self.tail_append(p);
    }

    /// The rule node that places box resource `n` with dimensions `dims`,
    /// and its width, height and depth; `None` if there is no such
    /// resource.
    pub fn box_resource_node(&mut self, n: i32, dims: Dims) -> Option<(NodeRef, (i32, i32, i32))> {
        let slot = self.box_resource_slot(u32::try_from(n).ok()?)?;
        let (w0, h0, d0) = self.box_resources[slot].size;
        // A given dimension scales the others in proportion.
        let (w, h, d) = match (dims.width, dims.height, dims.depth) {
            (None, None, None) => (w0, h0, d0),
            (Some(w), Some(h), Some(d)) => (w, h, d),
            (Some(w), h, d) => (
                w,
                h.unwrap_or_else(|| scale(h0, w, w0)),
                d.unwrap_or_else(|| scale(d0, w, w0)),
            ),
            (None, Some(h), d) => (scale(w0, h, h0), h, d.unwrap_or_else(|| scale(d0, h, h0))),
            (None, None, Some(d)) => (scale(w0, d, d0), scale(h0, d, d0), d),
        };
        let p = self.nodes.new_rule(w, h, d);
        self.nodes.get_mut(p).subtype = BOX_RESOURCE_RULE;
        if self.eqtb.attrs_in_use {
            let a = self.cur_attr();
            self.nodes.set_attr(p, a);
        }
        if let crate::nodes::NodeData::Rule { index, .. } = &mut self.nodes.get_mut(p).data {
            *index = n;
        }
        Some((p, (w, h, d)))
    }
}

/// The image formats retex reads beyond the driver's own (SVG, JPEG 2000,
/// GIF, WebP, TIFF, JPEG XL), declared to graphicx after the driver's
/// extensions.
const GRAPHICS_EXTENSIONS: &[u8] = b"\\@namedef{Gin@rule@.svg}#1{{pdf}{.svg}{#1}}%
\\@namedef{Gin@rule@.SVG}#1{{pdf}{.SVG}{#1}}%
\\@namedef{Gin@rule@.jp2}#1{{png}{.jp2}{#1}}%
\\@namedef{Gin@rule@.JP2}#1{{png}{.JP2}{#1}}%
\\@namedef{Gin@rule@.jpx}#1{{png}{.jpx}{#1}}%
\\@namedef{Gin@rule@.JPX}#1{{png}{.JPX}{#1}}%
\\@namedef{Gin@rule@.gif}#1{{png}{.gif}{#1}}%
\\@namedef{Gin@rule@.GIF}#1{{png}{.GIF}{#1}}%
\\@namedef{Gin@rule@.webp}#1{{png}{.webp}{#1}}%
\\@namedef{Gin@rule@.WEBP}#1{{png}{.WEBP}{#1}}%
\\@namedef{Gin@rule@.tif}#1{{png}{.tif}{#1}}%
\\@namedef{Gin@rule@.TIF}#1{{png}{.TIF}{#1}}%
\\@namedef{Gin@rule@.tiff}#1{{png}{.tiff}{#1}}%
\\@namedef{Gin@rule@.TIFF}#1{{png}{.TIFF}{#1}}%
\\@namedef{Gin@rule@.jxl}#1{{png}{.jxl}{#1}}%
\\@namedef{Gin@rule@.JXL}#1{{png}{.JXL}{#1}}%
\\edef\\Gin@extensions{\\Gin@extensions,.svg,.SVG,%
  .jp2,.jpx,.gif,.webp,.tif,.tiff,.jxl,.JP2,.JPX,.GIF,.WEBP,.TIF,.TIFF,.JXL}%
";

/// What the default output mode adds to package files, before their final
/// `\endinput`: the file name, a text that identifies the file, and the
/// addition. `--compat=lualatex` reads the files as they are.
///
/// * graphicx's drivers `luatex.def` and `pdftex.def` (the pdfTeX
///   identity's): `.svg` files are included as PDF pages (`retex-image`
///   converts them); JPEG 2000 (`.jp2`, `.jpx`), GIF, WebP, TIFF and JPEG
///   XL (`.jxl`) files as images (LuaTeX reads JPEG 2000 files but the
///   driver leaves the extensions out). All are found after the driver's
///   own extensions.
/// * The `svg` package: `\includesvg` includes the SVG file itself with
///   `\includegraphics` and the package's size and angle options, without
///   Inkscape; `inkscapelatex` is ignored (the SVG file's own text is
///   drawn).
/// * minted 2 (`minted.sty` of version 2, `minted2.sty`): its test of the
///   shell escape at the end of its loading passes. retex answers its
///   commands in process ([`Engine::minted2_in_process`]), with no
///   program run, so they need no `-shell-escape`. The test reads
///   `\pdf@shellescape`, which pdftexcmds fixes when it is loaded (often
///   before minted, by hyperref), so the addition, a deliberate special
///   case, makes it 1 for minted 2's own end-of-package code only: the
///   hook added after minted's restores it. Elsewhere (other packages,
///   the document, minted 3) it keeps its value, and `status.shell_escape`
///   is never changed.
const PACKAGE_ADDITIONS: &[(&str, &[u8], &[u8])] = &[
    ("minted.sty", MINTED2_MARK, MINTED2_ADDITION),
    ("minted2.sty", MINTED2_MARK, MINTED2_ADDITION),
    ("luatex.def", b"\\def\\Gin@extensions", GRAPHICS_EXTENSIONS),
    // The pdfTeX identity's driver, with retex's formats too.
    ("pdftex.def", b"\\def\\Gin@extensions", GRAPHICS_EXTENSIONS),
    (
        "svg.sty",
        b"\\newcommand*\\includesvg",
        b"\\renewcommand*\\includesvg[2][]{%
  \\begingroup
    \\svg@deprecated@param
    \\svg@local@param@set{#1}%
    \\@svg@ink@latexfalse
    \\svg@get@path{#2}{}%
    \\if@svg@file@found
      \\svg@@input{\\svg@file@base.\\svg@file@ext}%
    \\else
      \\svg@file@missing[\\svg@file@ext]{\\svg@file@base}{}%
    \\fi
  \\endgroup
}%
",
    ),
];

/// minted 2's test of the shell escape (minted 3 has none).
const MINTED2_MARK: &[u8] = b"\\ifnum\\pdf@shellescape=1\\relax\\else";

const MINTED2_ADDITION: &[u8] = b"\\let\\retex@minted@shellescape\\pdf@shellescape
\\def\\pdf@shellescape{1}%
\\AtEndOfPackage{\\let\\pdf@shellescape\\retex@minted@shellescape}%
";

impl Engine {
    /// The text of an input file, with its [`PACKAGE_ADDITIONS`] in the
    /// default output mode.
    pub(crate) fn extend_package(&self, path: &std::path::Path, data: Vec<u8>) -> Vec<u8> {
        if self.diagnostics.is_none() {
            return data;
        }
        let Some(&(_, _, addition)) = PACKAGE_ADDITIONS.iter().find(|(name, mark, _)| {
            path.file_name() == Some(std::ffi::OsStr::new(name))
                && data.windows(mark.len()).any(|w| w == *mark)
        }) else {
            return data;
        };
        if addition == MINTED2_ADDITION && !self.minted2_in_process {
            return data;
        }
        let Some(at) = data
            .windows(b"\\endinput".len())
            .rposition(|w| w == b"\\endinput")
            .filter(|&i| i == 0 || data[i - 1] == b'\n')
        else {
            return data;
        };
        [&data[..at], addition, &data[at..]].concat()
    }
}

impl Engine {
    /// Before the first image: conversions of SVG files are kept in
    /// retex's cache, and SVG text finds its fonts by family name in
    /// the font name database (the one of luaotfload's `name:` lookups,
    /// scanned when first needed).
    fn set_svg_font_finder(&mut self) {
        if self.svg_fonts_set {
            return;
        }
        self.svg_fonts_set = true;
        let Some(k) = &self.kpse else {
            return;
        };
        let mut k = k.borrow_mut();
        let dirs = retex_font::loader::name_dirs(&mut k);
        let cache = k.cache_dir().map(std::path::Path::to_path_buf);
        // With the decoded images, beside the file name databases.
        retex_image::svg::set_cache_dir(
            cache
                .as_deref()
                .and_then(std::path::Path::parent)
                .map(|d| d.join("images")),
        );
        retex_image::svg::set_font_finder(std::sync::Arc::new(move |family| {
            retex_font::names::NameDatabase::shared(dirs.clone(), cache.as_deref())
                .family_files(family)
                .into_iter()
                .map(std::path::Path::to_path_buf)
                .collect()
        }));
    }
}

/// The start of a JPEG file, where its headers are (up to 256 KiB).
fn jpeg_head(path: &std::path::Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(256 * 1024)
        .read_to_end(&mut head)
        .ok()?;
    Some(head)
}
