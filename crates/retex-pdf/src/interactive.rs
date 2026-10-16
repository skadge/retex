//! Interactive features: annotations, links, destinations, outlines and
//! the destination name tree, written the way LuaTeX 1.22 writes the
//! objects of `\pdfextension annot`, `startlink`, `dest` and `outline`.
//!
//! # Layout (observed in LuaTeX 1.22 output)
//!
//! * `\pdfextension annot {data}`:
//!   `<< /Type /Annot data /Rect [ x1 y1 x2 y2 ] >>`.
//! * A link with a `goto` or `thread` action:
//!   `<< /Type /Annot /Subtype /Link attr /Rect [ … ]/A  action >>`
//!   (`attr` and its space only when given); with a `user` action:
//!   `<< /Type /Annot attr /Rect [ … ]\n user\n >>`.
//! * Destinations: `[ page 0 R /XYZ x y zoom ]` (`null` without zoom; the
//!   zoom `z` printed as the C expression `"%d.%d", z / 1000, z % 1000`),
//!   `/Fit`, `/FitB`, `/FitH y`, `/FitBH y`, `/FitV x`, `/FitBV x`,
//!   `/FitR x1 y1 x2 y2`. Named destinations are wrapped in
//!   `<< /D … >>`; numbered ones are the bare array.
//! * Outlines: the root `<< /Type /Outlines /First f /Last l /Count n >>`,
//!   entries `<< /Title t /A a /Parent p /Prev x /Next y /First f /Last l
//!   /Count n >>` (keys only when they apply) with `attr` appended as
//!   `\n attr\n`. The root is allocated when the outlines are written, at
//!   the end of the document; it is written first, then the entries in the
//!   reverse order of their creation. An entry's `/Count` is the number of
//!   descendants visible when it is open, negative when it is closed.
//! * The name tree: leaves of at most 32 names, sorted by bytes,
//!   `<< /Names [ (n) o 0 R … ] /Limits [ (first) (last) ] >>`, and, above
//!   them, nodes of at most 32 kids `<< /Kids [ … ] /Limits [ … ] >>`
//!   (the root too has `/Limits`). Leaves are written first, then each
//!   level up.

use std::io::Write;

use crate::Error;
use crate::num::{Sp, sp_to_scaled_bp, write_fixed};
use crate::object::ObjRef;
use crate::writer::PdfWriter;

/// Names per leaf and kids per node of the name tree.
pub const NAME_TREE_FANOUT: usize = 32;

/// Appends ` [ x1 y1 x2 y2 ]` (sp converted to bp).
pub fn write_rect(out: &mut Vec<u8>, r: [Sp; 4], digits: u32) {
    out.extend_from_slice(b" [");
    for v in r {
        out.push(b' ');
        write_fixed(out, sp_to_scaled_bp(i64::from(v), digits), digits);
    }
    out.extend_from_slice(b" ]");
}

fn coord(out: &mut Vec<u8>, v: Sp, digits: u32) {
    out.push(b' ');
    write_fixed(out, sp_to_scaled_bp(i64::from(v), digits), digits);
}

/// The dictionary of an annotation (`\pdfextension annot`).
pub fn annot_dict(rect: [Sp; 4], data: &[u8], digits: u32) -> Vec<u8> {
    let mut d = b"<< /Type /Annot ".to_vec();
    d.extend_from_slice(data);
    d.extend_from_slice(b" /Rect");
    write_rect(&mut d, rect, digits);
    d.extend_from_slice(b" >>");
    d
}

/// The action of a link.
#[derive(Clone, Copy, Debug)]
pub enum LinkAction<'a> {
    /// `user {…}`: the text holds the link's own entries (`/Subtype`,
    /// `/A`, …).
    User(&'a [u8]),
    /// A `goto` or `thread` action dictionary.
    Action(&'a [u8]),
}

/// The dictionary of a link annotation (`\pdfextension startlink`).
pub fn link_dict(rect: [Sp; 4], attr: &[u8], action: LinkAction<'_>, digits: u32) -> Vec<u8> {
    let mut d = b"<< /Type /Annot".to_vec();
    if matches!(action, LinkAction::Action(_)) {
        d.extend_from_slice(b" /Subtype /Link");
    }
    if !attr.is_empty() {
        d.push(b' ');
        d.extend_from_slice(attr);
    }
    d.extend_from_slice(b" /Rect");
    write_rect(&mut d, rect, digits);
    match action {
        LinkAction::User(u) => {
            d.extend_from_slice(b"\n ");
            d.extend_from_slice(u);
            d.extend_from_slice(b"\n >>");
        }
        LinkAction::Action(a) => {
            d.extend_from_slice(b"/A  ");
            d.extend_from_slice(a);
            d.extend_from_slice(b" >>");
        }
    }
    d
}

/// The view of a destination, in page coordinates (sp).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestView {
    /// `/XYZ x y zoom` (zoom in thousandths, 0 for `null`).
    Xyz {
        /// Left.
        x: Sp,
        /// Top.
        y: Sp,
        /// `zoom` times 1000; 0 means none.
        zoom: i32,
    },
    /// `/Fit`.
    Fit,
    /// `/FitB`.
    FitB,
    /// `/FitH y`.
    FitH(Sp),
    /// `/FitBH y`.
    FitBH(Sp),
    /// `/FitV x`.
    FitV(Sp),
    /// `/FitBV x`.
    FitBV(Sp),
    /// `/FitR x1 y1 x2 y2`.
    FitR([Sp; 4]),
}

