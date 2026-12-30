//! Font loading: resolving a request to a file, parsing it once, and
//! building TeX fonts from it.
//!
//! [`FontLoader`] plays the role of luaotfload's `define_font` callback.
//! Parsed font files are cached by path, and TeX fonts by file, request
//! features and size, so that equivalent requests share one font as they
//! do with luaotfload (which then reports the first request's name in
//! `\fontname`).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use retex_kpath::FileFormat;

use crate::added::{AddedFeature, AddedStep, AddedSteps};
use crate::names::NameDatabase;
use crate::request::{FontRequest, FontSource};
use crate::shape::Shaper;
use crate::{Error, OpenTypeFont, TexFont};

/// A font ready for typesetting: TeX metrics plus the shaper.
#[derive(Debug, Clone)]
pub struct LoadedFont {
    /// The parsed font file.
    pub file: Arc<OpenTypeFont>,
    /// The request that created this font.
    pub request: FontRequest,
    /// The TeX font.
    pub tex: TexFont,
    /// The node-mode shaper for the requested features.
    pub shaper: Shaper,
    /// HarfBuzz shaping (see [`crate::harf`]), made when first needed.
    harf: std::sync::OnceLock<Option<Arc<crate::harf::HarfFace>>>,
    /// The font's number in its file (for HarfBuzz).
    index: u32,
    /// An instance of a variable font (see [`crate::variations`]).
    pub instance: Option<Instance>,
}

/// The instance of a variable font that a request selected.
#[derive(Debug, Clone)]
pub struct Instance {
    /// The static font file (TrueType) of the instance.
    pub data: Arc<Vec<u8>>,
    /// Its location: each axis's tag and value in user units.
    pub variations: Vec<(String, f64)>,
    /// The number of its request (1 for the first request of an instance
    /// of any font; 0 in mode=harf): LuaTeX names its PDF font `Name:1`
    /// (observed).
    pub number: u32,
}

/// The ligatures of the synthetic `tlig` feature in base mode (observed;
/// its quotes are single substitutions there).
const TLIG: [(u32, u32, u32); 7] = [
    (0x21, 0x60, 0xA1),
    (0x2C, 0x2C, 0x201E),
    (0x2D, 0x2D, 0x2013),
    (0x3C, 0x3C, 0xAB),
    (0x3E, 0x3E, 0xBB),
    (0x3F, 0x60, 0xBF),
    (0x2013, 0x2D, 0x2014),
];

impl LoadedFont {
    /// Whether character `c` of glyph `g` is not the first of its glyph:
    /// it then has no kerns (see [`crate::shape`]).
    pub fn is_duplicate(&self, c: u32, g: u16) -> bool {
        self.file.cmap.glyph(c) == Some(g) && self.tex.code_of_glyph(g).is_some_and(|p| p != c)
    }

    /// The kerns of a font loaded in base mode, as luaotfload's font table
    /// gives them: for each character, the characters it is kerned with
    /// and the kerns, scaled but not rounded. Empty in the other modes.
    /// Observed: the left character is the one that has the glyph of the
    /// pair, after substitutions (`+ssty`); the right one is the character
    /// of that glyph in the font, before them.
    pub fn base_kerns(&self) -> HashMap<u32, Vec<(u32, f64)>> {
        let mut out: HashMap<u32, Vec<(u32, f64)>> = HashMap::new();
        if self.request.mode != crate::request::Mode::Base {
            return out;
        }
        let mut lefts: HashMap<u16, Vec<u32>> = HashMap::new();
        for (c, m) in self.tex.chars() {
            if !self.is_duplicate(c, m.glyph) {
                lefts.entry(m.glyph).or_default().push(c);
            }
        }
        let f = self.tex.size_f64 / f64::from(self.tex.units_per_em);
        for (l, r) in self.shaper.kern_candidates(&self.file) {
            let (Some(left), Some(right)) = (lefts.get(&l), self.tex.code_of_glyph(r)) else {
                continue;
            };
            let k = self.shaper.pair_kern_units(&self.file, &self.tex, l, r);
            if k != 0 {
                for &c in left {
                    let list = out.entry(c).or_default();
                    list.push((right, f64::from(k) * f));
                }
            }
        }
        out
    }

