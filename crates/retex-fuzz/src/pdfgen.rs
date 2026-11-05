//! Random PDF files for the `pdfout` target: pages whose content streams,
//! written uncompressed, use every operator the converters interpret, with
//! resources for them (fonts, Type 3 fonts, form and image XObjects,
//! shadings of all seven types, tiling and shading patterns, colour spaces
//! with functions of all four types, graphics states with soft masks,
//! marked content, annotations), including resources that refer to
//! themselves.

use std::fmt::Write as _;
use std::io::Write as _;

use crate::mutate::Rng;

/// The resource names content streams use.
const FONTS: &[&str] = &["F1", "F2", "F3"];
const XOBJECTS: &[&str] = &["X1", "X2", "Im1", "Im2"];
const SHADINGS: &[&str] = &["Sh1", "Sh2"];
const PATTERNS: &[&str] = &["P1", "P2"];
const SPACES: &[&str] = &[
    "CS1",
    "CS2",
    "DeviceRGB",
    "DeviceGray",
    "DeviceCMYK",
    "Pattern",
];
const STATES: &[&str] = &["GS1", "GS2"];

/// A random PDF file.
pub fn document(rng: &mut Rng) -> Vec<u8> {
    let mut g = Gen {
        rng,
        objs: Vec::new(),
    };
    g.document()
}

struct Gen<'a> {
    rng: &'a mut Rng,
    /// Object bodies; object `i + 1` is `objs[i]`.
    objs: Vec<Vec<u8>>,
}

