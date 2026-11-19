//! biblatex's control file (`.bcf`): options, the data model, templates,
//! source maps, citations and data lists (biber's `bcf.rng` schema).

use std::collections::HashMap;

use roxmltree::Node;

/// An option's value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OptVal {
    Single(String),
    /// A multivalued option, in order, each value with its `type`
    /// attribute (`labeldatespec`).
    Multi(Vec<(String, String)>),
}

impl OptVal {
    pub fn as_str(&self) -> &str {
        match self {
            OptVal::Single(s) => s,
            OptVal::Multi(v) => v.first().map_or("", |(s, _)| s),
        }
    }
}

/// Options by name.
pub(crate) type Options = HashMap<String, OptVal>;

/// A field of the data model.
#[derive(Debug, Clone)]
pub(crate) struct FieldDef {
    pub list: bool,
    pub datatype: String,
    pub skip_output: bool,
    pub nullok: bool,
}

/// The data model.
#[derive(Debug, Default)]
pub(crate) struct DataModel {
    pub types: Vec<String>,
    pub fields: HashMap<String, FieldDef>,
    /// The fields in the order of the data model.
    pub field_order: Vec<String>,
    /// The fields allowed per entry type (`ALL` for all types).
    pub entryfields: HashMap<String, Vec<String>>,
    pub multiscript: Vec<String>,
    pub constants: HashMap<String, String>,
}

/// A step of a source map.
#[derive(Debug, Clone, Default)]
pub(crate) struct MapStep {
    pub attrs: HashMap<String, String>,
}

impl MapStep {
    pub fn get(&self, k: &str) -> Option<&str> {
        self.attrs.get(k).map(String::as_str)
    }

    pub fn flag(&self, k: &str) -> bool {
        matches!(self.get(k), Some("1" | "true"))
    }
}

/// A map of a source map.
#[derive(Debug, Clone, Default)]
pub(crate) struct Map {
    pub attrs: HashMap<String, String>,
    pub per_type: Vec<String>,
    pub per_nottype: Vec<String>,
    pub per_datasource: Vec<String>,
    pub steps: Vec<MapStep>,
}

/// A source map's maps, of one level.
#[derive(Debug, Clone, Default)]
pub(crate) struct Maps {
    pub datatype: String,
    pub level: String,
    pub overwrite: bool,
    pub maps: Vec<Map>,
}

/// A part of a template (name part with attributes).
#[derive(Debug, Clone, Default)]
pub(crate) struct Part {
    pub name: String,
    pub attrs: HashMap<String, String>,
}

impl Part {
    pub fn get(&self, k: &str) -> Option<&str> {
        self.attrs.get(k).map(String::as_str)
    }

    pub fn flag(&self, k: &str) -> bool {
        matches!(self.get(k), Some("1" | "true"))
    }
}

/// An element of a sorting template: its items, and whether it is final
/// or descending.
#[derive(Debug, Clone, Default)]
pub(crate) struct SortElement {
    pub attrs: HashMap<String, String>,
    pub items: Vec<Part>,
}

/// A sorting template.
#[derive(Debug, Clone, Default)]
pub(crate) struct SortTemplate {
    pub locale: Option<String>,
    pub elements: Vec<SortElement>,
}

/// A label element of a label template: alternatives tried in order.
pub(crate) type LabelElement = Vec<Part>;

/// A citation of a section.
#[derive(Debug, Clone)]
pub(crate) struct CiteKey {
    pub key: String,
    pub nocite: bool,
    /// The citation command's order, and the key's order within all.
    pub order: i64,
    pub intorder: i64,
}

/// A section.
#[derive(Debug, Clone, Default)]
pub(crate) struct Section {
    pub number: u32,
    pub citekeys: Vec<CiteKey>,
    pub datasources: Vec<String>,
}

/// A data list of a section.
#[derive(Debug, Clone, Default)]
pub(crate) struct DataList {
    pub section: u32,
    pub name: String,
    pub ty: String,
    pub attrs: HashMap<String, String>,
    pub filters: Vec<Part>,
}