/// Writes the destination array `[ page 0 R /View … ]`.
pub fn dest_array(page: ObjRef, view: DestView, digits: u32) -> Vec<u8> {
    let mut d = format!("[ {page} ").into_bytes();
    match view {
        DestView::Xyz { x, y, zoom } => {
            d.extend_from_slice(b"/XYZ");
            coord(&mut d, x, digits);
            coord(&mut d, y, digits);
            if zoom == 0 {
                d.extend_from_slice(b" null");
            } else {
                d.extend_from_slice(format!(" {}.{}", zoom / 1000, zoom % 1000).as_bytes());
            }
        }
        DestView::Fit => d.extend_from_slice(b"/Fit"),
        DestView::FitB => d.extend_from_slice(b"/FitB"),
        DestView::FitH(y) => {
            d.extend_from_slice(b"/FitH");
            coord(&mut d, y, digits);
        }
        DestView::FitBH(y) => {
            d.extend_from_slice(b"/FitBH");
            coord(&mut d, y, digits);
        }
        DestView::FitV(x) => {
            d.extend_from_slice(b"/FitV");
            coord(&mut d, x, digits);
        }
        DestView::FitBV(x) => {
            d.extend_from_slice(b"/FitBV");
            coord(&mut d, x, digits);
        }
        DestView::FitR(r) => {
            d.extend_from_slice(b"/FitR");
            for v in r {
                coord(&mut d, v, digits);
            }
        }
    }
    d.extend_from_slice(b" ]");
    d
}

/// The destination object: `<< /D [ … ] >>` for a named destination, the
/// bare array for a numbered one.
pub fn dest_object(page: ObjRef, view: DestView, named: bool, digits: u32) -> Vec<u8> {
    let a = dest_array(page, view, digits);
    if named {
        let mut d = b"<< /D ".to_vec();
        d.extend_from_slice(&a);
        d.extend_from_slice(b" >>");
        d
    } else {
        a
    }
}

/// An outline entry (`\pdfextension outline`), in creation order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutlineItem {
    /// The entry's object.
    pub obj: ObjRef,
    /// The title string object.
    pub title: ObjRef,
    /// The action object.
    pub action: ObjRef,
    /// Extra entries (`attr {…}`).
    pub attr: Vec<u8>,
    /// `count`: the number of direct children (they follow in creation
    /// order); negative when the entry is closed.
    pub count: i32,
}

struct Node {
    parent: Option<usize>,
    children: Vec<usize>,
}

/// Builds the outline tree from the creation order and the counts: each
/// entry takes the next `|count|` entries of its level as children.
/// Returns the parent and children of every entry, and the top-level
/// entries.
fn outline_tree(items: &[OutlineItem]) -> (Vec<Node>, Vec<usize>) {
    let mut nodes: Vec<Node> = items
        .iter()
        .map(|_| Node {
            parent: None,
            children: Vec::new(),
        })
        .collect();
    let mut top = Vec::new();
    // Open parents with the number of children they still expect.
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        while stack.last().is_some_and(|&(_, left)| left == 0) {
            stack.pop();
        }
        match stack.last_mut() {
            Some((p, left)) => {
                *left -= 1;
                nodes[i].parent = Some(*p);
                nodes[*p].children.push(i);
            }
            None => top.push(i),
        }
        let n = it.count.unsigned_abs() as usize;
        if n > 0 {
            stack.push((i, n));
        }
    }
    (nodes, top)
}

/// Number of descendants of `i` visible when `i` is open.
fn visible(items: &[OutlineItem], nodes: &[Node], i: usize) -> i32 {
    nodes[i]
        .children
        .iter()
        .map(|&c| {
            1 + if items[c].count > 0 {
                visible(items, nodes, c)
            } else {
                0
            }
        })
        .sum()
}

