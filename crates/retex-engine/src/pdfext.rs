//! `\pdfextension` (LuaTeX manual §3.2.2): PDF literals, matrices,
//! colour stacks, objects, annotations, links, destinations, outlines and
//! document-level dictionaries.
//!
//! Commands that act at shipout become whatsit nodes in the current list;
//! document-level data is collected in [`PdfState`] for the backend.
//! Object numbers are allocated through the backend so that they follow
//! the PDF file's numbering, as in LuaTeX.

use crate::Engine;
use crate::nodes::{LateData, NodeData, Whatsit, id, whatsit_sub};
use crate::token::TokenList;

/// Literal modes (`mode` of `pdf_literal` whatsits).
#[allow(missing_docs)]
pub mod literal_mode {
    pub const ORIGIN: u8 = 0;
    pub const PAGE: u8 = 1;
    pub const DIRECT: u8 = 2;
    pub const RAW: u8 = 3;
}

/// Colour-stack commands.
#[allow(missing_docs)]
pub mod colorstack_cmd {
    pub const SET: u8 = 0;
    pub const PUSH: u8 = 1;
    pub const POP: u8 = 2;
    pub const CURRENT: u8 = 3;
}

/// A PDF object created with `\pdfextension obj`.
#[derive(Clone, Debug, Default)]
pub struct PdfObject {
    /// The PDF object number.
    pub num: i32,
    /// The object content (dictionary text, or stream data).
    pub data: Vec<u8>,
    /// Whether this is a stream object.
    pub stream: bool,
    /// Stream dictionary entries (`attr {…}`).
    pub attr: Vec<u8>,
    /// Whether `data` names a file whose content is the stream.
    pub file: bool,
    /// Whether the object must not go into an object stream.
    pub uncompressed: bool,
    /// Whether the content has been given (not just reserved).
    pub defined: bool,
    /// Whether it has been written (immediately or at shipout).
    pub written: bool,
}

/// An outline entry (`\pdfextension outline`).
#[derive(Clone, Debug, Default)]
pub struct Outline {
    /// Extra dictionary entries.
    pub attr: Vec<u8>,
    /// The action (raw text).
    pub action: Vec<u8>,
    /// `count` (number of direct children; negative means closed).
    pub count: i32,
    /// The title.
    pub title: Vec<u8>,
}

/// Colour-stack definition.
#[derive(Clone, Debug)]
pub struct ColorStack {
    /// Whether the stack is reset on every page (`page` keyword).
    pub page: bool,
    /// Whether literals are emitted in direct mode.
    pub direct: bool,
    /// The initial value.
    pub init: Vec<u8>,
}

/// Kinds of PDF object numbers, as `pdf.getobjtype` names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjKind {
    /// `\pdfextension obj`, `pdf.obj`, `pdf.reserveobj()`.
    Obj,
    /// `\pdfextension annot`, `pdf.reserveobj("annot")`.
    Annot,
    /// Links (`\pdfextension startlink`); LuaTeX reports `others`.
    Link,
    /// Page objects (`pdf.getpageref`, `\pdffeedback pageref`).
    Page,
    /// Font objects (`pdf.getfontobjnum`, `\pdffeedback fontobjnum`).
    Font,
    /// Image XObjects (`\saveimageresource`).
    Ximage,
    /// Box resources (`\saveboxresource`).
    Xform,
}

impl ObjKind {
    /// The name returned by `pdf.getobjtype`.
    pub fn name(self) -> &'static str {
        match self {
            ObjKind::Obj => "obj",
            ObjKind::Annot => "annot",
            ObjKind::Link => "others",
            ObjKind::Page => "page",
            ObjKind::Font => "font",
            ObjKind::Ximage => "ximage",
            ObjKind::Xform => "xform",
        }
    }
}

