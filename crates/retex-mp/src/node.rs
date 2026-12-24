//! Nodes (`mp_node` and the structures that extend it in `mp.w`).
//!
//! Every node has the common part of `mp_node_data` (`type`, `name_type`,
//! `link` and the value data); what the larger C structures add is in
//! [`Ext`]. The accessors are named after `mp.w`'s macros; one used on a
//! node of the wrong structure panics, as the C code would read garbage.

use std::rc::Rc;

use crate::Mp;
use crate::codes::*;
use crate::knot::KnotId;
use crate::number::Number;
use crate::sym::SymId;

/// A string value (`mp_string`); strings are shared, not reference-counted
/// by hand.
pub type Str = Rc<[u8]>;

/// A node in the arena; [`NodeId::NULL`] is no node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct NodeId(pub u32);

impl NodeId {
    /// No node (`NULL`).
    pub const NULL: NodeId = NodeId(0);
    /// `MP_VOID`: a non-null pointer to no node.
    pub const VOID: NodeId = NodeId(1);

    /// Whether this is [`NodeId::NULL`].
    pub(crate) fn is_null(self) -> bool {
        self.0 == 0
    }
}

/// `mp_independent_data`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Indep {
    /// `indep_scale`.
    pub scale: i32,
    /// `indep_value` (also `sym_info` and `equiv`).
    pub serial: i32,
}

/// The value fields of a node (`mp_value_data`).
#[derive(Clone, Debug, Default)]
pub struct Data {
    /// `indep`.
    pub indep: Indep,
    /// `n`: the number.
    pub n: Number,
    /// `str`.
    pub str: Option<Str>,
    /// `sym`.
    pub sym: SymId,
    /// `node`.
    pub node: NodeId,
    /// `p`: a path or pen.
    pub p: KnotId,
}

/// A graphical object (`mp_fill_node_data`, `mp_stroked_node_data`,
/// `mp_text_node_data`: their fields together).
#[derive(Clone, Debug, Default)]
#[allow(missing_docs)] // the fields of `mp.w`'s structures
pub struct GrObj {
    pub color_model: i32,
    pub red: Number,
    pub green: Number,
    pub blue: Number,
    pub black: Number,
    pub pre_script: Option<Str>,
    pub post_script: Option<Str>,
    pub path_p: KnotId,
    pub pen_p: KnotId,
    pub ljoin: u8,
    pub miterlim: Number,
    pub lcap: u8,
    pub dash_p: NodeId,
    pub dash_scale: Number,
    pub text_p: Option<Str>,
    pub font_n: i32,
    pub width: Number,
    pub height: Number,
    pub depth: Number,
    pub tx: Number,
    pub ty: Number,
    pub txx: Number,
    pub txy: Number,
    pub tyx: Number,
    pub tyy: Number,
}

/// An edge header (`mp_edge_header_node_data`), apart from its dash part.
#[derive(Clone, Debug, Default)]
#[allow(missing_docs)] // the fields of `mp.w`'s structures
pub struct EdgeHeader {
    pub minx: Number,
    pub miny: Number,
    pub maxx: Number,
    pub maxy: Number,
    pub bblast: NodeId,
    pub bbtype: i32,
    pub list: NodeId,
    pub obj_tail: NodeId,
    pub ref_count: i32,
}

/// The fields of a dash node, also the first ones of an edge header.
#[derive(Clone, Debug, Default)]
#[allow(missing_docs)] // the fields of `mp.w`'s structures
pub struct Dash {
    pub start_x: Number,
    pub stop_x: Number,
    pub dash_y: Number,
    pub dash_info: NodeId,
}

