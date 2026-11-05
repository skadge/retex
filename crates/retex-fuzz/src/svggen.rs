//! Random SVG documents for the `svg` target: the elements, attributes and
//! references `usvg` resolves (gradients, patterns, clip paths, masks,
//! markers, `use`, nested images, text, CSS), with values at their edges
//! (zero, negative, huge, not finite) and the shapes of hostile files:
//! entity expansion, deep nesting, reference cycles, images whose header
//! claims a huge size, references to the file itself.

use std::fmt::Write as _;

use crate::mutate::Rng;

/// The ids elements get and references point to: few, so that most
/// references resolve (and some to themselves).
const IDS: &[&str] = &["a", "b", "c", "d", "e", "f"];

/// A random SVG document.
pub fn document(rng: &mut Rng) -> String {
    let mut g = Gen {
        rng,
        out: String::new(),
        depth: 0,
    };
    g.document();
    g.out
}

struct Gen<'a> {
    rng: &'a mut Rng,
    out: String,
    depth: usize,
}

impl Gen<'_> {
    fn document(&mut self) {
        if self.rng.one_in(4) {
            self.out
                .push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        }
        let entities = self.rng.one_in(8);
        if entities {
            self.entities();
        }
        let _ = write!(
            self.out,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\""
        );
        if !self.rng.one_in(6) {
            let w = self.length();
            let _ = write!(self.out, " width=\"{w}\"");
        }
        if !self.rng.one_in(6) {
            let h = self.length();
            let _ = write!(self.out, " height=\"{h}\"");
        }
        if self.rng.one_in(2) {
            let v = self.view_box();
            let _ = write!(self.out, " viewBox=\"{v}\"");
        }
        if self.rng.one_in(5) {
            let p = self.rng.word(&[
                "none",
                "xMidYMid meet",
                "xMinYMax slice",
                "xMaxYMin",
                "bogus",
            ]);
            let _ = write!(self.out, " preserveAspectRatio=\"{p}\"");
        }
        self.presentation();
        self.out.push_str(">\n");
        if entities {
            self.out.push_str("<text x=\"1\" y=\"10\">&e5;</text>\n");
        }
        if self.rng.one_in(4) {
            self.style();
        }
        if self.rng.one_in(2) {
            self.defs();
        }
        if self.rng.one_in(10) {
            self.deep();
        }
        let n = 1 + self.rng.below(8);
        for _ in 0..n {
            self.element();
        }
        self.out.push_str("</svg>\n");
    }

    /// Nested entities (expansion that grows with each level).
    fn entities(&mut self) {
        let fan = 2 + self.rng.below(9);
        self.out.push_str("<!DOCTYPE svg [\n<!ENTITY e0 \"lol\">\n");
        for i in 1..6 {
            let _ = write!(self.out, "<!ENTITY e{i} \"");
            for _ in 0..fan {
                let _ = write!(self.out, "&e{};", i - 1);
            }
            self.out.push_str("\">\n");
        }
        if self.rng.one_in(3) {
            self.out.push_str(
                "<!ENTITY ext SYSTEM \"file:///etc/passwd\">\n<!ENTITY self \"&self;\">\n",
            );
        }
        self.out.push_str("]>\n");
    }

    /// Groups nested deeper than any real file.
    fn deep(&mut self) {
        let n = *self.rng.pick(&[100usize, 1000, 10_000, 100_000]);
        let tag = self
            .rng
            .word(&["g", "svg", "a", "switch", "g opacity=\"0.5\""]);
        let name = tag.split(' ').next().unwrap_or("g");
        for _ in 0..n {
            let _ = write!(self.out, "<{tag}>");
        }
        self.out.push_str("<rect width=\"10\" height=\"10\"/>");
        for _ in 0..n {
            let _ = write!(self.out, "</{name}>");
        }
        self.out.push('\n');
    }

    fn style(&mut self) {
        self.out.push_str("<style>");
        for _ in 0..1 + self.rng.below(4) {
            let sel = self.rng.word(&[
                "*",
                "rect",
                "#a",
                ".c",
                "g > path",
                "svg|rect",
                ":first-child",
                "[x]",
                "@import",
            ]);
            let prop = self.rng.word(&[
                "fill",
                "stroke",
                "opacity",
                "transform",
                "stroke-width",
                "font-size",
                "display",
                "clip-path",
                "mask",
            ]);
            let val = self.paint();
            let _ = write!(self.out, "{sel} {{ {prop}: {val} }} ");
        }
        if self.rng.one_in(4) {
            self.out
                .push_str("@import url(fuzz.css); @font-face { src: url(x) }");
        }
        self.out.push_str("</style>\n");
    }

    fn defs(&mut self) {
        self.out.push_str("<defs>\n");
        for _ in 0..1 + self.rng.below(5) {
            match self.rng.below(7) {
                0 | 1 => self.gradient(),
                2 => self.container("pattern"),
                3 => self.container("clipPath"),
                4 => self.container("mask"),
                5 => self.container("marker"),
                _ => self.container("symbol"),
            }
        }
        self.out.push_str("</defs>\n");
    }

    fn id(&mut self) -> &'static str {
        self.rng.word(IDS)
    }

    fn url(&mut self) -> String {
        if self.rng.one_in(10) {
            return self
                .rng
                .word(&["url(#nope)", "url()", "url(#", "url(fuzz.svg#a)", "none"])
                .to_owned();
        }
        let id = self.id();
        format!("url(#{id})")
    }

    fn gradient(&mut self) {
        let radial = self.rng.one_in(2);
        let tag = if radial {
            "radialGradient"
        } else {
            "linearGradient"
        };
        let id = self.id();
        let _ = write!(self.out, "<{tag} id=\"{id}\"");
        if radial {
            for a in ["cx", "cy", "r", "fx", "fy", "fr"] {
                if self.rng.one_in(2) {
                    let v = self.number();
                    let _ = write!(self.out, " {a}=\"{v}\"");
                }
            }
        } else {
            for a in ["x1", "y1", "x2", "y2"] {
                if self.rng.one_in(2) {
                    let v = self.number();
                    let _ = write!(self.out, " {a}=\"{v}\"");
                }
            }
        }
        if self.rng.one_in(2) {
            let s = self.rng.word(&["pad", "repeat", "reflect", "bogus"]);
            let _ = write!(self.out, " spreadMethod=\"{s}\"");
        }
        if self.rng.one_in(2) {
            let u = self.rng.word(&["userSpaceOnUse", "objectBoundingBox"]);
            let _ = write!(self.out, " gradientUnits=\"{u}\"");
        }
        if self.rng.one_in(3) {
            let t = self.transform();
            let _ = write!(self.out, " gradientTransform=\"{t}\"");
        }
        if self.rng.one_in(3) {
            let r = self.id();
            let _ = write!(self.out, " href=\"#{r}\"");
        }
        self.out.push_str(">\n");
        let stops = if self.rng.one_in(20) {
            1000 + self.rng.below(5000)
        } else {
            self.rng.below(6)
        };
        for _ in 0..stops {
            let off = self.number();
            let c = self.color();
            let _ = write!(self.out, "<stop offset=\"{off}\" stop-color=\"{c}\"");
            if self.rng.one_in(3) {
                let o = self.unit();
                let _ = write!(self.out, " stop-opacity=\"{o}\"");
            }
            self.out.push_str("/>\n");
        }
        let _ = writeln!(self.out, "</{tag}>");
    }

    /// An element with children: a pattern, clip path, mask, marker or
    /// symbol.
    fn container(&mut self, tag: &str) {
        let id = self.id();
        let _ = write!(self.out, "<{tag} id=\"{id}\"");
        match tag {
            "pattern" => {
                for a in ["x", "y", "width", "height"] {
                    let v = self.length();
                    let _ = write!(self.out, " {a}=\"{v}\"");
                }
                for a in ["patternUnits", "patternContentUnits"] {
                    if self.rng.one_in(2) {
                        let u = self.rng.word(&["userSpaceOnUse", "objectBoundingBox"]);
                        let _ = write!(self.out, " {a}=\"{u}\"");
                    }
                }
                if self.rng.one_in(3) {
                    let t = self.transform();
                    let _ = write!(self.out, " patternTransform=\"{t}\"");
                }
                if self.rng.one_in(3) {
                    let v = self.view_box();
                    let _ = write!(self.out, " viewBox=\"{v}\"");
                }
                if self.rng.one_in(3) {
                    let r = self.id();
                    let _ = write!(self.out, " href=\"#{r}\"");
                }
            }
            "mask" => {
                for a in ["x", "y", "width", "height"] {
                    if self.rng.one_in(2) {
                        let v = self.length();
                        let _ = write!(self.out, " {a}=\"{v}\"");
                    }
                }
                if self.rng.one_in(2) {
                    let u = self.rng.word(&["userSpaceOnUse", "objectBoundingBox"]);
                    let _ = write!(self.out, " maskContentUnits=\"{u}\"");
                }
                if self.rng.one_in(3) {
                    let t = self.rng.word(&["alpha", "luminance"]);
                    let _ = write!(self.out, " mask-type=\"{t}\"");
                }
                if self.rng.one_in(3) {
                    let u = self.url();
                    let _ = write!(self.out, " mask=\"{u}\"");
                }
            }
            "clipPath" => {
                if self.rng.one_in(2) {
                    let u = self.rng.word(&["userSpaceOnUse", "objectBoundingBox"]);
                    let _ = write!(self.out, " clipPathUnits=\"{u}\"");
                }
                if self.rng.one_in(3) {
                    let u = self.url();
                    let _ = write!(self.out, " clip-path=\"{u}\"");
                }
                if self.rng.one_in(4) {
                    let t = self.transform();
                    let _ = write!(self.out, " transform=\"{t}\"");
                }
            }
            "marker" => {
                for a in ["markerWidth", "markerHeight", "refX", "refY"] {
                    if self.rng.one_in(2) {
                        let v = self.number();
                        let _ = write!(self.out, " {a}=\"{v}\"");
                    }
                }
                if self.rng.one_in(2) {
                    let o = self.rng.word(&["auto", "auto-start-reverse", "45", "nan"]);
                    let _ = write!(self.out, " orient=\"{o}\"");
                }
                if self.rng.one_in(2) {
                    let u = self.rng.word(&["strokeWidth", "userSpaceOnUse"]);
                    let _ = write!(self.out, " markerUnits=\"{u}\"");
                }
                if self.rng.one_in(3) {
                    let v = self.view_box();
                    let _ = write!(self.out, " viewBox=\"{v}\"");
                }
            }
            _ => {
                if self.rng.one_in(2) {
                    let v = self.view_box();
                    let _ = write!(self.out, " viewBox=\"{v}\"");
                }
            }
        }
        self.out.push_str(">\n");
        for _ in 0..1 + self.rng.below(3) {
            self.element();
        }
        let _ = writeln!(self.out, "</{tag}>");
    }

    fn element(&mut self) {
        if self.depth > 6 {
            self.shape();
            return;
        }
        self.depth += 1;
        match self.rng.below(16) {
            0..=6 => self.shape(),
            7 | 8 => {
                let tag = self.rng.word(&["g", "a", "switch", "svg"]);
                let _ = write!(self.out, "<{tag}");
                if tag == "svg" {
                    for a in ["x", "y", "width", "height"] {
                        if self.rng.one_in(2) {
                            let v = self.length();
                            let _ = write!(self.out, " {a}=\"{v}\"");
                        }
                    }
                    if self.rng.one_in(2) {
                        let v = self.view_box();
                        let _ = write!(self.out, " viewBox=\"{v}\"");
                    }
                }
                self.common();
                self.out.push_str(">\n");
                for _ in 0..1 + self.rng.below(4) {
                    self.element();
                }
                let _ = writeln!(self.out, "</{tag}>");
            }
            9 => self.text(),
            10 => self.image(),
            11 => self.use_(),
            12 => self.gradient(),
            13 => {
                let tag = self
                    .rng
                    .word(&["pattern", "clipPath", "mask", "marker", "symbol"]);
                self.container(tag);
            }
            14 => {
                // Filters are left out of the conversion, but parsed.
                let id = self.id();
                let prim = self.rng.word(&[
                    "<feGaussianBlur stdDeviation=\"1e9\"/>",
                    "<feOffset dx=\"5\"/>",
                    "<feTurbulence baseFrequency=\"0.05\" numOctaves=\"100\"/>",
                    "<feImage href=\"#a\"/>",
                    "<feMorphology radius=\"1e6\"/>",
                ]);
                let _ = writeln!(self.out, "<filter id=\"{id}\">{prim}</filter>");
            }
            _ => {
                // Unknown and foreign elements.
                let s = self.rng.word(&[
                    "<foreignObject width=\"10\" height=\"10\"><div xmlns=\"http://www.w3.org/1999/xhtml\">x</div></foreignObject>",
                    "<script>alert(1)</script>",
                    "<animate attributeName=\"x\" from=\"0\" to=\"10\" dur=\"1s\"/>",
                    "<title>t</title><desc>d</desc><metadata/>",
                    "<bogus a=\"b\"><rect width=\"1\" height=\"1\"/></bogus>",
                    "<![CDATA[ <rect/> ]]>",
                    "<!-- comment -->",
                    "<?pi x?>",
                ]);
                self.out.push_str(s);
                self.out.push('\n');
            }
        }
        self.depth -= 1;
    }

    fn shape(&mut self) {
        match self.rng.below(7) {
            0 => {
                self.out.push_str("<rect");
                for a in ["x", "y", "width", "height", "rx", "ry"] {
                    if !self.rng.one_in(4) {
                        let v = self.length();
                        let _ = write!(self.out, " {a}=\"{v}\"");
                    }
                }
            }
            1 => {
                self.out.push_str("<circle");
                for a in ["cx", "cy", "r"] {
                    let v = self.length();
                    let _ = write!(self.out, " {a}=\"{v}\"");
                }
            }
            2 => {
                self.out.push_str("<ellipse");
                for a in ["cx", "cy", "rx", "ry"] {
                    let v = self.length();
                    let _ = write!(self.out, " {a}=\"{v}\"");
                }
            }
            3 => {
                self.out.push_str("<line");
                for a in ["x1", "y1", "x2", "y2"] {
                    let v = self.number();
                    let _ = write!(self.out, " {a}=\"{v}\"");
                }
            }
            4 => {
                let tag = self.rng.word(&["polyline", "polygon"]);
                let _ = write!(self.out, "<{tag} points=\"");
                for _ in 0..self.rng.below(12) {
                    let (x, y) = (self.number(), self.number());
                    let _ = write!(self.out, "{x},{y} ");
                }
                self.out.push('"');
            }
            _ => {
                let d = self.path_data();
                let _ = write!(self.out, "<path d=\"{d}\"");
                if self.rng.one_in(4) {
                    let v = self.number();
                    let _ = write!(self.out, " pathLength=\"{v}\"");
                }
            }
        }
        if self.rng.one_in(3) {
            for a in ["marker-start", "marker-mid", "marker-end"] {
                if self.rng.one_in(2) {
                    let u = self.url();
                    let _ = write!(self.out, " {a}=\"{u}\"");
                }
            }
        }
        self.common();
        self.out.push_str("/>\n");
    }

    fn path_data(&mut self) -> String {
        let mut d = String::new();
        let n = if self.rng.one_in(30) {
            10_000 + self.rng.below(50_000)
        } else {
            self.rng.below(16)
        };
        if !self.rng.one_in(8) {
            let (x, y) = (self.number(), self.number());
            let _ = write!(d, "M{x} {y}");
        }
        for _ in 0..n {
            let cmd = *self.rng.pick(&[
                'M', 'm', 'L', 'l', 'H', 'h', 'V', 'v', 'C', 'c', 'S', 's', 'Q', 'q', 'T', 't',
                'A', 'a', 'Z', 'z',
            ]);
            d.push(cmd);
            let args = match cmd.to_ascii_uppercase() {
                'Z' => 0,
                'H' | 'V' => 1,
                'M' | 'L' | 'T' => 2,
                'S' | 'Q' => 4,
                'C' => 6,
                _ => 7,
            };
            for i in 0..args {
                if cmd.eq_ignore_ascii_case(&'A') && (i == 3 || i == 4) {
                    d.push_str(self.rng.word(&["0", "1", "2"]));
                } else {
                    let v = self.number();
                    d.push_str(&v);
                }
                d.push(if self.rng.one_in(4) { ',' } else { ' ' });
            }
        }
        if self.rng.one_in(10) {
            d.push_str(self.rng.word(&["X", "M", "1e", "--5", "."]));
        }
        d
    }

    fn text(&mut self) {
        self.out.push_str("<text");
        for a in ["x", "y", "dx", "dy", "rotate"] {
            if self.rng.one_in(2) {
                let v = self.number_list();
                let _ = write!(self.out, " {a}=\"{v}\"");
            }
        }
        if self.rng.one_in(3) {
            let v = self.length();
            let _ = write!(self.out, " textLength=\"{v}\"");
            let a = self.rng.word(&["spacing", "spacingAndGlyphs"]);
            let _ = write!(self.out, " lengthAdjust=\"{a}\"");
        }
        for (attr, vals) in [
            (
                "font-family",
                &[
                    "serif",
                    "sans-serif",
                    "monospace",
                    "DejaVu Sans",
                    "Nope",
                    "'a', b",
                ][..],
            ),
            ("font-weight", &["bold", "100", "950", "x"]),
            ("font-style", &["italic", "oblique 20deg"]),
            ("text-anchor", &["middle", "end"]),
            ("writing-mode", &["tb", "vertical-rl", "lr"]),
            ("dominant-baseline", &["central", "hanging", "ideographic"]),
            ("baseline-shift", &["super", "sub", "-50%", "1e9"]),
            ("text-decoration", &["underline", "line-through overline"]),
            ("font-variant", &["small-caps"]),
            ("font-stretch", &["condensed", "200%"]),
            ("font-kerning", &["none"]),
        ] {
            if self.rng.one_in(4) {
                let v = self.rng.word(vals);
                let _ = write!(self.out, " {attr}=\"{v}\"");
            }
        }
        for a in ["font-size", "letter-spacing", "word-spacing"] {
            if self.rng.one_in(3) {
                let v = self.length();
                let _ = write!(self.out, " {a}=\"{v}\"");
            }
        }
        self.common();
        self.out.push('>');
        for _ in 0..1 + self.rng.below(3) {
            match self.rng.below(4) {
                0 => {
                    let t = self.words();
                    let (dx, dy) = (self.number(), self.number());
                    let _ = write!(
                        self.out,
                        "<tspan dx=\"{dx}\" dy=\"{dy}\" baseline-shift=\"super\">{t}</tspan>"
                    );
                }
                1 => {
                    let r = self.id();
                    let t = self.words();
                    let off = self.length();
                    let side = self.rng.word(&["left", "right"]);
                    let _ = write!(
                        self.out,
                        "<textPath href=\"#{r}\" startOffset=\"{off}\" side=\"{side}\">{t}</textPath>"
                    );
                }
                _ => {
                    let t = self.words();
                    self.out.push_str(&t);
                }
            }
        }
        self.out.push_str("</text>\n");
    }

    fn words(&mut self) -> String {
        let s = self.rng.word(&[
            "Hello",
            "fi ffl",
            "سلام",
            "नमस्ते",
            "שָׁלוֹם",
            "日本語",
            "x\u{301}\u{302}\u{303}",
            "\u{200d}\u{200b}",
            "&lt;&amp;&#x1F600;&#0;",
            "\u{10FFFF}",
            "  ",
            "🏳️‍🌈",
            "&#xD800;",
        ]);
        if self.rng.one_in(30) {
            s.repeat(2000)
        } else {
            s.to_owned()
        }
    }

    fn image(&mut self) {
        self.out.push_str("<image");
        for a in ["x", "y", "width", "height"] {
            if !self.rng.one_in(4) {
                let v = self.length();
                let _ = write!(self.out, " {a}=\"{v}\"");
            }
        }
        let href = match self.rng.below(9) {
            0 => format!("data:image/png;base64,{}", base64(&png(self.rng))),
            1 => format!("data:image/jpeg;base64,{}", base64(&jpeg(self.rng))),
            2 => {
                let inner = if self.depth < 3 {
                    self.depth += 3;
                    let d = document(self.rng);
                    self.depth -= 3;
                    d
                } else {
                    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"4\" height=\"4\"/>"
                        .to_owned()
                };
                format!("data:image/svg+xml;base64,{}", base64(inner.as_bytes()))
            }
            3 => "data:image/svg+xml;utf8,%3Csvg xmlns='http://www.w3.org/2000/svg'/%3E".to_owned(),
            4 => "data:image/gif;base64,R0lGODlhAQABAAAAACw=".to_owned(),
            5 => "data:;base64,!!!!".to_owned(),
            // The file itself, its neighbours and files elsewhere.
            6 => self
                .rng
                .word(&["fuzz.svg", "./fuzz.svg#a", "fuzz.png", "missing.png"])
                .to_owned(),
            7 => self
                .rng
                .word(&[
                    "/etc/passwd",
                    "../../../../etc/hostname",
                    "/dev/zero",
                    "/proc/self/maps",
                ])
                .to_owned(),
            _ => self
                .rng
                .word(&["http://example.com/x.png", "file:///dev/urandom", "#a", ""])
                .to_owned(),
        };
        let attr = if self.rng.one_in(2) {
            "href"
        } else {
            "xlink:href"
        };
        let _ = write!(self.out, " {attr}=\"{href}\"");
        if self.rng.one_in(3) {
            let r = self.rng.word(&["optimizeSpeed", "pixelated", "auto"]);
            let _ = write!(self.out, " image-rendering=\"{r}\"");
        }
        if self.rng.one_in(3) {
            let p = self.rng.word(&["none", "xMidYMid slice", "xMaxYMax meet"]);
            let _ = write!(self.out, " preserveAspectRatio=\"{p}\"");
        }
        self.common();
        self.out.push_str("/>\n");
    }

    fn use_(&mut self) {
        let r = self.id();
        let _ = write!(self.out, "<use href=\"#{r}\"");
        if self.rng.one_in(2) {
            let id = self.id();
            let _ = write!(self.out, " id=\"{id}\"");
        }
        for a in ["x", "y", "width", "height"] {
            if self.rng.one_in(3) {
                let v = self.length();
                let _ = write!(self.out, " {a}=\"{v}\"");
            }
        }
        self.presentation();
        self.out.push_str("/>\n");
    }

    /// Attributes every graphics element takes: an id, a transform and
    /// the presentation attributes.
    fn common(&mut self) {
        if self.rng.one_in(3) {
            let id = self.id();
            let _ = write!(self.out, " id=\"{id}\"");
        }
        if self.rng.one_in(4) {
            let c = self.rng.word(&["c", "d e", ""]);
            let _ = write!(self.out, " class=\"{c}\"");
        }
        if self.rng.one_in(3) {
            let t = self.transform();
            let _ = write!(self.out, " transform=\"{t}\"");
        }
        self.presentation();
    }

    fn presentation(&mut self) {
        if self.rng.one_in(2) {
            let p = self.paint();
            let _ = write!(self.out, " fill=\"{p}\"");
        }
        if self.rng.one_in(2) {
            let p = self.paint();
            let _ = write!(self.out, " stroke=\"{p}\"");
        }
        if self.rng.one_in(3) {
            let w = self.length();
            let _ = write!(self.out, " stroke-width=\"{w}\"");
        }
        if self.rng.one_in(4) {
            let d = self.number_list();
            let _ = write!(self.out, " stroke-dasharray=\"{d}\"");
            let o = self.number();
            let _ = write!(self.out, " stroke-dashoffset=\"{o}\"");
        }
        for (attr, vals) in [
            ("stroke-linecap", &["butt", "round", "square"][..]),
            (
                "stroke-linejoin",
                &["miter", "round", "bevel", "miter-clip", "arcs"],
            ),
            ("fill-rule", &["evenodd", "nonzero"]),
            ("clip-rule", &["evenodd"]),
            (
                "mix-blend-mode",
                &[
                    "multiply",
                    "screen",
                    "color-dodge",
                    "hue",
                    "luminosity",
                    "plus-lighter",
                ],
            ),
            ("isolation", &["isolate"]),
            ("visibility", &["hidden", "collapse"]),
            ("display", &["none", "inline"]),
            ("paint-order", &["stroke", "markers fill"]),
            ("shape-rendering", &["crispEdges"]),
        ] {
            if self.rng.one_in(8) {
                let v = self.rng.word(vals);
                let _ = write!(self.out, " {attr}=\"{v}\"");
            }
        }
        for a in [
            "opacity",
            "fill-opacity",
            "stroke-opacity",
            "stroke-miterlimit",
        ] {
            if self.rng.one_in(6) {
                let v = self.unit();
                let _ = write!(self.out, " {a}=\"{v}\"");
            }
        }
        for a in ["clip-path", "mask", "filter"] {
            if self.rng.one_in(6) {
                let u = self.url();
                let _ = write!(self.out, " {a}=\"{u}\"");
            }
        }
        if self.rng.one_in(8) {
            let p = self.paint();
            let t = self.transform();
            let w = self.length();
            let _ = write!(
                self.out,
                " style=\"fill:{p};transform:{t};stroke-width:{w}\""
            );
        }
    }

    fn paint(&mut self) -> String {
        match self.rng.below(6) {
            0 | 1 => self.color(),
            2 | 3 => {
                let u = self.url();
                if self.rng.one_in(3) {
                    format!("{u} {}", self.color())
                } else {
                    u
                }
            }
            4 => self
                .rng
                .word(&[
                    "none",
                    "currentColor",
                    "context-fill",
                    "context-stroke",
                    "inherit",
                ])
                .to_owned(),
            _ => self
                .rng
                .word(&[
                    "",
                    "#",
                    "#12",
                    "rgb(",
                    "url(#a",
                    "hsl(1e9,200%,-5%)",
                    "icc-color(x, 1)",
                ])
                .to_owned(),
        }
    }

    fn color(&mut self) -> String {
        match self.rng.below(5) {
            0 => format!("#{:06x}", self.rng.next() & 0xff_ffff),
            1 => format!("#{:03x}", self.rng.next() & 0xfff),
            2 => format!("rgb({},{},{})", self.number(), self.number(), self.number()),
            3 => format!("rgba(10%,20%,30%,{})", self.unit()),
            _ => self
                .rng
                .word(&[
                    "red",
                    "transparent",
                    "black",
                    "currentColor",
                    "hsl(120, 100%, 50%)",
                ])
                .to_owned(),
        }
    }

    fn transform(&mut self) -> String {
        let mut t = String::new();
        for _ in 0..1 + self.rng.below(3) {
            let s = match self.rng.below(7) {
                0 => format!("translate({} {})", self.number(), self.number()),
                1 => format!("scale({})", self.number()),
                2 => format!("scale({} {})", self.number(), self.number()),
                3 => format!(
                    "rotate({} {} {})",
                    self.number(),
                    self.number(),
                    self.number()
                ),
                4 => format!("skewX({})", self.number()),
                5 => format!(
                    "matrix({} {} {} {} {} {})",
                    self.number(),
                    self.number(),
                    self.number(),
                    self.number(),
                    self.number(),
                    self.number()
                ),
                _ => self
                    .rng
                    .word(&[
                        "scale(0)",
                        "matrix(0 0 0 0 0 0)",
                        "skewY(90)",
                        "rotate(",
                        "bogus",
                    ])
                    .to_owned(),
            };
            t.push_str(&s);
            t.push(' ');
        }
        t
    }

    fn view_box(&mut self) -> String {
        format!(
            "{} {} {} {}",
            self.number(),
            self.number(),
            self.number(),
            self.number()
        )
    }

    fn number_list(&mut self) -> String {
        let n = if self.rng.one_in(20) {
            1000 + self.rng.below(10_000)
        } else {
            1 + self.rng.below(5)
        };
        let mut s = String::new();
        for _ in 0..n {
            let v = self.number();
            s.push_str(&v);
            s.push(' ');
        }
        s
    }

    /// A length: a number, often with a unit.
    fn length(&mut self) -> String {
        let v = self.number();
        if self.rng.one_in(3) {
            let u = self
                .rng
                .word(&["px", "pt", "mm", "in", "%", "em", "ex", "pc", "cm", "q"]);
            format!("{v}{u}")
        } else {
            v
        }
    }

    /// A number between 0 and 1, sometimes not.
    fn unit(&mut self) -> String {
        if self.rng.one_in(6) {
            self.number()
        } else {
            format!("{:.2}", self.rng.below(101) as f64 / 100.0)
        }
    }

    /// A number: mostly small and ordinary, sometimes at an edge.
    fn number(&mut self) -> String {
        match self.rng.below(12) {
            0..=6 => format!("{}", self.rng.below(200) as i64 - 20),
            7 => format!("{:.3}", (self.rng.below(2000) as f64 - 1000.0) / 997.0),
            8 => self
                .rng
                .word(&["0", "-0", "1e-30", "1e-7", "0.0001"])
                .to_owned(),
            9 => self
                .rng
                .word(&[
                    "1e30",
                    "3.4e38",
                    "1e39",
                    "-1e38",
                    "16777217",
                    "2147483648",
                    "1e308",
                ])
                .to_owned(),
            10 => self
                .rng
                .word(&["NaN", "inf", "-inf", "1e", ".", "--1", "0x10"])
                .to_owned(),
            _ => format!("{}", self.rng.next() as i32),
        }
    }
}