/// Dictionary texts set from Lua (`pdf.setcatalog` and friends). They are
/// independent of the token lists set at the TeX end and are written after
/// them; `None` means never set (the getters return `nil`).
#[derive(Clone, Debug, Default)]
pub struct LuaPdfTexts {
    /// `pdf.setcatalog`.
    pub catalog: Option<Vec<u8>>,
    /// `pdf.setinfo`.
    pub info: Option<Vec<u8>>,
    /// `pdf.setnames`.
    pub names: Option<Vec<u8>>,
    /// `pdf.settrailer`.
    pub trailer: Option<Vec<u8>>,
    /// `pdf.settrailerid`.
    pub trailer_id: Option<Vec<u8>>,
    /// `pdf.setpageattributes`.
    pub page_attributes: Option<Vec<u8>>,
    /// `pdf.setpageresources`.
    pub page_resources: Option<Vec<u8>>,
    /// `pdf.setpagesattributes`.
    pub pages_attributes: Option<Vec<u8>>,
    /// `pdf.setxformattributes`.
    pub xform_attributes: Option<Vec<u8>>,
    /// `pdf.setxformresources`.
    pub xform_resources: Option<Vec<u8>>,
}

/// State of the `\latelua` call being executed at shipout.
#[derive(Clone, Debug, Default)]
pub struct LateLuaContext {
    /// Literals queued by `pdf.print`: (literal mode, text).
    pub prints: Vec<(u8, Vec<u8>)>,
    /// Annotations added with `pdf.registerannot`.
    pub annots: Vec<i32>,
}

/// Document-level PDF state.
#[derive(Clone, Debug, Default)]
pub struct PdfState {
    /// Objects by PDF object number.
    pub objects: std::collections::BTreeMap<i32, PdfObject>,
    /// `\pdfextension catalog` text.
    pub catalog: Vec<u8>,
    /// The catalog's open action.
    pub open_action: Vec<u8>,
    /// `\pdfextension info` text.
    pub info: Vec<u8>,
    /// `\pdfextension names` text.
    pub names: Vec<u8>,
    /// `\pdfextension trailer` text.
    pub trailer: Vec<u8>,
    /// Outline entries in order.
    pub outlines: Vec<Outline>,
    /// `\pdfextension glyphtounicode` pairs.
    pub glyph_to_unicode: Vec<(Vec<u8>, Vec<u8>)>,
    /// Colour stacks; stack 0 is the predefined colour stack.
    pub colorstacks: Vec<ColorStack>,
    /// `\pdffeedback lastobj`.
    pub last_obj: i32,
    /// `\pdffeedback lastannot`.
    pub last_annot: i32,
    /// `\pdffeedback lastlink`.
    pub last_link: i32,
    /// The highest object number allocated so far.
    pub next_obj: i32,
    /// The kind of each allocated object number.
    pub kinds: std::collections::HashMap<i32, ObjKind>,
    /// Page object numbers by page number (forward references included).
    pub page_refs: std::collections::HashMap<i32, i32>,
    /// PDF fonts (resource name number, object number) by font, see
    /// [`Engine::pdf_font`].
    pub fonts: std::collections::HashMap<u32, (u32, i32)>,
    /// `pdf.setfontattributes` texts by font.
    pub font_attrs: std::collections::HashMap<u32, Vec<u8>>,
    /// Map files and map lines (`pdf.mapfile`, `pdf.mapline`,
    /// `\pdfextension mapfile`/`mapline`), in order.
    pub map_entries: Vec<Vec<u8>>,
    /// Texts set from Lua.
    pub lua: LuaPdfTexts,
    /// `\pdffeedback retval`.
    pub retval: i32,
    /// The position (PDF coordinates, sp) of the last `\latelua`, for
    /// `pdf.getpos`.
    pub pos: (i32, i32),
    /// The `\latelua` being executed, if any.
    pub late: Option<LateLuaContext>,
    /// Annotations registered from Lua for the page being shipped.
    pub page_annots: Vec<i32>,
    /// Whether `pdf.obj` opened the output file (in DVI mode LuaTeX then
    /// leaves an empty DVI file when no page is shipped out).
    pub output_opened: bool,
}

impl Engine {
    /// Scans a balanced text (expanded) and returns its characters.
    fn scan_pdf_string(&mut self) -> Vec<u8> {
        let toks = self.scan_toks_expanded();
        self.print_to_string(|e| e.show_token_list(&toks, 0, toks.len(), i64::MAX))
    }

