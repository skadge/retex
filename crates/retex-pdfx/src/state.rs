//! The graphics state of a content stream, as the checks, the black
//! overprint and the flattening follow it (ISO 32000-1, §8.4 and §9.3).
//!
//! [`Interpreter::step`] applies the operators that change the state: the
//! saved states, the transformation, the line width and the overprint, the
//! path being built and the text state. What an operator paints, and the
//! colours, are left to each user, which keeps what else it needs in the
//! state's `own` part, saved and restored with the rest.

use retex_pdf_reader::matrix::{IDENTITY, Matrix, apply, concat};
use retex_pdf_reader::{Dict, Object};

use crate::boxes::Rect;
use crate::content::Token;
use crate::table::Table;

/// Overprint as a graphics state sets it: stroking (`OP`), filling
/// (`op`) and the mode (`OPM`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Overprint {
    pub stroke: bool,
    pub fill: bool,
    /// Overprint mode 1: zero CMYK components leave the inks below.
    pub mode1: bool,
}

impl Overprint {
    /// Applies the entries of graphics state dictionary `d`.
    pub fn set(&mut self, d: &Dict) {
        let b = |k: &[u8]| match d.get(k) {
            Some(Object::Bool(b)) => Some(*b),
            _ => None,
        };
        if let Some(v) = b(b"OP") {
            self.stroke = v;
            self.fill = v;
        }
        if let Some(v) = b(b"op") {
            self.fill = v;
        }
        if let Some(m) = d.get(b"OPM").and_then(Object::as_i64) {
            self.mode1 = m == 1;
        }
    }
}

/// The text state.
#[derive(Clone, Debug)]
pub struct Text {
    /// The font's object.
    pub font: Option<u32>,
    pub size: f64,
    pub char_spacing: f64,
    pub word_spacing: f64,
    /// The horizontal scale (1: 100%).
    pub scale: f64,
    pub leading: f64,
    pub rise: f64,
    /// The rendering mode.
    pub render: i64,
}

/// The graphics state; `own`: what its user adds.
#[derive(Clone, Debug)]
pub struct State<S> {
    pub ctm: Matrix,
    pub line_width: f64,
    pub overprint: Overprint,
    pub text: Text,
    pub own: S,
}

impl<S> State<S> {
    /// The state at the start of a page.
    pub fn new(own: S) -> State<S> {
        State {
            ctm: IDENTITY,
            line_width: 1.0,
            overprint: Overprint::default(),
            text: Text {
                font: None,
                size: 0.0,
                char_spacing: 0.0,
                word_spacing: 0.0,
                scale: 1.0,
                leading: 0.0,
                rise: 0.0,
                render: 0,
            },
            own,
        }
    }

    /// The width of lines as drawn.
    pub fn drawn_line_width(&self) -> f64 {
        let m = &self.ctm;
        self.line_width * (m[0] * m[3] - m[1] * m[2]).abs().sqrt()
    }
}

/// The path being built.
#[derive(Clone, Debug)]
pub struct Path {
    /// The box of its points, transformed; `None`: no path.
    pub bbox: Option<Rect>,
    /// Whether it is only rectangles (`re`).
    pub rects_only: bool,
    /// The shortest side of its rectangles, as drawn.
    pub thinnest: f64,
}

impl Path {
    const EMPTY: Path = Path {
        bbox: None,
        rects_only: true,
        thinnest: f64::MAX,
    };

    fn add(&mut self, ctm: Matrix, x: f64, y: f64) {
        let (x, y) = apply(ctm, x, y);
        let r = self.bbox.get_or_insert([x, y, x, y]);
        r[0] = r[0].min(x);
        r[1] = r[1].min(y);
        r[2] = r[2].max(x);
        r[3] = r[3].max(y);
    }
}

/// What an operator that ends a path does with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Painting {
    pub fills: bool,
    pub strokes: bool,
}

/// What path-painting operator `op` does; `None` for other operators.
pub fn painting(op: &[u8]) -> Option<Painting> {
    let (fills, strokes) = match op {
        b"f" | b"F" | b"f*" => (true, false),
        b"B" | b"B*" | b"b" | b"b*" => (true, true),
        b"S" | b"s" => (false, true),
        b"n" => (false, false),
        _ => return None,
    };
    Some(Painting { fills, strokes })
}

/// The state while a content stream is read.
pub struct Interpreter<S> {
    pub gs: State<S>,
    stack: Vec<State<S>>,
    pub path: Path,
    /// The text matrix.
    pub tm: Matrix,
    /// The text line matrix.
    tlm: Matrix,
}

impl<S: Clone> Interpreter<S> {
    /// An interpreter that starts from `gs`.
    pub fn new(gs: State<S>) -> Interpreter<S> {
        Interpreter {
            gs,
            stack: Vec::new(),
            path: Path::EMPTY,
            tm: IDENTITY,
            tlm: IDENTITY,
        }
    }

    /// Whether no state is saved (no `q` is open).
    pub fn top_level(&self) -> bool {
        self.stack.is_empty()
    }

    /// The path, which ends here.
    pub fn take_path(&mut self) -> Path {
        std::mem::replace(&mut self.path, Path::EMPTY)
    }