/// A PNG file: mostly small and valid, sometimes with a header that claims
/// a huge size, broken data or odd formats.
pub fn png(rng: &mut Rng) -> Vec<u8> {
    let (w, h) = match rng.below(6) {
        0 => (0x7fff_ffff, 1),
        1 => (100_000, 100_000),
        2 => (0, 5),
        _ => (1 + rng.below(8) as u32, 1 + rng.below(8) as u32),
    };
    let (depth, color) = *rng.pick(&[
        (8u8, 2u8),
        (8, 6),
        (16, 6),
        (1, 0),
        (4, 3),
        (8, 4),
        (16, 0),
        (3, 2),
    ]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[depth, color, 0, 0, rng.below(2) as u8]);
    chunk(&mut out, b"IHDR", &ihdr);
    if color == 3 {
        let n = rng.below(20) * 3;
        let pal: Vec<u8> = (0..n).map(|_| rng.next() as u8).collect();
        chunk(&mut out, b"PLTE", &pal);
        if rng.one_in(2) {
            chunk(&mut out, b"tRNS", &[0, 128, 255]);
        }
    }
    if rng.one_in(4) {
        chunk(&mut out, b"pHYs", &[0, 0, 0x0e, 0xc4, 0, 0, 0x0e, 0xc4, 1]);
    }
    // Raw scanlines (filter bytes included), compressed.
    let bpp = usize::from(depth)
        * match color {
            2 => 3,
            4 => 2,
            6 => 4,
            _ => 1,
        };
    let row = (w.min(64) as usize * bpp).div_ceil(8) + 1;
    let raw: Vec<u8> = (0..row * h.min(64) as usize)
        .map(|_| {
            if rng.one_in(3) {
                rng.below(6) as u8
            } else {
                rng.next() as u8
            }
        })
        .collect();
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    let _ = std::io::Write::write_all(&mut z, &raw);
    let mut data = z.finish().unwrap_or_default();
    if rng.one_in(5) {
        data.truncate(rng.below(data.len() + 1));
    }
    chunk(&mut out, b"IDAT", &data);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

/// A JPEG header (passed through, never decoded): SOF with random sizes
/// and component counts.
pub fn jpeg(rng: &mut Rng) -> Vec<u8> {
    let mut out = vec![0xff, 0xd8];
    if rng.one_in(2) {
        out.extend_from_slice(b"\xff\xe0\x00\x10JFIF\x00\x01\x01\x01\x00\x48\x00\x48\x00\x00");
    }
    if rng.one_in(3) {
        out.extend_from_slice(b"\xff\xee\x00\x0eAdobe\x00\x64\x00\x00\x00\x00\x02");
    }
    let comps = *rng.pick(&[1u8, 3, 4, 0, 2, 255]);
    let sof = *rng.pick(&[0xc0u8, 0xc2, 0xc1, 0xc3, 0xcf]);
    let len = 8 + 3 * u16::from(comps);
    out.extend_from_slice(&[0xff, sof]);
    out.extend_from_slice(&len.to_be_bytes());
    out.push(*rng.pick(&[8u8, 12, 0, 16]));
    let (h, w) = (rng.next() as u16, rng.next() as u16);
    out.extend_from_slice(&h.to_be_bytes());
    out.extend_from_slice(&w.to_be_bytes());
    out.push(comps);
    for i in 0..comps.min(4) {
        out.extend_from_slice(&[i + 1, 0x11, 0]);
    }
    out.extend_from_slice(&[0xff, 0xda, 0, 2, 0, 0, 0xff, 0xd9]);
    if rng.one_in(4) {
        out.truncate(rng.below(out.len() + 1));
    }
    out
}

/// Standard base64.
pub fn base64(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let v = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        for i in 0..4 {
            if i <= c.len() {
                s.push(A[(v >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}