/// The control file.
#[derive(Debug, Default)]
pub(crate) struct Bcf {
    /// A data source retex-bib does not read (BibLaTeXML, RIS, remote
    /// files).
    pub unsupported: Option<String>,
    pub biber: Options,
    pub global: Options,
    /// Per entry type.
    pub per_type: HashMap<String, Options>,
    pub datamodel: DataModel,
    pub sourcemaps: Vec<Maps>,
    pub labelalpha: HashMap<String, Vec<LabelElement>>,
    pub labelalphaname: HashMap<String, Vec<Part>>,
    pub extradate_scope: Vec<Vec<String>>,
    pub inheritance: Inheritance,
    pub uniquename: HashMap<String, Vec<Part>>,
    pub namehash: HashMap<String, Vec<Part>>,
    /// Sorting name key templates: key parts, each a list of parts.
    pub sortingnamekey: HashMap<String, Vec<Vec<Part>>>,
    /// `presort` per type (`""` for all).
    pub presort: HashMap<String, String>,
    pub sorting: HashMap<String, SortTemplate>,
    pub sections: Vec<Section>,
    pub datalists: Vec<DataList>,
    /// Options allowed per scope (`ENTRY`, `NAMELIST`...).
    pub optionscope: HashMap<String, Vec<(String, String)>>,
    pub datafieldsets: HashMap<String, Vec<Part>>,
    pub nosort: Vec<(String, String)>,
    pub noinit: Vec<String>,
    pub nolabel: Vec<String>,
    pub transliteration: Vec<Part>,
}

/// Inheritance rules (crossref).
#[derive(Debug, Default, Clone)]
pub(crate) struct Inheritance {
    pub inherit_all: bool,
    pub override_target: bool,
    /// Default per-type-pair rules: (source, target, inherit_all,
    /// override_target).
    pub type_defaults: Vec<(String, String, Option<bool>, Option<bool>)>,
    pub inherits: Vec<Inherit>,
}

/// An inheritance rule: for the type pairs, the fields mapped.
#[derive(Debug, Default, Clone)]
pub(crate) struct Inherit {
    pub pairs: Vec<(String, String)>,
    /// (source field, target field, override, skip).
    pub fields: Vec<(String, Option<String>, Option<bool>, bool)>,
}

fn attrs(n: Node) -> HashMap<String, String> {
    n.attributes()
        .map(|a| (a.name().to_owned(), a.value().to_owned()))
        .collect()
}

fn text(n: Node) -> String {
    n.text().unwrap_or("").trim().to_owned()
}

fn elems<'a, 'i>(n: Node<'a, 'i>, name: &'a str) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children()
        .filter(move |c| c.is_element() && c.tag_name().name() == name)
}

fn parts(n: Node, name: &str) -> Vec<Part> {
    let mut v: Vec<(i64, Part)> = elems(n, name)
        .map(|c| {
            let a = attrs(c);
            let order = a.get("order").and_then(|o| o.parse().ok()).unwrap_or(0);
            (
                order,
                Part {
                    name: text(c),
                    attrs: a,
                },
            )
        })
        .collect();
    v.sort_by_key(|(o, _)| *o);
    v.into_iter().map(|(_, p)| p).collect()
}

fn options(n: Node) -> Options {
    let mut out = Options::new();
    for o in elems(n, "option") {
        let key = elems(o, "key").next().map(text).unwrap_or_default();
        let mut vals: Vec<(i64, String, String)> = elems(o, "value")
            .map(|v| {
                let a = attrs(v);
                (
                    a.get("order").and_then(|x| x.parse().ok()).unwrap_or(0),
                    text(v),
                    a.get("type").cloned().unwrap_or_default(),
                )
            })
            .collect();
        let val = if o.attribute("type") == Some("multivalued") {
            vals.sort_by_key(|(o, _, _)| *o);
            OptVal::Multi(vals.into_iter().map(|(_, v, t)| (v, t)).collect())
        } else {
            OptVal::Single(vals.pop().map(|(_, v, _)| v).unwrap_or_default())
        };
        out.insert(key, val);
    }
    out
}