/// Writes the outlines; returns the root (`/Outlines`), if there are
/// entries.
pub fn write_outlines<W: Write>(
    w: &mut PdfWriter<W>,
    items: &[OutlineItem],
) -> Result<Option<ObjRef>, Error> {
    if items.is_empty() {
        return Ok(None);
    }
    let (nodes, top) = outline_tree(items);
    let root = w.alloc();
    let root_count: i32 = top
        .iter()
        .map(|&c| {
            1 + if items[c].count > 0 {
                visible(items, &nodes, c)
            } else {
                0
            }
        })
        .sum();
    let (first, last) = (items[top[0]].obj, items[top[top.len() - 1]].obj);
    w.write_object(
        root,
        format!("<< /Type /Outlines /First {first} /Last {last} /Count {root_count} >>").as_bytes(),
    )?;
    for i in (0..items.len()).rev() {
        let it = &items[i];
        let siblings = match nodes[i].parent {
            Some(p) => &nodes[p].children,
            None => &top,
        };
        let pos = siblings.iter().position(|&s| s == i).unwrap_or(0);
        let parent = nodes[i].parent.map_or(root, |p| items[p].obj);
        let mut d = format!("<< /Title {} /A {} /Parent {parent}", it.title, it.action);
        if pos > 0 {
            d.push_str(&format!(" /Prev {}", items[siblings[pos - 1]].obj));
        }
        if pos + 1 < siblings.len() {
            d.push_str(&format!(" /Next {}", items[siblings[pos + 1]].obj));
        }
        let kids = &nodes[i].children;
        if let (Some(&f), Some(&l)) = (kids.first(), kids.last()) {
            let n = visible(items, &nodes, i);
            let n = if it.count < 0 { -n } else { n };
            d.push_str(&format!(
                " /First {} /Last {} /Count {n}",
                items[f].obj, items[l].obj
            ));
        }
        let mut d = d.into_bytes();
        if !it.attr.is_empty() {
            d.extend_from_slice(b"\n ");
            d.extend_from_slice(&it.attr);
            d.push(b'\n');
        }
        d.extend_from_slice(b" >>");
        w.write_object(it.obj, &d)?;
    }
    Ok(Some(root))
}

fn write_string(out: &mut Vec<u8>, s: &[u8]) {
    out.push(b'(');
    out.extend_from_slice(s);
    out.push(b')');
}

