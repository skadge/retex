//! The fields of a node by name, read and set, those of whatsits included.

use super::{attr_value, int, lua_ref, lua_refs_synced, set_attr_value, to_ref, wrap};
use crate::with_engine;
use mlua::{Lua, Value};
use retex_engine::Engine;
use retex_engine::nodes::{NodeData, NodeRef, id, noad_opt};

/// Default data for a new node of type `t`.
pub(super) fn new_data(t: u8) -> NodeData {
    use retex_engine::glue::Glue;
    match t {
        id::HLIST | id::VLIST => NodeData::Box(Box::default()),
        id::RULE => NodeData::Rule {
            width: retex_engine::nodes::RUNNING,
            depth: retex_engine::nodes::RUNNING,
            height: retex_engine::nodes::RUNNING,
            dir: 0,
            index: 0,
            left: 0,
            right: 0,
        },
        id::GLUE | id::GLUE_SPEC => NodeData::Glue {
            spec: Glue::ZERO,
            leader: NodeRef::NULL,
        },
        id::KERN => NodeData::Kern {
            kern: 0,
            expansion_factor: 0,
        },
        id::PENALTY => NodeData::Penalty { penalty: 0 },
        id::MARGIN_KERN => NodeData::MarginKern {
            width: 0,
            glyph: NodeRef::NULL,
        },
        id::GLYPH => NodeData::Glyph(Default::default()),
        id::DISC => NodeData::Disc {
            pre: NodeRef::NULL,
            post: NodeRef::NULL,
            replace: NodeRef::NULL,
            penalty: 0,
        },
        id::BOUNDARY => NodeData::Boundary { value: 0 },
        id::MATH => NodeData::Math {
            surround: 0,
            glue: Glue::ZERO,
        },
        id::ADJUST => NodeData::Adjust {
            head: NodeRef::NULL,
        },
        id::MARK => NodeData::Mark {
            class: 0,
            mark: retex_engine::token::empty_list(),
        },
        id::DIR => NodeData::Dir { dir: 0, level: 0 },
        id::STYLE => NodeData::Style { style: 0 },
        // Math nodes, with zero fields (observed; luatexja makes
        // sub_box kernels).
        id::NOAD | id::RADICAL | id::ACCENT => NodeData::Noad(Default::default()),
        id::FRACTION => NodeData::Fraction(Box::new(retex_engine::nodes::FractionData {
            thickness: 0,
            num: NodeRef::NULL,
            denom: NodeRef::NULL,
            left: NodeRef::NULL,
            right: NodeRef::NULL,
            middle: NodeRef::NULL,
            options: 0,
            new_hlist: NodeRef::NULL,
        })),
        id::FENCE => NodeData::Fence(Default::default()),
        id::MATH_CHAR | id::MATH_TEXT_CHAR => NodeData::MathChar { fam: 0, chr: 0 },
        id::SUB_BOX | id::SUB_MLIST => NodeData::SubList {
            head: NodeRef::NULL,
        },
        id::DELIM => NodeData::Delim {
            small_fam: 0,
            small_char: 0,
            large_fam: 0,
            large_char: 0,
        },
        id::CHOICE => NodeData::Choice(Box::new([NodeRef::NULL; 4])),
        id::LOCAL_PAR => NodeData::LocalPar {
            pen_inter: 0,
            pen_broken: 0,
            dir: 0,
            box_left: NodeRef::NULL,
            box_left_width: 0,
            box_right: NodeRef::NULL,
            box_right_width: 0,
        },
        id::WHATSIT => NodeData::Whatsit(Box::new(retex_engine::nodes::Whatsit::Other {
            fields: Vec::new(),
            data: Vec::new(),
        })),
        _ => NodeData::Temp,
    }
}

/// Reads field `key` of node `p`.
pub(super) fn get_field(lua: &Lua, p: NodeRef, key: &str) -> mlua::Result<Value> {
    // Observed: nodes of the types without subtypes read their subtype
    // field as nil (getsubtype, getfield and traverse give 0).
    if key == "subtype"
        && matches!(with_engine(lua, |e| e.nodes.id(p))?, 9 | 30..=32 | 35..=37 | 39 | 41..=49)
    {
        return Ok(Value::Nil);
    }
    // Observed: the `width` of a kern is only for getwidth and setwidth.
    if key == "width" && with_engine(lua, |e| e.nodes.id(p))? == id::KERN {
        return Ok(Value::Nil);
    }
    get_field_impl(lua, p, key, false)
}

/// A field value read under the engine borrow.
pub(super) enum R {
    I(i64),
    N(NodeRef),
    F(f64),
    S(Vec<u8>),
    /// A Lua value kept by reference (see [`lua_ref`]).
    L(i32),
    Nil,
}

