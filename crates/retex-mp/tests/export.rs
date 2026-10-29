//! Shipping pictures out: the figures of a run, compared with what
//! LuaTeX's mplib (MetaPost 2.11) exports for the same input, as
//! `src/testdata/export_dump.lua` prints it (`luatex --luaonly
//! export_dump.lua file.mp [double]`).

use retex_mp::export::{Figure, GrObject, GrPath};
use retex_mp::number::Mode;
use retex_mp::{Mp, Options, RunResult};

fn run(code: &str, mode: Mode) -> RunResult {
    let mut mp = Mp::initialize(Options {
        mode,
        job_name: Some("fig".into()),
        ..Options::default()
    });
    mp.math.fused = true; // the oracle is Ubuntu's build
    mp.execute(code.as_bytes())
}

fn arr(v: &[f64]) -> String {
    let s: Vec<String> = v.iter().map(|x| x.to_string()).collect();
    format!("{{{}}}", s.join(","))
}

fn opt_str(s: &Option<Vec<u8>>) -> String {
    match s {
        Some(s) => String::from_utf8_lossy(s).into_owned(),
        None => "nil".into(),
    }
}

/// The lines of `export_dump.lua` for a path or pen.
fn knots(out: &mut Vec<String>, name: &str, p: Option<&GrPath>, pen: bool) {
    let Some(p) = p else {
        out.push(format!("  {name} = nil"));
        return;
    };
    if pen && p.is_elliptical() {
        out.push(format!("  {name}: type=elliptical"));
    } else {
        out.push(format!("  {name}:"));
    }
    for k in &p.knots {
        let mut l = String::from("   ");
        if !pen && k.left_type == 0 {
            l.push_str(" left_type=endpoint");
        }
        l.push_str(&format!(" left_x={} left_y={}", k.left_x, k.left_y));
        if !pen && k.right_type == 0 {
            l.push_str(" right_type=endpoint");
        }
        l.push_str(&format!(
            " right_x={} right_y={} x_coord={} y_coord={}",
            k.right_x, k.right_y, k.x_coord, k.y_coord
        ));
        out.push(l);
    }
}

fn dump(r: &RunResult) -> Vec<String> {
    let mut out = vec![format!("status {}", r.status)];
    for (i, f) in r.figures.iter().enumerate() {
        dump_figure(&mut out, i + 1, f);
    }
    out
}

fn dump_figure(out: &mut Vec<String>, i: usize, f: &Figure) {
    out.push(format!(
        "fig {i} bbox={} charcode={} width={} height={} depth={} italcorr={} filename={}",
        arr(&f.boundingbox()),
        f.charcode,
        f.width,
        f.height,
        f.depth,
        f.ital_corr,
        f.filename
    ));
    for (j, o) in f.objects.iter().enumerate() {
        out.push(format!(" obj {} {}", j + 1, o.type_name()));
        match o {
            GrObject::Fill(t) => {
                knots(out, "path", Some(&t.path), false);
                knots(out, "htap", t.htap.as_ref(), false);
                knots(out, "pen", t.pen.as_ref(), true);
                out.push(format!("  color = {}", arr(&t.color.values())));
                out.push(format!("  linejoin = {}", t.ljoin));
                out.push(format!("  miterlimit = {}", t.miterlim));
                out.push(format!("  prescript = {}", opt_str(&t.pre_script)));
                out.push(format!("  postscript = {}", opt_str(&t.post_script)));
            }
            GrObject::Outline(t) => {
                knots(out, "path", Some(&t.path), false);
                knots(out, "pen", t.pen.as_ref(), true);
                out.push(format!("  color = {}", arr(&t.color.values())));
                out.push(format!("  linejoin = {}", t.ljoin));
                out.push(format!("  miterlimit = {}", t.miterlim));
                out.push(format!("  linecap = {}", t.lcap));
                match &t.dash {
                    Some(d) => out.push(format!(
                        "  dash: dashes={} offset={}",
                        arr(&d.dashes),
                        d.offset
                    )),
                    None => out.push("  dash = nil".into()),
                }
                out.push(format!("  prescript = {}", opt_str(&t.pre_script)));
                out.push(format!("  postscript = {}", opt_str(&t.post_script)));
            }
            GrObject::Text(t) => {
                out.push(format!("  text = {}", String::from_utf8_lossy(&t.text)));
                out.push(format!("  dsize = {}", t.font_dsize));
                out.push(format!(
                    "  font = {}",
                    String::from_utf8_lossy(&t.font_name)
                ));
                out.push(format!("  color = {}", arr(&t.color.values())));
                out.push(format!("  width = {}", t.width));
                out.push(format!("  height = {}", t.height));
                out.push(format!("  depth = {}", t.depth));
                out.push(format!("  transform = {}", arr(&t.transform())));
                out.push(format!("  prescript = {}", opt_str(&t.pre_script)));
                out.push(format!("  postscript = {}", opt_str(&t.post_script)));
            }
            GrObject::StartClip(p) | GrObject::StartBounds(p) => {
                knots(out, "path", Some(p), false);
            }
            GrObject::StopClip | GrObject::StopBounds => {}
            GrObject::Special(s) => {
                out.push(format!("  prescript = {}", String::from_utf8_lossy(s)));
            }
        }
        if let Some(pi) = o.pen_info(true) {
            out.push(format!(
                "  pen_info: width={} sx={} rx={} ry={} sy={} tx={} ty={}",
                pi.width, pi.sx, pi.rx, pi.ry, pi.sy, pi.tx, pi.ty
            ));
        }
    }
}

