//! PDF functions (sampled, exponential, stitching, PostScript calculator)
//! for shadings and colour spaces.

use retex_pdf_reader::PdfFile;
use retex_pdf_reader::object::{Dict, Object};

use crate::{num, nums};

/// A parsed function.
#[derive(Clone, Debug)]
pub enum Function {
    /// Type 0: samples on a grid (one input only).
    Sampled {
        domain: [f64; 2],
        encode: [f64; 2],
        decode: Vec<f64>,
        size: usize,
        outputs: usize,
        samples: Vec<f64>,
    },
    /// Type 2: `C0 + x^N (C1 - C0)`.
    Exponential {
        domain: [f64; 2],
        c0: Vec<f64>,
        c1: Vec<f64>,
        n: f64,
    },
    /// Type 3: functions over subdomains.
    Stitching {
        domain: [f64; 2],
        functions: Vec<Function>,
        bounds: Vec<f64>,
        encode: Vec<f64>,
    },
    /// Type 4: a PostScript calculator program.
    Calculator {
        domain: Vec<f64>,
        range: Vec<f64>,
        program: Vec<PsOp>,
    },
    /// Several one-output functions (an array of functions).
    Array(Vec<Function>),
}

/// An operation of a type 4 program.
#[derive(Clone, Debug)]
pub enum PsOp {
    /// A number.
    Num(f64),
    /// An operator.
    Op(String),
    /// `{…} if` or `{…} {…} ifelse`.
    If(Vec<PsOp>, Option<Vec<PsOp>>),
}

impl Function {
    /// Reads the function object `o` (a dictionary, a stream or an array).
    pub fn parse(pdf: &PdfFile, o: &Object) -> Option<Function> {
        let o = match o {
            Object::Ref(..) => pdf.resolve(o)?.as_ref().clone(),
            o => o.clone(),
        };
        if let Object::Array(a) = &o {
            return Some(Function::Array(
                a.iter()
                    .map(|f| Function::parse(pdf, f))
                    .collect::<Option<_>>()?,
            ));
        }
        let (dict, data): (Dict, Option<Vec<u8>>) = match &o {
            Object::Dict(d) => (d.clone(), None),
            Object::Stream(s) => (s.dict.clone(), pdf.decode_stream(s).ok()),
            _ => return None,
        };
        let get = |k: &[u8]| {
            dict.get(k).and_then(|v| match v {
                Object::Ref(..) => pdf.resolve(v).map(|r| r.as_ref().clone()),
                v => Some(v.clone()),
            })
        };
        let arr = |k: &[u8]| get(k).map(|v| nums(&v)).unwrap_or_default();
        let domain2 = |d: &[f64]| {
            [
                d.first().copied().unwrap_or(0.0),
                d.get(1).copied().unwrap_or(1.0),
            ]
        };
        match get(b"FunctionType").and_then(|v| v.as_i64())? {
            0 => {
                let domain = domain2(&arr(b"Domain"));
                let size = arr(b"Size").first().copied().unwrap_or(2.0).max(1.0) as usize;
                let range = arr(b"Range");
                let outputs = range.len() / 2;
                let bps = get(b"BitsPerSample").and_then(|v| v.as_i64()).unwrap_or(8) as u32;
                let encode = {
                    let e = arr(b"Encode");
                    if e.len() >= 2 {
                        [e[0], e[1]]
                    } else {
                        [0.0, size as f64 - 1.0]
                    }
                };
                let decode = {
                    let d = arr(b"Decode");
                    if d.len() >= 2 * outputs {
                        d
                    } else {
                        range.clone()
                    }
                };
                let data = data?;
                // The sizes the specification allows, and a sample table
                // of a sane size (a damaged file's /Size is not trusted).
                if !matches!(bps, 1 | 2 | 4 | 8 | 12 | 16 | 24 | 32)
                    || size.saturating_mul(outputs) > 1 << 16
                {
                    return None;
                }
                let max = ((1u64 << bps) - 1) as f64;
                let mut samples = Vec::with_capacity(size * outputs);
                let mut bit = 0usize;
                for _ in 0..size * outputs {
                    let mut v = 0u64;
                    for _ in 0..bps {
                        let byte = data.get(bit / 8).copied().unwrap_or(0);
                        v = v << 1 | u64::from(byte >> (7 - bit % 8) & 1);
                        bit += 1;
                    }
                    samples.push(v as f64 / max);
                }
                Some(Function::Sampled {
                    domain,
                    encode,
                    decode,
                    size,
                    outputs,
                    samples,
                })
            }
            2 => {
                let c0 = get(b"C0").map(|v| nums(&v)).unwrap_or_else(|| vec![0.0]);
                let c1 = get(b"C1").map(|v| nums(&v)).unwrap_or_else(|| vec![1.0]);
                Some(Function::Exponential {
                    domain: domain2(&arr(b"Domain")),
                    c0,
                    c1,
                    n: get(b"N").as_ref().and_then(num).unwrap_or(1.0),
                })
            }
            3 => {
                let Some(Object::Array(fs)) = get(b"Functions") else {
                    return None;
                };
                Some(Function::Stitching {
                    domain: domain2(&arr(b"Domain")),
                    functions: fs
                        .iter()
                        .map(|f| Function::parse(pdf, f))
                        .collect::<Option<_>>()?,
                    bounds: arr(b"Bounds"),
                    encode: arr(b"Encode"),
                })
            }
            4 => {
                let text = data?;
                let mut pos = 0;
                let program = ps_block(&text, &mut pos)?;
                Some(Function::Calculator {
                    domain: arr(b"Domain"),
                    range: arr(b"Range"),
                    program,
                })
            }
            _ => None,
        }
    }

