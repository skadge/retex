// A fake GitLab REST API over a local git repository, for the tests of
// the editor's GitLab code (gitlab.test.mjs uses it in process) and for
// trying the editor without gitlab.com, as a server:
//   node web/test/fake-gitlab.mjs REPO PORT [--private TOKEN] [--no-archive] [--protected BRANCH]
// It serves one project, `g/p`, with CORS as gitlab.com does: the calls
// the editor makes (the project, branches, the tree, archives, raw blobs,
// commits with several actions, merge requests). Commits are written with
// git's plumbing, so their trees and blob ids are git's.

import { createServer } from 'node:http';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const CORS = {
  'Access-Control-Allow-Origin': '*',
  'Access-Control-Allow-Headers': 'authorization,content-type',
  'Access-Control-Expose-Headers': 'X-Next-Page',
  'Access-Control-Allow-Methods': 'GET, POST, OPTIONS',
};

/// The API over `repo`: `handle(method, url, headers, body)` answers
/// `{ status, headers, body }`. `token`: the project is private and
/// needs it; `archive` false refuses archives; `protectedBranches` cannot
/// take commits; `base`: the server's address, for `web_url`s.
export function gitlabOverGit(repo, { token = '', archive = true, protectedBranches = [], base = 'http://gitlab.test' } = {}) {
  const git = (args, options = {}) => execFileSync('git', ['-C', repo, ...args], { maxBuffer: 1 << 28, ...options });
  const text = (args, options) => git(args, options).toString().trim();
  const exists = (branch) => {
    try {
      git(['rev-parse', '--verify', '-q', `refs/heads/${branch}`], { stdio: 'pipe' });
      return true;
    } catch {
      return false;
    }
  };
  const requests = [];
  const mergeRequests = [];

  /// A commit from the commits API's body: `{ status, body }`.
  function commit(body) {
    const fail = (status, message) => ({ status, body: { message } });
    const { branch, commit_message: message, start_branch: startBranch, start_sha: startSha, actions = [] } = body;
    if (!branch || !message) return fail(400, 'branch and commit_message are required');
    if (protectedBranches.includes(branch)) return fail(403, 'You are not allowed to push into this branch');
    let parent;
    if (startSha || startBranch) {
      if (exists(branch)) return fail(400, `A branch called '${branch}' already exists`);
      parent = startSha ?? text(['rev-parse', `refs/heads/${startBranch}`]);
    } else {
      if (!exists(branch)) return fail(400, 'You can only create or edit files when you are on a branch');
      parent = text(['rev-parse', `refs/heads/${branch}`]);
    }
    const dir = mkdtempSync(join(tmpdir(), 'fake-gitlab-'));
    const env = { ...process.env, GIT_INDEX_FILE: join(dir, 'index'), GIT_AUTHOR_NAME: 'Fake', GIT_AUTHOR_EMAIL: 'fake@gitlab.test', GIT_COMMITTER_NAME: 'Fake', GIT_COMMITTER_EMAIL: 'fake@gitlab.test' };
    try {
      git(['read-tree', parent], { env });
      const has = (path) => text(['ls-files', '--', path], { env }) === path;
      const put = (path, action) => {
        const bytes = action.encoding === 'base64' ? Buffer.from(action.content ?? '', 'base64') : Buffer.from(action.content ?? '');
        const id = text(['hash-object', '-w', '--stdin'], { env, input: bytes });
        git(['update-index', '--add', '--cacheinfo', `100644,${id},${path}`], { env });
      };
      for (const a of actions) {
        const path = a.file_path;
        if (a.action === 'create') {
          if (has(path)) return fail(400, 'A file with this name already exists');
          put(path, a);
        } else if (a.action === 'update') {
          if (!has(path)) return fail(400, "A file with this name doesn't exist");
          put(path, a);
        } else if (a.action === 'delete') {
          if (!has(path)) return fail(400, "A file with this name doesn't exist");
          git(['update-index', '--force-remove', '--', path], { env });
        } else if (a.action === 'move') {
          if (!has(a.previous_path)) return fail(400, "A file with this name doesn't exist");
          if (has(path)) return fail(400, 'A file with this name already exists');
          const id = text(['ls-files', '-s', '--', a.previous_path], { env }).split(/\s+/)[1];
          git(['update-index', '--force-remove', '--', a.previous_path], { env });
          if (a.content !== undefined) put(path, a);
          else git(['update-index', '--add', '--cacheinfo', `100644,${id},${path}`], { env });
        } else {
          return fail(400, `Unknown action ${a.action}`);
        }
      }
      const tree = text(['write-tree'], { env });
      const id = text(['commit-tree', tree, '-p', parent, '-m', message], { env });
      git(['update-ref', `refs/heads/${branch}`, id], { env });
      return {
        status: 201,
        body: { id, short_id: id.slice(0, 8), title: message.split('\n')[0], message, parent_ids: [parent], web_url: `${base}/g/p/-/commit/${id}` },
      };
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }

  async function handle(method, url, headers = {}, body = '') {
    const u = new URL(url, base);
    requests.push(`${method} ${u.pathname}${u.search}`);
    const json = (status, value, h = {}) => ({ status, headers: { ...CORS, 'Content-Type': 'application/json', ...h }, body: JSON.stringify(value) });
    const raw = (status, bytes) => ({ status, headers: { ...CORS }, body: bytes });
    if (method === 'OPTIONS') return raw(200, '');
    const auth = headers.authorization ?? headers.Authorization;
    if (token && auth !== `Bearer ${token}`) return json(404, { message: '404 Project Not Found' });
    const p = decodeURIComponent(u.pathname.replace('/api/v4/projects/', ''));
    if (p === 'g/p') {
      return json(200, { default_branch: 'main', web_url: `${base}/g/p`, permissions: { project_access: { access_level: 40 } } });
    }
    const branch = p.match(/^g\/p\/repository\/branches\/(.+)$/);
    if (branch) {
      const name = branch[1];
      if (!exists(name)) return json(404, { message: '404 Branch Not Found' });
      return json(200, { name, commit: { id: text(['rev-parse', `refs/heads/${name}`]) }, protected: protectedBranches.includes(name), can_push: Boolean(auth) && !protectedBranches.includes(name) });
    }
    if (p === 'g/p/repository/tree') {
      const all = text(['ls-tree', '-r', '-t', u.searchParams.get('ref')]).split('\n').filter(Boolean).map((l) => {
        const [meta, path] = l.split('\t');
        const [, type, id] = meta.split(' ');
        return { path, type, id };
      });
      const page = Number(u.searchParams.get('page')) || 1;
      const per = Number(u.searchParams.get('per_page')) || 20;
      return json(200, all.slice((page - 1) * per, page * per), { 'X-Next-Page': page * per < all.length ? String(page + 1) : '' });
    }
    if (p === 'g/p/repository/archive.tar.gz') {
      if (!archive) return raw(429, 'Retry later');
      const sha = u.searchParams.get('sha');
      return raw(200, git(['archive', '--format=tar.gz', `--prefix=p-${sha}/`, sha]));
    }
    const blob = p.match(/^g\/p\/repository\/blobs\/(\w+)\/raw$/);
    if (blob) return raw(200, git(['cat-file', 'blob', blob[1]]));
    if (p === 'g/p/repository/commits' && method === 'POST') {
      if (!auth) return json(401, { message: '401 Unauthorized' });
      const { status, body: answer } = commit(JSON.parse(body));
      return json(status, answer);
    }
    if (p === 'g/p/merge_requests' && method === 'POST') {
      const { source_branch: source, target_branch: target, title } = JSON.parse(body);
      if (!exists(source) || !exists(target)) return json(400, { message: 'Invalid branch' });
      const iid = mergeRequests.length + 1;
      mergeRequests.push({ iid, source, target, title });
      return json(201, { iid, title, web_url: `${base}/g/p/-/merge_requests/${iid}` });
    }
    return json(404, { message: '404 Not Found' });
  }

  /// `fetch` for the code under test.
  const fetchImpl = async (url, init = {}) => {
    const { status, headers, body } = await handle(init.method ?? 'GET', url, init.headers ?? {}, init.body ?? '');
    return new Response(status === 204 ? null : body, { status, headers });
  };

  return { handle, fetchImpl, requests, mergeRequests, git: text };
}

// As a server.
if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [repo, port, ...flags] = process.argv.slice(2);
  const option = (name) => (flags.includes(name) ? flags[flags.indexOf(name) + 1] : '');
  const api = gitlabOverGit(repo, {
    token: option('--private'),
    archive: !flags.includes('--no-archive'),
    protectedBranches: option('--protected') ? [option('--protected')] : [],
    base: `http://localhost:${port}`,
  });
  createServer((req, res) => {
    const chunks = [];
    req.on('data', (c) => chunks.push(c));
    req.on('end', async () => {
      const { status, headers, body } = await api.handle(req.method, req.url, req.headers, Buffer.concat(chunks).toString());
      console.log(req.method, req.url, status);
      res.writeHead(status, headers);
      res.end(body);
    });
  }).listen(Number(port));
}
