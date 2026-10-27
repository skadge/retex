// Tests of web/gitlab.js, in Node 22: `node --test web/test/*.test.mjs`.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import {
  parseLink, projectKey, gunzip, untar, loadProject, guessMain, GitLabError,
  pkce, authorizeUrl, exchangeCode, refreshToken, expired,
  Api, blobId, fileText, changes, commitActions, catchUp, commit, committedBlobs,
} from '../gitlab.js';
import { merge3 } from '../merge.js';
import { gitlabOverGit } from './fake-gitlab.mjs';

test('links name a project', () => {
  assert.deepEqual(parseLink('group/project'), { instance: 'https://gitlab.com', path: 'group/project', ref: '' });
  assert.deepEqual(parseLink('group/sub/project', 'dev'), { instance: 'https://gitlab.com', path: 'group/sub/project', ref: 'dev' });
  assert.deepEqual(parseLink('https://gitlab.example.org/a/b.git'), { instance: 'https://gitlab.example.org', path: 'a/b', ref: '' });
  assert.deepEqual(parseLink('https://gitlab.com/a/b/-/tree/feature/x/'), { instance: 'https://gitlab.com', path: 'a/b', ref: 'feature/x' });
  assert.deepEqual(parseLink('https://gitlab.com/a/b/-/blob/main/paper.tex').path, 'a/b');
  assert.equal(parseLink('project'), null);
  assert.equal(parseLink(''), null);
  assert.equal(projectKey(parseLink('a/b')), 'gitlab:https://gitlab.com/a/b');
});

test('the main file', () => {
  const doc = '\\documentclass{article}\n';
  assert.equal(guessMain({ 'paper.tex': doc, 'sections/intro.tex': 'Hi' }), 'paper.tex');
  assert.equal(guessMain({ 'a.tex': doc, 'main.tex': doc }), 'main.tex');
  assert.equal(guessMain({ 'a.tex': '% \\documentclass{x}\n', 'src/b.tex': doc }), 'src/b.tex');
  assert.equal(guessMain({ 'notes.md': '' }), '');
});

