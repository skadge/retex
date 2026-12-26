//! Sequences drawn as pictures: their groups cut out of a page's SVG.

/// The group of marked-content sequence `id`, cut from `svg`, as a
/// picture file of its own: its name, data and box (with a margin).
pub fn region_picture(
    svg: &mut String,
    page: &retex_svg::Page,
    num: usize,
    id: usize,
) -> Option<(String, Vec<u8>, [f64; 4])> {
    let bbox = region_box(page, id)?;
    boxed_picture(svg, page, num, id, bbox)
}

/// The box of marked-content sequence `id` on the page, if it draws.
fn region_box(page: &retex_svg::Page, id: usize) -> Option<[f64; 4]> {
    page.regions
        .iter()
        .find(|r| r.0 == id && r.1[0] <= r.1[2])
        .map(|r| r.1)
}

/// What a float draws outside its paragraphs, as [`region_picture`]; if
/// that is rules only (the frame of a listing), in their own box, as the
/// float's box also has the text between them.
pub fn float_picture(
    svg: &mut String,
    page: &retex_svg::Page,
    num: usize,
    id: usize,
) -> Option<(String, Vec<u8>, [f64; 4])> {
    let whole = region_box(page, id)?;
    let mut rest = svg.clone();
    let group = cut_group(&mut rest, id)?;
    let bbox = if only_rules(group.as_bytes()) {
        rules_box(&group, page.flip).unwrap_or(whole)
    } else {
        whole
    };
    boxed_picture(svg, page, num, id, bbox)
}

/// The box of the straight lines of `group`, in the page's coordinates
/// (`flip`); `None` if it draws anything else, or in a group with a
/// transformation of its own.
fn rules_box(group: &str, flip: [f64; 6]) -> Option<[f64; 4]> {
    let attr = |tag: &str, name: &str| -> Option<String> {
        let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
        let value = tag.get(start..)?;
        Some(value.split('"').next()?.to_owned())
    };
    let numbers = |s: &str| -> Option<Vec<f64>> {
        s.split([' ', ',', 'M', 'L'])
            .filter(|t| !t.is_empty())
            .map(|t| t.parse::<f64>().ok())
            .collect()
    };
    let to = |m: &[f64], x: f64, y: f64| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
    let nested = |g: &str| {
        g.split('>')
            .next()
            .is_some_and(|t| t.contains("transform="))
    };
    if group.split("<g ").skip(1).any(nested) {
        return None;
    }
    let mut b: Option<[f64; 4]> = None;
    for path in group.split("<path").skip(1) {
        let tag = path.split('>').next()?;
        let points = numbers(&attr(tag, "d")?)?;
        let matrix = match attr(tag, "transform") {
            Some(t) => numbers(t.strip_prefix("matrix(")?.strip_suffix(')')?)?,
            None => vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        };
        if matrix.len() != 6 || points.len() % 2 != 0 {
            return None;
        }
        let half = attr(tag, "stroke-width")
            .and_then(|w| w.parse::<f64>().ok())
            .unwrap_or(1.0)
            / 2.0;
        for q in points.chunks(2) {
            let (x, y) = to(&matrix, q[0], q[1]);
            let (x, y) = to(&flip, x, y);
            let e = b.get_or_insert([x - half, y - half, x + half, y + half]);
            *e = [
                e[0].min(x - half),
                e[1].min(y - half),
                e[2].max(x + half),
                e[3].max(y + half),
            ];
        }
    }
    b
}

/// The group of sequence `id`, cut from `svg`, as a picture of box `bbox`
/// and a margin.
fn boxed_picture(
    svg: &mut String,
    page: &retex_svg::Page,
    num: usize,
    id: usize,
    bbox: [f64; 4],
) -> Option<(String, Vec<u8>, [f64; 4])> {
    let group = cut_group(svg, id)?;
    let name = format!("Pictures/s{num}-{id}.svg");
    let pad = 0.5;
    let (x, y, w, h) = (
        bbox[0] - pad,
        bbox[1] - pad,
        bbox[2] - bbox[0] + 2.0 * pad,
        bbox[3] - bbox[1] + 2.0 * pad,
    );
    let defs = defs_of(svg);
    let f = page.flip;
    let doc = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
         version=\"1.1\" width=\"{w:.3}pt\" height=\"{h:.3}pt\" viewBox=\"{x:.3} {y:.3} {w:.3} {h:.3}\">\n\
         <defs>{defs}</defs>\n<g transform=\"matrix({} {} {} {} {} {})\">\n{group}</g>\n</svg>\n",
        f[0], f[1], f[2], f[3], f[4], f[5]
    );
    Some((name, prune(&doc).into_bytes(), [x, y, x + w, y + h]))
}