    /// The outputs for the inputs `x`.
    pub fn eval(&self, x: &[f64]) -> Vec<f64> {
        let x0 = x.first().copied().unwrap_or(0.0);
        let clip = |v: f64, d: [f64; 2]| v.clamp(d[0].min(d[1]), d[0].max(d[1]));
        match self {
            Function::Sampled {
                domain,
                encode,
                decode,
                size,
                outputs,
                samples,
            } => {
                let v = clip(x0, *domain);
                let e = encode[0]
                    + (v - domain[0]) * (encode[1] - encode[0])
                        / (domain[1] - domain[0]).max(1e-12);
                let e = e.clamp(0.0, *size as f64 - 1.0);
                let i0 = e.floor() as usize;
                let i1 = (i0 + 1).min(size - 1);
                let f = e - i0 as f64;
                (0..*outputs)
                    .map(|j| {
                        let a = samples.get(i0 * outputs + j).copied().unwrap_or(0.0);
                        let b = samples.get(i1 * outputs + j).copied().unwrap_or(0.0);
                        let s = a + (b - a) * f;
                        let d0 = decode.get(2 * j).copied().unwrap_or(0.0);
                        let d1 = decode.get(2 * j + 1).copied().unwrap_or(1.0);
                        d0 + s * (d1 - d0)
                    })
                    .collect()
            }
            Function::Exponential { domain, c0, c1, n } => {
                let v = clip(x0, *domain);
                let p = v.powf(*n);
                c0.iter().zip(c1).map(|(a, b)| a + p * (b - a)).collect()
            }
            Function::Stitching {
                domain,
                functions,
                bounds,
                encode,
            } => {
                let v = clip(x0, *domain);
                let k = bounds
                    .iter()
                    .take_while(|&&b| v >= b)
                    .count()
                    .min(functions.len().saturating_sub(1));
                let lo = if k == 0 { domain[0] } else { bounds[k - 1] };
                let hi = bounds.get(k).copied().unwrap_or(domain[1]);
                let e0 = encode.get(2 * k).copied().unwrap_or(0.0);
                let e1 = encode.get(2 * k + 1).copied().unwrap_or(1.0);
                let t = if hi > lo {
                    e0 + (v - lo) * (e1 - e0) / (hi - lo)
                } else {
                    e0
                };
                functions.get(k).map(|f| f.eval(&[t])).unwrap_or_default()
            }
            Function::Calculator {
                domain,
                range,
                program,
            } => {
                let mut stack: Vec<f64> = x
                    .iter()
                    .enumerate()
                    .map(|(i, &v)| {
                        let d = [
                            domain.get(2 * i).copied().unwrap_or(0.0),
                            domain.get(2 * i + 1).copied().unwrap_or(1.0),
                        ];
                        clip(v, d)
                    })
                    .collect();
                run_ps(program, &mut stack);
                let n = range.len() / 2;
                let start = stack.len().saturating_sub(n);
                stack[start..]
                    .iter()
                    .enumerate()
                    .map(|(i, &v)| clip(v, [range[2 * i], range[2 * i + 1]]))
                    .collect()
            }
            Function::Array(fs) => fs.iter().flat_map(|f| f.eval(x)).collect(),
        }
    }