/// What a node has beyond `mp_node_data`.
#[derive(Clone, Debug, Default)]
#[allow(missing_docs)] // the fields of `mp.w`'s structures
pub enum Ext {
    /// Symbolic and token nodes: nothing.
    #[default]
    None,
    /// Value, attribute, subscript and dependency nodes
    /// (`mp_value_node_data`).
    Value {
        subscript: Number,
        hashloc: SymId,
        parent: NodeId,
        attr_head: NodeId,
        subscr_head: NodeId,
    },
    /// Pair, transform, color and cmykcolor nodes: their parts, in the
    /// order of the C structures (x, y; tx, ty, xx, yx, xy, yy; red, green,
    /// blue; cyan, magenta, yellow, black).
    Parts([NodeId; 6]),
    /// Fill, stroked and text nodes.
    Gr(Box<GrObj>),
    /// Start clip and start bounds nodes: their path.
    Path(KnotId),
    /// Dash nodes.
    Dash(Box<Dash>),
    /// Edge headers.
    Edges(Box<(Dash, EdgeHeader)>),
    /// If nodes: `if_line_field`.
    If(i32),
}

/// A node.
#[derive(Clone, Debug, Default)]
pub struct Node {
    /// `type`.
    pub ty: u16,
    /// `name_type`.
    pub name_type: u16,
    /// `link`.
    pub link: NodeId,
    /// The value fields.
    pub data: Data,
    /// The fields of the larger structures.
    pub ext: Ext,
}

/// The node arena.
#[derive(Clone, Debug)]
pub struct Nodes {
    nodes: Vec<Node>,
    free: Vec<NodeId>,
}

impl Default for Nodes {
    fn default() -> Nodes {
        Nodes::new()
    }
}

impl Nodes {
    /// An empty arena: index 0 is `NULL`, 1 is `MP_VOID`.
    pub(crate) fn new() -> Nodes {
        Nodes {
            nodes: vec![Node::default(), Node::default()],
            free: Vec::new(),
        }
    }

    /// Allocates a node.
    pub(crate) fn alloc(&mut self, n: Node) -> NodeId {
        if let Some(id) = self.free.pop() {
            self.nodes[id.0 as usize] = n;
            id
        } else {
            self.nodes.push(n);
            NodeId(self.nodes.len() as u32 - 1)
        }
    }

    /// Frees a node.
    pub(crate) fn release(&mut self, id: NodeId) {
        if id.0 > 1 {
            self.nodes[id.0 as usize] = Node::default();
            self.free.push(id);
        }
    }
}

impl std::ops::Index<NodeId> for Nodes {
    type Output = Node;
    fn index(&self, id: NodeId) -> &Node {
        // The null node: a structure the job's errors left inconsistent
        // (MetaPost crashes there), a confusion.
        if id.0 <= 1 {
            crate::number::confusion("null node");
        }
        &self.nodes[id.0 as usize]
    }
}

impl std::ops::IndexMut<NodeId> for Nodes {
    fn index_mut(&mut self, id: NodeId) -> &mut Node {
        // The null node: a structure the job's errors left inconsistent
        // (MetaPost crashes there), a confusion.
        if id.0 <= 1 {
            crate::number::confusion("null node");
        }
        &mut self.nodes[id.0 as usize]
    }
}

macro_rules! value_field {
    ($get:ident, $set:ident, $field:ident, $t:ty) => {
        #[doc = concat!("`", stringify!($get), "` of a value node.")]
        #[track_caller]
        pub fn $get(&self, p: NodeId) -> $t {
            match &self.nodes[p].ext {
                Ext::Value { $field, .. } => *$field,
                // A structure the job's errors left inconsistent (MetaPost
                // reads garbage there or crashes): a confusion.
                _ => crate::number::confusion(stringify!($get)),
            }
        }
        #[doc = concat!("Sets `", stringify!($get), "` of a value node.")]
        pub fn $set(&mut self, p: NodeId, v: $t) {
            match &mut self.nodes[p].ext {
                Ext::Value { $field, .. } => *$field = v,
                _ => crate::number::confusion(stringify!($set)),
            }
        }
    };
}

