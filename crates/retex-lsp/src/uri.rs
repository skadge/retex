//! `file:` URIs and paths. The server works with URIs; builds report
//! paths, relative to the directory of the build or absolute.

/// Percent-encodes `path` for a `file:` URI (`/` kept).
fn encode(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for b in path.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The URI of an absolute path (`/dir/f.tex`, or `C:/dir/f.tex`).
pub fn from_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    if path.starts_with('/') {
        format!("file://{}", encode(&path))
    } else {
        // A Windows drive letter: its colon stays as it is.
        format!("file:///{}", encode(&path).replacen("%3A", ":", 1))
    }
}

/// The path of a `file:` URI, decoded; `None` for other schemes.
pub fn to_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    // The authority (a host name) is dropped.
    let rest = &rest[rest.find('/')?..];
    let mut bytes = Vec::with_capacity(rest.len());
    let mut it = rest.bytes();
    while let Some(b) = it.next() {
        if b == b'%' {
            let hex = [it.next()?, it.next()?];
            bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            bytes.push(b);
        }
    }
    let path = String::from_utf8(bytes).ok()?;
    // `/C:/dir` is `C:/dir`.
    let b = path.as_bytes();
    if b.len() > 2 && b[2] == b':' && b[1].is_ascii_alphabetic() {
        return Some(path[1..].to_owned());
    }
    Some(path)
}

/// The same URI in one spelling, for comparisons: percent-encoding as
/// [`from_path`] writes it, the drive letter of a Windows path in lower
/// case. Other schemes are left as they are.
pub fn canonical(uri: &str) -> String {
    match to_path(uri) {
        Some(p) => {
            let b = p.as_bytes();
            if b.len() > 1 && b[1] == b':' {
                from_path(&format!("{}{}", p[..1].to_ascii_lowercase(), &p[1..]))
            } else {
                from_path(&p)
            }
        }
        None => uri.to_owned(),
    }
}

/// The URI of the directory holding `uri`, with a final `/`.
pub fn dir(uri: &str) -> String {
    match uri.rfind('/') {
        Some(i) => uri[..=i].to_owned(),
        None => uri.to_owned(),
    }
}

/// The URI of `path` as a build in directory `dir` (a URI ending with
/// `/`) reports it: relative to `dir`, or absolute.
pub fn resolve(dir: &str, path: &str) -> String {
    let path = path.replace('\\', "/");
    let path = path.strip_prefix("./").unwrap_or(&path);
    let b = path.as_bytes();
    if path.starts_with('/') || (b.len() > 2 && b[1] == b':' && b[2] == b'/') {
        return from_path(path);
    }
    let mut parts: Vec<String> = dir
        .strip_suffix('/')
        .unwrap_or(dir)
        .split('/')
        .map(str::to_owned)
        .collect();
    for p in path.split('/') {
        match p {
            "." | "" => {}
            // Not above `file:///`.
            ".." if parts.len() > 3 => {
                parts.pop();
            }
            ".." => {}
            p => parts.push(encode(p)),
        }
    }
    parts.join("/")
}

/// `uri` relative to the directory URI `dir`, as a path, if it is
/// inside it.
pub fn relative(dir: &str, uri: &str) -> Option<String> {
    let rest = uri.strip_prefix(dir)?;
    to_path(&format!("file:///{rest}")).map(|p| p.trim_start_matches('/').to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris() {
        assert_eq!(from_path("/a b/é.tex"), "file:///a%20b/%C3%A9.tex");
        assert_eq!(to_path("file:///a%20b/%C3%A9.tex").unwrap(), "/a b/é.tex");
        assert_eq!(from_path("C:\\Users\\x.tex"), "file:///C:/Users/x.tex");
        assert_eq!(
            to_path("file:///c%3A/Users/x.tex").unwrap(),
            "c:/Users/x.tex"
        );
        assert_eq!(dir("file:///p/main.tex"), "file:///p/");
        assert_eq!(
            resolve("file:///p/", "./ch/one.tex"),
            "file:///p/ch/one.tex"
        );
        assert_eq!(resolve("file:///p/", "../x y.tex"), "file:///x%20y.tex");
        assert_eq!(resolve("file:///", "sub/a.tex"), "file:///sub/a.tex");
        assert_eq!(resolve("file:///", "../a.tex"), "file:///a.tex");
        assert_eq!(
            resolve("file:///p/", "/usr/share/a.sty"),
            "file:///usr/share/a.sty"
        );
        assert_eq!(
            relative("file:///p/", "file:///p/ch/a%20b.tex").unwrap(),
            "ch/a b.tex"
        );
        assert_eq!(relative("file:///p/", "file:///q/a.tex"), None);
        assert_eq!(canonical("file:///c%3A/x%2Dy.tex"), "file:///c:/x-y.tex");
        assert_eq!(canonical("file:///C:/x-y.tex"), "file:///c:/x-y.tex");
        assert_eq!(canonical("untitled:1"), "untitled:1");
    }
}