/// Parses the control file.
pub(crate) fn parse(xml: &str) -> Result<Bcf, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    let mut bcf = Bcf::default();
    for n in root.children().filter(Node::is_element) {
        match n.tag_name().name() {
            "options" => {
                let o = options(n);
                match (n.attribute("component"), n.attribute("type")) {
                    (Some("biber"), _) => bcf.biber.extend(o),
                    (_, Some("global")) => bcf.global.extend(o),
                    (_, Some(t)) => bcf.per_type.entry(t.to_owned()).or_default().extend(o),
                    _ => {}
                }
            }
            "optionscope" => {
                let ty = n.attribute("type").unwrap_or("").to_owned();
                let v = elems(n, "option")
                    .map(|o| (text(o), o.attribute("datatype").unwrap_or("").to_owned()))
                    .collect();
                bcf.optionscope.insert(ty, v);
            }
            "datafieldset" => {
                let name = n.attribute("name").unwrap_or("").to_owned();
                let v = elems(n, "member")
                    .map(|m| Part {
                        name: String::new(),
                        attrs: attrs(m),
                    })
                    .collect();
                bcf.datafieldsets.insert(name, v);
            }
            "sourcemap" => {
                for ms in elems(n, "maps") {
                    let a = attrs(ms);
                    let mut maps = Maps {
                        datatype: a.get("datatype").cloned().unwrap_or_default(),
                        level: a.get("level").cloned().unwrap_or_default(),
                        overwrite: matches!(a.get("map_overwrite").map(String::as_str), Some("1")),
                        maps: Vec::new(),
                    };
                    for m in elems(ms, "map") {
                        let mut map = Map {
                            attrs: attrs(m),
                            ..Default::default()
                        };
                        for c in m.children().filter(Node::is_element) {
                            match c.tag_name().name() {
                                "per_type" => map.per_type.push(text(c)),
                                "per_nottype" => map.per_nottype.push(text(c)),
                                "per_datasource" => map.per_datasource.push(text(c)),
                                "map_step" => map.steps.push(MapStep { attrs: attrs(c) }),
                                _ => {}
                            }
                        }
                        maps.maps.push(map);
                    }
                    bcf.sourcemaps.push(maps);
                }
            }
            "labelalphanametemplate" => {
                let name = n.attribute("name").unwrap_or("global").to_owned();
                bcf.labelalphaname.insert(name, parts(n, "namepart"));
            }
            "labelalphatemplate" => {
                let ty = n.attribute("type").unwrap_or("global").to_owned();
                let mut els: Vec<(i64, LabelElement)> = elems(n, "labelelement")
                    .map(|e| {
                        (
                            e.attribute("order")
                                .and_then(|o| o.parse().ok())
                                .unwrap_or(0),
                            elems(e, "labelpart")
                                .map(|p| Part {
                                    name: text(p),
                                    attrs: attrs(p),
                                })
                                .collect(),
                        )
                    })
                    .collect();
                els.sort_by_key(|(o, _)| *o);
                bcf.labelalpha
                    .insert(ty, els.into_iter().map(|(_, e)| e).collect());
            }
            "extradatespec" => {
                for s in elems(n, "scope") {
                    let f: Vec<String> = parts(s, "field").into_iter().map(|p| p.name).collect();
                    bcf.extradate_scope.push(f);
                }
            }
            "inheritance" => bcf.inheritance = inheritance(n),
            "uniquenametemplate" => {
                let name = n.attribute("name").unwrap_or("global").to_owned();
                bcf.uniquename.insert(name, parts(n, "namepart"));
            }
            "namehashtemplate" => {
                let name = n.attribute("name").unwrap_or("global").to_owned();
                bcf.namehash.insert(name, parts(n, "namepart"));
            }
            "sortingnamekeytemplate" => {
                let name = n.attribute("name").unwrap_or("global").to_owned();
                let mut kps: Vec<(i64, Vec<Part>)> = elems(n, "keypart")
                    .map(|k| {
                        (
                            k.attribute("order")
                                .and_then(|o| o.parse().ok())
                                .unwrap_or(0),
                            parts(k, "part"),
                        )
                    })
                    .collect();
                kps.sort_by_key(|(o, _)| *o);
                bcf.sortingnamekey
                    .insert(name, kps.into_iter().map(|(_, k)| k).collect());
            }
            "presort" => {
                let ty = n.attribute("type").unwrap_or("").to_owned();
                bcf.presort.insert(ty, text(n));
            }
            "noinits" => {
                for c in elems(n, "noinit") {
                    if let Some(v) = c.attribute("value") {
                        bcf.noinit.push(v.to_owned());
                    }
                }
            }
            "nosorts" => {
                for c in elems(n, "nosort") {
                    bcf.nosort.push((
                        c.attribute("field").unwrap_or("").to_owned(),
                        c.attribute("value").unwrap_or("").to_owned(),
                    ));
                }
            }
            "nolabels" => {
                for c in elems(n, "nolabel") {
                    if let Some(v) = c.attribute("value") {
                        bcf.nolabel.push(v.to_owned());
                    }
                }
            }
            "datamodel" => bcf.datamodel = datamodel(n),
            "bibdata" => {
                let num = n
                    .attribute("section")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                let mut ds = Vec::new();
                for d in elems(n, "datasource") {
                    let datatype = d.attribute("datatype").unwrap_or("bibtex");
                    let ty = d.attribute("type").unwrap_or("file");
                    if datatype == "bibtex" && ty == "file" {
                        ds.push(text(d));
                    } else {
                        bcf.unsupported = Some(format!("{datatype} data source ({ty})"));
                    }
                }
                section_mut(&mut bcf, num).datasources.extend(ds);
            }
            "section" => {
                let num = n
                    .attribute("number")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                let mut keys: Vec<(i64, CiteKey)> = elems(n, "citekey")
                    .map(|c| {
                        (
                            c.attribute("order")
                                .and_then(|o| o.parse().ok())
                                .unwrap_or(0),
                            CiteKey {
                                key: text(c),
                                nocite: c.attribute("nocite") == Some("1"),
                                order: c
                                    .attribute("order")
                                    .and_then(|o| o.parse().ok())
                                    .unwrap_or(0),
                                intorder: c
                                    .attribute("intorder")
                                    .and_then(|o| o.parse().ok())
                                    .unwrap_or(0),
                            },
                        )
                    })
                    .collect();
                keys.sort_by_key(|(o, _)| *o);
                section_mut(&mut bcf, num)
                    .citekeys
                    .extend(keys.into_iter().map(|(_, k)| k));
            }
            "sortingtemplate" => {
                let name = n.attribute("name").unwrap_or("").to_owned();
                let mut els: Vec<(i64, SortElement)> = elems(n, "sort")
                    .map(|s| {
                        let a = attrs(s);
                        (
                            a.get("order").and_then(|o| o.parse().ok()).unwrap_or(0),
                            SortElement {
                                items: parts(s, "sortitem"),
                                attrs: a,
                            },
                        )
                    })
                    .collect();
                els.sort_by_key(|(o, _)| *o);
                bcf.sorting.insert(
                    name,
                    SortTemplate {
                        locale: n.attribute("locale").map(str::to_owned),
                        elements: els.into_iter().map(|(_, e)| e).collect(),
                    },
                );
            }
            "datalist" => {
                let a = attrs(n);
                bcf.datalists.push(DataList {
                    section: a.get("section").and_then(|s| s.parse().ok()).unwrap_or(0),
                    name: a.get("name").cloned().unwrap_or_default(),
                    ty: a.get("type").cloned().unwrap_or_else(|| "entry".into()),
                    filters: elems(n, "filter")
                        .map(|f| Part {
                            name: text(f),
                            attrs: attrs(f),
                        })
                        .collect(),
                    attrs: a,
                });
            }
            "transliteration" => bcf.transliteration = parts(n, "translit"),
            _ => {}
        }
    }
    Ok(bcf)
}

