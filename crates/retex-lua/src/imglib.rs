//! The `img` library of LuaTeX: images from Lua (luapstricks, luahttp,
//! rpgicons).
//!
//! The functions are those the LuaTeX manual describes; the details were
//! observed with `luatex -ini` (TeX Live 2025):
//!
//! * `img.scan` completes the size from the natural one and changes the
//!   image it is given; the default page box is the media box.
//! * A copy shares the file and the resource of its original, not the size.
//! * `img.node` and `img.write` make the image a resource when it is not
//!   one yet; `index` and `objnum` are then its object number.
//! * `number * image` is a scaled copy.
//! * Unknown fields, and those Lua cannot change, are ignored when set;
//!   once the file is read, setting what it is read by is an error.
//!
//! Not supported: `transform` other than 0, setting `bbox`, `stream` and
//! the fields for encrypted files.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{AnyUserData, IntoLua, Lua, MetaMethod, MultiValue, Table};
use mlua::{UserData, UserDataMethods, Value};
use retex_engine::image::{Dims, FoundImage, color_depth, complete};
use retex_engine::nodes::NodeRef;
use retex_image::{Kind, PageBox};

use crate::with_engine;

/// The names of the fields, as `img.keys` gives them.
const KEYS: [&str; 25] = [
    "attribute_list",
    "bbox",
    "colordepth",
    "colorspace",
    "depth",
    "filename",
    "filepath",
    "height",
    "imagetype",
    "index",
    "keepopen",
    "objnum",
    "pagebox",
    "page",
    "pages",
    "ref_count",
    "rotation",
    "stream",
    "transform",
    "visiblefilename",
    "width",
    "xres",
    "xsize",
    "yres",
    "ysize",
];

/// The image types, from 0.
const TYPES: [&str; 8] = [
    "none",
    "pdf",
    "png",
    "jpg",
    "jp2",
    "jbig2",
    "stream",
    "memstream",
];

/// The page boxes, from 1.
const BOXES: [&str; 6] = ["none", "media", "crop", "bleed", "trim", "art"];

/// What the copies of an image share.
#[derive(Default)]
struct Source {
    filename: Option<Vec<u8>>,
    page: u32,
    /// Position in [`BOXES`].
    page_box: usize,
    attr: Option<Vec<u8>>,
    colorspace: Option<i64>,
    found: Option<(FoundImage, i32)>,
    /// The image resource's index, once it is one.
    index: Option<i32>,
    keep_open: bool,
}

/// An image (`img.new`).
struct Image {
    source: Rc<RefCell<Source>>,
    size: Dims,
    transform: i64,
}

impl Image {
    fn new() -> Self {
        Image {
            source: Rc::new(RefCell::new(Source {
                page: 1,
                page_box: 1,
                ..Source::default()
            })),
            size: Dims::default(),
            transform: 0,
        }
    }

    /// Another image of the same source, `factor` times as large.
    fn scaled(&self, factor: f64) -> Self {
        let by = |x: Option<i32>| x.map(|x| (f64::from(x) * factor).round() as i32);
        Image {
            source: self.source.clone(),
            size: Dims {
                width: by(self.size.width),
                height: by(self.size.height),
                depth: by(self.size.depth),
            },
            transform: self.transform,
        }
    }

    /// Finds the file and completes the size.
    fn scan(&mut self, lua: &Lua) -> mlua::Result<()> {
        let mut source = self.source.borrow_mut();
        if source.found.is_none() {
            let Some(name) = source.filename.clone() else {
                return Err(error("img.scan needs a filename"));
            };
            let (page, page_box) = (source.page, page_box(source.page_box));
            let found = with_engine(lua, |e| e.find_image(&name, page, page_box))?;
            let Some(found) = found else {
                return Err(error(&format!(
                    "cannot use image file '{}'",
                    String::from_utf8_lossy(&name)
                )));
            };
            let depth = match found.info.kind {
                Kind::Pdf => 0,
                _ => color_depth(&found.path),
            };
            source.found = Some((found, depth));
        }
        if let Some((found, _)) = &source.found {
            let (w, h, d) = complete(self.size, found.natural);
            self.size = Dims {
                width: Some(w),
                height: Some(h),
                depth: Some(d),
            };
        }
        Ok(())
    }