pub(super) fn get_field_impl(
    lua: &Lua,
    p: NodeRef,
    key: &str,
    direct: bool,
) -> mlua::Result<Value> {
    if key == "attr" {
        return attr_value(lua, p);
    }
    let r = with_engine(lua, |e| -> R {
        let n = e.nodes.get(p);
        match key {
            "id" => return R::I(i64::from(n.id)),
            "subtype" => return R::I(i64::from(n.subtype)),
            "next" => return R::N(n.next),
            "prev" => return R::N(n.prev),
            _ => {}
        }
        match &n.data {
            NodeData::Box(b) | NodeData::Unset { b, .. } => match key {
                "width" => R::I(b.width.into()),
                "height" => R::I(b.height.into()),
                "depth" => R::I(b.depth.into()),
                "shift" => R::I(b.shift.into()),
                "dir" => R::S(dir_name(b.dir).into()),
                "direction" => R::I(b.dir.into()),
                "glue_order" => R::I(b.glue_order.into()),
                "glue_sign" => R::I(b.glue_sign.into()),
                "glue_set" => R::F(b.glue_set),
                "head" | "list" => R::N(b.head),
                _ => R::Nil,
            },
            NodeData::Glyph(g) => match key {
                "char" => R::I(g.chr.into()),
                "font" => R::I(g.font.into()),
                "lang" => R::I(g.lang.into()),
                "left" => R::I(g.left.into()),
                "right" => R::I(g.right.into()),
                "uchyph" => R::I(i64::from(g.uchyph)),
                "components" => R::N(g.components),
                "xoffset" => R::I(g.xoffset.into()),
                "yoffset" => R::I(g.yoffset.into()),
                "expansion_factor" => R::I(g.expansion_factor.into()),
                "data" => R::I(g.data.into()),
                "width" => R::I(e.font_char_dimen(g.font, g.chr, 0).into()),
                "height" => R::I(e.font_char_dimen(g.font, g.chr, 1).into()),
                "depth" => R::I(e.font_char_dimen(g.font, g.chr, 2).into()),
                _ => R::Nil,
            },
            NodeData::Glue { spec, leader } => match key {
                "width" => R::I(spec.width.into()),
                "stretch" => R::I(spec.stretch.into()),
                "shrink" => R::I(spec.shrink.into()),
                "stretch_order" => R::I(spec.stretch_order.into()),
                "shrink_order" => R::I(spec.shrink_order.into()),
                "leader" => R::N(*leader),
                _ => R::Nil,
            },
            NodeData::Kern {
                kern,
                expansion_factor,
            } => match key {
                "kern" | "width" => R::I((*kern).into()),
                "expansion_factor" => R::I((*expansion_factor).into()),
                _ => R::Nil,
            },
            NodeData::Penalty { penalty } => match key {
                "penalty" => R::I((*penalty).into()),
                _ => R::Nil,
            },
            NodeData::MarginKern { width, glyph } => match key {
                "width" => R::I((*width).into()),
                "glyph" => R::N(*glyph),
                _ => R::Nil,
            },
            NodeData::Rule {
                width,
                depth,
                height,
                dir,
                index,
                left,
                right,
            } => match key {
                "width" => R::I((*width).into()),
                "depth" => R::I((*depth).into()),
                "height" => R::I((*height).into()),
                "dir" => R::S(dir_name(*dir).into()),
                "direction" => R::I((*dir).into()),
                "index" => R::I((*index).into()),
                "left" => R::I((*left).into()),
                "right" => R::I((*right).into()),
                _ => R::Nil,
            },
            NodeData::Disc {
                pre,
                post,
                replace,
                penalty,
            } => match key {
                "pre" => R::N(*pre),
                "post" => R::N(*post),
                "replace" => R::N(*replace),
                "penalty" => R::I((*penalty).into()),
                _ => R::Nil,
            },
            NodeData::Boundary { value } => match key {
                "value" => R::I((*value).into()),
                _ => R::Nil,
            },
            NodeData::Whatsit(w) => {
                let w = (**w).clone();
                whatsit_field(e, &w, key)
            }
            NodeData::Mark { class, mark } => match key {
                "class" => R::I((*class).into()),
                "mark" => {
                    let mark = mark.clone();
                    R::S(e.print_to_string(|e| e.show_token_list(&mark, 0, mark.len(), i64::MAX)))
                }
                _ => R::Nil,
            },
            NodeData::Ins {
                cost,
                depth,
                height,
                spec,
                head,
            } => match key {
                "width" => R::I(spec.width.into()),
                "stretch" => R::I(spec.stretch.into()),
                "shrink" => R::I(spec.shrink.into()),
                "stretch_order" => R::I(spec.stretch_order.into()),
                "shrink_order" => R::I(spec.shrink_order.into()),
                "cost" => R::I((*cost).into()),
                "depth" => R::I((*depth).into()),
                "height" => R::I((*height).into()),
                "head" | "list" => R::N(*head),
                _ => R::Nil,
            },
            NodeData::Adjust { head } => match key {
                "head" | "list" => R::N(*head),
                _ => R::Nil,
            },
            // Observed: "+TRT" opens, "-TRT" (subtype 1) closes.
            NodeData::Dir { dir, level } => match key {
                "dir" => {
                    let sign = if n.subtype == 0 { "+" } else { "-" };
                    R::S(format!("{sign}{}", dir_name(*dir)).into_bytes())
                }
                "direction" => R::I((*dir).into()),
                "level" => R::I((*level).into()),
                _ => R::Nil,
            },
            NodeData::LocalPar {
                dir,
                pen_inter,
                pen_broken,
                box_left,
                box_left_width,
                box_right,
                box_right_width,
            } => match key {
                "dir" => R::S(dir_name(*dir).into()),
                "direction" => R::I((*dir).into()),
                "pen_inter" => R::I((*pen_inter).into()),
                "pen_broken" => R::I((*pen_broken).into()),
                "box_left" => R::N(*box_left),
                "box_left_width" => R::I((*box_left_width).into()),
                "box_right" => R::N(*box_right),
                "box_right_width" => R::I((*box_right_width).into()),
                _ => R::Nil,
            },
            NodeData::Math { surround, glue } => match key {
                "surround" => R::I((*surround).into()),
                "width" => R::I(glue.width.into()),
                "stretch" => R::I(glue.stretch.into()),
                "shrink" => R::I(glue.shrink.into()),
                "stretch_order" => R::I(glue.stretch_order.into()),
                "shrink_order" => R::I(glue.shrink_order.into()),
                _ => R::Nil,
            },
            NodeData::Noad(d) => match key {
                "nucleus" => R::N(d.nucleus),
                "sub" => R::N(d.sub),
                "sup" => R::N(d.sup),
                "options" => R::I(d.options.into()),
                "left" => R::N(d.left),
                "degree" => R::N(d.degree),
                "width" => R::I(d.width.into()),
                // Observed: top_accent is accent; an overlay accent
                // reads as overlay_accent only.
                "accent" | "top_accent" if d.options & noad_opt::OVERLAY == 0 => R::N(d.accent),
                "overlay_accent" if d.options & noad_opt::OVERLAY != 0 => R::N(d.accent),
                "bot_accent" => R::N(d.bot_accent),
                "fraction" => R::I(d.fraction.into()),
                _ => R::Nil,
            },
            NodeData::Fraction(d) => match key {
                "width" => R::I(d.thickness.into()),
                "num" => R::N(d.num),
                "denom" => R::N(d.denom),
                "left" => R::N(d.left),
                "right" => R::N(d.right),
                "middle" => R::N(d.middle),
                "options" => R::I(d.options.into()),
                _ => R::Nil,
            },
            NodeData::Fence(d) => match key {
                "delim" => R::N(d.delim),
                "italic" => R::I(d.italic.into()),
                "height" => R::I(d.height.into()),
                "depth" => R::I(d.depth.into()),
                "options" => R::I(d.options.into()),
                "class" => R::I(d.class.into()),
                _ => R::Nil,
            },
            // Observed: the style of a style node reads as its name.
            NodeData::Style { style } => match key {
                "style" => R::S(
                    crate::texlib::MATH_STYLE_NAMES
                        .get(usize::from(*style))
                        .copied()
                        .unwrap_or("display")
                        .as_bytes()
                        .to_vec(),
                ),
                _ => R::Nil,
            },
            NodeData::Choice(c) => match key {
                "display" => R::N(c[0]),
                "text" => R::N(c[1]),
                "script" => R::N(c[2]),
                "scriptscript" => R::N(c[3]),
                _ => R::Nil,
            },
            NodeData::MathChar { fam, chr } => match key {
                "fam" => R::I((*fam).into()),
                "char" => R::I((*chr).into()),
                _ => R::Nil,
            },
            NodeData::SubList { head } => match key {
                "head" | "list" => R::N(*head),
                _ => R::Nil,
            },
            NodeData::Delim {
                small_fam,
                small_char,
                large_fam,
                large_char,
            } => match key {
                "small_fam" => R::I((*small_fam).into()),
                "small_char" => R::I((*small_char).into()),
                "large_fam" => R::I((*large_fam).into()),
                "large_char" => R::I((*large_char).into()),
                _ => R::Nil,
            },
            _ => R::Nil,
        }
    })?;
    Ok(match r {
        R::I(i) => Value::Integer(i),
        R::N(n) => wrap(lua, n, direct)?,
        R::F(f) => Value::Number(f),
        R::S(s) => Value::String(lua.create_string(&s)?),
        R::L(n) => lua_refs_synced(lua)?.raw_get(n)?,
        R::Nil => Value::Nil,
    })
}