    /// Allocates a PDF object number of kind `kind`.
    pub fn pdf_alloc_obj(&mut self, kind: ObjKind) -> i32 {
        let n = match self.backend.take() {
            Some(mut be) => {
                let n = be.alloc_object(self);
                self.backend = Some(be);
                n
            }
            None => self.pdf.next_obj + 1,
        };
        self.pdf.next_obj = self.pdf.next_obj.max(n);
        self.pdf.kinds.insert(n, kind);
        n
    }

    /// The kind of object number `n`, if it was allocated.
    pub fn pdf_obj_kind(&self, n: i32) -> Option<ObjKind> {
        self.pdf.kinds.get(&n).copied()
    }

    /// The object number of page `page` (counting from 1), allocated on
    /// first request (`pdf.getpageref`, `\pdffeedback pageref`).
    pub fn pdf_page_ref(&mut self, page: i32) -> i32 {
        if let Some(&n) = self.pdf.page_refs.get(&page) {
            return n;
        }
        let n = self.pdf_alloc_obj(ObjKind::Page);
        self.pdf.page_refs.insert(page, n);
        n
    }

    /// The PDF font of font `f`: the number in its resource name `/F<n>`
    /// and its object number. Fonts with the same name share one PDF font.
    /// It is created when first asked for (by `\pdffeedback fontname` or
    /// `fontobjnum`, or their Lua counterparts), named after the font
    /// asked for, and gets an object number then (observed: asking for
    /// `cmr10 at 12pt` before `cmr10` names both after the former).
    pub fn pdf_font(&mut self, f: u32) -> (u32, i32) {
        if let Some(&r) = self.pdf.fonts.get(&f) {
            return r;
        }
        let name = self.font(f).name.clone();
        let shared = self
            .pdf
            .fonts
            .iter()
            .filter(|(g, _)| self.font_exists(**g as i32) && self.font(**g).name == name)
            .map(|(_, r)| *r)
            .min();
        let r = match shared {
            Some(r) => r,
            None => (f, self.pdf_alloc_obj(ObjKind::Font)),
        };
        self.pdf.fonts.insert(f, r);
        r
    }

    /// Defines a new colour stack and returns its number; stack 0 is the
    /// predefined one (`\pdffeedback colorstackinit`, `pdf.newcolorstack`).
    pub fn pdf_new_colorstack(&mut self, init: Vec<u8>, page: bool, direct: bool) -> i32 {
        if self.pdf.colorstacks.is_empty() {
            self.pdf.colorstacks.push(ColorStack {
                page: true,
                direct: false,
                init: b"0 g 0 G".to_vec(),
            });
        }
        self.pdf.colorstacks.push(ColorStack { page, direct, init });
        (self.pdf.colorstacks.len() - 1) as i32
    }

    /// Appends a `pdf_refobj` whatsit for object `n` to the current list
    /// (`\pdfextension refobj`, `pdf.refobj` in `\directlua`).
    pub fn pdf_append_refobj(&mut self, n: i32) {
        self.append_whatsit(
            whatsit_sub::PDF_REFOBJ,
            Whatsit::Other {
                fields: vec![i64::from(n)],
                data: Vec::new(),
            },
        );
    }

    /// Stores object `obj`, makes it `\pdffeedback lastobj`, and writes it
    /// now if `immediate`.
    pub fn pdf_define_object(&mut self, obj: PdfObject, immediate: bool) {
        let n = obj.num;
        self.pdf.last_obj = n;
        self.pdf.objects.insert(n, obj);
        if immediate {
            self.pdf_write_object(n);
        }
    }

    /// Appends a whatsit to the current list.
    fn append_whatsit(&mut self, subtype: u16, w: Whatsit) {
        let p = self
            .nodes
            .alloc(id::WHATSIT, subtype, NodeData::Whatsit(Box::new(w)));
        self.tail_append(p);
    }

    /// Scans `width`, `height`, `depth` keywords (`scan_rule_spec` for
    /// annotations); unspecified dimensions are running.
    fn scan_pdf_rule_spec(&mut self) -> (i32, i32, i32) {
        let (mut w, mut h, mut d) = (
            crate::nodes::RUNNING,
            crate::nodes::RUNNING,
            crate::nodes::RUNNING,
        );
        loop {
            if self.scan_keyword("width") {
                self.scan_normal_dimen();
                w = self.cur_val;
            } else if self.scan_keyword("height") {
                self.scan_normal_dimen();
                h = self.cur_val;
            } else if self.scan_keyword("depth") {
                self.scan_normal_dimen();
                d = self.cur_val;
            } else {
                return (w, h, d);
            }
        }
    }