    /// The ligatures of a font in base mode, by first character, as
    /// LuaTeX's font tables have them: the second character and the
    /// ligature. Observed: a ligature of three characters is one of the
    /// ligature of the first two and the third.
    pub fn base_ligatures(&self) -> HashMap<u32, BTreeMap<u32, u32>> {
        let mut out: HashMap<u32, BTreeMap<u32, u32>> = HashMap::new();
        if self.request.mode != crate::request::Mode::Base {
            return out;
        }
        if self.shaper.tlig {
            for (left, right, lig) in TLIG {
                if [left, right, lig].iter().all(|&c| self.tex.has_char(c)) {
                    out.entry(left).or_default().insert(right, lig);
                }
            }
        }
        let mut list = self.shaper.ligatures(&self.file);
        list.sort_by_key(|(components, _)| components.len());
        let mut made: HashMap<Vec<u16>, u16> = HashMap::new();
        for (components, lig) in list {
            let Some((&last, before)) = components.split_last() else {
                continue;
            };
            let left = match before {
                [] => continue,
                [g] => Some(*g),
                _ => made.get(before).copied(),
            };
            let code = |g: u16| self.tex.code_of_glyph(g);
            if let Some(l) = left.and_then(code)
                && let (Some(r), Some(c)) = (code(last), code(lig))
            {
                out.entry(l).or_default().entry(r).or_insert(c);
                made.entry(components).or_insert(lig);
            }
        }
        out
    }

    /// The font's number in its file (0 unless it is a collection).
    pub fn index(&self) -> u32 {
        self.index
    }

    /// This font with OpenType feature `name` set to `value`, as if the
    /// request had asked for it: same file and metrics, another shaper
    /// (luatexja enables `vert` in a font it loaded for vertical text).
    pub fn with_feature(&self, name: &str, value: crate::FeatureValue) -> LoadedFont {
        let mut request = self.request.clone();
        request.features.retain(|(k, _)| k != name);
        request.features.push((name.to_owned(), value));
        let shaper = Shaper::new(&self.file, &request);
        LoadedFont {
            file: self.file.clone(),
            request,
            tex: self.tex.clone(),
            shaper,
            harf: std::sync::OnceLock::new(),
            index: self.index,
            instance: self.instance.clone(),
        }
    }

    /// The font's number in the file of [`LoadedFont::data`] (an
    /// instance's file has one font).
    pub fn data_index(&self) -> u32 {
        if self.instance.is_some() {
            0
        } else {
            self.index
        }
    }

    /// The PostScript name of the font in the PDF: an instance of a
    /// variable font gets its number after a colon (observed: LuaTeX's
    /// `JosefinSans-Thin:1`), but not in mode=harf (`Ubuntu-Regular`).
    pub fn pdf_name(&self) -> String {
        let base = self.file.postscript_name();
        match &self.instance {
            Some(i) if i.number > 0 => format!("{base}:{}", i.number),
            _ => base,
        }
    }

    /// The bytes of the font file: the instance's for an instance of a
    /// variable font, else the file's.
    pub fn data(&self) -> std::io::Result<Arc<Vec<u8>>> {
        match &self.instance {
            Some(i) => Ok(i.data.clone()),
            None => std::fs::read(&self.tex.path).map(Arc::new),
        }
    }

    /// HarfBuzz shaping for this font, if its file can be read.
    pub fn harf(&self) -> Option<&crate::harf::HarfFace> {
        self.harf
            .get_or_init(|| {
                // An instance of a variable font is shaped as a static
                // font: its advances and positioning are HarfBuzz's (see
                // `crate::variations::instance`).
                let data = self.data().ok()?;
                crate::harf::HarfFace::new(&data, self.data_index(), &self.request, &[])
                    .map(|h| Arc::new(h.with_images(self.file.bitmap_bboxes.as_ref())))
            })
            .as_deref()
    }
}