/// The name of direction `d` (`TLT`, `TRT`, …).
fn dir_name(d: i8) -> &'static str {
    retex_engine::showbox::DIR_NAMES[i32::from(d).rem_euclid(4) as usize]
}

/// A direction given to a `dir` or `direction` field: a number, or a name
/// with an optional sign (`"-TRT"` closes a direction: `Some(true)`).
fn dir_value(v: &Value) -> (i8, Option<bool>) {
    match v {
        Value::String(s) => {
            let b = s.as_bytes();
            let (cancel, name) = match b.first() {
                Some(b'+') => (Some(false), &b[1..]),
                Some(b'-') => (Some(true), &b[1..]),
                _ => (None, &b[..]),
            };
            let d = retex_engine::showbox::DIR_NAMES
                .iter()
                .position(|n| n.as_bytes() == name)
                .unwrap_or(0);
            (d as i8, cancel)
        }
        _ => (int(v).clamp(0, 3) as i8, None),
    }
}

/// Writes field `key` of node `p`.
pub(super) fn set_field(lua: &Lua, p: NodeRef, key: &str, v: Value) -> mlua::Result<()> {
    if !matches!(key, "next" | "prev" | "subtype" | "attr")
        && with_engine(lua, |e| e.nodes.id(p) == id::WHATSIT)?
    {
        return set_whatsit_field(lua, p, key, v);
    }
    if key == "attr" {
        return set_attr_value(lua, p, &v);
    }
    let r = to_ref(&v).unwrap_or(NodeRef::NULL);
    let i = int(&v);
    // A style is set by name or by number.
    let style_value = match &v {
        Value::String(name) => crate::texlib::MATH_STYLE_NAMES
            .iter()
            .position(|n| n.as_bytes() == name.as_bytes().as_ref())
            .unwrap_or(0) as i64,
        _ => i.clamp(0, 7),
    };
    let f = match &v {
        Value::Number(x) => *x,
        Value::Integer(x) => *x as f64,
        _ => 0.0,
    };
    with_engine(lua, |e| {
        let n = e.nodes.get_mut(p);
        match key {
            "next" => {
                n.next = r;
                return;
            }
            "prev" => {
                n.prev = r;
                return;
            }
            // Observed: a style node's subtype follows its style and
            // cannot be set.
            "subtype" if n.id == id::STYLE => return,
            "subtype" => {
                n.subtype = i as u16;
                return;
            }
            // A sign also sets whether the node opens or closes.
            "dir" | "direction" if n.id == id::DIR => {
                let (d, cancel) = dir_value(&v);
                if let Some(c) = cancel {
                    n.subtype = u16::from(c);
                }
                if let NodeData::Dir { dir, .. } = &mut n.data {
                    *dir = d;
                }
                return;
            }
            "dir" | "direction" if n.id == id::LOCAL_PAR => {
                if let NodeData::LocalPar { dir, .. } = &mut n.data {
                    *dir = dir_value(&v).0;
                }
                return;
            }
            _ => {}
        }
        match &mut n.data {
            NodeData::Box(b) | NodeData::Unset { b, .. } => match key {
                "width" => b.width = i as i32,
                "height" => b.height = i as i32,
                "depth" => b.depth = i as i32,
                "shift" => b.shift = i as i32,
                "dir" | "direction" => b.dir = dir_value(&v).0,
                "glue_order" => b.glue_order = i as u8,
                "glue_sign" => b.glue_sign = i as u8,
                "glue_set" => b.glue_set = f64::from(f as f32),
                "head" | "list" => b.head = r,
                _ => {}
            },
            NodeData::Glyph(g) => match key {
                "char" => g.chr = i as u32,
                "font" => g.font = i as u32,
                "lang" => g.lang = i as u16,
                "left" => g.left = i as u8,
                "right" => g.right = i as u8,
                "uchyph" => g.uchyph = i != 0,
                "components" => g.components = r,
                "xoffset" => g.xoffset = i as i32,
                "yoffset" => g.yoffset = i as i32,
                "expansion_factor" => g.expansion_factor = i as i32,
                "data" => g.data = i as i32,
                _ => {}
            },
            NodeData::Glue { spec, leader } => match key {
                "width" => spec.width = i as i32,
                "stretch" => spec.stretch = i as i32,
                "shrink" => spec.shrink = i as i32,
                "stretch_order" => spec.stretch_order = i as u8,
                "shrink_order" => spec.shrink_order = i as u8,
                "leader" => *leader = r,
                _ => {}
            },
            NodeData::Kern {
                kern,
                expansion_factor,
            } => {
                if key == "kern" || key == "width" {
                    *kern = i as i32;
                } else if key == "expansion_factor" {
                    *expansion_factor = i as i32;
                }
            }
            NodeData::MarginKern { width, glyph } => match key {
                "width" => *width = i as i32,
                "glyph" => *glyph = r,
                _ => {}
            },
            NodeData::Penalty { penalty } => {
                if key == "penalty" {
                    *penalty = i as i32;
                }
            }
            NodeData::Rule {
                width,
                depth,
                height,
                dir,
                ..
            } => match key {
                "dir" | "direction" => *dir = dir_value(&v).0,
                "width" => *width = i as i32,
                "depth" => *depth = i as i32,
                "height" => *height = i as i32,
                _ => {}
            },
            NodeData::Disc {
                pre,
                post,
                replace,
                penalty,
            } => match key {
                "pre" => *pre = r,
                "post" => *post = r,
                "replace" => *replace = r,
                "penalty" => *penalty = i as i32,
                _ => {}
            },
            NodeData::Boundary { value } => {
                if key == "value" {
                    *value = i as i32;
                }
            }
            NodeData::Mark { class, .. } => {
                if key == "class" {
                    *class = i as u32;
                }
            }
            NodeData::Noad(d) => match key {
                "nucleus" => d.nucleus = r,
                "sub" => d.sub = r,
                "sup" => d.sup = r,
                "options" => d.options = i as u32,
                "left" => d.left = r,
                "degree" => d.degree = r,
                "width" => d.width = i as i32,
                "accent" | "top_accent" => {
                    d.accent = r;
                    d.options &= !noad_opt::OVERLAY;
                }
                "overlay_accent" => {
                    d.accent = r;
                    d.options |= noad_opt::OVERLAY;
                }
                "bot_accent" => d.bot_accent = r,
                "fraction" => d.fraction = i as i32,
                _ => {}
            },
            NodeData::Fraction(d) => match key {
                "width" => d.thickness = i as i32,
                "num" => d.num = r,
                "denom" => d.denom = r,
                "left" => d.left = r,
                "right" => d.right = r,
                "middle" => d.middle = r,
                "options" => d.options = i as u32,
                _ => {}
            },
            NodeData::Fence(d) => match key {
                "delim" => d.delim = r,
                "italic" => d.italic = i as i32,
                "height" => d.height = i as i32,
                "depth" => d.depth = i as i32,
                "options" => d.options = i as u32,
                "class" => d.class = i as i32,
                _ => {}
            },
            NodeData::Style { style } => {
                if key == "style" {
                    *style = style_value as u8;
                    n.subtype = u16::from(*style);
                }
            }
            NodeData::Choice(c) => match key {
                "display" => c[0] = r,
                "text" => c[1] = r,
                "script" => c[2] = r,
                "scriptscript" => c[3] = r,
                _ => {}
            },
            NodeData::MathChar { fam, chr } => match key {
                "fam" => *fam = i as u32,
                "char" => *chr = i as u32,
                _ => {}
            },
            NodeData::SubList { head } => {
                if key == "head" || key == "list" {
                    *head = r;
                }
            }
            NodeData::Delim {
                small_fam,
                small_char,
                large_fam,
                large_char,
            } => match key {
                "small_fam" => *small_fam = i as u32,
                "small_char" => *small_char = i as u32,
                "large_fam" => *large_fam = i as u32,
                "large_char" => *large_char = i as u32,
                _ => {}
            },
            NodeData::Ins {
                cost,
                depth,
                height,
                spec,
                head,
            } => match key {
                "cost" => *cost = i as i32,
                "depth" => *depth = i as i32,
                "height" => *height = i as i32,
                "width" => spec.width = i as i32,
                "stretch" => spec.stretch = i as i32,
                "shrink" => spec.shrink = i as i32,
                "stretch_order" => spec.stretch_order = i as u8,
                "shrink_order" => spec.shrink_order = i as u8,
                "head" | "list" => *head = r,
                _ => {}
            },
            NodeData::Adjust { head } => {
                if key == "head" || key == "list" {
                    *head = r;
                }
            }
            NodeData::Math { surround, glue } => match key {
                "surround" => *surround = i as i32,
                "width" => glue.width = i as i32,
                "stretch" => glue.stretch = i as i32,
                "shrink" => glue.shrink = i as i32,
                "stretch_order" => glue.stretch_order = i as u8,
                "shrink_order" => glue.shrink_order = i as u8,
                _ => {}
            },
            _ => {}
        }
    })
}

