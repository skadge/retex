// Line diffs and three-way merges, for the changes made in the editor to
// a file that also changed on GitLab (docs/design/gitlab.md). No DOM, so
// that it runs in Node too (web/test/merge.test.mjs).

/// The lines of `a` and `b` that a shortest edit script keeps, as pairs of
/// indices `[i, j]` (`a[i] === b[j]`), in order: Myers's O(ND) algorithm,
/// after the common start and end are set aside.
export function matches(a, b) {
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) {
    endA--;
    endB--;
  }
  const pairs = [];
  for (let i = 0; i < start; i++) pairs.push([i, i]);
  const n = endA - start;
  const m = endB - start;
  if (n && m) {
    // Furthest reaching paths: `v[k]` is the furthest x on diagonal k
    // (x - y = k), one copy kept per edit count to walk back.
    const max = n + m;
    const off = max + 1;
    let v = new Int32Array(2 * max + 3);
    const trace = [];
    let found = false;
    for (let d = 0; d <= max && !found; d++) {
      trace.push(v.slice());
      for (let k = -d; k <= d; k += 2) {
        let x = k === -d || (k !== d && v[off + k - 1] < v[off + k + 1]) ? v[off + k + 1] : v[off + k - 1] + 1;
        let y = x - k;
        while (x < n && y < m && a[start + x] === b[start + y]) {
          x++;
          y++;
        }
        v[off + k] = x;
        if (x >= n && y >= m) {
          found = true;
          break;
        }
      }
    }
    // Back from (n, m): each edit step, then the diagonal before it.
    const middle = [];
    let x = n;
    let y = m;
    for (let d = trace.length - 1; d > 0; d--) {
      const w = trace[d];
      const k = x - y;
      const down = k === -d || (k !== d && w[off + k - 1] < w[off + k + 1]);
      const pk = down ? k + 1 : k - 1;
      const px = w[off + pk];
      const py = px - pk;
      while (x > (down ? px : px + 1) && y > (down ? py + 1 : py)) {
        x--;
        y--;
        middle.push([start + x, start + y]);
      }
      x = px;
      y = py;
    }
    while (x > 0 && y > 0) {
      x--;
      y--;
      middle.push([start + x, start + y]);
    }
    pairs.push(...middle.reverse());
  }
  for (let i = 0; i < a.length - endA; i++) pairs.push([endA + i, endB + i]);
  return pairs;
}

const same = (a, b) => a.length === b.length && a.every((line, i) => line === b[i]);

/// A three-way merge of texts by line: the changes from `base` to `ours`
/// and to `theirs` together. Returns `{ text, conflicts }`; where both
/// changed the same lines differently, `text` keeps ours and `conflicts`
/// counts them (the caller decides).
export function merge3(base, ours, theirs) {
  const b = base.split('\n');
  const o = ours.split('\n');
  const t = theirs.split('\n');
  // For each line of the base, its line in ours and in theirs, if kept.
  const inOurs = new Int32Array(b.length).fill(-1);
  const inTheirs = new Int32Array(b.length).fill(-1);
  for (const [i, j] of matches(b, o)) inOurs[i] = j;
  for (const [i, j] of matches(b, t)) inTheirs[i] = j;
  const out = [];
  let conflicts = 0;
  let i = 0;
  let j = 0;
  let k = 0;
  for (;;) {
    // Lines kept by both, in step.
    while (i < b.length && inOurs[i] === j && inTheirs[i] === k) {
      out.push(b[i]);
      i++;
      j++;
      k++;
    }
    // The next line of the base kept by both: what lies before it is a
    // change on one side, or both.
    let next = i;
    while (next < b.length && (inOurs[next] < 0 || inTheirs[next] < 0)) next++;
    const endO = next < b.length ? inOurs[next] : o.length;
    const endT = next < b.length ? inTheirs[next] : t.length;
    const chunkB = b.slice(i, next);
    const chunkO = o.slice(j, endO);
    const chunkT = t.slice(k, endT);
    if (same(chunkO, chunkB)) out.push(...chunkT);
    else if (same(chunkT, chunkB) || same(chunkO, chunkT)) out.push(...chunkO);
    else {
      out.push(...chunkO);
      conflicts++;
    }
    if (next >= b.length) break;
    i = next;
    j = endO;
    k = endT;
  }
  return { text: out.join('\n'), conflicts };
}