    /// Makes the image a resource if it is not one, and returns its index.
    fn resource(&mut self, lua: &Lua, immediate: bool) -> mlua::Result<i32> {
        self.scan(lua)?;
        if self.transform != 0 {
            return Err(error("img: retex does not support transform"));
        }
        let mut source = self.source.borrow_mut();
        if let Some(n) = source.index {
            if immediate {
                with_engine(lua, |e| e.write_image_now(n as u32))?;
            }
            return Ok(n);
        }
        let Some((found, _)) = source.found.clone() else {
            return Err(error("img: no image"));
        };
        let attr = source.attr.clone().unwrap_or_default();
        let n = with_engine(lua, |e| e.add_image(found, self.size, attr, immediate))?;
        source.index = Some(n);
        source.keep_open |= immediate;
        Ok(n)
    }

    /// A node that places the image.
    fn node(&mut self, lua: &Lua) -> mlua::Result<NodeRef> {
        let n = self.resource(lua, false)?;
        let d = self.size;
        let size = [d.width, d.height, d.depth].map(|x| x.unwrap_or(0));
        with_engine(lua, |e| e.image_node(n, (size[0], size[1], size[2])))
    }

    fn get(&self, lua: &Lua, key: &str) -> mlua::Result<Value> {
        let s = self.source.borrow();
        let int = |x: Option<i32>| Ok(x.map_or(Value::Nil, |x| Value::Integer(x.into())));
        let text = |t: Option<&[u8]>| match t {
            Some(t) => lua.create_string(t)?.into_lua(lua),
            None => Ok(Value::Nil),
        };
        let found = s.found.as_ref().map(|(f, _)| f);
        match key {
            "width" => int(self.size.width),
            "height" => int(self.size.height),
            "depth" => int(self.size.depth),
            "transform" => Ok(Value::Integer(self.transform)),
            "filename" => text(s.filename.as_deref()),
            "filepath" => {
                let path = found.map(|f| f.path.to_string_lossy().into_owned());
                text(path.as_deref().map(str::as_bytes))
            }
            "attr" => text(s.attr.as_deref()),
            "page" => int(Some(s.page as i32)),
            "pages" => int(Some(found.map_or(0, |f| f.info.pages as i32))),
            "pagebox" => BOXES[s.page_box].into_lua(lua),
            "index" => int(Some(s.index.unwrap_or(-1))),
            "objnum" => int(s.index),
            "colorspace" => Ok(s.colorspace.map_or(Value::Nil, Value::Integer)),
            "colordepth" => int(s.found.as_ref().map(|(_, d)| *d).filter(|d| *d > 0)),
            "imagetype" => found.map(|f| type_name(f.info.kind)).into_lua(lua),
            // In quarter turns, counter-clockwise.
            "rotation" => int(Some(
                found.map_or(0, |f| (360 - f.info.rotate as i32) % 360 / 90),
            )),
            "xres" => int(Some(found.map_or(0, |f| f.info.x_dpi as i32))),
            "yres" => int(Some(found.map_or(0, |f| f.info.y_dpi as i32))),
            "xsize" => int(Some(found.map_or(0, |f| file_size(f).0))),
            "ysize" => int(Some(found.map_or(0, |f| file_size(f).1))),
            "bbox" => {
                let (w, h) = found.map_or((0, 0), file_size);
                let corner = found.and_then(|f| f.info.bbox);
                let [x, y] = corner.map_or([0, 0], |b| [b[0], b[1]].map(sp_of_bp));
                lua.create_sequence_from([x, y, x + w, y + h])?
                    .into_lua(lua)
            }
            "ref_count" => Ok(Value::Integer(Rc::strong_count(&self.source) as i64)),
            "keepopen" => Ok(Value::Boolean(s.keep_open)),
            "nolength" | "nobbox" => Ok(Value::Boolean(false)),
            _ => Ok(Value::Nil),
        }
    }