impl Gen<'_> {
    fn reserve(&mut self) -> usize {
        self.objs.push(b"null".to_vec());
        self.objs.len()
    }

    fn set(&mut self, id: usize, body: impl Into<Vec<u8>>) {
        self.objs[id - 1] = body.into();
    }

    fn add(&mut self, body: impl Into<Vec<u8>>) -> usize {
        self.objs.push(body.into());
        self.objs.len()
    }

    /// A stream; `Length` is sometimes wrong.
    fn stream(&mut self, dict: &str, data: &[u8]) -> usize {
        let len = if self.rng.one_in(30) {
            self.rng.below(data.len() + 10)
        } else {
            data.len()
        };
        let mut body = format!("<<{dict}/Length {len}>>\nstream\n").into_bytes();
        body.extend_from_slice(data);
        body.extend_from_slice(b"\nendstream");
        self.add(body)
    }

    fn document(&mut self) -> Vec<u8> {
        let catalog = self.reserve();
        let pages = self.reserve();
        // Resource objects, shared by the pages (and by forms, patterns
        // and Type 3 glyphs, which may draw themselves).
        let res = self.reserve();
        let res_dict = self.resources(res);
        self.set(res, res_dict);
        let n = 1 + self.rng.below(3);
        let mut kids = String::new();
        for _ in 0..n {
            let content = self.content(res, 0);
            let c = self.stream("", content.as_bytes());
            let mb = self.rect();
            let mut extra = String::new();
            if self.rng.one_in(4) {
                let r = *self.rng.pick(&[90i64, 180, 270, 45, -90, 1_000_000_000]);
                let _ = write!(extra, "/Rotate {r}");
            }
            for b in ["CropBox", "TrimBox", "BleedBox"] {
                if self.rng.one_in(5) {
                    let r = self.rect();
                    let _ = write!(extra, "/{b}{r}");
                }
            }
            if self.rng.one_in(3) {
                let a = self.annotation();
                let _ = write!(extra, "/Annots[{a} 0 R]");
            }
            if self.rng.one_in(4) {
                extra.push_str("/Group<</S/Transparency/CS/DeviceRGB/I true>>");
            }
            let page = self.add(format!(
                "<</Type/Page/Parent {pages} 0 R/MediaBox{mb}/Resources {res} 0 R/Contents {c} 0 R{extra}>>"
            ));
            let _ = write!(kids, "{page} 0 R ");
        }
        let count = if self.rng.one_in(10) { 1000 } else { n };
        self.set(pages, format!("<</Type/Pages/Kids[{kids}]/Count {count}>>"));
        let mut cat = format!("<</Type/Catalog/Pages {pages} 0 R");
        if self.rng.one_in(4) {
            cat.push_str("/MarkInfo<</Marked true>>/Lang(en)");
        }
        if self.rng.one_in(5) {
            cat.push_str("/OCProperties<</OCGs[]/D<<>>>>");
        }
        cat.push_str(">>");
        self.set(catalog, cat);
        self.finish(catalog)
    }

    fn finish(&mut self, root: usize) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in self.objs.iter().enumerate() {
            offsets.push(out.len());
            let _ = writeln!(out, "{} 0 obj", i + 1);
            out.extend_from_slice(o);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        let _ = write!(
            out,
            "xref\n0 {}\n0000000000 65535 f \n",
            self.objs.len() + 1
        );
        let skew = if self.rng.one_in(10) { 7 } else { 0 };
        for o in offsets {
            let _ = writeln!(out, "{:010} 00000 n ", o + skew);
        }
        let _ = write!(
            out,
            "trailer\n<</Size {}/Root {root} 0 R/Info<</Title(fuzz)/Producer(\\376\\377)>>>>\nstartxref\n{}\n%%EOF\n",
            self.objs.len() + 1,
            if self.rng.one_in(10) { 0 } else { xref }
        );
        out
    }

    fn rect(&mut self) -> String {
        if self.rng.one_in(8) {
            return self
                .rng
                .word(&[
                    "[0 0 0 0]",
                    "[0 0 1e10 1e10]",
                    "[0 0 14400 14400]",
                    "[612 792 0 0]",
                    "[0 0 -100 50]",
                    "[0 0 1]",
                    "[/a /b /c /d]",
                ])
                .to_owned();
        }
        let w = 50 + self.rng.below(600);
        let h = 50 + self.rng.below(800);
        format!("[0 0 {w} {h}]")
    }

    fn resources(&mut self, res: usize) -> String {
        let mut d = String::from("<<");
        d.push_str("/Font<<");
        for f in FONTS {
            let id = self.font(res);
            let _ = write!(d, "/{f} {id} 0 R");
        }
        d.push_str(">>/XObject<<");
        for x in XOBJECTS {
            let id = if x.starts_with("Im") {
                self.image()
            } else {
                self.form(res)
            };
            let _ = write!(d, "/{x} {id} 0 R");
        }
        d.push_str(">>/Shading<<");
        for s in SHADINGS {
            let id = self.shading();
            let _ = write!(d, "/{s} {id} 0 R");
        }
        d.push_str(">>/Pattern<<");
        for p in PATTERNS {
            let id = self.pattern(res);
            let _ = write!(d, "/{p} {id} 0 R");
        }
        d.push_str(">>/ColorSpace<<");
        for c in &SPACES[..2] {
            let cs = self.color_space(0);
            let _ = write!(d, "/{c} {cs}");
        }
        d.push_str(">>/ExtGState<<");
        for s in STATES {
            let gs = self.ext_gstate(res);
            let _ = write!(d, "/{s} {gs}");
        }
        d.push_str(">>/Properties<</MC0<</Type/OCG/Name(layer)>>/MC1<</Mark(x)>>>>");
        d.push_str(">>");
        d
    }

    fn font(&mut self, res: usize) -> usize {
        match self.rng.below(4) {
            0 => {
                let base = self.rng.word(&[
                    "Helvetica",
                    "Times-Bold",
                    "Courier",
                    "Symbol",
                    "ZapfDingbats",
                    "NoSuchFont",
                ]);
                let enc = self.rng.word(&[
                    "",
                    "/Encoding/WinAnsiEncoding",
                    "/Encoding/MacRomanEncoding",
                    "/Encoding<</Differences[0/a/b 32/space 300/x]>>",
                    "/Encoding/Bogus",
                ]);
                let widths = if self.rng.one_in(2) {
                    "/FirstChar 32/LastChar 34/Widths[500 -1 1e30]"
                } else {
                    ""
                };
                self.add(format!(
                    "<</Type/Font/Subtype/Type1/BaseFont/{base}{enc}{widths}>>"
                ))
            }
            1 => {
                // Type 3: glyphs are content streams with resources of
                // their own (often the page's: they may use themselves).
                let a = self.glyph(res);
                let b = self.glyph(res);
                let m = self.rng.word(&[
                    "[0.001 0 0 0.001 0 0]",
                    "[1 0 0 1 0 0]",
                    "[0 0 0 0 0 0]",
                    "[1e30 0 0 1e30 0 0]",
                    "[1 2]",
                ]);
                let toun = if self.rng.one_in(2) {
                    let cmap = "/CIDInit/ProcSet findresource begin 12 dict begin begincmap 1 begincodespacerange <00> <FF> endcodespacerange 2 beginbfchar <41> <0041> <42> <D83DDE00> endbfchar 1 beginbfrange <61> <7A> <0061> endbfrange endcmap end end";
                    let id = self.stream("", cmap.as_bytes());
                    format!("/ToUnicode {id} 0 R")
                } else {
                    String::new()
                };
                self.add(format!(
                    "<</Type/Font/Subtype/Type3/FontBBox[0 0 750 750]/FontMatrix{m}/CharProcs<</a {a} 0 R/b {b} 0 R>>/Encoding<</Type/Encoding/Differences[65/a/b 97/a]>>/FirstChar 65/LastChar 98/Widths[750 750 0 0]/Resources {res} 0 R{toun}>>"
                ))
            }
            2 => {
                // A composite font without a program.
                let desc = self.add(
                    "<</Type/Font/Subtype/CIDFontType2/BaseFont/X/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>/DW 1000/W[1[500 600]10 20 300]>>",
                );
                let enc =
                    self.rng
                        .word(&["/Identity-H", "/Identity-V", "/UniJIS-UCS2-H", "/Bogus"]);
                self.add(format!(
                    "<</Type/Font/Subtype/Type0/BaseFont/X/Encoding{enc}/DescendantFonts[{desc} 0 R]>>"
                ))
            }
            _ => {
                // A font with a broken embedded program.
                let junk: Vec<u8> = (0..self.rng.below(200))
                    .map(|_| self.rng.next() as u8)
                    .collect();
                let kind = self.rng.word(&["FontFile", "FontFile2", "FontFile3"]);
                let sub = if kind == "FontFile3" {
                    "/Subtype/Type1C"
                } else {
                    ""
                };
                let file = self.stream(&format!("/Length1 5{sub}"), &junk);
                let fd = self.add(format!(
                    "<</Type/FontDescriptor/FontName/X/Flags 4/FontBBox[0 0 1 1]/ItalicAngle 0/Ascent 1/Descent 0/CapHeight 1/StemV 1/{kind} {file} 0 R>>"
                ));
                let st = if kind == "FontFile2" {
                    "TrueType"
                } else {
                    "Type1"
                };
                self.add(format!(
                    "<</Type/Font/Subtype/{st}/BaseFont/X/FirstChar 0/LastChar 255/FontDescriptor {fd} 0 R>>"
                ))
            }
        }
    }

    fn glyph(&mut self, res: usize) -> usize {
        let mut c = String::new();
        if self.rng.one_in(2) {
            c.push_str("750 0 0 0 750 750 d1\n");
        } else {
            c.push_str("750 0 d0\n");
        }
        c.push_str(&self.content(res, 2));
        self.stream("", c.as_bytes())
    }

    fn form(&mut self, res: usize) -> usize {
        let bbox = self.rect();
        let mut extra = String::new();
        if self.rng.one_in(3) {
            let _ = write!(extra, "/Matrix[{} 0 0 {} 0 0]", self.num(), self.num());
        }
        if self.rng.one_in(3) {
            let k = if self.rng.one_in(2) { "true" } else { "false" };
            let _ = write!(
                extra,
                "/Group<</S/Transparency/I {k}/K true/CS/DeviceGray>>"
            );
        }
        // Forms use the shared resources: Do of a form may reach itself.
        let content = self.content(res, 1);
        let r = if self.rng.one_in(4) {
            String::new()
        } else {
            format!("/Resources {res} 0 R")
        };
        self.stream(
            &format!("/Type/XObject/Subtype/Form/BBox{bbox}{extra}{r}"),
            content.as_bytes(),
        )
    }

    fn image(&mut self) -> usize {
        let (w, h) = if self.rng.one_in(10) {
            (*self.rng.pick(&[0usize, 100_000, 2_000_000_000]), 3)
        } else {
            (1 + self.rng.below(6), 1 + self.rng.below(6))
        };
        let bpc = *self.rng.pick(&[1usize, 2, 4, 8, 16, 0, 3, 32]);
        let cs = self.color_space(1);
        let n = 4;
        let len = (w.min(16) * n * bpc).div_ceil(8) * h.min(16);
        let data: Vec<u8> = (0..len).map(|_| self.rng.next() as u8).collect();
        let mut extra = String::new();
        if self.rng.one_in(3) {
            extra.push_str("/Decode[1 0 1 0 1 0 1 0]");
        }
        if self.rng.one_in(4) {
            let m = self.rng.below(2);
            if m == 0 {
                extra.push_str("/ImageMask true");
            } else {
                extra.push_str("/Mask[0 10 0 10 0 10]");
            }
        }
        if self.rng.one_in(4) {
            let sm: Vec<u8> = (0..w.min(16) * h.min(16))
                .map(|_| self.rng.next() as u8)
                .collect();
            let s = self.stream(
                &format!("/Type/XObject/Subtype/Image/Width {w}/Height {h}/ColorSpace/DeviceGray/BitsPerComponent 8"),
                &sm,
            );
            let _ = write!(extra, "/SMask {s} 0 R");
        }
        let filter = if self.rng.one_in(6) {
            self.rng.word(&[
                "/Filter/FlateDecode",
                "/Filter/DCTDecode",
                "/Filter/ASCIIHexDecode",
                "/Filter/RunLengthDecode",
                "/Filter/LZWDecode",
                "/Filter[/ASCII85Decode/FlateDecode]",
                "/Filter/JBIG2Decode",
                "/Filter/JPXDecode",
                "/Filter/CCITTFaxDecode/DecodeParms<</K -1/Columns 3>>",
            ])
        } else {
            ""
        };
        self.stream(
            &format!(
                "/Type/XObject/Subtype/Image/Width {w}/Height {h}/ColorSpace {cs}/BitsPerComponent {bpc}{extra}{filter}"
            ),
            &data,
        )
    }

    /// A colour space; `depth` keeps nested spaces finite.
    fn color_space(&mut self, depth: usize) -> String {
        let k = if depth > 2 { 0 } else { self.rng.below(9) };
        match k {
            0 => self
                .rng
                .word(&["/DeviceRGB", "/DeviceGray", "/DeviceCMYK", "/Bogus"])
                .to_owned(),
            1 => {
                let n = *self.rng.pick(&[1usize, 3, 4, 0, 2]);
                let profile: Vec<u8> = (0..self.rng.below(200))
                    .map(|_| self.rng.next() as u8)
                    .collect();
                let alt = self.color_space(depth + 1);
                let id = self.stream(&format!("/N {n}/Alternate {alt}"), &profile);
                format!("[/ICCBased {id} 0 R]")
            }
            2 => {
                let base = self.color_space(depth + 1);
                let hival = *self.rng.pick(&[0usize, 1, 3, 255, 256, 100_000]);
                let mut lookup = String::new();
                for _ in 0..hival.min(40) * 3 {
                    let _ = write!(lookup, "{:02X}", self.rng.next() as u8);
                }
                format!("[/Indexed {base} {hival} <{lookup}>]")
            }
            3 | 4 => {
                let alt = self.color_space(depth + 1);
                let f = self.function(1, 3, 0);
                let name = self.rng.word(&["/Spot", "/All", "/None", "/Cyan"]);
                format!("[/Separation {name} {alt} {f}]")
            }
            5 => {
                let alt = self.color_space(depth + 1);
                let f = self.function(2, 4, 0);
                format!("[/DeviceN[/A/B] {alt} {f}]")
            }
            6 => "[/CalRGB<</WhitePoint[0.95 1 1.09]/Gamma[2.2 2.2 2.2]>>]".to_owned(),
            7 => "[/Lab<</WhitePoint[0.95 1 1.09]/Range[-100 100 -100 100]>>]".to_owned(),
            _ => {
                let under = self.color_space(depth + 1);
                format!("[/Pattern {under}]")
            }
        }
    }

    /// A function from `m` inputs to `n` outputs, of a random type.
    fn function(&mut self, m: usize, n: usize, depth: usize) -> String {
        let domain = " 0 1".repeat(m);
        let range = " 0 1".repeat(n);
        match if depth > 2 { 1 } else { self.rng.below(5) } {
            0 => {
                // Sampled.
                let size = *self.rng.pick(&[1usize, 2, 4, 0, 1_000_000]);
                let bps = *self.rng.pick(&[1usize, 8, 16, 32, 12, 24, 7]);
                let cells = size.clamp(1, 4).pow(m as u32) * n;
                let data: Vec<u8> = (0..(cells * bps).div_ceil(8))
                    .map(|_| self.rng.next() as u8)
                    .collect();
                let sizes = format!(" {size}").repeat(m);
                let order = 1 + self.rng.below(3);
                let id = self.stream(
                    &format!("/FunctionType 0/Domain[{domain}]/Range[{range}]/Size[{sizes}]/BitsPerSample {bps}/Order {order}"),
                    &data,
                );
                format!("{id} 0 R")
            }
            1 => {
                let e = self.rng.word(&["1", "2.2", "0", "-1", "0.5", "1e30"]);
                let c1 = " 1".repeat(n);
                format!(
                    "<</FunctionType 2/Domain[0 1]/C0[{}]/C1[{c1}]/N {e}>>",
                    " 0".repeat(n)
                )
            }
            2 => {
                let k = self.rng.below(4);
                let mut fs = String::new();
                let mut bounds = String::new();
                for i in 0..k + 1 {
                    let f = self.function(1, n, depth + 1);
                    fs.push_str(&f);
                    if i > 0 {
                        let _ = write!(bounds, "{} ", self.num());
                    }
                }
                let encode = " 0 1".repeat(k + 1 + self.rng.below(2));
                format!(
                    "<</FunctionType 3/Domain[0 1]/Functions[{fs}]/Bounds[{bounds}]/Encode[{encode}]>>"
                )
            }
            3 => {
                let code = self.postscript();
                let id = self.stream(
                    &format!("/FunctionType 4/Domain[{domain}]/Range[{range}]"),
                    code.as_bytes(),
                );
                format!("{id} 0 R")
            }
            _ => {
                // An array of n functions of one output each.
                let mut fs = String::from("[");
                for _ in 0..n {
                    let f = self.function(m, 1, depth + 1);
                    fs.push_str(&f);
                    fs.push(' ');
                }
                fs.push(']');
                fs
            }
        }
    }

    /// A PostScript calculator program.
    fn postscript(&mut self) -> String {
        let mut s = String::from("{");
        let ops = [
            "add",
            "sub",
            "mul",
            "div",
            "idiv",
            "mod",
            "neg",
            "abs",
            "ceiling",
            "floor",
            "round",
            "truncate",
            "sqrt",
            "sin",
            "cos",
            "atan",
            "exp",
            "ln",
            "log",
            "cvi",
            "cvr",
            "eq",
            "ne",
            "gt",
            "ge",
            "lt",
            "le",
            "and",
            "or",
            "xor",
            "not",
            "bitshift",
            "true",
            "false",
            "pop",
            "exch",
            "dup",
            "copy",
            "index",
            "roll",
            "1",
            "0",
            "-1",
            "2147483647",
            "0.5",
            "1e30",
            "100",
        ];
        let n = if self.rng.one_in(20) {
            2000
        } else {
            self.rng.below(16)
        };
        let mut open = 0;
        for _ in 0..n {
            match self.rng.below(12) {
                0 if open < 50 => {
                    s.push_str(" {");
                    open += 1;
                }
                1 if open > 0 => {
                    s.push_str(self.rng.word(&[" } if", " } {", " } ifelse"]));
                    open -= 1;
                }
                _ => {
                    s.push(' ');
                    s.push_str(self.rng.word(&ops));
                }
            }
        }
        for _ in 0..open {
            s.push_str(" } if");
        }
        s.push_str(" }");
        s
    }

    fn shading(&mut self) -> usize {
        let t = 1 + self.rng.below(7);
        let cs = self.color_space(1);
        let f = if self.rng.one_in(3) && t < 4 {
            String::new()
        } else {
            let m = if t == 1 { 2 } else { 1 };
            let f = self.function(m, 3, 0);
            format!("/Function {f}")
        };
        let ext = if self.rng.one_in(2) {
            "/Extend[true true]"
        } else {
            ""
        };
        let bg = if self.rng.one_in(4) {
            "/Background[1 0 0]/BBox[0 0 10 10]"
        } else {
            ""
        };
        match t {
            1 => self.add(format!(
                "<</ShadingType 1/ColorSpace {cs}{f}/Domain[0 1 0 1]/Matrix[100 0 0 100 0 0]{bg}>>"
            )),
            2 | 3 => {
                let coords = if t == 2 {
                    format!(
                        "{} {} {} {}",
                        self.num(),
                        self.num(),
                        self.num(),
                        self.num()
                    )
                } else {
                    format!(
                        "{} {} {} {} {} {}",
                        self.num(),
                        self.num(),
                        self.num(),
                        self.num(),
                        self.num(),
                        self.num()
                    )
                };
                self.add(format!(
                    "<</ShadingType {t}/ColorSpace {cs}{f}/Coords[{coords}]/Domain[0 1]{ext}{bg}>>"
                ))
            }
            _ => {
                // Meshes: random vertex data.
                let bpc = *self.rng.pick(&[8usize, 16, 32, 1, 0]);
                let bpf = *self.rng.pick(&[2usize, 8, 0, 3]);
                let bpcomp = *self.rng.pick(&[8usize, 16, 1, 0]);
                let len = self.rng.below(400);
                let data: Vec<u8> = (0..len).map(|_| self.rng.next() as u8).collect();
                let vpr = if t == 5 {
                    format!(
                        "/VerticesPerRow {}",
                        *self.rng.pick(&[2i64, 3, 0, 1, -1, 1000])
                    )
                } else {
                    String::new()
                };
                let decode = if f.is_empty() { "0 1 0 1 0 1" } else { "0 1" };
                let bpflag = if t == 5 {
                    String::new()
                } else {
                    format!("/BitsPerFlag {bpf}")
                };
                self.stream(
                    &format!(
                        "/ShadingType {t}/ColorSpace {cs}{f}/BitsPerCoordinate {bpc}/BitsPerComponent {bpcomp}{bpflag}{vpr}/Decode[0 100 0 100 {decode}]"
                    ),
                    &data,
                )
            }
        }
    }

    fn pattern(&mut self, res: usize) -> usize {
        if self.rng.one_in(2) {
            let sh = self.shading();
            let m = self.matrix();
            self.add(format!("<</PatternType 2/Shading {sh} 0 R/Matrix{m}>>"))
        } else {
            let paint = 1 + self.rng.below(2);
            let (xs, ys) = (self.num(), self.num());
            let bbox = self.rect();
            let content = self.content(res, 2);
            let m = self.matrix();
            self.stream(
                &format!("/PatternType 1/PaintType {paint}/TilingType 1/BBox{bbox}/XStep {xs}/YStep {ys}/Matrix{m}/Resources {res} 0 R"),
                content.as_bytes(),
            )
        }
    }

    fn ext_gstate(&mut self, res: usize) -> String {
        let mut d = String::from("<<");
        if self.rng.one_in(2) {
            let _ = write!(d, "/ca {}/CA {}", self.unit(), self.unit());
        }
        if self.rng.one_in(2) {
            let bm = self.rng.word(&[
                "Normal",
                "Multiply",
                "Screen",
                "Overlay",
                "Darken",
                "Lighten",
                "ColorDodge",
                "ColorBurn",
                "HardLight",
                "SoftLight",
                "Difference",
                "Exclusion",
                "Hue",
                "Saturation",
                "Color",
                "Luminosity",
                "Bogus",
            ]);
            let _ = write!(d, "/BM/{bm}");
        }
        if self.rng.one_in(3) {
            let g = self.form(res);
            let s = self.rng.word(&["Luminosity", "Alpha"]);
            let tr = if self.rng.one_in(3) {
                let f = self.function(1, 1, 0);
                format!("/TR {f}")
            } else {
                String::new()
            };
            let _ = write!(d, "/SMask<</Type/Mask/S/{s}/G {g} 0 R/BC[0 0 0]{tr}>>");
        }
        if self.rng.one_in(4) {
            d.push_str("/SMask/None");
        }
        if self.rng.one_in(3) {
            let _ = write!(
                d,
                "/LW {}/LC 1/LJ 2/ML {}/D[[{} {}] 0]",
                self.num(),
                self.num(),
                self.num(),
                self.num()
            );
        }
        if self.rng.one_in(4) {
            d.push_str("/OP true/op true/OPM 1");
        }
        if self.rng.one_in(6) {
            d.push_str("/Font[1 0 R 12]");
        }
        d.push_str(">>");
        d
    }

    fn annotation(&mut self) -> usize {
        let sub = self
            .rng
            .word(&["Link", "Widget", "Text", "Screen", "Popup"]);
        let r = self.rect();
        let a = match self.rng.below(4) {
            0 => "/A<</S/URI/URI(http://example.com/\\(x\\))>>".to_owned(),
            1 => "/Dest[1 0 R/XYZ null null 0]".to_owned(),
            2 => "/A<</S/GoTo/D(nowhere)>>".to_owned(),
            _ => "/A<</S/Launch/F(/bin/sh)>>".to_owned(),
        };
        self.add(format!(
            "<</Type/Annot/Subtype/{sub}/Rect{r}{a}/Border[0 0 1]>>"
        ))
    }

    fn matrix(&mut self) -> String {
        format!(
            "[{} {} {} {} {} {}]",
            self.num(),
            self.num(),
            self.num(),
            self.num(),
            self.num(),
            self.num()
        )
    }

    /// A content stream; `depth` is how deep in forms and glyphs it is.
    fn content(&mut self, _res: usize, depth: usize) -> String {
        let mut c = String::new();
        let n = if self.rng.one_in(40) {
            5000
        } else {
            1 + self.rng.below(30)
        };
        let mut q = 0;
        let mut bt = false;
        for _ in 0..n {
            let op = self.op(&mut q, &mut bt, depth);
            c.push_str(&op);
            c.push('\n');
        }
        if self.rng.one_in(10) {
            c.push_str(
                self.rng
                    .word(&["(unterminated", "<4", "[1 2", "<<", "BI /W 1 ID", "/"]),
            );
        }
        c
    }

    fn op(&mut self, q: &mut usize, bt: &mut bool, depth: usize) -> String {
        match self.rng.below(40) {
            0 => {
                *q += 1;
                "q".to_owned()
            }
            1 => {
                *q = q.saturating_sub(1);
                "Q".to_owned()
            }
            2 => format!("{} cm", self.matrix().trim_matches(['[', ']'])),
            3 => format!("{} {} m", self.num(), self.num()),
            4 => format!("{} {} l", self.num(), self.num()),
            5 => format!(
                "{} {} {} {} {} {} c",
                self.num(),
                self.num(),
                self.num(),
                self.num(),
                self.num(),
                self.num()
            ),
            6 => format!(
                "{} {} {} {} {}",
                self.num(),
                self.num(),
                self.num(),
                self.num(),
                self.rng.word(&["v", "y"])
            ),
            7 => format!(
                "{} {} {} {} re",
                self.num(),
                self.num(),
                self.num(),
                self.num()
            ),
            8 => self
                .rng
                .word(&[
                    "h", "S", "s", "f", "F", "f*", "B", "B*", "b", "b*", "n", "W n", "W* n",
                ])
                .to_owned(),
            9 => {
                *bt = true;
                "BT".to_owned()
            }
            10 => {
                *bt = false;
                "ET".to_owned()
            }
            11 => format!("/{} {} Tf", self.rng.word(FONTS), self.num()),
            12 => format!(
                "{} {} {}",
                self.num(),
                self.num(),
                self.rng.word(&["Td", "TD"])
            ),
            13 => format!("{} Tm", self.matrix().trim_matches(['[', ']'])),
            14 => self.rng.word(&["T*", "(AB) '", "1 2 (ab) \""]).to_owned(),
            15 => {
                let s = self.string();
                format!("{s} Tj")
            }
            16 => {
                let a = self.string();
                let b = self.string();
                format!("[{a} {} {b} {}] TJ", self.num(), self.num())
            }
            17 => format!(
                "{} {}",
                self.num(),
                self.rng
                    .word(&["Tc", "Tw", "Tz", "TL", "Ts", "w", "M", "i"])
            ),
            18 => format!("{} Tr", self.rng.below(9)),
            19 => format!("{} {}", self.unit(), self.rng.word(&["g", "G"])),
            20 => format!(
                "{} {} {} {}",
                self.unit(),
                self.unit(),
                self.unit(),
                self.rng.word(&["rg", "RG"])
            ),
            21 => format!(
                "{} {} {} {} {}",
                self.unit(),
                self.unit(),
                self.unit(),
                self.unit(),
                self.rng.word(&["k", "K"])
            ),
            22 => format!(
                "/{} {}",
                self.rng.word(SPACES),
                self.rng.word(&["cs", "CS"])
            ),
            23 => {
                let args = match self.rng.below(4) {
                    0 => format!("/{}", self.rng.word(PATTERNS)),
                    1 => format!("{} /{}", self.unit(), self.rng.word(PATTERNS)),
                    2 => self.unit(),
                    _ => format!(
                        "{} {} {} {}",
                        self.unit(),
                        self.unit(),
                        self.unit(),
                        self.unit()
                    ),
                };
                format!("{args} {}", self.rng.word(&["sc", "scn", "SC", "SCN"]))
            }
            24 => format!("/{} sh", self.rng.word(SHADINGS)),
            25 | 26 if depth < 4 => format!("/{} Do", self.rng.word(XOBJECTS)),
            27 => format!("/{} gs", self.rng.word(STATES)),
            28 => format!("[{} {}] {} d", self.num(), self.num(), self.num()),
            29 => format!("{} {}", self.rng.below(4), self.rng.word(&["J", "j"])),
            30 => format!("/{} ri", self.rng.word(&["Perceptual", "Bogus"])),
            31 => {
                let w = 1 + self.rng.below(4);
                let h = 1 + self.rng.below(4);
                let cs = self.rng.word(&["/G", "/RGB", "/CMYK", "/DeviceGray", "/I"]);
                let bpc = *self.rng.pick(&[1usize, 8, 16, 4]);
                let len = w * h * 4 * bpc / 8 + 1;
                let data: String = (0..len)
                    .map(|_| char::from(b'a' + self.rng.below(26) as u8))
                    .collect();
                let filter = if self.rng.one_in(4) { "/F/AHx " } else { "" };
                format!("BI /W {w} /H {h} /CS {cs} /BPC {bpc} {filter}ID {data} EI")
            }
            32 => {
                let tag = self
                    .rng
                    .word(&["Span", "P", "Artifact", "OC", "Figure", "retex"]);
                let props = self.rng.word(&[
                    "/MC0",
                    "<</ActualText(x)>>",
                    "<</MCID 0/Alt(\\376\\377\\000A)>>",
                    "<</E(abbr)/Lang(fr)>>",
                    "/Missing",
                ]);
                format!("/{tag} {props} BDC")
            }
            33 => format!("/{} BMC", self.rng.word(&["Artifact", "X"])),
            34 => "EMC".to_owned(),
            35 => format!("/Tag {} DP", self.rng.word(&["/MC1", "<<>>"])),
            36 => format!("{} {} d0", self.num(), self.num()),
            37 => self
                .rng
                .word(&[
                    "BX /Unknown 1 2 3 foo EX",
                    "%comment",
                    "]",
                    ">>",
                    "null true false",
                ])
                .to_owned(),
            _ => {
                // Close what is open, now and then.
                let mut s = String::new();
                if *bt && self.rng.one_in(2) {
                    s.push_str("ET ");
                    *bt = false;
                }
                for _ in 0..*q {
                    s.push_str("Q ");
                }
                *q = 0;
                s
            }
        }
    }

    fn string(&mut self) -> String {
        match self.rng.below(5) {
            0 => "(AB)".to_owned(),
            1 => "<41424344>".to_owned(),
            2 => "(a\\(b\\)\\\\\\101\\n)".to_owned(),
            3 => "<0001FFFE>".to_owned(),
            _ => {
                let n = if self.rng.one_in(30) {
                    5000
                } else {
                    1 + self.rng.below(6)
                };
                let mut s = String::from("<");
                for _ in 0..n {
                    let _ = write!(s, "{:02X}", self.rng.next() as u8);
                }
                s.push('>');
                s
            }
        }
    }

    fn unit(&mut self) -> String {
        if self.rng.one_in(8) {
            self.num()
        } else {
            format!("{:.2}", self.rng.below(101) as f64 / 100.0)
        }
    }

    fn num(&mut self) -> String {
        match self.rng.below(12) {
            0..=6 => format!("{}", self.rng.below(300) as i64 - 30),
            7 => format!("{:.3}", (self.rng.below(2000) as f64 - 1000.0) / 997.0),
            8 => self
                .rng
                .word(&["0", "-0", "0.00001", ".5", "-.5"])
                .to_owned(),
            9 => self
                .rng
                .word(&[
                    "1e30",
                    "3.4e38",
                    "99999999999",
                    "-2147483649",
                    "1e308",
                    "4294967296",
                ])
                .to_owned(),
            10 => self
                .rng
                .word(&["--1", "1.2.3", "+-", "/n", "()"])
                .to_owned(),
            _ => format!("{}", self.rng.next() as i32),
        }
    }
}