    /// Gradient stops over `[t0, t1]`: exact for exponential functions
    /// with `N = 1` and for stitching functions made of them, sampled
    /// otherwise. Offsets are from 0 to 1.
    pub fn stops(&self, t0: f64, t1: f64) -> Vec<(f64, Vec<f64>)> {
        let mut ts = Vec::new();
        self.breakpoints(t0, t1, &mut ts);
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        let span = if (t1 - t0).abs() < 1e-12 {
            1.0
        } else {
            t1 - t0
        };
        ts.into_iter()
            .map(|t| (((t - t0) / span).clamp(0.0, 1.0), self.eval(&[t])))
            .collect()
    }

    fn breakpoints(&self, t0: f64, t1: f64, out: &mut Vec<f64>) {
        let (lo, hi) = (t0.min(t1), t0.max(t1));
        match self {
            Function::Exponential { n, .. } if (*n - 1.0).abs() < 1e-9 => out.extend([t0, t1]),
            Function::Stitching {
                domain,
                functions,
                bounds,
                encode,
            } if functions.len() == bounds.len() + 1 => {
                out.extend([t0, t1]);
                for k in 0..functions.len() {
                    let a = if k == 0 { domain[0] } else { bounds[k - 1] };
                    let b = bounds.get(k).copied().unwrap_or(domain[1]);
                    let (a2, b2) = (a.max(lo), b.min(hi));
                    if a2 > b2 {
                        continue;
                    }
                    let e0 = encode.get(2 * k).copied().unwrap_or(0.0);
                    let e1 = encode.get(2 * k + 1).copied().unwrap_or(1.0);
                    let map = |t: f64| {
                        if b > a {
                            e0 + (t - a) * (e1 - e0) / (b - a)
                        } else {
                            e0
                        }
                    };
                    let unmap = |e: f64| {
                        if (e1 - e0).abs() > 1e-12 {
                            a + (e - e0) * (b - a) / (e1 - e0)
                        } else {
                            a
                        }
                    };
                    let mut inner = Vec::new();
                    functions[k].breakpoints(map(a2), map(b2), &mut inner);
                    // Equal bounds make a sharp step: both sides' colours.
                    out.push(a2);
                    out.push(b2);
                    out.extend(
                        inner
                            .into_iter()
                            .map(unmap)
                            .filter(|t| *t >= a2 && *t <= b2),
                    );
                }
            }
            _ => {
                for i in 0..=32 {
                    out.push(t0 + (t1 - t0) * f64::from(i) / 32.0);
                }
            }
        }
    }
}