fn section_mut(bcf: &mut Bcf, num: u32) -> &mut Section {
    if let Some(i) = bcf.sections.iter().position(|s| s.number == num) {
        return &mut bcf.sections[i];
    }
    bcf.sections.push(Section {
        number: num,
        ..Default::default()
    });
    bcf.sections.last_mut().unwrap()
}

fn bool_attr(n: Node, k: &str) -> Option<bool> {
    n.attribute(k).map(|v| v == "true" || v == "1")
}

fn inheritance(n: Node) -> Inheritance {
    let mut inh = Inheritance::default();
    for c in n.children().filter(Node::is_element) {
        match c.tag_name().name() {
            "defaults" => {
                inh.inherit_all = bool_attr(c, "inherit_all").unwrap_or(true);
                inh.override_target = bool_attr(c, "override_target").unwrap_or(false);
                for tp in elems(c, "type_pair") {
                    inh.type_defaults.push((
                        tp.attribute("source").unwrap_or("*").to_owned(),
                        tp.attribute("target").unwrap_or("*").to_owned(),
                        bool_attr(tp, "inherit_all"),
                        bool_attr(tp, "override_target"),
                    ));
                }
            }
            "inherit" => {
                let mut rule = Inherit::default();
                for e in c.children().filter(Node::is_element) {
                    match e.tag_name().name() {
                        "type_pair" => rule.pairs.push((
                            e.attribute("source").unwrap_or("*").to_owned(),
                            e.attribute("target").unwrap_or("*").to_owned(),
                        )),
                        "field" => rule.fields.push((
                            e.attribute("source").unwrap_or("").to_owned(),
                            e.attribute("target").map(str::to_owned),
                            bool_attr(e, "override_target"),
                            bool_attr(e, "skip").unwrap_or(false),
                        )),
                        _ => {}
                    }
                }
                inh.inherits.push(rule);
            }
            _ => {}
        }
    }
    inh
}