macro_rules! dash_field {
    ($get:ident, $set:ident, $field:ident, $t:ty) => {
        #[doc = concat!("`", stringify!($get), "` of a dash node or edge header.")]
        pub fn $get(&self, p: NodeId) -> $t {
            match &self.nodes[p].ext {
                Ext::Dash(d) => d.$field,
                Ext::Edges(e) => e.0.$field,
                _ => crate::number::confusion(stringify!($get)),
            }
        }
        #[doc = concat!("Sets `", stringify!($get), "` of a dash node or edge header.")]
        pub fn $set(&mut self, p: NodeId, v: $t) {
            match &mut self.nodes[p].ext {
                Ext::Dash(d) => d.$field = v,
                Ext::Edges(e) => e.0.$field = v,
                _ => crate::number::confusion(stringify!($set)),
            }
        }
    };
}

impl Mp {
    /// The node `p`.
    pub(crate) fn n(&self, p: NodeId) -> &Node {
        &self.nodes[p]
    }

    /// The node `p`, to change.
    pub(crate) fn nm(&mut self, p: NodeId) -> &mut Node {
        &mut self.nodes[p]
    }

    /// `mp_link`.
    pub(crate) fn link(&self, p: NodeId) -> NodeId {
        self.nodes[p].link
    }

    /// `set_mp_link`.
    pub(crate) fn set_link(&mut self, p: NodeId, q: NodeId) {
        self.nodes[p].link = q;
    }

    /// `mp_type`.
    pub(crate) fn ty(&self, p: NodeId) -> u16 {
        self.nodes[p].ty
    }

    /// Sets `mp_type`.
    pub(crate) fn set_ty(&mut self, p: NodeId, t: u16) {
        self.nodes[p].ty = t;
    }

    /// `mp_name_type`.
    pub(crate) fn name_type(&self, p: NodeId) -> u16 {
        self.nodes[p].name_type
    }

    /// Sets `mp_name_type`.
    pub(crate) fn set_name_type(&mut self, p: NodeId, t: u16) {
        self.nodes[p].name_type = t;
    }

    /// `value_number` (also `dep_value`).
    pub(crate) fn value_number(&self, p: NodeId) -> Number {
        self.nodes[p].data.n
    }

    /// `set_value_number`: also clears the node, string and knot.
    pub(crate) fn set_value_number(&mut self, p: NodeId, v: Number) {
        let d = &mut self.nodes[p].data;
        d.p = KnotId::NULL;
        d.str = None;
        d.node = NodeId::NULL;
        d.n = v;
    }

    /// `value_node`.
    pub(crate) fn value_node(&self, p: NodeId) -> NodeId {
        self.nodes[p].data.node
    }

    /// `set_value_node`: also clears the knot and string, and zeroes the
    /// number.
    pub(crate) fn set_value_node(&mut self, p: NodeId, v: NodeId) {
        let z = self.math.zero();
        let d = &mut self.nodes[p].data;
        d.p = KnotId::NULL;
        d.str = None;
        d.node = v;
        d.n = z;
    }

    /// `value_str`.
    pub(crate) fn value_str(&self, p: NodeId) -> Option<Str> {
        self.nodes[p].data.str.clone()
    }

    /// `set_value_str`: also clears the knot and node, and zeroes the
    /// number.
    pub(crate) fn set_value_str(&mut self, p: NodeId, v: Option<Str>) {
        let z = self.math.zero();
        let d = &mut self.nodes[p].data;
        d.p = KnotId::NULL;
        d.str = v;
        d.node = NodeId::NULL;
        d.n = z;
    }

    /// `value_knot`.
    pub(crate) fn value_knot(&self, p: NodeId) -> KnotId {
        self.nodes[p].data.p
    }

