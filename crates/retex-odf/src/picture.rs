//! Sequences drawn as pictures: their groups cut out of a page's SVG.

/// The group of marked-content sequence `id`, cut from `svg`, as a
/// picture file of its own: its name, data and box (with a margin).
pub fn region_picture(
    svg: &mut String,
    page: &retex_svg::Page,
    num: usize,
    id: usize,
) -> Option<(String, Vec<u8>, [f64; 4])> {
    let group = cut_group(svg, id)?;
    let &(_, bbox) = page
        .regions
        .iter()
        .find(|r| r.0 == id && r.1[0] <= r.1[2])?;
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
