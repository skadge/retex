// The URIs of the project's files, spelled as the language server spells
// them (crates/retex-lsp/src/uri.rs).

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { uriOf, pathOf } from '../lsp.js';

test('URIs of the project\'s files', () => {
  assert.equal(uriOf('main.tex'), 'file:///main.tex');
  assert.equal(uriOf('chapters/a b/é.tex'), 'file:///chapters/a%20b/%C3%A9.tex');
  assert.equal(uriOf('x-y_z~1.tex'), 'file:///x-y_z~1.tex');
  assert.equal(pathOf('file:///chapters/a%20b/%C3%A9.tex'), 'chapters/a b/é.tex');
  assert.equal(pathOf('file:///texlive/texmf-dist/tex/latex/base/latex.ltx'), 'texlive/texmf-dist/tex/latex/base/latex.ltx');
  assert.equal(pathOf('untitled:1'), 'untitled:1');
});