    /// `set_value_knot`: also clears the string and node, and zeroes the
    /// number.
    pub(crate) fn set_value_knot(&mut self, p: NodeId, v: KnotId) {
        let z = self.math.zero();
        let d = &mut self.nodes[p].data;
        d.p = v;
        d.str = None;
        d.node = NodeId::NULL;
        d.n = z;
    }

    /// `value_sym` (also `mp_sym_sym`).
    pub(crate) fn value_sym(&self, p: NodeId) -> SymId {
        self.nodes[p].data.sym
    }

    /// `set_value_sym` (also `set_mp_sym_sym`).
    pub(crate) fn set_value_sym(&mut self, p: NodeId, v: SymId) {
        self.nodes[p].data.sym = v;
    }

    /// `indep_value` (also `mp_sym_info`).
    pub(crate) fn indep_value(&self, p: NodeId) -> i32 {
        self.nodes[p].data.indep.serial
    }

    /// `set_indep_value` (also `set_mp_sym_info`).
    pub(crate) fn set_indep_value(&mut self, p: NodeId, v: i32) {
        self.nodes[p].data.indep.serial = v;
    }

    /// `indep_scale`.
    pub(crate) fn indep_scale(&self, p: NodeId) -> i32 {
        self.nodes[p].data.indep.scale
    }

    /// `set_indep_scale`.
    pub(crate) fn set_indep_scale(&mut self, p: NodeId, v: i32) {
        self.nodes[p].data.indep.scale = v;
    }

    value_field!(subscript, set_subscript, subscript, Number);
    value_field!(hashloc, set_hashloc, hashloc, SymId);
    value_field!(parent, set_parent, parent, NodeId);
    value_field!(attr_head, set_attr_head, attr_head, NodeId);
    value_field!(subscr_head, set_subscr_head, subscr_head, NodeId);

    /// `dep_info`.
    #[track_caller]
    pub(crate) fn dep_info(&self, p: NodeId) -> NodeId {
        self.parent(p)
    }

    /// `set_dep_info`.
    #[track_caller]
    pub(crate) fn set_dep_info(&mut self, p: NodeId, q: NodeId) {
        self.set_parent(p, q);
    }

    /// `dep_list`.
    #[track_caller]
    pub(crate) fn dep_list(&self, p: NodeId) -> NodeId {
        self.attr_head(p)
    }

    /// `set_dep_list`.
    #[track_caller]
    pub(crate) fn set_dep_list(&mut self, p: NodeId, q: NodeId) {
        self.set_attr_head(p, q);
    }

    /// `prev_dep`.
    pub(crate) fn prev_dep(&self, p: NodeId) -> NodeId {
        self.subscr_head(p)
    }

    /// `set_prev_dep`.
    pub(crate) fn set_prev_dep(&mut self, p: NodeId, q: NodeId) {
        self.set_subscr_head(p, q);
    }

    /// Part `i` of a pair, transform, color or cmykcolor node.
    pub(crate) fn part(&self, p: NodeId, i: usize) -> NodeId {
        match &self.nodes[p].ext {
            Ext::Parts(a) => a[i],
            e => panic!("part of {e:?}"),
        }
    }

    /// Sets part `i` of a big node.
    pub(crate) fn set_part(&mut self, p: NodeId, i: usize, q: NodeId) {
        match &mut self.nodes[p].ext {
            Ext::Parts(a) => a[i] = q,
            e => panic!("set_part of {e:?}"),
        }
    }

    /// The graphical object fields of a fill, stroked or text node.
    pub(crate) fn gr(&self, p: NodeId) -> &GrObj {
        match &self.nodes[p].ext {
            Ext::Gr(g) => g,
            e => panic!("graphical object fields of {e:?}"),
        }
    }

    /// The graphical object fields, to change.
    pub(crate) fn grm(&mut self, p: NodeId) -> &mut GrObj {
        match &mut self.nodes[p].ext {
            Ext::Gr(g) => g,
            e => panic!("graphical object fields of {e:?}"),
        }
    }