impl DataModel {
    /// The name parts, in the data model's order: the last `nameparts`
    /// constant (biblatex-fiwi declares a second one, with truefamily and
    /// truegiven), else biblatex's default.
    pub fn nameparts(&self) -> Vec<&str> {
        match self.constants.get("nameparts") {
            Some(v) if !v.trim().is_empty() => v.split(',').map(str::trim).collect(),
            _ => super::names::DEFAULT_PARTS.to_vec(),
        }
    }
}

fn datamodel(n: Node) -> DataModel {
    let mut dm = DataModel::default();
    for c in n.children().filter(Node::is_element) {
        match c.tag_name().name() {
            "constants" => {
                for k in elems(c, "constant") {
                    dm.constants
                        .insert(k.attribute("name").unwrap_or("").to_owned(), text(k));
                }
            }
            "entrytypes" => dm.types = elems(c, "entrytype").map(text).collect(),
            "fields" => {
                for f in elems(c, "field") {
                    let name = text(f);
                    let a = attrs(f);
                    let get = |k: &str| a.get(k).cloned().unwrap_or_default();
                    dm.field_order.push(name.clone());
                    dm.fields.insert(
                        name,
                        FieldDef {
                            list: get("fieldtype") == "list",
                            datatype: get("datatype"),
                            skip_output: get("skip_output") == "true",
                            nullok: get("nullok") == "true",
                        },
                    );
                }
            }
            "entryfields" => {
                let types: Vec<String> = elems(c, "entrytype").map(text).collect();
                let fields: Vec<String> = elems(c, "field").map(text).collect();
                let types = if types.is_empty() {
                    vec!["ALL".to_owned()]
                } else {
                    types
                };
                for t in types {
                    dm.entryfields
                        .entry(t)
                        .or_default()
                        .extend(fields.iter().cloned());
                }
            }
            "multiscriptfields" => dm.multiscript = elems(c, "field").map(text).collect(),
            _ => {}
        }
    }
    dm
}