    /// Scans an action specification (`user {…}` | `goto …` | `thread …`)
    /// and returns it as PDF text.
    fn scan_pdf_action(&mut self) -> Vec<u8> {
        if self.scan_keyword("user") {
            return self.scan_pdf_string();
        }
        let goto = if self.scan_keyword("goto") {
            true
        } else if self.scan_keyword("thread") {
            false
        } else {
            self.print_err("Action type missing");
            self.help(&[]);
            self.error();
            return Vec::new();
        };
        let mut file = None;
        if self.scan_keyword("file") {
            file = Some(self.scan_pdf_string());
        }
        let mut dest = Vec::new();
        if self.scan_keyword("page") {
            self.scan_int();
            let page = self.cur_val;
            let spec = self.scan_pdf_string();
            dest.extend_from_slice(format!("/Page {page} ").as_bytes());
            dest.extend_from_slice(&spec);
        } else if self.scan_keyword("name") {
            let n = self.scan_pdf_string();
            dest.extend_from_slice(b"/Name (");
            dest.extend_from_slice(&n);
            dest.push(b')');
        } else if self.scan_keyword("num") {
            self.scan_int();
            dest.extend_from_slice(format!("/Num {}", self.cur_val).as_bytes());
        }
        let _ = self.scan_keyword("newwindow") || self.scan_keyword("nonewwindow");
        let mut out = Vec::new();
        out.extend_from_slice(if goto { b"/S /GoTo " } else { b"/S /Thread " });
        if let Some(f) = file {
            out.extend_from_slice(b"/F (");
            out.extend_from_slice(&f);
            out.extend_from_slice(b") ");
        }
        out.extend_from_slice(&dest);
        out
    }