/// Removes the group of marked-content sequence `id` from `svg`; returns
/// its content.
pub fn cut_group(svg: &mut String, id: usize) -> Option<String> {
    let open = format!("<g id=\"mark{id}\">\n");
    let start = svg.find(&open)?;
    let body = start + open.len();
    let mut depth = 1;
    let mut i = body;
    let bytes = svg.as_bytes();
    while i < bytes.len() {
        if bytes[i..].starts_with(b"</g>") {
            depth -= 1;
            if depth == 0 {
                let inner = svg[body..i].to_owned();
                svg.replace_range(start..i + 4, "");
                return Some(inner);
            }
            i += 4;
        } else if bytes[i..].starts_with(b"<g ") || bytes[i..].starts_with(b"<g>") {
            depth += 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    None
}

/// `svg` without the attributes that name the groups of marked content.
pub fn strip_marks(svg: &str) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(i) = rest.find(" data-mark=\"") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 12..];
        rest = after.split_once('"').map_or("", |(_, r)| r);
    }
    out.push_str(rest);
    out
}

/// `svg` without the definitions nothing uses (those of the groups cut
/// out of it, ...).
pub fn prune(svg: &str) -> String {
    let (Some(a), Some(b)) = (svg.find("<defs>"), svg.find("</defs>")) else {
        return svg.to_owned();
    };
    let defs = &svg[a + 6..b];
    // The top-level elements of the definitions, with their ids.
    let mut elems: Vec<(Option<&str>, &str)> = Vec::new();
    let bytes = defs.as_bytes();
    let (mut i, mut depth, mut start) = (0, 0usize, 0);
    while let Some(lt) = defs[i..].find('<') {
        let at = i + lt;
        let Some(gt) = defs[at..].find('>') else {
            break;
        };
        let end = at + gt + 1;
        let closing = bytes.get(at + 1) == Some(&b'/');
        let selfclosing = bytes[end - 2] == b'/';
        if depth == 0 && !closing {
            start = at;
        }
        if closing {
            depth = depth.saturating_sub(1);
        } else if !selfclosing {
            depth += 1;
        }
        if depth == 0 {
            let e = &defs[start..end];
            let id = e
                .split_once(" id=\"")
                .and_then(|(_, r)| r.split_once('"'))
                .map(|(id, _)| id);
            elems.push((id, e));
        }
        i = end;
    }
    let body = &svg[b..];
    let refs = |text: &str, out: &mut Vec<String>| {
        for part in text.split('#').skip(1) {
            let id: String = part
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            out.push(id);
        }
    };
    let mut used: Vec<String> = Vec::new();
    refs(body, &mut used);
    let mut keep = vec![false; elems.len()];
    loop {
        let mut more = false;
        for (k, (id, e)) in elems.iter().enumerate() {
            if !keep[k] && id.is_some_and(|id| used.iter().any(|u| u == id)) {
                keep[k] = true;
                refs(e, &mut used);
                more = true;
            }
        }
        if !more {
            break;
        }
    }
    let mut out = String::with_capacity(svg.len());
    out.push_str(&svg[..a + 6]);
    out.push('\n');
    for (k, (_, e)) in elems.iter().enumerate() {
        if keep[k] {
            out.push_str(e);
            out.push('\n');
        }
    }
    out.push_str(body);
    out
}

pub fn defs_of(svg: &str) -> &str {
    let Some(a) = svg.find("<defs>") else {
        return "";
    };
    let b = svg[a..].find("</defs>").map_or(svg.len(), |b| a + b);
    &svg[a + 6..b]
}

/// Whether an SVG page draws anything.
pub fn draws(svg: &str) -> bool {
    let body = svg.split("</defs>").nth(1).unwrap_or(svg);
    ["<path", "<use", "<rect", "<image", "<text"]
        .iter()
        .any(|t| body.contains(t))
}

/// Whether SVG picture `svg` draws rules only (unfilled paths: frames).
pub fn only_rules(svg: &[u8]) -> bool {
    let svg = String::from_utf8_lossy(svg);
    let body = svg.split("</defs>").nth(1).unwrap_or(&svg);
    let paths: Vec<&str> = body
        .split("<path")
        .skip(1)
        .map(|p| p.split('>').next().unwrap_or(""))
        .collect();
    !paths.is_empty()
        && paths.iter().all(|p| p.contains("fill=\"none\""))
        && ![
            "<use", "<image", "<text", "<rect", "<circle", "<ellipse", "<polygon",
        ]
        .iter()
        .any(|t| body.contains(t))
}

#[cfg(test)]
mod tests {
    use super::rules_box;

    const FLIP: [f64; 6] = [1.0, 0.0, 0.0, -1.0, 0.0, 800.0];

    #[test]
    fn box_of_a_rule() {
        let rule = "<path d=\"M0 0L200 0\" fill=\"none\" stroke-width=\"0.4\" \
                    transform=\"matrix(1 0 0 1 50 700)\"/>";
        let b = rules_box(rule, FLIP).unwrap();
        for (x, y) in b.iter().zip([49.8, 99.8, 250.2, 100.2]) {
            assert!((x - y).abs() < 1e-9, "{b:?}");
        }
        // Curves, and groups with a transformation, keep the float's box.
        assert!(rules_box("<path d=\"M0 0C1 1 2 2 3 3\"/>", FLIP).is_none());
        let group = format!("<g transform=\"matrix(2 0 0 2 0 0)\">{rule}</g>");
        assert!(rules_box(&group, FLIP).is_none());
        assert!(rules_box("", FLIP).is_none());
    }
}