test('archives as git makes them', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'retex-untar-'));
  try {
    const long = `${'folder-with-a-long-name/'.repeat(6)}figure.pdf`;
    const files = {
      'paper.tex': '\\documentclass{article}\n',
      'empty.bib': '',
      [long]: Buffer.from([0, 1, 2, 255]),
      'big.dat': Buffer.alloc(70000, 7),
    };
    for (const [p, c] of Object.entries(files)) {
      mkdirSync(join(dir, p, '..'), { recursive: true });
      writeFileSync(join(dir, p), c);
    }
    const git = (...args) => execFileSync('git', ['-C', dir, '-c', 'user.name=t', '-c', 'user.email=t@t', ...args]);
    git('init', '-q');
    git('add', '.');
    git('commit', '-qm', 'files');
    const archive = git('archive', '--format=tar.gz', '--prefix=project-abc/', 'HEAD');
    const out = untar(await gunzip(new Uint8Array(archive)));
    assert.deepEqual([...out.keys()].sort(), Object.keys(files).sort());
    for (const [p, c] of Object.entries(files)) assert.deepEqual(Buffer.from(out.get(p)), Buffer.from(c), p);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

/// A fake GitLab: a project with `files`, answering the calls loadProject
/// makes; `archive` false refuses archives.
function fakeGitLab(files, { archive = true, private: hidden = false, limited = 0 } = {}) {
  const calls = [];
  const ids = Object.fromEntries(Object.keys(files).map((p, i) => [p, `blob${i}`]));
  const reply = (body, headers = {}) => new Response(
    body instanceof Uint8Array ? body : JSON.stringify(body), { status: 200, headers });
  const fetchImpl = async (url, { headers }) => {
    const u = new URL(url);
    calls.push(u.pathname + u.search);
    if (hidden && !headers.Authorization) return new Response('', { status: 404 });
    const p = decodeURIComponent(u.pathname.replace('/api/v4/projects/', ''));
    if (p === 'g/p') return reply({ default_branch: 'main', web_url: 'https://gitlab.com/g/p', permissions: { project_access: { access_level: 30 } } });
    if (p === 'g/p/repository/branches/main') return reply({ commit: { id: 'c0ffee' } });
    if (p === 'g/p/repository/tree') {
      const all = Object.keys(files).map((path) => ({ path, type: 'blob', id: ids[path] }));
      all.push({ path: 'sub', type: 'tree', id: 't' });
      const page = Number(u.searchParams.get('page'));
      const per = Number(u.searchParams.get('per_page'));
      const next = page * per < all.length ? String(page + 1) : '';
      return reply(all.slice((page - 1) * per, page * per), { 'X-Next-Page': next });
    }
    if (p === 'g/p/repository/archive.tar.gz') {
      if (!archive) return new Response('', { status: 429 });
      return reply(new Uint8Array(await tarGz(files)));
    }
    const m = p.match(/^g\/p\/repository\/blobs\/(.+)\/raw$/);
    if (m && limited > 0) {
      limited--;
      return new Response('Retry later', { status: 429 });
    }
    if (m) {
      const path = Object.keys(ids).find((k) => ids[k] === m[1]);
      return reply(new Uint8Array(Buffer.from(files[path])));
    }
    return new Response('', { status: 404 });
  };
  return { fetchImpl, calls, ids };
}

/// A tar.gz of `files` in a `p-c0ffee/` folder, made by git.
async function tarGz(files) {
  const dir = mkdtempSync(join(tmpdir(), 'retex-fake-'));
  try {
    for (const [p, c] of Object.entries(files)) {
      mkdirSync(join(dir, p, '..'), { recursive: true });
      writeFileSync(join(dir, p), c);
    }
    const git = (...args) => execFileSync('git', ['-C', dir, '-c', 'user.name=t', '-c', 'user.email=t@t', ...args]);
    git('init', '-q');
    git('add', '.');
    git('commit', '-qm', 'files');
    return git('archive', '--format=tar.gz', '--prefix=p-c0ffee/', 'HEAD');
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const many = (n) => Object.fromEntries(Array.from({ length: n }, (_, i) => [`sec/s${i}.tex`, `Section ${i}\n`]));

test('a small project, file by file', async () => {
  const files = { 'paper.tex': '\\documentclass{article}\n', 'fig.png': '\x89PNG' };
  const gl = fakeGitLab(files);
  const p = await loadProject({ instance: 'https://gitlab.com', path: 'g/p', ref: '' }, { fetchImpl: gl.fetchImpl });
  assert.equal(p.ref, 'main');
  assert.equal(p.commit, 'c0ffee');
  assert.equal(p.access, 30);
  assert.deepEqual(p.blobs, gl.ids);
  assert.equal(new TextDecoder().decode(p.files['paper.tex']), files['paper.tex']);
  assert.ok(!gl.calls.some((c) => c.includes('archive')));
});

test('a larger project, from one archive, with a paginated tree', async () => {
  const files = { 'paper.tex': '\\documentclass{article}\n', ...many(150) };
  const gl = fakeGitLab(files);
  const p = await loadProject({ instance: 'https://gitlab.com', path: 'g/p', ref: 'main' }, { fetchImpl: gl.fetchImpl });
  assert.equal(Object.keys(p.files).length, 151);
  assert.equal(new TextDecoder().decode(p.files['sec/s149.tex']), 'Section 149\n');
  assert.equal(gl.calls.filter((c) => c.includes('/tree')).length, 2);
  assert.ok(!gl.calls.some((c) => c.includes('/blobs/')));
});

test('archives refused: the files one by one', async () => {
  const gl = fakeGitLab(many(30), { archive: false });
  const p = await loadProject({ instance: 'https://gitlab.com', path: 'g/p', ref: '' }, { fetchImpl: gl.fetchImpl });
  assert.equal(Object.keys(p.files).length, 30);
  assert.equal(gl.calls.filter((c) => c.includes('/blobs/')).length, 30);
});

test('a private project without a token', async () => {
  const gl = fakeGitLab(many(2), { private: true });
  await assert.rejects(
    loadProject({ instance: 'https://gitlab.com', path: 'g/p', ref: '' }, { fetchImpl: gl.fetchImpl }),
    (e) => e instanceof GitLabError && /private/.test(e.message));
});

test('signing in: PKCE, the code, refreshing', async () => {
  const { verifier, challenge } = await pkce();
  assert.match(verifier, /^[A-Za-z0-9_-]{43}$/);
  const { createHash } = await import('node:crypto');
  assert.equal(challenge, createHash('sha256').update(verifier).digest('base64url'));
  const url = new URL(authorizeUrl({ instance: 'https://gitlab.com', clientId: 'app', redirectUri: 'http://localhost:8000/', scope: 'read_api', state: 's', challenge }));
  assert.equal(url.pathname, '/oauth/authorize');
  assert.equal(url.searchParams.get('code_challenge_method'), 'S256');
  assert.equal(url.searchParams.get('redirect_uri'), 'http://localhost:8000/');

  const sent = [];
  const fetchImpl = async (u, { body }) => {
    const params = Object.fromEntries(new URLSearchParams(body));
    sent.push(params);
    if (params.code === 'bad') return new Response(JSON.stringify({ error: 'invalid_grant', error_description: 'The code is invalid' }), { status: 400 });
    return new Response(JSON.stringify({ access_token: `a-${sent.length}`, refresh_token: `r-${sent.length}`, expires_in: 7200, created_at: 1000, scope: 'read_api' }));
  };
  const token = await exchangeCode({ instance: 'https://gitlab.com', clientId: 'app', redirectUri: 'http://localhost:8000/', code: 'c', verifier }, fetchImpl);
  assert.deepEqual(token, { access: 'a-1', refresh: 'r-1', expires: 1000 * 1000 + 7200 * 1000, scope: 'read_api', verifier });
  assert.equal(sent[0].grant_type, 'authorization_code');
  assert.equal(sent[0].code_verifier, verifier);
  assert.ok(!expired(token, 1000 * 1000 + 3600 * 1000));
  assert.ok(expired(token, 1000 * 1000 + 7170 * 1000));
  const renewed = await refreshToken({ instance: 'https://gitlab.com', clientId: 'app', redirectUri: 'http://localhost:8000/', token }, fetchImpl);
  assert.equal(renewed.access, 'a-2');
  assert.equal(sent[1].grant_type, 'refresh_token');
  assert.equal(sent[1].refresh_token, 'r-1');
  await assert.rejects(
    exchangeCode({ instance: 'https://gitlab.com', clientId: 'app', redirectUri: 'x', code: 'bad', verifier }, fetchImpl),
    /Signing in failed: The code is invalid/);
});

test('within GitLab\'s limits: paced, and waiting after a 429', async () => {
  const gl = fakeGitLab(many(150), { archive: false, limited: 1 });
  let clock = 0;
  const waits = [];
  const notes = [];
  const p = await loadProject({ instance: 'https://paced.example', path: 'g/p', ref: '' }, {
    token: 't', fetchImpl: gl.fetchImpl, progress: (t) => notes.push(t),
    now: () => clock, sleep: async (ms) => { waits.push(ms); clock += ms; },
  });
  assert.equal(Object.keys(p.files).length, 150);
  assert.ok(waits.includes(61000), 'a minute after the 429');
  assert.ok(notes.includes('GitLab limits requests: waiting a minute'));
  assert.ok(notes.some((n) => n.startsWith("waiting for GitLab's limit")), 'paced');
  // The project, the branch, 2 pages of the tree, the archive (refused,
  // not waited for), 150 blobs and the one retried.
  assert.equal(gl.calls.length, 156);
});

test('the archive\'s failure is said when the files one by one fail too', async () => {
  const gl = fakeGitLab(many(30), { archive: false, limited: 99 });
  await assert.rejects(
    loadProject({ instance: 'https://gitlab.com', path: 'g/p', ref: '' }, { fetchImpl: gl.fetchImpl }),
    /\(the project's archive could not be used: GitLab limits requests without an account/);
});

// ---------------------------------------------------------------------
// Changes and commits, against a fake GitLab over a real repository

/// A repository with `files` on main, and its fake GitLab.
function repository(files, options) {
  const dir = mkdtempSync(join(tmpdir(), 'retex-repo-'));
  for (const [p, c] of Object.entries(files)) {
    mkdirSync(join(dir, p, '..'), { recursive: true });
    writeFileSync(join(dir, p), c);
  }
  const git = (...args) => execFileSync('git', ['-C', dir, '-c', 'user.name=t', '-c', 'user.email=t@t', ...args]).toString().trim();
  git('init', '-q', '-b', 'main');
  git('add', '.');
  git('commit', '-qm', 'files');
  /// Someone else's commit: `changed` by path (null deletes).
  const push = (changed) => {
    for (const [p, c] of Object.entries(changed)) {
      if (c === null) rmSync(join(dir, p));
      else {
        mkdirSync(join(dir, p, '..'), { recursive: true });
        writeFileSync(join(dir, p), c);
      }
    }
    git('add', '-A');
    git('commit', '-qm', 'theirs');
  };
  return { dir, git, push, gl: gitlabOverGit(dir, options), done: () => rmSync(dir, { recursive: true, force: true }) };
}

const isText = (p) => /\.(tex|bib|txt)$/.test(p);

/// A project loaded as the editor keeps it (editor.js's fromGitLab).
async function open(gl, token = 't') {
  const loaded = await loadProject({ instance: 'http://gitlab.test', path: 'g/p', ref: '' }, { token, fetchImpl: gl.fetchImpl });
  const files = {};
  const eol = {};
  for (const [p, bytes] of Object.entries(loaded.files)) {
    if (!isText(p)) files[p] = bytes;
    else {
      const t = fileText(bytes);
      files[p] = t.text;
      if (t.eol === '\r\n') eol[p] = '\r\n';
    }
  }
  return { files, source: { path: 'g/p', ref: loaded.ref, commit: loaded.commit, blobs: loaded.blobs, eol, skipped: loaded.skipped } };
}

test('blob ids are git\'s', async () => {
  const r = repository({ 'a.tex': 'Hello\n', 'crlf.tex': 'One\r\nTwo\r\n' });
  try {
    assert.equal(await blobId(new TextEncoder().encode('Hello\n')), r.git('rev-parse', 'HEAD:a.tex'));
    // Unchanged files are unchanged, \r\n line endings included.
    const p = await open(r.gl);
    assert.equal(p.files['crlf.tex'], 'One\nTwo\n');
    assert.deepEqual((await changes(p.files, p.source)).list, []);
  } finally {
    r.done();
  }
});

test('changes: added, modified, deleted, renamed', async () => {
  const r = repository({ 'a.tex': 'A\n', 'b.tex': 'B\n', 'c.tex': 'C\n', 'fig.png': Buffer.from([1, 2, 3]) });
  try {
    const p = await open(r.gl);
    p.files['a.tex'] = 'A, changed\n';
    delete p.files['b.tex'];
    p.files['moved/c.tex'] = p.files['c.tex'];
    delete p.files['c.tex'];
    p.files['new.tex'] = 'New\n';
    const { list } = await changes(p.files, p.source);
    assert.deepEqual(list, [
      { kind: 'modified', path: 'a.tex' },
      { kind: 'deleted', path: 'b.tex' },
      { kind: 'renamed', path: 'moved/c.tex', from: 'c.tex' },
      { kind: 'added', path: 'new.tex' },
    ]);
    // Skipped files (too large to load) are not deleted.
    delete p.files['fig.png'];
    assert.equal((await changes(p.files, { ...p.source, skipped: ['fig.png'] })).list.length, 4);
  } finally {
    r.done();
  }
});

test('a commit to the branch, then the base moves', async () => {
  const r = repository({ 'paper.tex': 'One\r\nTwo\r\n', 'old.tex': 'Old\n', 'fig.png': Buffer.from([0, 255]) });
  try {
    const p = await open(r.gl);
    p.files['paper.tex'] = 'One\nTwo, edited\n';
    p.files['fig.png'] = new Uint8Array([9, 9, 9]);
    p.files['moved.tex'] = p.files['old.tex'];
    delete p.files['old.tex'];
    const { list, ids } = await changes(p.files, p.source);
    const api = new Api('http://gitlab.test', 't', r.gl.fetchImpl);
    const state = await catchUp({ api, source: p.source, files: p.files, list, isText, merge: merge3 });
    assert.ok(state.upToDate);
    const made = await commit({ api, path: 'g/p', branch: 'main', message: 'Edits from retex', actions: commitActions(list, p.files, p.source.eol) });
    assert.equal(made.parent, p.source.commit);
    assert.equal(r.git('rev-parse', 'main'), made.commit);
    // The line endings kept, the binary file as it was written.
    assert.equal(r.git('show', 'main:paper.tex'), 'One\r\nTwo, edited');
    assert.deepEqual([...execFileSync('git', ['-C', r.dir, 'show', 'main:fig.png'])], [9, 9, 9]);
    assert.equal(r.git('ls-tree', '--name-only', 'main').split('\n').sort().join(' '), 'fig.png moved.tex paper.tex');
    // The new base's blob ids are the commit's.
    const blobs = committedBlobs(p.source.blobs, list, ids);
    for (const path of Object.keys(blobs)) assert.equal(blobs[path], r.git('rev-parse', `main:${path}`), path);
    assert.deepEqual((await changes(p.files, { ...p.source, commit: made.commit, blobs })).list, []);
  } finally {
    r.done();
  }
});

test('catching up: their files taken, both sides merged, conflicts', async () => {
  const text = 'one\ntwo\nthree\nfour\nfive\n';
  const r = repository({ 'a.tex': text, 'b.tex': text, 'c.tex': text, 'd.tex': text, 'e.tex': text });
  try {
    const p = await open(r.gl);
    p.files['b.tex'] = text.replace('one', 'ONE');
    p.files['c.tex'] = text.replace('two', 'mine');
    p.files['d.tex'] = text.replace('four', 'FOUR');
    r.push({
      'a.tex': text.replace('five', 'FIVE'), // theirs only
      'b.tex': text.replace('five', 'FIVE'), // both, apart: merged
      'c.tex': text.replace('two', 'theirs'), // both, same line: conflict
      'd.tex': text.replace('four', 'FOUR'), // both, the same change
      'e.tex': null, // deleted there
      'new.tex': 'New\n', // added there
    });
    const { list } = await changes(p.files, p.source);
    const api = new Api('http://gitlab.test', 't', r.gl.fetchImpl);
    const s = await catchUp({ api, source: p.source, files: p.files, list, isText, merge: merge3 });
    assert.ok(!s.upToDate);
    assert.equal(s.head, r.git('rev-parse', 'main'));
    assert.deepEqual(Object.keys(s.taken).sort(), ['a.tex', 'e.tex', 'new.tex']);
    assert.equal(s.taken['a.tex'].content, text.replace('five', 'FIVE'));
    assert.equal(s.taken['e.tex'], null);
    assert.deepEqual(s.merged, { 'b.tex': text.replace('one', 'ONE').replace('five', 'FIVE') });
    assert.deepEqual(s.conflicts.map((c) => c.path), ['c.tex']);
    assert.equal(s.conflicts[0].theirs.content, text.replace('two', 'theirs'));
  } finally {
    r.done();
  }
});

test('a new branch and a merge request, from the base', async () => {
  const r = repository({ 'a.tex': 'A\n' });
  try {
    const p = await open(r.gl);
    const base = p.source.commit;
    r.push({ 'a.tex': 'Theirs\n' });
    p.files['a.tex'] = 'Mine\n';
    const { list } = await changes(p.files, p.source);
    const api = new Api('http://gitlab.test', 't', r.gl.fetchImpl);
    const made = await commit({ api, path: 'g/p', branch: 'main', message: 'Mine\n\nFrom retex', actions: commitActions(list, p.files), newBranch: 'retex-edits', from: base });
    assert.equal(made.parent, base);
    assert.equal(r.git('show', 'retex-edits:a.tex'), 'Mine');
    assert.equal(r.git('show', 'main:a.tex'), 'Theirs');
    assert.deepEqual(r.gl.mergeRequests, [{ iid: 1, source: 'retex-edits', target: 'main', title: 'Mine' }]);
    assert.equal(made.mergeRequest.iid, 1);
    // GitLab's refusals in its words: the branch exists now.
    await assert.rejects(
      commit({ api, path: 'g/p', branch: 'main', message: 'Again', actions: commitActions(list, p.files), newBranch: 'retex-edits', from: base }),
      (e) => e instanceof GitLabError && e.status === 400 && /already exists/.test(e.message));
  } finally {
    r.done();
  }
});

test('a protected branch refuses commits', async () => {
  const r = repository({ 'a.tex': 'A\n' }, { protectedBranches: ['main'] });
  try {
    const p = await open(r.gl);
    p.files['a.tex'] = 'Mine\n';
    const { list } = await changes(p.files, p.source);
    const api = new Api('http://gitlab.test', 't', r.gl.fetchImpl);
    const s = await catchUp({ api, source: p.source, files: p.files, list, isText, merge: merge3 });
    assert.equal(s.canPush, false);
    await assert.rejects(
      commit({ api, path: 'g/p', branch: 'main', message: 'Mine', actions: commitActions(list, p.files) }),
      (e) => e.status === 403 && /not allowed to push/.test(e.message));
  } finally {
    r.done();
  }
});