    fn set(&mut self, lua: &Lua, key: &str, v: Value) -> mlua::Result<()> {
        let mut s = self.source.borrow_mut();
        match key {
            "width" => self.size.width = dimension(lua, key, v)?,
            "height" => self.size.height = dimension(lua, key, v)?,
            "depth" => self.size.depth = dimension(lua, key, v)?,
            "transform" => self.transform = v.as_i64().unwrap_or(0),
            // What an image shows cannot change once its file is read.
            "filename" | "attr" | "colorspace" | "keepopen" | "page" | "pagebox" | "bbox"
                if s.found.is_some() =>
            {
                return Err(error(&format!("img.{key} is now read-only")));
            }
            "filename" => s.filename = v.as_string().map(|t| t.as_bytes().to_vec()),
            "attr" => s.attr = v.as_string().map(|t| t.as_bytes().to_vec()),
            "colorspace" => s.colorspace = v.as_i64(),
            "keepopen" => s.keep_open = v.as_boolean().unwrap_or(false),
            "page" => s.page = v.as_i64().map_or(1, |n| n.clamp(1, i32::MAX.into()) as u32),
            "pagebox" => {
                let name = v.as_string().map(|t| t.as_bytes().to_vec());
                let known = BOXES
                    .iter()
                    .position(|b| Some(b.as_bytes()) == name.as_deref());
                let Some(i) = known else {
                    return Err(error("img.pagebox needs the name of a page box"));
                };
                s.page_box = i;
            }
            _ => {}
        }
        Ok(())
    }
}

/// PostScript points in scaled points.
fn sp_of_bp(x: f64) -> i32 {
    (x * 65_781.76).round() as i32
}

fn error(text: &str) -> mlua::Error {
    mlua::Error::runtime(text)
}

/// The page box at position `i` of [`BOXES`].
fn page_box(i: usize) -> PageBox {
    match i {
        2 => PageBox::Crop,
        3 => PageBox::Bleed,
        4 => PageBox::Trim,
        5 => PageBox::Art,
        _ => PageBox::Media,
    }
}

fn type_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Pdf => "pdf",
        Kind::Jpeg => "jpg",
        Kind::Jpx => "jp2",
        Kind::Jbig2 => "jbig2",
        // The formats retex converts end up as a PNG's data does.
        _ => "png",
    }
}

/// The size before rotation: of a page in scaled points, of another image
/// in pixels.
fn file_size(f: &FoundImage) -> (i32, i32) {
    let (w, h) = f.natural;
    match f.info.bbox {
        Some(_) if f.info.rotate % 180 == 90 => (h, w),
        Some(_) => (w, h),
        None => (f.info.width_px as i32, f.info.height_px as i32),
    }
}

/// A size: scaled points, text such as `3cm`, or nil.
fn dimension(lua: &Lua, key: &str, v: Value) -> mlua::Result<Option<i32>> {
    match v {
        Value::Nil => Ok(None),
        Value::Integer(n) => Ok(Some(n as i32)),
        Value::Number(x) => Ok(Some(x.round() as i32)),
        Value::String(s) => {
            let s = s.to_str()?.to_owned();
            Ok(Some(with_engine(lua, |e| e.dimen_from_string(&s))? as i32))
        }
        _ => Err(error(&format!(
            "img.{key} needs integer or nil value or dimension string"
        ))),
    }
}