/// A whatsit of subtype `sub` as `node.new` makes it.
pub(super) fn new_whatsit(sub: u16) -> retex_engine::nodes::Whatsit {
    use retex_engine::nodes::{LateData, UserValue, Whatsit, whatsit_sub as ws};
    match sub {
        ws::SPECIAL => Whatsit::Special {
            data: [][..].into(),
        },
        ws::LATE_LUA => Whatsit::LateLua {
            data: LateData::Bytes([][..].into()),
            name: Vec::new(),
        },
        ws::PDF_LITERAL | ws::PDF_LATE_LITERAL => Whatsit::PdfLiteral {
            mode: 0,
            data: LateData::Bytes([][..].into()),
            late: sub == ws::PDF_LATE_LITERAL,
        },
        ws::PDF_COLORSTACK => Whatsit::PdfColorstack {
            stack: 0,
            cmd: 0,
            data: [][..].into(),
        },
        ws::PDF_SETMATRIX => Whatsit::PdfSetmatrix {
            data: [][..].into(),
        },
        ws::PDF_SAVE => Whatsit::PdfSave,
        ws::PDF_RESTORE => Whatsit::PdfRestore,
        ws::PDF_REFOBJ => Whatsit::PdfRefobj { objnum: 0 },
        ws::PDF_END_LINK => Whatsit::PdfEndLink,
        // Observed: new links and annotations have zero dimensions.
        ws::PDF_START_LINK => Whatsit::PdfStartLink {
            dims: [0; 3],
            objnum: 0,
            attr: Vec::new(),
            action: retex_engine::pdfext::PdfAction::User(Vec::new()),
        },
        ws::PDF_ANNOT => Whatsit::PdfAnnot {
            dims: [0; 3],
            objnum: 0,
            data: Vec::new(),
        },
        ws::SAVE_POS => Whatsit::SavePos,
        ws::PDF_LINK_STATE => Whatsit::PdfLinkState { state: 0 },
        ws::USER_DEFINED => Whatsit::UserDefined {
            user_id: 0,
            value: UserValue::Int(0),
        },
        _ => Whatsit::Other {
            fields: Vec::new(),
            data: Vec::new(),
        },
    }
}