/// The tokens of a line, numbers compared as numbers (Lua prints 17
/// significant digits, Rust the shortest representation).
fn same_line(a: &str, b: &str) -> bool {
    let toks = |s: &str| -> Vec<String> {
        s.replace(['{', '}', ',', '='], " ")
            .split_whitespace()
            .map(String::from)
            .collect()
    };
    let (ta, tb) = (toks(a), toks(b));
    ta.len() == tb.len()
        && ta
            .iter()
            .zip(&tb)
            .all(|(x, y)| match (x.parse::<f64>(), y.parse::<f64>()) {
                (Ok(u), Ok(v)) => u == v,
                _ => x == y,
            })
}

fn check(name: &str, mode: Mode, expected: &str) {
    let code = std::fs::read_to_string(format!("src/testdata/{name}.mp")).unwrap();
    let r = run(&code, mode);
    let got = dump(&r);
    let (figs, term) = expected.split_once("--term--\n").unwrap();
    let want: Vec<&str> = figs.lines().collect();
    for (k, (g, w)) in got.iter().zip(&want).enumerate() {
        assert!(
            same_line(g, w),
            "{name} {mode:?} line {}:\n got {g}\nwant {w}",
            k + 1
        );
    }
    assert_eq!(got.len(), want.len(), "{name} {mode:?}: {got:#?}");
    // (The banner is not part of the terminal output here.)
    let term = term
        .strip_prefix("This is MetaPost, Version 2.11\n")
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&r.term),
        term,
        "{name} {mode:?}: term"
    );
}

#[test]
fn figures_scaled() {
    check(
        "export_figs",
        Mode::Scaled,
        include_str!("../src/testdata/export_figs.mplog"),
    );
}

#[test]
fn figures_double() {
    check(
        "export_figs",
        Mode::Double,
        include_str!("../src/testdata/export_figs_double.mplog"),
    );
}

#[test]
fn pens_scaled() {
    check(
        "export_pens",
        Mode::Scaled,
        include_str!("../src/testdata/export_pens.mplog"),
    );
}

#[test]
fn pens_double() {
    check(
        "export_pens",
        Mode::Double,
        include_str!("../src/testdata/export_pens_double.mplog"),
    );
}

#[test]
fn figures_across_chunks() {
    // Each result carries the figures shipped out by its chunk; the
    // count of figures is reported at the end.
    let mut mp = Mp::initialize(Options::default());
    let r = mp.execute(b"delimiters (); picture p; p := nullpicture; shipout p;");
    assert_eq!(r.figures.len(), 1);
    let r = mp.execute(b"shipout p; shipout p;");
    assert_eq!(r.figures.len(), 2);
    assert_eq!(r.figures[0].filename, "mpout.0");
    let r = mp.execute(b"end");
    assert!(r.figures.is_empty());
    assert!(String::from_utf8_lossy(&r.term).contains("3 figures created."));
}