/// Loads fonts from requests, with caching.
pub struct FontLoader {
    kpse: retex_kpath::Shared,
    files: HashMap<(PathBuf, u32), Arc<OpenTypeFont>>,
    fonts: HashMap<FontKey, Arc<LoadedFont>>,
    names: Option<Arc<NameDatabase>>,
    /// luaotfload's `location-precedence`.
    precedence: Vec<Location>,
    /// The database in the order of a precedence other than the default.
    ordered: Option<NameDatabase>,
    /// The features added with `fonts.handlers.otf.addfeature` to each
    /// font file (or instance), by its address in `files` or `instances`,
    /// and the number of the last definition added.
    added: HashMap<usize, (u32, AddedSteps)>,
    /// Instances of variable fonts.
    instances: HashMap<InstanceKey, CachedInstance>,
    /// The numbers of instance requests (their `axis=` and `instance=`
    /// values), shared by all fonts.
    instance_numbers: HashMap<String, u32>,
    /// Whether the outlines embedded for instances of variable TrueType
    /// fonts are the specification's (retex's default mode) or
    /// luaotfload's (the compatibility mode). The TeX font is
    /// luaotfload's either way.
    spec_outlines: bool,
    /// Warnings about requests (see [`FontLoader::take_notes`]).
    notes: Vec<String>,
}

/// An instance of a variable font in [`FontLoader`]'s cache: file, index,
/// and user coordinates (as bits) followed by the mode and the request's
/// number.
type InstanceKey = (PathBuf, u32, Vec<u64>);

/// A cached instance: the parsed font, its file and its location.
type CachedInstance = (Arc<OpenTypeFont>, Arc<Vec<u8>>, Vec<(String, f64)>);

/// A pair of glyphs and their kern in font units, in a feature added with
/// luaotfload's `fonts.handlers.otf.addfeature`.
pub type KernPair = (GlyphKey, GlyphKey, i32);

/// A glyph in a feature added with luaotfload's
/// `fonts.handlers.otf.addfeature`: a character (a string of one
/// character, or its code) or a glyph name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GlyphKey {
    /// A character.
    Char(u32),
    /// A glyph name (`five.fitted`).
    Name(String),
}

impl GlyphKey {
    /// The glyph of `font` this key names.
    fn glyph(&self, font: &OpenTypeFont) -> Option<u16> {
        match self {
            GlyphKey::Char(c) => font.cmap.glyph(*c),
            GlyphKey::Name(n) => {
                let mut chars = n.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => font
                        .cmap
                        .glyph(u32::from(c))
                        .or_else(|| font.glyph_by_name(n)),
                    _ => font.glyph_by_name(n),
                }
            }
        }
    }
}

/// Where a font file is, for luaotfload's `location-precedence`: the
/// system's font directories (the user's included), the TeX trees, the
/// document's directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Location {
    /// The system's font directories (the user's included).
    System,
    /// The TeX trees.
    Texmf,
    /// The document's directory.
    Local,
}

/// luaotfload's default `location-precedence`, "system,texmf,local".
const DEFAULT_PRECEDENCE: [Location; 3] = [Location::System, Location::Texmf, Location::Local];

impl std::fmt::Debug for FontLoader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontLoader")
            .field("files", &self.files.len())
            .field("fonts", &self.fonts.len())
            .finish_non_exhaustive()
    }
}

