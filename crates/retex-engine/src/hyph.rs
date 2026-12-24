//! Language data: `\patterns`, `\hyphenation`, `\hjcode` and the
//! per-language hyphen characters (LuaTeX manual §5.4–§5.8), stored per
//! `\language` with `retex-hyph`.

use crate::Engine;
use crate::primitives_gen::assign_int as ip;
use retex_hyph::Language;

/// `hyph_data` modifiers.
#[allow(missing_docs)]
pub mod codes {
    pub const HYPHENATION: u32 = 0;
    pub const PATTERNS: u32 = 1;
    pub const PRE_HYPHEN_CHAR: u32 = 2;
    pub const POST_HYPHEN_CHAR: u32 = 3;
    pub const PRE_EX_HYPHEN_CHAR: u32 = 4;
    pub const POST_EX_HYPHEN_CHAR: u32 = 5;
    pub const HYPHENATION_MIN: u32 = 6;
    pub const HJCODE: u32 = 7;
}

/// The largest language number.
pub const MAX_LANGUAGE: i32 = 16383;

/// A language of the language table, read from the format on first use:
/// a pdflatex format holds every language of TeX Live, of which a document
/// uses one or two, and building them all took a quarter of a second each
/// run.
#[derive(Clone, Default)]
pub struct LangSlot {
    /// The serialized language from the format, until it is built.
    raw: Option<std::rc::Rc<[u8]>>,
    lang: std::cell::OnceCell<Language>,
}

impl LangSlot {
    /// A slot holding `l`.
    pub fn new(l: Language) -> LangSlot {
        LangSlot {
            raw: None,
            lang: std::cell::OnceCell::from(l),
        }
    }

    /// A slot for serialized language `bytes`, checked but not built.
    pub fn from_bytes(bytes: &[u8]) -> Result<LangSlot, retex_hyph::Error> {
        retex_hyph::LanguageView::new(bytes)?;
        Ok(LangSlot {
            raw: Some(std::rc::Rc::from(bytes)),
            lang: std::cell::OnceCell::new(),
        })
    }

    /// The language, built on first use.
    pub fn get(&self) -> &Language {
        self.lang.get_or_init(|| {
            self.raw
                .as_deref()
                .and_then(|b| Language::from_bytes(b).ok())
                .unwrap_or_default()
        })
    }

    /// The language, to change it.
    pub fn get_mut(&mut self) -> &mut Language {
        self.get();
        self.raw = None;
        self.lang.get_mut().expect("built")
    }

    /// The serialized language (the format's bytes when it was not built).
    pub fn to_bytes(&self) -> Vec<u8> {
        match (&self.raw, self.lang.get()) {
            (Some(raw), None) => raw.to_vec(),
            _ => self.get().to_bytes(),
        }
    }
}

impl Engine {
    /// The current language number (`\language`, clamped as LuaTeX does).
    pub(crate) fn cur_lang(&self) -> u32 {
        let l = self.eqtb.int(ip::LANGUAGE);
        if (0..=MAX_LANGUAGE).contains(&l) {
            l as u32
        } else {
            0
        }
    }

    /// Language `n`, created on first use.
    pub fn language_mut(&mut self, n: u32) -> &mut Language {
        let i = n as usize;
        if self.languages.len() <= i {
            self.languages.resize_with(i + 1, || None);
        }
        self.languages[i]
            .get_or_insert_with(|| LangSlot::new(Language::new()))
            .get_mut()
    }

    /// Language `n`, if it exists.
    pub fn language(&self, n: u32) -> Option<&Language> {
        self.languages
            .get(n as usize)
            .and_then(Option::as_ref)
            .map(LangSlot::get)
    }

    /// Initializes a language's hj codes from the current `\lccode`s, as
    /// `\savinghyphcodes > 0` requests when patterns are loaded.
    fn save_hyph_codes(&mut self, n: u32) {
        if self.eqtb.int(ip::SAVINGHYPHCODES) <= 0 {
            return;
        }
        if self.language(n).is_some_and(Language::has_hj_codes) {
            return;
        }
        let codes: Vec<(u32, u32)> = self
            .eqtb
            .lc
            .explicit()
            .filter(|(_, v, _)| *v > 0)
            .map(|(c, v, _)| (c, v as u32))
            .collect();
        self.language_mut(n).init_hj_codes(codes);
    }

    /// The text of a braced argument as a string (for `\patterns` and
    /// `\hyphenation`).
    fn scan_hyph_text(&mut self, patterns: bool) -> String {
        let toks = self.scan_toks_expanded();
        if self.pdftex {
            // The pdfTeX identity prints the codes 128-255 in ^^ notation:
            // the characters are taken from the tokens instead, as codes
            // (an 8-bit pattern's "é" is the T1 code 0xE9).
            let mut out = String::new();
            for (i, t) in toks.iter().enumerate() {
                if t.is_cs() {
                    let s = self.print_to_string(|e| e.show_token_list(&toks, i, i + 1, i64::MAX));
                    out.push_str(&String::from_utf8_lossy(&s));
                } else {
                    // TeX stores the letters of patterns by their \lccode
                    // (ruhyphen's KOI8-R patterns become T2A through the
                    // \lccodes of the KOI8 bytes).
                    let mut c = t.chr();
                    if patterns && !((0x30..=0x39).contains(&c) || c == 0x2e || c == 0x20) {
                        let lc = self.eqtb.lc.get(c);
                        if lc > 0 {
                            c = lc as u32;
                        }
                    }
                    if let Some(c) = char::from_u32(c) {
                        out.push(c);
                    }
                }
            }
            return out;
        }
        let s = self.print_to_string(|e| e.show_token_list(&toks, 0, toks.len(), i64::MAX));
        String::from_utf8_lossy(&s).into_owned()
    }

    /// Executes a `hyph_data` command.
    pub(crate) fn hyph_data(&mut self, _global: bool) {
        let lang = self.cur_lang();
        match self.cur_chr {
            codes::PATTERNS => {
                let text = self.scan_hyph_text(true);
                self.save_hyph_codes(lang);
                self.language_mut(lang).add_patterns(&text);
            }
            codes::HYPHENATION => {
                let text = self.scan_hyph_text(false);
                let r = if self.language(lang).is_some_and(Language::has_hj_codes) {
                    self.language_mut(lang).add_exceptions(&text)
                } else {
                    let lc = self.eqtb.lc.clone();
                    self.language_mut(lang)
                        .add_exceptions_with(&text, &|c| lc.get(c).max(0) as u32)
                };
                if r.is_err() {
                    self.print_err("exception syntax error");
                    self.help(&[]);
                    self.error();
                }
            }
            codes::HJCODE => {
                self.scan_char_num();
                let c = self.cur_val as u32;
                self.scan_optional_equals();
                self.scan_int();
                let v = self.cur_val.max(0) as u32;
                self.language_mut(lang).set_hj_code(c, v);
            }
            code => {
                self.scan_optional_equals();
                self.scan_int();
                let v = self.cur_val;
                let s = &mut self.language_mut(lang).settings;
                match code {
                    codes::PRE_HYPHEN_CHAR => s.pre_hyphen_char = v,
                    codes::POST_HYPHEN_CHAR => s.post_hyphen_char = v,
                    codes::PRE_EX_HYPHEN_CHAR => s.pre_ex_hyphen_char = v,
                    codes::POST_EX_HYPHEN_CHAR => s.post_ex_hyphen_char = v,
                    _ => s.hyphenation_min = v,
                }
            }
        }
    }
}