    /// Applies operator `op` to the state, if it changes it. `operands`
    /// are its operands, `nums` the same as numbers (empty if some are
    /// not), `res` the resources. The operators that end a path leave it
    /// to the caller ([`take_path`](Self::take_path)).
    pub fn step(
        &mut self,
        t: &Table,
        res: Option<&Dict>,
        op: &[u8],
        operands: &[Token],
        nums: &[f64],
    ) {
        let gs = &mut self.gs;
        match (op, nums) {
            (b"q", _) => self.stack.push(gs.clone()),
            (b"Q", _) => {
                if let Some(s) = self.stack.pop() {
                    *gs = s;
                }
            }
            (b"cm", &[a, b, c, d, e, f]) => gs.ctm = concat([a, b, c, d, e, f], gs.ctm),
            (b"w", &[w]) => gs.line_width = w,
            (b"gs", _) => {
                if let Some(d) = ext_gstate(t, res, operands) {
                    gs.overprint.set(d);
                    if let Some(w) = d.get(b"LW").and_then(Object::as_f64) {
                        gs.line_width = w;
                    }
                    if let Some(Object::Array(f)) = d.get(b"Font").and_then(|f| t.resolve(f))
                        && let [Object::Ref(n, _), size] = f.as_slice()
                    {
                        gs.text.font = Some(*n);
                        gs.text.size = size.as_f64().unwrap_or(0.0);
                    }
                }
            }
            (b"m" | b"l", &[_, _]) | (b"c", &[_, _, _, _, _, _]) | (b"v" | b"y", &[_, _, _, _]) => {
                if op != b"m" {
                    self.path.rects_only = false;
                }
                for p in nums.chunks_exact(2) {
                    self.path.add(gs.ctm, p[0], p[1]);
                }
            }
            (b"re", &[x, y, w, h]) => {
                // The four corners: under a rotation, two opposite ones
                // do not give the box.
                for (x, y) in [(x, y), (x + w, y), (x, y + h), (x + w, y + h)] {
                    self.path.add(gs.ctm, x, y);
                }
                let m = &gs.ctm;
                let w = w.abs() * (m[0] * m[0] + m[1] * m[1]).sqrt();
                let h = h.abs() * (m[2] * m[2] + m[3] * m[3]).sqrt();
                self.path.thinnest = self.path.thinnest.min(w.min(h));
            }
            (b"BT", _) => (self.tm, self.tlm) = (IDENTITY, IDENTITY),
            (b"Tf", _) => {
                if let [Token::Operand(font), Token::Operand(size)] = operands {
                    gs.text.size = size.as_f64().unwrap_or(0.0);
                    gs.text.font = match resource(t, res, b"Font", font) {
                        Some(Object::Ref(n, _)) => Some(*n),
                        _ => None,
                    };
                }
            }
            (b"Tc", &[v]) => gs.text.char_spacing = v,
            (b"Tw", &[v]) => gs.text.word_spacing = v,
            (b"Tz", &[v]) => gs.text.scale = v / 100.0,
            (b"TL", &[v]) => gs.text.leading = v,
            (b"Ts", &[v]) => gs.text.rise = v,
            (b"Tr", &[v]) => gs.text.render = v as i64,
            (b"Td" | b"TD", &[x, y]) => {
                if op == b"TD" {
                    gs.text.leading = -y;
                }
                self.next_line(x, y);
            }
            (b"Tm", &[a, b, c, d, e, f]) => {
                self.tlm = [a, b, c, d, e, f];
                self.tm = self.tlm;
            }
            // `'` and `"` show their text on the next line, `"` with the
            // word and character spacing it gives.
            (b"T*" | b"'" | b"\"", _) => {
                if let (b"\"", [Token::Operand(word), Token::Operand(char), _]) = (op, operands)
                    && let (Some(word), Some(char)) = (word.as_f64(), char.as_f64())
                {
                    gs.text.word_spacing = word;
                    gs.text.char_spacing = char;
                }
                let y = -gs.text.leading;
                self.next_line(0.0, y);
            }
            _ => {}
        }
    }

    /// Moves to the start of a line (`x`, `y`) from the start of this one.
    fn next_line(&mut self, x: f64, y: f64) {
        self.tlm = concat([1.0, 0.0, 0.0, 1.0, x, y], self.tlm);
        self.tm = self.tlm;
    }
}

/// The resource of kind `kind` (`Font`, `XObject`…) that name `key` stands
/// for in resources `res`, as it is written there.
pub fn resource<'a>(
    t: &'a Table,
    res: Option<&'a Dict>,
    kind: &[u8],
    key: &Object,
) -> Option<&'a Object> {
    let Object::Name(key) = key else { return None };
    t.dict(res?.get(kind)?)?.get(key)
}

/// The graphics state dictionary that the operands of `gs` name.
pub fn ext_gstate<'a>(t: &'a Table, res: Option<&'a Dict>, operands: &[Token]) -> Option<&'a Dict> {
    let Some(Token::Operand(key)) = operands.last() else {
        return None;
    };
    t.dict(resource(t, res, b"ExtGState", key)?)
}

/// The object of the XObject that the operands of `Do` name.
pub fn xobject(t: &Table, res: Option<&Dict>, operands: &[Token]) -> Option<u32> {
    let Some(Token::Operand(key)) = operands.last() else {
        return None;
    };
    match resource(t, res, b"XObject", key)? {
        Object::Ref(n, _) => Some(*n),
        _ => None,
    }
}

/// The `Matrix` of form or pattern `dict`, if it has a valid one.
pub fn form_matrix(t: &Table, dict: &Dict) -> Option<Matrix> {
    let Object::Array(m) = t.resolve(dict.get(b"Matrix")?)? else {
        return None;
    };
    let m: Option<Vec<f64>> = m.iter().map(Object::as_f64).collect();
    m?.try_into().ok()
}