impl UserData for Image {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_meta_method(MetaMethod::Index, |lua, this, key: String| {
            this.get(lua, &key)
        });
        m.add_meta_method_mut(
            MetaMethod::NewIndex,
            |lua, this, (key, v): (String, Value)| this.set(lua, &key, v),
        );
        m.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            let s = this.source.borrow();
            let name = s.filename.as_deref().unwrap_or(b"unset");
            let name = String::from_utf8_lossy(name).into_owned();
            Ok(format!("<img {name} : {:p}>", this as *const Image))
        });
        m.add_meta_function(MetaMethod::Mul, |lua, (a, b): (Value, Value)| {
            let (factor, image) = match (&a, &b) {
                (Value::UserData(u), Value::Integer(n))
                | (Value::Integer(n), Value::UserData(u)) => (*n as f64, u),
                (Value::UserData(u), Value::Number(x)) | (Value::Number(x), Value::UserData(u)) => {
                    (*x, u)
                }
                _ => return Err(error("an image can be multiplied by a number")),
            };
            lua.create_userdata(image.borrow::<Image>()?.scaled(factor))
        });
    }
}

/// The image of the arguments of `img.<name>`: one image, or a table of
/// its fields.
fn image(lua: &Lua, name: &str, args: &MultiValue) -> mlua::Result<AnyUserData> {
    match (args.len(), args.front()) {
        (1, Some(Value::UserData(u))) if u.is::<Image>() => Ok(u.clone()),
        (1, Some(Value::Table(t))) => from_table(lua, t),
        (1, Some(_)) => Err(error(&format!(
            "bad argument #1 to 'img.{name}' (image.meta expected)"
        ))),
        _ => Err(error(&format!("img.{name} needs exactly 1 argument"))),
    }
}

fn from_table(lua: &Lua, t: &Table) -> mlua::Result<AnyUserData> {
    let mut image = Image::new();
    for pair in t.pairs::<Value, Value>() {
        let (k, v) = pair?;
        if let Value::String(k) = k {
            image.set(lua, &k.to_string_lossy(), v)?;
        }
    }
    lua.create_userdata(image)
}

/// Sets `img.<name>` to a function that does `f` with an image and returns
/// the image.
fn on_image(
    lua: &Lua,
    t: &Table,
    name: &'static str,
    f: impl Fn(&Lua, &mut Image) -> mlua::Result<()> + 'static,
) -> mlua::Result<()> {
    let call = move |lua: &Lua, args: MultiValue| {
        let u = image(lua, name, &args)?;
        f(lua, &mut *u.borrow_mut::<Image>()?)?;
        Ok(u)
    };
    t.set(name, lua.create_function(call)?)
}

/// Installs `img`.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let t = lua.create_table()?;
    t.set(
        "new",
        lua.create_function(|lua, v: Value| match v {
            Value::Nil => lua.create_userdata(Image::new()),
            Value::Table(t) => from_table(lua, &t),
            _ => Err(error("img.new needs table as optional argument")),
        })?,
    )?;
    on_image(lua, &t, "scan", |lua, i| i.scan(lua))?;
    on_image(lua, &t, "write", |lua, i| {
        let p = i.node(lua)?;
        with_engine(lua, |e| e.tail_append(p))
    })?;
    on_image(lua, &t, "immediatewrite", |lua, i| {
        i.resource(lua, true).map(|_| ())
    })?;
    t.set(
        "copy",
        lua.create_function(|lua, args: MultiValue| {
            let u = image(lua, "copy", &args)?;
            let copy = u.borrow::<Image>()?.scaled(1.0);
            lua.create_userdata(copy)
        })?,
    )?;
    t.set(
        "node",
        lua.create_function(|lua, args: MultiValue| {
            let u = image(lua, "node", &args)?;
            let p = u.borrow_mut::<Image>()?.node(lua)?;
            crate::nodelib::wrap(lua, p, false)
        })?,
    )?;
    for name in ["keys", "fields"] {
        t.set(
            name,
            lua.create_function(|lua, ()| lua.create_sequence_from(KEYS))?,
        )?;
    }
    t.set(
        "boxes",
        lua.create_function(|lua, ()| lua.create_sequence_from(BOXES))?,
    )?;
    t.set(
        "types",
        lua.create_function(|lua, ()| {
            let t = lua.create_table()?;
            for (i, name) in TYPES.iter().enumerate() {
                t.set(i, *name)?;
            }
            Ok(t)
        })?,
    )?;
    lua.globals().set("img", t)
}