/// The index of `width`, `height` or `depth` in a whatsit's dimensions.
fn dim_index(key: &str) -> usize {
    match key {
        "width" => 0,
        "height" => 1,
        _ => 2,
    }
}

/// Reads a whatsit field.
fn whatsit_field(e: &mut Engine, w: &retex_engine::nodes::Whatsit, key: &str) -> R {
    use retex_engine::nodes::{LateData, UserValue, Whatsit};
    let mut late = |d: &LateData| match d {
        LateData::Bytes(b) | LateData::Lua { data: b, .. } => R::S(b.to_vec()),
        LateData::Tokens(t) => {
            R::S(e.print_to_string(|e| e.show_token_list(t, 0, t.len(), i64::MAX)))
        }
        LateData::Function { reference } => R::L(*reference),
    };
    match (w, key) {
        (Whatsit::Special { data }, "data") => R::S(data.to_vec()),
        (Whatsit::LateLua { data, .. }, "data" | "string" | "token") => late(data),
        (Whatsit::LateLua { name, .. }, "name") => R::S(name.clone()),
        (Whatsit::PdfLiteral { mode, .. }, "mode") => R::I((*mode).into()),
        (Whatsit::PdfLiteral { data, .. }, "data") => late(data),
        (Whatsit::PdfColorstack { stack, .. }, "stack") => R::I((*stack).into()),
        (Whatsit::PdfColorstack { cmd, .. }, "command") => R::I((*cmd).into()),
        (Whatsit::PdfColorstack { data, .. }, "data") => R::S(data.to_vec()),
        (Whatsit::PdfSetmatrix { data }, "data") => R::S(data.to_vec()),
        (Whatsit::PdfRefobj { objnum }, "objnum") => R::I((*objnum).into()),
        // Observed: `link_attr` reads as a string; running dimensions
        // read as -2^30.
        (Whatsit::PdfStartLink { objnum, .. } | Whatsit::PdfAnnot { objnum, .. }, "objnum") => {
            R::I((*objnum).into())
        }
        (Whatsit::PdfStartLink { attr, .. }, "link_attr") => R::S(attr.clone()),
        (Whatsit::PdfAnnot { data, .. }, "data") => R::S(data.clone()),
        (
            Whatsit::PdfStartLink { dims, .. } | Whatsit::PdfAnnot { dims, .. },
            "width" | "height" | "depth",
        ) => R::I(dims[dim_index(key)].into()),
        // lualinksplit reads a link state as `objnum` with the subtype
        // switched to pdf_refobj (the field it shares in LuaTeX).
        (Whatsit::PdfLinkState { state }, "objnum") => R::I((*state).into()),
        (Whatsit::UserDefined { user_id, .. }, "user_id") => R::I((*user_id).into()),
        (Whatsit::UserDefined { value, .. }, "type") => R::I(i64::from(user_type(value))),
        (Whatsit::UserDefined { value, .. }, "value") => match value {
            UserValue::Int(n) => R::I((*n).into()),
            UserValue::Str(s) => R::S(s.clone()),
            UserValue::Tokens(t) => {
                R::S(e.print_to_string(|e| e.show_token_list(t, 0, t.len(), i64::MAX)))
            }
            UserValue::Nodes(p) => R::N(*p),
            UserValue::Lua(n) => R::L(*n),
            UserValue::Attr => R::Nil,
        },
        _ => R::Nil,
    }
}