/// Writes the name tree of named destinations; `names` must be sorted by
/// bytes. Returns the root, if there are names.
pub fn write_name_tree<W: Write>(
    w: &mut PdfWriter<W>,
    names: &[(Vec<u8>, ObjRef)],
) -> Result<Option<ObjRef>, Error> {
    if names.is_empty() {
        return Ok(None);
    }
    // (object, first name, last name) of the nodes of the current level.
    let mut level = Vec::new();
    for chunk in names.chunks(NAME_TREE_FANOUT) {
        let r = w.alloc();
        let mut d = b"<< /Names [".to_vec();
        for (name, obj) in chunk {
            d.push(b' ');
            write_string(&mut d, name);
            d.extend_from_slice(format!(" {obj}").as_bytes());
        }
        let (first, last) = (&chunk[0].0, &chunk[chunk.len() - 1].0);
        d.extend_from_slice(b" ] /Limits [ ");
        write_string(&mut d, first);
        d.push(b' ');
        write_string(&mut d, last);
        d.extend_from_slice(b" ] >>");
        w.write_object(r, &d)?;
        level.push((r, first.clone(), last.clone()));
    }
    while level.len() > 1 {
        let mut up = Vec::new();
        for chunk in level.chunks(NAME_TREE_FANOUT) {
            let r = w.alloc();
            let mut d = b"<< /Kids [".to_vec();
            for (k, _, _) in chunk {
                d.extend_from_slice(format!(" {k}").as_bytes());
            }
            let (first, last) = (&chunk[0].1, &chunk[chunk.len() - 1].2);
            d.extend_from_slice(b" ] /Limits [ ");
            write_string(&mut d, first);
            d.push(b' ');
            write_string(&mut d, last);
            d.extend_from_slice(b" ] >>");
            w.write_object(r, &d)?;
            up.push((r, first.clone(), last.clone()));
        }
        level = up;
    }
    Ok(level.first().map(|l| l.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writer::{Trailer, WriterOptions};

    const PT: Sp = 65536;

    fn s(v: &[u8]) -> String {
        String::from_utf8_lossy(v).into_owned()
    }

    #[test]
    fn annotations_and_links() {
        let r = [10 * PT, 20 * PT, 30 * PT, 40 * PT];
        assert_eq!(
            s(&annot_dict(r, b"/Subtype /Text /Contents (hi)", 3)),
            "<< /Type /Annot /Subtype /Text /Contents (hi) /Rect [ 9.963 19.925 29.888 39.851 ] >>"
        );
        assert_eq!(
            s(&link_dict(
                [0, 0, 10 * PT, PT],
                b"/Border [0 0 1]",
                LinkAction::Action(b"<< /S /GoTo /D (foo) >>"),
                3
            )),
            "<< /Type /Annot /Subtype /Link /Border [0 0 1] /Rect [ 0 0 9.963 0.996 ]/A  << /S /GoTo /D (foo) >> >>"
        );
        assert_eq!(
            s(&link_dict(
                [0, 0, 10 * PT, PT],
                b"",
                LinkAction::User(b"/Subtype /Link /A << /S /URI /URI (http://x) >>"),
                3
            )),
            "<< /Type /Annot /Rect [ 0 0 9.963 0.996 ]\n /Subtype /Link /A << /S /URI /URI (http://x) >>\n >>"
        );
    }

    #[test]
    fn destinations() {
        let p = ObjRef(34);
        let xyz = |zoom| DestView::Xyz {
            x: (72 * 7227 * i64::from(PT) / 7200) as Sp,
            y: 0,
            zoom,
        };
        assert_eq!(
            s(&dest_object(p, xyz(0), true, 3)),
            "<< /D [ 34 0 R /XYZ 72 0 null ] >>"
        );
        for (z, txt) in [
            (1500, "1.500"),
            (1, "0.1"),
            (1010, "1.10"),
            (2000, "2.0"),
            (-5, "0.-5"),
        ] {
            assert_eq!(
                s(&dest_array(p, xyz(z), 3)),
                format!("[ 34 0 R /XYZ 72 0 {txt} ]")
            );
        }
        assert_eq!(
            s(&dest_object(p, DestView::Fit, false, 3)),
            "[ 34 0 R /Fit ]"
        );
        assert_eq!(
            s(&dest_array(p, DestView::FitBV(0), 3)),
            "[ 34 0 R /FitBV 0 ]"
        );
    }

    fn writer() -> PdfWriter<Vec<u8>> {
        let opts = WriterOptions {
            compress_level: 0,
            obj_compress_level: 0,
            ..Default::default()
        };
        PdfWriter::new(Vec::new(), opts).unwrap()
    }

    #[test]
    fn outline_counts() {
        // LuaTeX: A (count -2) with children B (count 1, child C) and D:
        // A has /Count -3, B /Count 1, the root /Count 1.
        let mut w = writer();
        let mut items = Vec::new();
        for count in [-2, 1, 0, 0] {
            let (title, action, obj) = (w.alloc(), w.alloc(), w.alloc());
            items.push(OutlineItem {
                obj,
                title,
                action,
                attr: Vec::new(),
                count,
            });
        }
        items[1].attr = b"/C [1 0 0]".to_vec();
        let root = write_outlines(&mut w, &items).unwrap().unwrap();
        assert_eq!(root, ObjRef(13));
        let out = s(&w.finish(&Trailer::default()).unwrap());
        let objs: Vec<&str> = out.split("endobj").collect();
        assert!(
            objs[0]
                .ends_with("13 0 obj\n<< /Type /Outlines /First 3 0 R /Last 3 0 R /Count 1 >>\n")
        );
        assert!(
            objs[1].contains("12 0 obj\n<< /Title 10 0 R /A 11 0 R /Parent 3 0 R /Prev 6 0 R >>")
        );
        assert!(objs[3].contains(
            "6 0 obj\n<< /Title 4 0 R /A 5 0 R /Parent 3 0 R /Next 12 0 R /First 9 0 R /Last 9 0 R /Count 1\n /C [1 0 0]\n >>"
        ));
        assert!(objs[4].contains(
            "3 0 obj\n<< /Title 1 0 R /A 2 0 R /Parent 13 0 R /First 6 0 R /Last 12 0 R /Count -3 >>"
        ));
    }

    #[test]
    fn name_tree_levels() {
        let mut w = writer();
        let mut names: Vec<(Vec<u8>, ObjRef)> = (1..=40)
            .map(|i| (format!("n{i}").into_bytes(), w.alloc()))
            .collect();
        names.sort();
        let root = write_name_tree(&mut w, &names).unwrap().unwrap();
        assert_eq!(root, ObjRef(43));
        let out = s(&w.finish(&Trailer::default()).unwrap());
        assert!(out.contains("/Limits [ (n1) (n38) ] >>"));
        assert!(out.contains("<< /Names [ (n39) 39 0 R (n4) 4 0 R (n40) 40 0 R (n5) 5 0 R"));
        assert!(out.contains("43 0 obj\n<< /Kids [ 41 0 R 42 0 R ] /Limits [ (n1) (n9) ] >>"));
    }
}
