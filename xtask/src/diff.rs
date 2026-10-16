//! Unified diff of the first differences between two line sequences.
//!
//! The common prefix and suffix are skipped, then a window of at most
//! [`WINDOW`] lines from each side is aligned with a longest-common-
//! subsequence table. That is enough to show the first divergences of large
//! logs without quadratic cost over the whole file.

/// Maximum number of lines per side aligned after the common prefix.
const WINDOW: usize = 1500;

/// Returns a unified diff (`---`/`+++` headers, `@@` hunks with `context`
/// lines of context), truncated after `max_lines` output lines, or `None`
/// if the sequences are equal.
pub fn unified(
    a: &[String],
    b: &[String],
    a_name: &str,
    b_name: &str,
    context: usize,
    max_lines: usize,
) -> Option<String> {
    if a == b {
        return None;
    }
    let prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let a_mid = &a[prefix..a.len() - suffix];
    let b_mid = &b[prefix..b.len() - suffix];
    let truncated = a_mid.len() > WINDOW || b_mid.len() > WINDOW;
    let a_win = &a_mid[..a_mid.len().min(WINDOW)];
    let b_win = &b_mid[..b_mid.len().min(WINDOW)];

    // Edit script over the window: (tag, a index, b index), absolute.
    let mut ops: Vec<(char, usize, usize)> = Vec::new();
    for (tag, i, j) in lcs_ops(a_win, b_win) {
        ops.push((tag, prefix + i, prefix + j));
    }
    // Trailing context after the window comes from the common suffix.
    let a_end = if truncated {
        prefix + a_win.len()
    } else {
        a.len()
    };
    let b_end = if truncated {
        prefix + b_win.len()
    } else {
        b.len()
    };
    let (mut i, mut j) = ops
        .last()
        .map(|&(t, i, j)| match t {
            '-' => (i + 1, j),
            '+' => (i, j + 1),
            _ => (i + 1, j + 1),
        })
        .unwrap_or((prefix, prefix));
    while i < a_end && j < b_end {
        ops.push((' ', i, j));
        i += 1;
        j += 1;
    }
    let mut full: Vec<(char, usize, usize)> = (0..prefix).map(|k| (' ', k, k)).collect();
    full.extend(ops);

    let mut out = format!("--- {a_name}\n+++ {b_name}\n");
    let mut emitted = 0;
    let changes: Vec<usize> = (0..full.len()).filter(|&k| full[k].0 != ' ').collect();
    let mut k = 0;
    while k < changes.len() {
        let start = changes[k].saturating_sub(context);
        let mut end = changes[k] + context + 1;
        while k + 1 < changes.len() && changes[k + 1] <= end + context {
            k += 1;
            end = changes[k] + context + 1;
        }
        let end = end.min(full.len());
        let hunk = &full[start..end];
        let a_start = hunk.iter().find(|o| o.0 != '+').map_or(0, |o| o.1);
        let b_start = hunk.iter().find(|o| o.0 != '-').map_or(0, |o| o.2);
        let a_count = hunk.iter().filter(|o| o.0 != '+').count();
        let b_count = hunk.iter().filter(|o| o.0 != '-').count();
        out.push_str(&format!(
            "@@ -{},{a_count} +{},{b_count} @@\n",
            a_start + 1,
            b_start + 1
        ));
        for &(tag, i, j) in hunk {
            let text = if tag == '+' { &b[j] } else { &a[i] };
            out.push(tag);
            out.push_str(text);
            out.push('\n');
            emitted += 1;
            if emitted >= max_lines {
                out.push_str("[... diff truncated ...]\n");
                return Some(out);
            }
        }
        k += 1;
    }
    if truncated {
        out.push_str("[... later differences not shown ...]\n");
    }
    Some(out)
}

/// Edit operations (`' '`, `'-'`, `'+'`) aligning `a` with `b` via LCS.
fn lcs_ops(a: &[String], b: &[String]) -> Vec<(char, usize, usize)> {
    let (n, m) = (a.len(), b.len());
    // len[i][j] = LCS length of a[i..] and b[j..].
    let mut len = vec![0u16; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            len[at(i, j)] = if a[i] == b[j] {
                len[at(i + 1, j + 1)] + 1
            } else {
                len[at(i + 1, j)].max(len[at(i, j + 1)])
            };
        }
    }
    let mut ops = Vec::with_capacity(n + m);
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            ops.push((' ', i, j));
            i += 1;
            j += 1;
        } else if i < n && (j == m || len[at(i + 1, j)] >= len[at(i, j + 1)]) {
            ops.push(('-', i, j));
            i += 1;
        } else {
            ops.push(('+', i, j));
            j += 1;
        }
    }
    ops
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Vec<String> {
        s.split(' ').map(String::from).collect()
    }

    #[test]
    fn equal_is_none() {
        assert!(unified(&v("a b"), &v("a b"), "x", "y", 3, 100).is_none());
    }

    #[test]
    fn simple_change() {
        let d = unified(&v("a b c d e"), &v("a b X d e"), "ref", "cand", 1, 100).unwrap();
        assert_eq!(d, "--- ref\n+++ cand\n@@ -2,3 +2,3 @@\n b\n-c\n+X\n d\n");
    }

    #[test]
    fn insertion_at_end() {
        let d = unified(&v("a b"), &v("a b c"), "ref", "cand", 3, 100).unwrap();
        assert_eq!(d, "--- ref\n+++ cand\n@@ -1,2 +1,3 @@\n a\n b\n+c\n");
    }
}