fn ps_block(text: &[u8], pos: &mut usize) -> Option<Vec<PsOp>> {
    while *pos < text.len() && text[*pos] != b'{' {
        *pos += 1;
    }
    *pos += 1;
    let mut ops = Vec::new();
    let mut pending: Vec<Vec<PsOp>> = Vec::new();
    loop {
        while *pos < text.len() && text[*pos].is_ascii_whitespace() {
            *pos += 1;
        }
        let c = *text.get(*pos)?;
        if c == b'}' {
            *pos += 1;
            return Some(ops);
        }
        if c == b'{' {
            pending.push(ps_block(text, pos)?);
            continue;
        }
        let start = *pos;
        while *pos < text.len()
            && !text[*pos].is_ascii_whitespace()
            && !matches!(text[*pos], b'{' | b'}')
        {
            *pos += 1;
        }
        let tok = std::str::from_utf8(&text[start..*pos]).ok()?;
        match tok {
            "if" => {
                let a = pending.pop()?;
                ops.push(PsOp::If(a, None));
            }
            "ifelse" => {
                let b = pending.pop()?;
                let a = pending.pop()?;
                ops.push(PsOp::If(a, Some(b)));
            }
            t => match t.parse::<f64>() {
                Ok(v) => ops.push(PsOp::Num(v)),
                Err(_) => ops.push(PsOp::Op(t.to_owned())),
            },
        }
    }
}