/// The type letter of a `user_defined` value.
fn user_type(v: &retex_engine::nodes::UserValue) -> u8 {
    use retex_engine::nodes::UserValue;
    match v {
        UserValue::Int(_) => b'd',
        UserValue::Str(_) => b's',
        UserValue::Tokens(_) => b't',
        UserValue::Nodes(_) => b'n',
        UserValue::Lua(_) => b'l',
        UserValue::Attr => b'a',
    }
}

/// Writes a whatsit field.
fn set_whatsit_field(lua: &Lua, p: NodeRef, key: &str, v: Value) -> mlua::Result<()> {
    use retex_engine::nodes::{LateData, Whatsit};
    let s: Option<Vec<u8>> = match &v {
        Value::String(s) => Some(s.as_bytes().to_vec()),
        Value::Integer(n) => Some(n.to_string().into_bytes()),
        Value::Number(n) => Some(crate::texlib::lua_number_string(*n).into_bytes()),
        _ => None,
    };
    let node = to_ref(&v);
    let i = int(&v);
    // The type of a user_defined node decides how `value` is stored.
    let (is_user, utype) = with_engine(lua, |e| match &e.nodes.get(p).data {
        NodeData::Whatsit(w) => match &**w {
            Whatsit::UserDefined { value, .. } => (true, user_type(value)),
            _ => (false, 0),
        },
        _ => (false, 0),
    })?;
    let lref = if is_user && key == "value" && utype == b'l' {
        Some(lua_ref(lua, v.clone())?)
    } else {
        None
    };
    // Observed: outside IniTeX, a string set from Lua is kept as a Lua
    // reference, and box displays show the reference.
    let ini = with_engine(lua, |e| e.ini_version)?;
    let lua_string = |s: Vec<u8>| -> mlua::Result<LateData> {
        if ini {
            Ok(LateData::Bytes(s.into()))
        } else {
            let reference = lua_ref(lua, Value::String(lua.create_string(&s)?))?;
            Ok(LateData::Lua {
                data: s.into(),
                reference,
            })
        }
    };
    let late = match (&s, key) {
        (Some(s), "data") => Some(lua_string(s.clone())?),
        // Observed: a function as `\latelua` data is kept by reference,
        // except in IniTeX, which keeps an empty string.
        (None, "data" | "string") if matches!(v, Value::Function(_)) && late_lua(lua, p)? => {
            Some(if ini {
                LateData::Bytes([][..].into())
            } else {
                LateData::Function {
                    reference: lua_ref(lua, v.clone())?,
                }
            })
        }
        _ => None,
    };
    with_engine(lua, |e| {
        let tokens = |e: &Engine, s: &[u8]| -> retex_engine::token::TokenList {
            let _ = e;
            let toks: Vec<retex_engine::token::Token> = String::from_utf8_lossy(s)
                .chars()
                .map(|c| {
                    if c == ' ' {
                        retex_engine::token::Token::SPACE
                    } else {
                        retex_engine::token::Token::other(c as u32)
                    }
                })
                .collect();
            std::rc::Rc::from(toks)
        };
        let toks = s.as_ref().map(|s| tokens(e, s));
        // Observed: a new value takes its reference before the old one is
        // released.
        let old_ref = e.nodes.lua_ref_of(p);
        set_whatsit_data(e, p, key, &s, &late, &toks, node, i, lref);
        if let Some(r) = old_ref
            && e.nodes.lua_ref_of(p) != Some(r)
        {
            e.nodes.lua_refs.release(r);
        }
    })
}

