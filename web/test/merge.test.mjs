// Tests of web/merge.js, in Node: `node --test web/test/*.test.mjs`.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { matches, merge3 } from '../merge.js';

/// The length of a longest common subsequence, by dynamic programming.
function lcs(a, b) {
  const row = new Array(b.length + 1).fill(0);
  for (let i = 1; i <= a.length; i++) {
    let diag = 0;
    for (let j = 1; j <= b.length; j++) {
      const up = row[j];
      row[j] = a[i - 1] === b[j - 1] ? diag + 1 : Math.max(row[j], row[j - 1]);
      diag = up;
    }
  }
  return row[b.length];
}

test('line matches: a longest common subsequence, in order', () => {
  // A small generator, so that failures repeat.
  let seed = 7;
  const random = (n) => {
    seed = (seed * 1103515245 + 12345) % 2147483648;
    return seed % n;
  };
  for (let round = 0; round < 400; round++) {
    const a = Array.from({ length: random(14) }, () => 'abcd'[random(4)]);
    const b = Array.from({ length: random(14) }, () => 'abcd'[random(4)]);
    const pairs = matches(a, b);
    for (const [i, j] of pairs) assert.equal(a[i], b[j]);
    for (let n = 1; n < pairs.length; n++) {
      assert.ok(pairs[n][0] > pairs[n - 1][0] && pairs[n][1] > pairs[n - 1][1], 'in order');
    }
    assert.equal(pairs.length, lcs(a, b), `${a.join('')} / ${b.join('')}`);
  }
  assert.deepEqual(matches([], ['x']), []);
  assert.deepEqual(matches(['x', 'y'], ['x', 'y']), [[0, 0], [1, 1]]);
});

const lines = (...l) => `${l.join('\n')}\n`;

test('three-way merges', () => {
  const base = lines('one', 'two', 'three', 'four', 'five');
  // Changes in different places merge.
  assert.deepEqual(
    merge3(base, lines('ONE', 'two', 'three', 'four', 'five'), lines('one', 'two', 'three', 'four', 'FIVE')),
    { text: lines('ONE', 'two', 'three', 'four', 'FIVE'), conflicts: 0 });
  // Insertions and deletions.
  assert.deepEqual(
    merge3(base, lines('one', 'two', 'two and a half', 'three', 'four', 'five'), lines('one', 'two', 'three', 'five')),
    { text: lines('one', 'two', 'two and a half', 'three', 'five'), conflicts: 0 });
  // The same change on both sides.
  assert.deepEqual(
    merge3(base, lines('one', 'TWO', 'three', 'four', 'five'), lines('one', 'TWO', 'three', 'four', 'five')),
    { text: lines('one', 'TWO', 'three', 'four', 'five'), conflicts: 0 });
  // Different changes to the same line: a conflict, ours kept.
  assert.deepEqual(
    merge3(base, lines('one', 'mine', 'three', 'four', 'five'), lines('one', 'theirs', 'three', 'four', 'five')),
    { text: lines('one', 'mine', 'three', 'four', 'five'), conflicts: 1 });
  // One side unchanged: the other side as it is.
  const other = lines('a', 'b');
  assert.deepEqual(merge3(base, base, other), { text: other, conflicts: 0 });
  assert.deepEqual(merge3(base, other, base), { text: other, conflicts: 0 });
  // Insertions at the same place, different: a conflict.
  assert.equal(merge3(base, lines('zero', ...base.trim().split('\n')), lines('nought', ...base.trim().split('\n'))).conflicts, 1);
  // At the end, after the last line.
  assert.deepEqual(merge3('a\nb', 'a\nb\nc', 'A\nb'), { text: 'A\nb\nc', conflicts: 0 });
});