    /// Executes `\pdfextension` (`immediate` when prefixed by
    /// `\immediate`).
    pub fn pdf_extension(&mut self, immediate: bool) {
        if self.eqtb.int(crate::primitives_gen::assign_int::OUTPUTMODE) <= 0 {
            // Observed: in DVI mode LuaTeX ignores `\pdfextension` without
            // reading any keyword.
            return;
        }
        if self.scan_keyword("literal") {
            let late = self.scan_keyword("shipout");
            let mode = if self.scan_keyword("direct") {
                literal_mode::DIRECT
            } else if self.scan_keyword("page") {
                literal_mode::PAGE
            } else if self.scan_keyword("raw") {
                literal_mode::RAW
            } else {
                literal_mode::ORIGIN
            };
            let data = if late {
                LateData::Tokens(self.scan_general_text())
            } else {
                LateData::Bytes(self.scan_pdf_string())
            };
            self.append_whatsit(
                if late {
                    whatsit_sub::PDF_LATE_LITERAL
                } else {
                    whatsit_sub::PDF_LITERAL
                },
                Whatsit::PdfLiteral { mode, data, late },
            );
        } else if self.scan_keyword("lateliteral") {
            let data = LateData::Tokens(self.scan_general_text());
            self.append_whatsit(
                whatsit_sub::PDF_LATE_LITERAL,
                Whatsit::PdfLiteral {
                    mode: literal_mode::ORIGIN,
                    data,
                    late: true,
                },
            );
        } else if self.scan_keyword("save") {
            self.append_whatsit(whatsit_sub::PDF_SAVE, Whatsit::PdfSave);
        } else if self.scan_keyword("restore") {
            self.append_whatsit(whatsit_sub::PDF_RESTORE, Whatsit::PdfRestore);
        } else if self.scan_keyword("setmatrix") {
            let data = self.scan_pdf_string();
            self.append_whatsit(whatsit_sub::PDF_SETMATRIX, Whatsit::PdfSetmatrix { data });
        } else if self.scan_keyword("colorstack") {
            self.scan_int();
            let stack = self.cur_val;
            let (cmd, data) = if self.scan_keyword("set") {
                (colorstack_cmd::SET, self.scan_pdf_string())
            } else if self.scan_keyword("push") {
                (colorstack_cmd::PUSH, self.scan_pdf_string())
            } else if self.scan_keyword("pop") {
                (colorstack_cmd::POP, Vec::new())
            } else if self.scan_keyword("current") {
                (colorstack_cmd::CURRENT, Vec::new())
            } else {
                self.print_err("Color stack action is missing");
                self.help(&[
                    "The expected actions for \\pdfextension colorstack:",
                    "    set, push, pop, current",
                ]);
                self.error();
                return;
            };
            self.append_whatsit(
                whatsit_sub::PDF_COLORSTACK,
                Whatsit::PdfColorstack { stack, cmd, data },
            );
        } else if self.scan_keyword("obj") {
            self.pdf_obj(immediate);
        } else if self.scan_keyword("refobj") {
            self.scan_int();
            let n = self.cur_val;
            self.pdf_append_refobj(n);
        } else if self.scan_keyword("annot") {
            let objnum = if self.scan_keyword("reserveobjnum") {
                let n = self.pdf_alloc_obj(ObjKind::Annot);
                self.pdf.last_annot = n;
                self.scan_optional_space();
                return;
            } else if self.scan_keyword("useobjnum") {
                self.scan_int();
                self.cur_val
            } else {
                self.pdf_alloc_obj(ObjKind::Annot)
            };
            self.pdf.last_annot = objnum;
            let (w, h, d) = self.scan_pdf_rule_spec();
            let data = self.scan_pdf_string();
            self.append_whatsit(
                whatsit_sub::PDF_ANNOT,
                Whatsit::Other {
                    fields: vec![w.into(), h.into(), d.into(), objnum.into()],
                    data,
                },
            );
        } else if self.scan_keyword("startlink") {
            let (w, h, d) = self.scan_pdf_rule_spec();
            let mut attr = Vec::new();
            if self.scan_keyword("attr") {
                attr = self.scan_pdf_string();
            }
            let action = self.scan_pdf_action();
            let objnum = self.pdf_alloc_obj(ObjKind::Link);
            self.pdf.last_link = objnum;
            let mut data = attr;
            data.push(0);
            data.extend_from_slice(&action);
            self.append_whatsit(
                whatsit_sub::PDF_START_LINK,
                Whatsit::Other {
                    fields: vec![w.into(), h.into(), d.into(), objnum.into()],
                    data,
                },
            );
        } else if self.scan_keyword("endlink") {
            self.append_whatsit(
                whatsit_sub::PDF_END_LINK,
                Whatsit::Other {
                    fields: Vec::new(),
                    data: Vec::new(),
                },
            );
        } else if self.scan_keyword("dest") {
            let _ = self.scan_keyword("struct") && {
                self.scan_int();
                true
            };
            let name = if self.scan_keyword("num") {
                self.scan_int();
                format!("{}", self.cur_val).into_bytes()
            } else if self.scan_keyword("name") {
                self.scan_pdf_string()
            } else {
                self.print_err("identifier type missing");
                self.help(&[]);
                self.error();
                Vec::new()
            };
            let kind: &[u8] = if self.scan_keyword("xyz") {
                if self.scan_keyword("zoom") {
                    self.scan_int();
                }
                b"xyz"
            } else if self.scan_keyword("fitbh") {
                b"fitbh"
            } else if self.scan_keyword("fitbv") {
                b"fitbv"
            } else if self.scan_keyword("fitb") {
                b"fitb"
            } else if self.scan_keyword("fith") {
                b"fith"
            } else if self.scan_keyword("fitv") {
                b"fitv"
            } else if self.scan_keyword("fitr") {
                let _ = self.scan_pdf_rule_spec();
                b"fitr"
            } else if self.scan_keyword("fit") {
                b"fit"
            } else {
                b"xyz"
            };
            let mut data = name;
            data.push(0);
            data.extend_from_slice(kind);
            self.append_whatsit(
                whatsit_sub::PDF_DEST,
                Whatsit::Other {
                    fields: Vec::new(),
                    data,
                },
            );
        } else if self.scan_keyword("outline") {
            let mut o = Outline::default();
            if self.scan_keyword("attr") {
                o.attr = self.scan_pdf_string();
            }
            if self.scan_keyword("useobjnum") {
                self.scan_int();
                o.action = format!("{} 0 R", self.cur_val).into_bytes();
            } else {
                o.action = self.scan_pdf_action();
            }
            if self.scan_keyword("count") {
                self.scan_int();
                o.count = self.cur_val;
            }
            o.title = self.scan_pdf_string();
            self.pdf.outlines.push(o);
        } else if self.scan_keyword("glyphtounicode") {
            let a = self.scan_pdf_string();
            let b = self.scan_pdf_string();
            self.pdf.glyph_to_unicode.push((a, b));
        } else if self.scan_keyword("catalog") {
            let s = self.scan_pdf_string();
            append_dict(&mut self.pdf.catalog, &s);
            if self.scan_keyword("openaction") {
                self.pdf.open_action = self.scan_pdf_action();
            }
        } else if self.scan_keyword("info") {
            let s = self.scan_pdf_string();
            append_dict(&mut self.pdf.info, &s);
        } else if self.scan_keyword("names") {
            let s = self.scan_pdf_string();
            append_dict(&mut self.pdf.names, &s);
        } else if self.scan_keyword("trailer") {
            let s = self.scan_pdf_string();
            append_dict(&mut self.pdf.trailer, &s);
        } else if self.scan_keyword("fontattr") {
            self.scan_int();
            let _ = self.scan_pdf_string();
        } else if self.scan_keyword("mapfile") || self.scan_keyword("mapline") {
            let s = self.scan_pdf_string();
            self.pdf.map_entries.push(s);
        } else if self.scan_keyword("includechars") {
            let _ = self.scan_pdf_string();
        } else if self.scan_keyword("linkstate") {
            self.scan_int();
        } else if self.scan_keyword("startthread") || self.scan_keyword("thread") {
            let _ = self.scan_pdf_rule_spec();
            if self.scan_keyword("num") {
                self.scan_int();
            } else if self.scan_keyword("name") {
                let _ = self.scan_pdf_string();
            }
        } else if self.scan_keyword("endthread") {
        } else {
            // LuaTeX 1.22: lower case, no help text.
            self.print_err("unexpected use of \\pdfextension");
            self.help(&[]);
            self.error();
        }
    }