    /// `mp_path_p`: the path of a fill or stroked node, or of a start clip
    /// or start bounds node.
    pub(crate) fn path_p(&self, p: NodeId) -> KnotId {
        match &self.nodes[p].ext {
            Ext::Gr(g) => g.path_p,
            Ext::Path(k) => *k,
            e => panic!("mp_path_p of {e:?}"),
        }
    }

    /// Sets `mp_path_p`.
    pub(crate) fn set_path_p(&mut self, p: NodeId, k: KnotId) {
        match &mut self.nodes[p].ext {
            Ext::Gr(g) => g.path_p = k,
            Ext::Path(q) => *q = k,
            e => panic!("set mp_path_p of {e:?}"),
        }
    }

    dash_field!(start_x, set_start_x, start_x, Number);
    dash_field!(stop_x, set_stop_x, stop_x, Number);
    dash_field!(dash_y, set_dash_y, dash_y, Number);
    dash_field!(dash_info, set_dash_info, dash_info, NodeId);

    /// The edge header fields of `h`.
    pub(crate) fn eh(&self, h: NodeId) -> &EdgeHeader {
        match &self.nodes[h].ext {
            Ext::Edges(e) => &e.1,
            e => panic!("edge header fields of {e:?}"),
        }
    }

    /// The edge header fields, to change.
    pub(crate) fn ehm(&mut self, h: NodeId) -> &mut EdgeHeader {
        match &mut self.nodes[h].ext {
            Ext::Edges(e) => &mut e.1,
            e => panic!("edge header fields of {e:?}"),
        }
    }

    /// `if_line_field`.
    pub(crate) fn if_line_field(&self, p: NodeId) -> i32 {
        match &self.nodes[p].ext {
            Ext::If(l) => *l,
            e => panic!("if_line_field of {e:?}"),
        }
    }

    /// A new node.
    pub(crate) fn new_node(&mut self, ty: u16, name_type: u16, ext: Ext) -> NodeId {
        let z = self.math.zero();
        self.nodes.alloc(Node {
            ty,
            name_type,
            link: NodeId::NULL,
            data: Data {
                n: z,
                ..Data::default()
            },
            ext,
        })
    }

    /// `mp_get_symbolic_node`.
    pub(crate) fn get_symbolic_node(&mut self) -> NodeId {
        self.new_node(SYMBOL_NODE, NORMAL_SYM, Ext::None)
    }

    /// `mp_get_value_node`.
    pub(crate) fn get_value_node(&mut self) -> NodeId {
        let z = self.math.zero();
        self.new_node(
            VALUE_NODE_TYPE,
            0,
            Ext::Value {
                subscript: z,
                hashloc: SymId::NULL,
                parent: NodeId::NULL,
                attr_head: NodeId::NULL,
                subscr_head: NodeId::NULL,
            },
        )
    }

    /// `mp_get_token_node`.
    pub(crate) fn get_token_node(&mut self) -> NodeId {
        self.new_node(TOKEN_NODE_TYPE, 0, Ext::None)
    }

    /// `mp_free_node` (any node).
    pub(crate) fn free_node(&mut self, p: NodeId) {
        self.nodes.release(p);
    }

    /// `mp_free_symbolic_node`.
    pub(crate) fn free_symbolic_node(&mut self, p: NodeId) {
        self.nodes.release(p);
    }

    /// `mp_free_value_node`.
    pub(crate) fn free_value_node(&mut self, p: NodeId) {
        self.nodes.release(p);
    }

    /// `mp_free_token_node`.
    pub(crate) fn free_token_node(&mut self, p: NodeId) {
        self.nodes.release(p);
    }

    /// `mp_flush_node_list`: frees a list of token and symbolic nodes.
    pub(crate) fn flush_node_list(&mut self, mut p: NodeId) {
        while !p.is_null() {
            let q = p;
            p = self.link(p);
            self.nodes.release(q);
        }
    }
}