/// Whether `p` is a `late_lua` whatsit.
fn late_lua(lua: &Lua, p: NodeRef) -> mlua::Result<bool> {
    with_engine(lua, |e| match &e.nodes.get(p).data {
        NodeData::Whatsit(w) => matches!(&**w, retex_engine::nodes::Whatsit::LateLua { .. }),
        _ => false,
    })
}

/// Stores a whatsit field (for [`set_whatsit_field`]).
#[allow(clippy::too_many_arguments)]
fn set_whatsit_data(
    e: &mut Engine,
    p: NodeRef,
    key: &str,
    s: &Option<Vec<u8>>,
    late: &Option<retex_engine::nodes::LateData>,
    toks: &Option<retex_engine::token::TokenList>,
    node: Option<NodeRef>,
    i: i64,
    lref: Option<i32>,
) {
    use retex_engine::nodes::{LateData, UserValue, Whatsit};
    {
        let NodeData::Whatsit(w) = &mut e.nodes.get_mut(p).data else {
            return;
        };
        match (&mut **w, key) {
            (Whatsit::Special { data }, "data") => {
                if let Some(s) = &s {
                    *data = s[..].into();
                }
            }
            (Whatsit::LateLua { data, .. }, "data" | "string") => {
                if let Some(l) = late
                    .clone()
                    .or_else(|| s.as_deref().map(|s| LateData::Bytes(s.into())))
                {
                    *data = l;
                }
            }
            (Whatsit::LateLua { name, .. }, "name") => {
                if let Some(s) = &s {
                    *name = s.clone();
                }
            }
            (Whatsit::PdfLiteral { mode, .. }, "mode") => *mode = i as u8,
            (Whatsit::PdfLiteral { data, .. }, "data") => {
                if let Some(l) = late.clone() {
                    *data = l;
                }
            }
            (Whatsit::PdfColorstack { stack, .. }, "stack") => *stack = i as i32,
            (Whatsit::PdfColorstack { cmd, .. }, "command") => *cmd = i as u8,
            (Whatsit::PdfColorstack { data, .. }, "data")
            | (Whatsit::PdfSetmatrix { data }, "data") => {
                if let Some(s) = &s {
                    *data = s[..].into();
                }
            }
            (Whatsit::PdfRefobj { objnum }, "objnum")
            | (Whatsit::PdfStartLink { objnum, .. }, "objnum")
            | (Whatsit::PdfAnnot { objnum, .. }, "objnum") => *objnum = i as i32,
            (Whatsit::PdfStartLink { attr: data, .. }, "link_attr")
            | (Whatsit::PdfAnnot { data, .. }, "data") => {
                if let Some(s) = &s {
                    *data = s.clone();
                }
            }
            (
                Whatsit::PdfStartLink { dims, .. } | Whatsit::PdfAnnot { dims, .. },
                "width" | "height" | "depth",
            ) => dims[dim_index(key)] = i as i32,
            (Whatsit::PdfLinkState { state }, "value" | "objnum") => *state = i as i32,
            (Whatsit::UserDefined { user_id, .. }, "user_id") => *user_id = i as i32,
            // LuaTeX keeps the value when the type is set after it (as
            // `n.user_id, n.type, n.value = id, 100, v` does, right to
            // left); a value stored another way is reinterpreted there
            // (observed), and reset here.
            (Whatsit::UserDefined { value, .. }, "type") => {
                let kind = |t: u8| match t {
                    b's' | b't' | b'n' | b'l' | b'a' => t,
                    _ => b'd',
                };
                if kind(i as u8) != kind(user_type(value)) {
                    *value = match i as u8 {
                        b's' => UserValue::Str(Vec::new()),
                        b't' => UserValue::Tokens(retex_engine::token::empty_list()),
                        b'n' => UserValue::Nodes(NodeRef::NULL),
                        b'l' => UserValue::Lua(0),
                        b'a' => UserValue::Attr,
                        _ => UserValue::Int(0),
                    }
                }
            }
            (Whatsit::UserDefined { value, .. }, "value") => {
                *value = match user_type(value) {
                    b's' => UserValue::Str(s.clone().unwrap_or_default()),
                    b't' => UserValue::Tokens(
                        toks.clone().unwrap_or_else(retex_engine::token::empty_list),
                    ),
                    b'n' => UserValue::Nodes(node.unwrap_or(NodeRef::NULL)),
                    b'l' => UserValue::Lua(lref.unwrap_or(0)),
                    b'a' => UserValue::Attr,
                    _ => UserValue::Int(i as i32),
                }
            }
            _ => {}
        }
    }
}