    /// `\pdfextension obj …`.
    fn pdf_obj(&mut self, immediate: bool) {
        if self.scan_keyword("reserveobjnum") {
            let n = self.pdf_alloc_obj(ObjKind::Obj);
            self.pdf.objects.insert(
                n,
                PdfObject {
                    num: n,
                    ..Default::default()
                },
            );
            self.pdf.last_obj = n;
            return;
        }
        let n = if self.scan_keyword("useobjnum") {
            self.scan_int();
            self.cur_val
        } else {
            self.pdf_alloc_obj(ObjKind::Obj)
        };
        let uncompressed = self.scan_keyword("uncompressed");
        let mut obj = PdfObject {
            num: n,
            uncompressed,
            defined: true,
            ..Default::default()
        };
        if self.scan_keyword("stream") {
            obj.stream = true;
            if self.scan_keyword("attr") {
                obj.attr = self.scan_pdf_string();
            }
        }
        if self.scan_keyword("file") {
            obj.file = true;
        }
        obj.data = self.scan_pdf_string();
        self.pdf_define_object(obj, immediate);
    }

    /// Writes object `n` through the backend now.
    pub fn pdf_write_object(&mut self, n: i32) {
        let Some(obj) = self.pdf.objects.get(&n).cloned() else {
            return;
        };
        if obj.written || !obj.defined {
            return;
        }
        if let Some(mut be) = self.backend.take() {
            be.write_object(self, &obj);
            self.backend = Some(be);
        }
        if let Some(o) = self.pdf.objects.get_mut(&n) {
            o.written = true;
        }
    }

    /// A token list of whatsit data, for late expansion.
    pub fn whatsit_tokens(list: &TokenList) -> LateData {
        LateData::Tokens(list.clone())
    }
}

/// Appends dictionary text, separated by a space.
fn append_dict(buf: &mut Vec<u8>, s: &[u8]) {
    if !buf.is_empty() && !s.is_empty() {
        buf.push(b' ');
    }
    buf.extend_from_slice(s);
}