fn run_ps(program: &[PsOp], st: &mut Vec<f64>) {
    for op in program {
        match op {
            PsOp::Num(v) => st.push(*v),
            PsOp::If(a, b) => {
                let c = st.pop().unwrap_or(0.0) != 0.0;
                if c {
                    run_ps(a, st);
                } else if let Some(b) = b {
                    run_ps(b, st);
                }
            }
            PsOp::Op(name) => {
                let mut pop = || st.pop().unwrap_or(0.0);
                let r: Option<f64> = match name.as_str() {
                    "add" => {
                        let b = pop();
                        let a = pop();
                        Some(a + b)
                    }
                    "sub" => {
                        let b = pop();
                        let a = pop();
                        Some(a - b)
                    }
                    "mul" => {
                        let b = pop();
                        let a = pop();
                        Some(a * b)
                    }
                    "div" => {
                        let b = pop();
                        let a = pop();
                        Some(if b == 0.0 { 0.0 } else { a / b })
                    }
                    "idiv" => {
                        let b = pop() as i64;
                        let a = pop() as i64;
                        Some(if b == 0 {
                            0.0
                        } else {
                            a.wrapping_div(b) as f64
                        })
                    }
                    "mod" => {
                        let b = pop() as i64;
                        let a = pop() as i64;
                        Some(if b == 0 {
                            0.0
                        } else {
                            a.wrapping_rem(b) as f64
                        })
                    }
                    "neg" => Some(-pop()),
                    "abs" => Some(pop().abs()),
                    "ceiling" => Some(pop().ceil()),
                    "floor" => Some(pop().floor()),
                    "round" => Some(pop().round()),
                    "truncate" => Some(pop().trunc()),
                    "sqrt" => Some(pop().max(0.0).sqrt()),
                    "sin" => Some(pop().to_radians().sin()),
                    "cos" => Some(pop().to_radians().cos()),
                    "atan" => {
                        let b = pop();
                        let a = pop();
                        Some(a.atan2(b).to_degrees().rem_euclid(360.0))
                    }
                    "exp" => {
                        let b = pop();
                        let a = pop();
                        Some(a.powf(b))
                    }
                    "ln" => Some(pop().ln()),
                    "log" => Some(pop().log10()),
                    "cvi" => Some(pop().trunc()),
                    "cvr" => Some(pop()),
                    "eq" => {
                        let b = pop();
                        let a = pop();
                        Some(f64::from(u8::from(a == b)))
                    }
                    "ne" => {
                        let b = pop();
                        let a = pop();
                        Some(f64::from(u8::from(a != b)))
                    }
                    "gt" => {
                        let b = pop();
                        let a = pop();
                        Some(f64::from(u8::from(a > b)))
                    }
                    "ge" => {
                        let b = pop();
                        let a = pop();
                        Some(f64::from(u8::from(a >= b)))
                    }
                    "lt" => {
                        let b = pop();
                        let a = pop();
                        Some(f64::from(u8::from(a < b)))
                    }
                    "le" => {
                        let b = pop();
                        let a = pop();
                        Some(f64::from(u8::from(a <= b)))
                    }
                    "and" => {
                        let b = pop() as i64;
                        let a = pop() as i64;
                        Some((a & b) as f64)
                    }
                    "or" => {
                        let b = pop() as i64;
                        let a = pop() as i64;
                        Some((a | b) as f64)
                    }
                    "xor" => {
                        let b = pop() as i64;
                        let a = pop() as i64;
                        Some((a ^ b) as f64)
                    }
                    "not" => {
                        let a = pop();
                        Some(if a == 0.0 {
                            1.0
                        } else if a == 1.0 {
                            0.0
                        } else {
                            !(a as i64) as f64
                        })
                    }
                    "true" => Some(1.0),
                    "false" => Some(0.0),
                    "pop" => {
                        pop();
                        None
                    }
                    "dup" => {
                        let a = pop();
                        st.push(a);
                        Some(a)
                    }
                    "exch" => {
                        let b = pop();
                        let a = pop();
                        st.push(b);
                        Some(a)
                    }
                    "copy" => {
                        let n = pop().max(0.0) as usize;
                        let start = st.len().saturating_sub(n);
                        let tail: Vec<f64> = st[start..].to_vec();
                        st.extend(tail);
                        None
                    }
                    "index" => {
                        let n = pop().max(0.0) as usize;
                        let v = st
                            .len()
                            .checked_sub(n + 1)
                            .and_then(|i| st.get(i))
                            .copied()
                            .unwrap_or(0.0);
                        Some(v)
                    }
                    "roll" => {
                        let j = pop() as i64;
                        let n = pop().max(0.0) as usize;
                        if n > 0 && n <= st.len() {
                            let start = st.len() - n;
                            let k = j.rem_euclid(n as i64) as usize;
                            st[start..].rotate_right(k);
                        }
                        None
                    }
                    _ => None,
                };
                if let Some(v) = r {
                    st.push(v);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stitching_stops_are_exact() {
        let f = Function::Stitching {
            domain: [0.0, 1.0],
            functions: vec![
                Function::Exponential {
                    domain: [0.0, 1.0],
                    c0: vec![0.0],
                    c1: vec![1.0],
                    n: 1.0,
                },
                Function::Exponential {
                    domain: [0.0, 1.0],
                    c0: vec![1.0],
                    c1: vec![0.5],
                    n: 1.0,
                },
            ],
            bounds: vec![0.25],
            encode: vec![0.0, 1.0, 0.0, 1.0],
        };
        let s = f.stops(0.0, 1.0);
        let offs: Vec<f64> = s.iter().map(|x| x.0).collect();
        assert_eq!(offs, [0.0, 0.25, 1.0]);
        assert!((s[1].1[0] - 1.0).abs() < 1e-9);
        assert!((s[2].1[0] - 0.5).abs() < 1e-9);
    }

    #[test]
    fn calculator() {
        let mut pos = 0;
        let p = ps_block(b"{ dup 0.5 gt { 2 mul } { 0 mul } ifelse }", &mut pos).unwrap();
        let f = Function::Calculator {
            domain: vec![0.0, 1.0],
            range: vec![0.0, 10.0],
            program: p,
        };
        assert_eq!(f.eval(&[0.75]), [1.5]);
        assert_eq!(f.eval(&[0.25]), [0.0]);
    }

    /// The smallest integer divided by -1 overflowed (found by fuzzing).
    #[test]
    fn calculator_integer_overflow() {
        for op in ["idiv", "mod"] {
            let mut pos = 0;
            let text = format!("{{ pop -9223372036854775808 -1 {op} }}");
            let p = ps_block(text.as_bytes(), &mut pos).unwrap();
            let f = Function::Calculator {
                domain: vec![0.0, 1.0],
                range: vec![-1e30, 1e30],
                program: p,
            };
            assert_eq!(f.eval(&[0.5]).len(), 1);
        }
    }
}