/// Reads and parses a font file.
pub fn read_font_file(path: &Path, index: u32) -> Result<OpenTypeFont, Error> {
    let data = std::fs::read(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    OpenTypeFont::parse(&data, index)
}

impl FontLoader {
    /// Creates a loader that finds files through `kpse`.
    pub fn new(kpse: retex_kpath::Shared) -> FontLoader {
        FontLoader {
            kpse,
            files: HashMap::new(),
            fonts: HashMap::new(),
            names: None,
            precedence: DEFAULT_PRECEDENCE.to_vec(),
            ordered: None,
            added: HashMap::new(),
            instances: HashMap::new(),
            instance_numbers: HashMap::new(),
            spec_outlines: false,
            notes: Vec::new(),
        }
    }

    /// The instance of variable font `file` (at `path`) that `request`
    /// selects with `axis=` or `instance=`. Such a request makes an
    /// instance also at the default location (observed: luaotfload
    /// numbers `wdth=100` of Junicode VF, its default, and embeds it as a
    /// font of its own). The numbers go by the request's values, for all
    /// fonts (Pennstander VF's `wght=400` is `:3` after Junicode VF's
    /// `wght=400`), in node mode only.
    fn instance_for(
        &mut self,
        path: &Path,
        index: u32,
        file: &OpenTypeFont,
        request: &FontRequest,
    ) -> Result<Option<(Arc<OpenTypeFont>, Instance)>, Error> {
        let value = |k: &str| match request.feature(k) {
            Some(crate::FeatureValue::Value(v)) => Some(v.as_str()),
            _ => None,
        };
        let (axis, named) = (value("axis"), value("instance"));
        let loc = crate::variations::Location::from_request(axis, named);
        let has = |tag: &[u8; 4]| file.directory.tables.iter().any(|t| t.tag.0 == *tag);
        // CFF2 outlines are always written as CFF, at the default location
        // without a request (observed: LuaTeX embeds Cantarell VF as
        // `Cantarell-Regular`, CIDFontType0C).
        let cff2 = file.cff.is_none() && has(b"CFF2");
        if (loc.is_empty() && !cff2) || !has(b"fvar") {
            return Ok(None);
        }
        // TrueType (glyf) and CFF2 outlines.
        if file.cff.is_some() || !(has(b"glyf") || cff2) {
            return Ok(None);
        }
        let data = std::fs::read(path).map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let Some(fvar) = crate::variations::fvar(&data, index) else {
            return Ok(None);
        };
        for tag in crate::variations::ignored_axes(&fvar, &loc) {
            self.notes.push(format!(
                "axis {tag} of {} is ignored: axis names are read in lowercase \
                 (as lualatex reads them), and this axis has an uppercase tag",
                path.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            ));
        }
        let user =
            crate::variations::user_coords(&fvar, &loc, &|id| file.name(id).map(str::to_owned));
        let number = if request.mode == crate::request::Mode::Harf || loc.is_empty() {
            0
        } else {
            let key = format!("{}|{}", axis.unwrap_or(""), named.unwrap_or(""));
            let next = self.instance_numbers.len() as u32 + 1;
            *self.instance_numbers.entry(key).or_insert(next)
        };
        // A font of its own for each numbered request (the PDF writer
        // embeds one font per parsed file), the bytes shared.
        let harf = request.mode == crate::request::Mode::Harf;
        let mut bits: Vec<u64> = user.iter().map(|v| v.to_bits()).collect();
        bits.push(u64::from(harf));
        bits.push(u64::from(number));
        let key = (path.to_path_buf(), index, bits);
        let (parsed, bytes, variations) = match self.instances.get(&key) {
            Some(i) => i.clone(),
            None => {
                let same_place = self.instances.iter().find(|((p, i, b), _)| {
                    p == path && *i == index && b[..b.len() - 1] == key.2[..key.2.len() - 1]
                });
                let (parsed, bytes) = match same_place {
                    // A font of its own, the same metrics and bytes.
                    Some((_, (f, b, _))) => (Arc::new((**f).clone()), b.clone()),
                    None => {
                        // The TeX font from luaotfload's instance, the
                        // outlines embedded with every point rounded on
                        // its own.
                        let outlines = || {
                            crate::variations::instance(&data, index, &user, false, true)
                                .map(|i| i.bytes)
                        };
                        let two = self.spec_outlines && !harf && !cff2;
                        let (inst, rounded) = std::thread::scope(|s| {
                            // At the same time as the other one (if there
                            // are threads).
                            let t = (two && !cfg!(target_family = "wasm"))
                                .then(|| std::thread::Builder::new().spawn_scoped(s, outlines).ok())
                                .flatten();
                            let inst =
                                crate::variations::instance(&data, index, &user, harf, false);
                            let rounded = t
                                .map(|t| t.join().unwrap_or_else(|p| std::panic::resume_unwind(p)));
                            (inst, rounded)
                        });
                        let inst = inst?;
                        let mut parsed = OpenTypeFont::parse(&inst.bytes, 0)?;
                        parsed.fractional_advances = inst.fractional.map(Arc::new);
                        // Heights and depths from luaotfload's boxes.
                        if inst.boxes.is_some() {
                            parsed.glyf_bboxes = inst.boxes;
                        }
                        let b = match rounded {
                            Some(b) => b?,
                            None if two => outlines()?,
                            None => inst.bytes,
                        };
                        (Arc::new(parsed), Arc::new(b))
                    }
                };
                let variations: Vec<(String, f64)> = fvar
                    .axes
                    .iter()
                    .zip(&user)
                    .map(|(a, &v)| (a.tag.clone(), v))
                    .collect();
                let v = (parsed, bytes, variations);
                self.instances.insert(key, v.clone());
                v
            }
        };
        Ok(Some((
            parsed,
            Instance {
                data: bytes,
                variations,
                number,
            },
        )))
    }

    /// Embeds the specification's outlines for instances of variable
    /// TrueType fonts (see [`crate::variations::instance`]).
    pub fn set_spec_outlines(&mut self, on: bool) {
        self.spec_outlines = on;
    }

    /// The warnings about the requests loaded since the last call: what
    /// they ask that luaotfload ignores, and retex as well.
    pub fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    /// Whether the font that `raw` asks for at `tex_size` is a new one
    /// whose file lacks some of the features defined with `addfeature`, of
    /// which the last is number `last`: the font without its features, and
    /// the number of the last that the file has. The others have to be
    /// added with [`FontLoader::add_features`] (observed: not for a font in
    /// HarfBuzz mode).
    pub fn without_added(
        &mut self,
        raw: &str,
        tex_size: i32,
        last: u32,
    ) -> Result<Option<(Arc<LoadedFont>, u32)>, Error> {
        let mut found = self.locate(raw, tex_size)?;
        let has = self.added.get(&address(&found.file)).map_or(0, |a| a.0);
        if found.request.mode == crate::request::Mode::Harf
            || has >= last
            || self.fonts.contains_key(&found.key(tex_size))
        {
            return Ok(None);
        }
        found.request.mode = crate::request::Mode::Node;
        found.request.features.clear();
        self.make(found, tex_size).map(|f| Some((Arc::new(f), has)))
    }

    /// luaotfload's `fonts.handlers.otf.addfeature`: adds `steps`, in order
    /// of definition and up to definition number `last`, to the font file
    /// `file` (one of this loader's), for its fonts loaded afterwards whose
    /// request turns them on.
    ///
    /// A kern feature's pairs are added to the font's kerns (observed: in
    /// node mode summed with its own into one font kern, in base mode for
    /// the pairs it does not kern, in HarfBuzz mode none). The other types
    /// substitute glyphs in node mode (see [`crate::added`]).
    pub fn add_features(&mut self, file: &Arc<OpenTypeFont>, steps: Vec<AddedStep>, last: u32) {
        let added = self
            .added
            .entry(address(file))
            .or_insert_with(|| (0, AddedSteps::new(file)));
        added.0 = last;
        for step in steps {
            added.1.add(step);
        }
    }

    /// The added kerns that `request` turns on, by glyph pair of `font`.
    fn added_kerns(
        steps: &AddedSteps,
        font: &OpenTypeFont,
        request: &FontRequest,
    ) -> Option<Arc<HashMap<(u16, u16), i32>>> {
        if request.mode == crate::request::Mode::Harf {
            return None;
        }
        let mut out = HashMap::new();
        for (_, step) in steps.iter() {
            let AddedFeature::Kern(pairs) = &step.feature else {
                continue;
            };
            if step.on(request).is_none() {
                continue;
            }
            for (l, r, k) in pairs.iter() {
                if let (Some(l), Some(r)) = (l.glyph(font), r.glyph(font)) {
                    *out.entry((l, r)).or_insert(0) += k;
                }
            }
        }
        (!out.is_empty()).then(|| Arc::new(out))
    }

    /// luaotfload's `fonts.names.set_location_precedence`: the order in
    /// which fonts of the same name in different locations win ("system",
    /// "texmf", "local"; others are ignored). libertine, newtx, newpx,
    /// cochineal and XCharter put the TeX trees first.
    pub fn set_location_precedence(&mut self, names: &[String]) {
        self.precedence = names
            .iter()
            .filter_map(|n| match n.as_str() {
                "system" => Some(Location::System),
                "texmf" => Some(Location::Texmf),
                "local" => Some(Location::Local),
                _ => None,
            })
            .collect();
        self.ordered = None;
    }

    /// Finds a font file by file name: an existing path, else a kpathsea
    /// lookup as OpenType, then TrueType.
    pub fn find_file(&mut self, name: &str) -> Option<PathBuf> {
        let p = Path::new(name);
        if (p.is_absolute() || name.starts_with("./") || name.starts_with("../")) && p.is_file() {
            return Some(p.to_path_buf());
        }
        let mut k = self.kpse.borrow_mut();
        k.find_file(name, FileFormat::OpenType)
            .or_else(|| k.find_file(name, FileFormat::TrueType))
    }

    /// Resolves a request to a font: its file and its number in the file
    /// (for a collection). A font found by name is the member of the
    /// collection that has the name, whatever the subfont of the request
    /// (observed: `name:Noto Serif CJK SC(1)` is font 2 of
    /// `NotoSerifCJK-Regular.ttc`); a file is the member that the
    /// subfont selects, the first without one.
    pub fn resolve(&mut self, request: &FontRequest, size: i32) -> Result<(PathBuf, u32), Error> {
        let not_found = || Error::NotFound(request.raw.clone());
        let in_file = |p: PathBuf| {
            let index = request
                .subfont
                .as_deref()
                .map_or(0, |s| crate::names::subfont_index(&p, s));
            (p, index)
        };
        match &request.source {
            // A file not found through kpathsea may be one of the system
            // fonts that luaotfload indexes (observed for ~/.fonts).
            // A file name without a directory is first one of the indexed
            // font files, in their order of precedence (observed: the
            // system's `FontAwesome.otf` before the TeX tree's), then a file
            // kpathsea finds (in the document's directory, say).
            // `kpse:` and `path:` requests are kpathsea's and the file
            // system's first (observed: `kpse:FontAwesome.otf` is the TeX
            // tree's), then the index's, whatever the case of the name
            // (observed: `kpse:amiri-regular.ttf` is `Amiri-Regular.ttf`).
            FontSource::File(n)
                if ["kpse:", "path:"]
                    .iter()
                    .any(|p| request.raw.trim_start().starts_with(p)) =>
            {
                let harf = request.mode == crate::request::Mode::Harf;
                self.find_file(n)
                    .or_else(|| {
                        // Observed: not in mode=harf.
                        (!harf).then(|| self.find_bare_indexed_file(n)).flatten()
                    })
                    .map(in_file)
                    .ok_or_else(not_found)
            }
            FontSource::File(n) => match self.find_bare_indexed_file(n) {
                Some(p) => Ok(in_file(p)),
                None => match self.find_file(n) {
                    Some(p) => Ok(in_file(p)),
                    None => self.find_indexed_file(n).map(in_file).ok_or_else(not_found),
                },
            },
            FontSource::Any(n) => {
                match self.find_bare_indexed_file(n).or_else(|| self.find_file(n)) {
                    Some(p) => Ok(in_file(p)),
                    None => self.find_name(n, request, size).ok_or_else(not_found),
                }
            }
            // A name that is none of the indexed fonts' may be a file's
            // (observed: luaotfload finds `name:Arsenal-Regular.otf`).
            FontSource::Name(n) => match self.find_name(n, request, size) {
                Some(found) => Ok(found),
                None => self
                    .find_bare_indexed_file(n)
                    .or_else(|| self.find_file(n))
                    .map(in_file)
                    .ok_or_else(not_found),
            },
        }
    }

    fn find_name(
        &mut self,
        name: &str,
        request: &FontRequest,
        size: i32,
    ) -> Option<(PathBuf, u32)> {
        self.names()
            .lookup(name, request.style, size)
            .map(|e| (e.path.clone(), e.index))
    }

    /// The indexed font file named `name`, with or without its extension,
    /// when `name` has no directory. The case of the name counts only
    /// between files that differ in nothing else (observed: luaotfload
    /// finds `TeXGyreTermesX-Regular.otf` as `TexGyreTermesX-regular.otf`).
    fn find_bare_indexed_file(&mut self, name: &str) -> Option<PathBuf> {
        if name.contains('/') || name.contains('\\') {
            return None;
        }
        let entries = &self.names().entries;
        let is = |f: Option<&std::ffi::OsStr>, exact: bool| {
            f.and_then(|f| f.to_str()).is_some_and(|f| {
                if exact {
                    f == name
                } else {
                    f.eq_ignore_ascii_case(name)
                }
            })
        };
        [true, false].into_iter().find_map(|exact| {
            entries
                .iter()
                .filter(|e| maybe_named(&e.path, name))
                .find(|e| is(e.path.file_name(), exact) || is(e.path.file_stem(), exact))
                .map(|e| e.path.clone())
        })
    }

    /// The indexed font file named `name` (with its extension), in any
    /// case when none has the name's.
    fn find_indexed_file(&mut self, name: &str) -> Option<PathBuf> {
        let entries = &self.names().entries;
        let is = |e: &&crate::names::NameEntry, exact: bool| {
            e.path
                .file_name()
                .and_then(|f| f.to_str())
                .is_some_and(|f| {
                    if exact {
                        f == name
                    } else {
                        f.eq_ignore_ascii_case(name)
                    }
                })
        };
        [true, false]
            .into_iter()
            .find_map(|exact| {
                entries
                    .iter()
                    .filter(|e| maybe_named(&e.path, name))
                    .find(|e| is(e, exact))
            })
            .map(|e| e.path.clone())
    }

    /// The font name database, built on first use.
    fn names(&mut self) -> &NameDatabase {
        if self.names.is_none() {
            let mut k = self.kpse.borrow_mut();
            let dirs = name_dirs(&mut k);
            self.names = Some(NameDatabase::shared(dirs, k.cache_dir()));
        }
        if self.precedence == DEFAULT_PRECEDENCE {
            return self.names.get_or_insert_default();
        }
        if self.ordered.is_none() {
            let system = crate::fontconfig::font_dirs();
            let cwd = std::env::current_dir().ok();
            let precedence = &self.precedence;
            let rank = |p: &Path| {
                let at = if system.iter().any(|d| p.starts_with(d)) {
                    Location::System
                } else if p.is_relative() || cwd.as_ref().is_some_and(|c| p.starts_with(c)) {
                    Location::Local
                } else {
                    Location::Texmf
                };
                precedence
                    .iter()
                    .position(|&l| l == at)
                    .unwrap_or(precedence.len())
            };
            let base = self.names.get_or_insert_default();
            self.ordered = Some(base.reordered(rank));
        }
        self.ordered.get_or_insert_default()
    }

    /// Returns font number `index` of the file at `path`, parsing it on
    /// first use.
    pub fn file(&mut self, path: &Path, index: u32) -> Result<Arc<OpenTypeFont>, Error> {
        let key = (path.to_path_buf(), index);
        if let Some(f) = self.files.get(&key) {
            return Ok(f.clone());
        }
        let f = Arc::new(read_font_file(path, index)?);
        self.files.insert(key, f.clone());
        Ok(f)
    }

    /// The font file, or instance, that the request string `raw` asks for
    /// at `tex_size`.
    fn locate(&mut self, raw: &str, tex_size: i32) -> Result<Located, Error> {
        let request = FontRequest::parse(raw)?;
        let (path, index) = self.resolve(&request, tex_size)?;
        let file = self.file(&path, index)?;
        let (file, instance) = match self.instance_for(&path, index, &file, &request)? {
            Some((f, i)) => (f, Some(i)),
            None => (file, None),
        };
        Ok(Located {
            request,
            path,
            index,
            file,
            instance,
        })
    }

    /// The font of a located request, with the features added to its file.
    fn make(&self, found: Located, tex_size: i32) -> Result<LoadedFont, Error> {
        let Located {
            request,
            path,
            index,
            file,
            instance,
        } = found;
        let tex = TexFont::new(&file, &request, path, tex_size)?;
        let mut shaper = Shaper::new(&file, &request);
        if let Some((_, steps)) = self.added.get(&address(&file)) {
            shaper.added_kerns = Self::added_kerns(steps, &file, &request);
            shaper.added_gsub = crate::added::compile(steps, &file, &request);
            shaper.uses_context |= shaper.added_gsub.as_ref().is_some_and(|a| a.uses_context());
        }
        Ok(LoadedFont {
            file,
            request,
            tex,
            shaper,
            harf: std::sync::OnceLock::new(),
            index,
            instance,
        })
    }

    /// Loads the font for the request string `raw` at `tex_size` (scaled
    /// points, or `-s` for `scaled s`), as `\font` would.
    pub fn load(&mut self, raw: &str, tex_size: i32) -> Result<Arc<LoadedFont>, Error> {
        let found = self.locate(raw, tex_size)?;
        let key = found.key(tex_size);
        if let Some(f) = self.fonts.get(&key) {
            return Ok(f.clone());
        }
        let loaded = Arc::new(self.make(found, tex_size)?);
        self.fonts.insert(key, loaded.clone());
        Ok(loaded)
    }
}

/// A font request with the file, or instance, that it asks for.
struct Located {
    request: FontRequest,
    path: PathBuf,
    index: u32,
    file: Arc<OpenTypeFont>,
    instance: Option<Instance>,
}

impl Located {
    /// The key of the font at `tex_size` in [`FontLoader::fonts`].
    fn key(&self, tex_size: i32) -> FontKey {
        let size = crate::texfont::resolve_size(&self.file, tex_size);
        (
            self.path.clone(),
            self.index,
            self.request.share_key(),
            size,
        )
    }
}

/// A font's file, its number there, its request and its size.
type FontKey = (PathBuf, u32, String, i32);

/// The address of a font file, which the loader keeps.
fn address(file: &Arc<OpenTypeFont>) -> usize {
    Arc::as_ptr(file) as usize
}

/// Whether the file name of `path`, in any case, is `name` or starts with
/// `name` and a dot: a quick test before those that take paths apart, for
/// the thousands of indexed fonts.
fn maybe_named(path: &Path, name: &str) -> bool {
    let path = path.as_os_str().as_encoded_bytes();
    let start = path
        .iter()
        .rposition(|&b| std::path::is_separator(char::from(b)))
        .map_or(0, |i| i + 1);
    let file = &path[start..];
    file.get(..name.len())
        .is_some_and(|f| f.eq_ignore_ascii_case(name.as_bytes()))
        && file.get(name.len()).is_none_or(|&b| b == b'.')
}

/// The directories the font name database indexes, in luaotfload's
/// default order of precedence (`location-precedence`, "system,texmf"):
/// the system font directories luaotfload indexes, then the OpenType and
/// TrueType search paths (the TeX trees). A user's own font directories
/// come first: luaotfload takes `EB Garamond` from `~/.fonts` rather than
/// from the TeX tree (observed). Observed with TeX Live 2026: `FontAwesome`
/// (any request but `kpse:`), `DejaVu Sans` and `Noto Serif` are the
/// system's when the TeX tree has other files of the same names.
pub fn name_dirs(k: &mut retex_kpath::Kpathsea) -> Vec<PathBuf> {
    let mut elts = k.search_path(FileFormat::OpenType).to_vec();
    elts.extend_from_slice(k.search_path(FileFormat::TrueType));
    let mut dirs: Vec<PathBuf> = elts
        .iter()
        .map(|e| PathBuf::from(e.trim_start_matches("!!").trim_end_matches('/')))
        .collect();
    let home =
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let mut user = Vec::new();
    let mut system = Vec::new();
    for d in crate::fontconfig::font_dirs() {
        // Observed: luaotfload does not index fontconfig's directories in a
        // TeX tree (Debian's `/usr/share/texmf/fonts/opentype/public/lm`),
        // which TeX Live 2026 does not search; TeX Live 2025's Debian
        // packages search them as part of the tree.
        if d.components().any(|c| {
            c.as_os_str()
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("texmf")
        }) {
            continue;
        }
        if home.as_ref().is_some_and(|h| d.starts_with(h)) {
            user.push(d);
        } else {
            system.push(d);
        }
    }
    // A search path element in a system font directory (`$OSFONTDIR//`)
    // is one of them.
    dirs.retain(|e| !system.iter().chain(&user).any(|d| e.starts_with(d)));
    let mut out = Vec::new();
    // Observed with luaotfload: the user's font directories come first on
    // Unix, but `C:\Windows\Fonts` comes before the user's
    // `%LOCALAPPDATA%\Microsoft\Windows\Fonts` on Windows (#87).
    if cfg!(windows) {
        out.append(&mut system);
        out.append(&mut user);
    } else {
        out.append(&mut user);
        out.append(&mut system);
    }
    out.append(&mut dirs);
    out
}
