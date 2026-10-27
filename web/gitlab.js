// Projects from GitLab (docs/design/gitlab.md): the REST API from the
// page, which GitLab answers from any origin. No DOM here, so that it runs
// in Node too (web/test/gitlab.test.mjs).

export const GITLAB = 'https://gitlab.com';

/// Files larger than this are not loaded (datasets, videos).
export const FILE_LIMIT = 10 * 1024 * 1024;
/// Projects larger than this are refused.
export const PROJECT_LIMIT = 200 * 1024 * 1024;

/// What a `?gitlab=` link names: `group/project` on gitlab.com, or a
/// project's URL on any instance (a branch's page included:
/// `…/project/-/tree/BRANCH`). Returns `{ instance, path, ref }` (`ref`
/// empty for the default branch), or null.
export function parseLink(value, ref = '') {
  let text = (value ?? '').trim();
  if (!text) return null;
  let instance = GITLAB;
  if (/^https?:\/\//.test(text)) {
    let url;
    try {
      url = new URL(text);
    } catch {
      return null;
    }
    instance = url.origin;
    text = decodeURIComponent(url.pathname);
  }
  const [path, rest] = text.split('/-/');
  if (rest && !ref) {
    const m = rest.match(/^(?:tree|blob)\/(.+)$/);
    if (m) ref = m[1].replace(/\/+$/, '');
  }
  const clean = path.replace(/\.git$/, '').split('/').filter(Boolean).join('/');
  if (!clean.includes('/')) return null;
  return { instance, path: clean, ref };
}

/// The key under which a project from GitLab is stored.
export const projectKey = ({ instance, path }) => `gitlab:${instance}/${path}`;

/// An error to show as it is; `status`: GitLab's answer, if any.
export class GitLabError extends Error {
  constructor(message, status = 0) {
    super(message);
    this.status = status;
  }
}

/// Requests sent recently to each instance (times), shared by its `Api`s:
/// gitlab.com allows 100 API requests a minute to a user on the Free plan.
const sent = new Map();
const BUDGET = 90;

/// The REST API of an instance, with a token or without (public projects).
/// `progress(text)` is told when it waits for GitLab's limits.
export class Api {
  constructor(instance, token = '', fetchImpl = globalThis.fetch.bind(globalThis),
    { progress = () => {}, sleep = (ms) => new Promise((r) => setTimeout(r, ms)), now = Date.now } = {}) {
    this.instance = instance;
    this.base = `${instance}/api/v4`;
    this.token = token;
    this.fetch = fetchImpl;
    this.progress = progress;
    this.sleep = sleep;
    this.now = now;
  }

  /// Waits until a request fits in the minute's budget.
  async pace() {
    if (!sent.has(this.instance)) sent.set(this.instance, []);
    const times = sent.get(this.instance);
    for (;;) {
      const now = this.now();
      while (times.length && times[0] < now - 60000) times.shift();
      if (times.length < BUDGET) break;
      const wait = times[0] + 60000 - now;
      this.progress(`waiting for GitLab's limit on requests (${Math.ceil(wait / 1000)} s)`);
      await this.sleep(wait + 50);
    }
    times.push(this.now());
  }

  /// The response to `GET /api/v4/PATH` (or `method`, with `body` sent as
  /// JSON), retried when the network fails (a `GET`: a commit that may
  /// have been made is not sent again) and, twice, a minute after GitLab's
  /// limit on requests (unless `wait` is false); an error in words
  /// otherwise.
  async request(path, { wait = true, method = 'GET', body } = {}) {
    const headers = this.token ? { Authorization: `Bearer ${this.token}` } : {};
    const init = { headers, method };
    if (body !== undefined) {
      headers['Content-Type'] = 'application/json';
      init.body = JSON.stringify(body);
    }
    let response;
    for (let attempt = 0, limited = 0; ; attempt++) {
      await this.pace();
      try {
        response = await this.fetch(`${this.base}/${path}`, init);
      } catch (e) {
        if (attempt === 2 || method !== 'GET') throw new GitLabError(`GitLab cannot be reached (${e.message})`);
        await this.sleep(500 * (attempt + 1));
        continue;
      }
      // Without a token the limit is by the hour: no use waiting.
      if (response.status !== 429 || !this.token || !wait || limited === 2) break;
      limited++;
      this.progress('GitLab limits requests: waiting a minute');
      await this.sleep(61000);
    }
    if (response.ok) return response;
    const { status } = response;
    // What GitLab says of a refused change (`{ message }`).
    const said = method === 'GET' ? '' : await response.json().then((a) => {
      const m = a?.message ?? a?.error;
      return typeof m === 'string' ? m : m ? JSON.stringify(m) : '';
    }, () => '');
    if (said && status !== 429) throw new GitLabError(said, status);
    if (status === 404 || status === 401) {
      throw new GitLabError(this.token
        ? 'Not found, or not visible to your GitLab account'
        : 'Not found: the project does not exist or is private', status);
    }
    if (status === 403) throw new GitLabError('GitLab refused the request (403)', status);
    if (response.status === 429) {
      // Retry-After is not among the headers GitLab lets a page read
      // (Node sees it).
      const after = Number(response.headers.get('Retry-After'));
      const minutes = Math.ceil(after / 60);
      const when = !after ? 'later' : minutes <= 1 ? 'in a minute' : `in ${minutes} minutes`;
      throw new GitLabError(this.token
        ? `Too many requests to GitLab: try again ${when}`
        : `GitLab limits requests without an account: try again ${when}, or sign in`, status);
    }
    throw new GitLabError(`GitLab answered ${status} ${response.statusText}`, status);
  }

  async json(path, options) {
    return (await this.request(path, options)).json();
  }

  /// The bytes at `path`; `received(n)` is told how many have come so
  /// far, as they come (GitLab makes archives as it sends them, without
  /// saying their size).
  async bytes(path, { received, ...options } = {}) {
    const response = await this.request(path, options);
    if (!received || !response.body) return new Uint8Array(await response.arrayBuffer());
    const chunks = [];
    let n = 0;
    const reader = response.body.getReader();
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      chunks.push(value);
      n += value.length;
      received(n);
    }
    const out = new Uint8Array(n);
    let at = 0;
    for (const c of chunks) {
      out.set(c, at);
      at += c.length;
    }
    return out;
  }

  /// Every item of a paginated list.
  async all(path) {
    const out = [];
    const sep = path.includes('?') ? '&' : '?';
    for (let page = 1; page; ) {
      const response = await this.request(`${path}${sep}per_page=100&page=${page}`);
      out.push(...await response.json());
      page = Number(response.headers.get('X-Next-Page')) || 0;
    }
    return out;
  }
}

/// The contents of a gzip file.
export async function gunzip(bytes) {
  const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream('gzip'));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

/// The regular files of a tar archive, by path, without the archive's
/// top folder (GitLab's archives put everything in `project-COMMIT/`).
/// Reads ustar names, and pax and GNU long names.
export function untar(bytes) {
  const files = new Map();
  const text = (from, length) => {
    let end = from;
    while (end < from + length && bytes[end]) end++;
    return new TextDecoder().decode(bytes.subarray(from, end));
  };
  let longName = '';
  for (let at = 0; at + 512 <= bytes.length; ) {
    if (bytes.subarray(at, at + 512).every((b) => b === 0)) break;
    const size = parseInt(text(at + 124, 12).trim() || '0', 8);
    const type = String.fromCharCode(bytes[at + 156] || 48);
    const prefix = text(at + 345, 155);
    let name = longName || (prefix ? `${prefix}/${text(at, 100)}` : text(at, 100));
    const data = bytes.subarray(at + 512, at + 512 + size);
    at += 512 + Math.ceil(size / 512) * 512;
    longName = '';
    if (type === 'x') {
      // pax: "LENGTH path=NAME\n" records.
      const m = new TextDecoder().decode(data).match(/(?:^|\n)\d+ path=([^\n]*)\n/);
      if (m) longName = m[1];
    } else if (type === 'L') {
      longName = new TextDecoder().decode(data).replace(/\0[^]*$/, '');
    } else if (type === '0' || type === '7') {
      name = name.split('/').slice(1).join('/');
      if (name) files.set(name, data.slice());
    }
  }
  return files;
}

/// Runs `job` on each item, `n` at a time.
async function pool(items, n, job) {
  let next = 0;
  await Promise.all(Array.from({ length: Math.min(n, items.length) }, async () => {
    while (next < items.length) await job(items[next++]);
  }));
}

/// Loads a project at the head of a branch (the default branch if `ref` is
/// empty): `{ instance, path, ref, commit, webUrl, access, files, blobs,
/// skipped }`, `files` and `blobs` by path (contents as bytes, git blob
/// ids), `skipped` the files over `FILE_LIMIT`. `progress(text)` is told
/// what is being done.
export async function loadProject({ instance, path, ref }, { token = '', progress = () => {}, fetchImpl, sleep, now } = {}) {
  const api = new Api(instance, token, fetchImpl, { progress, sleep, now });
  const id = encodeURIComponent(path);
  progress('looking up the project');
  const info = await api.json(`projects/${id}`);
  const branch = ref || info.default_branch;
  if (!branch) throw new GitLabError('The project has no files yet');
  const head = await api.json(`projects/${id}/repository/branches/${encodeURIComponent(branch)}`);
  const commit = head.commit.id;
  progress('listing the files');
  const tree = await api.all(`projects/${id}/repository/tree?ref=${commit}&recursive=true`);
  const blobs = {};
  for (const entry of tree) if (entry.type === 'blob') blobs[entry.path] = entry.id;
  const paths = Object.keys(blobs);

  let files = new Map();
  let loaded = false;
  let archiveFailed = '';
  if (paths.length > 20) {
    // One archive rather than a request per file; GitLab limits archive
    // downloads, so the files one by one if refused.
    progress('downloading the files');
    try {
      // Refused: the files one by one at once, rather than wait.
      const archive = await api.bytes(`projects/${id}/repository/archive.tar.gz?sha=${commit}`, {
        wait: false,
        received: (n) => {
          if (n > PROJECT_LIMIT) throw new GitLabError('The project is too large for the editor');
          progress(`downloading the files (${(n / 1e6).toFixed(1)} MB)`);
        },
      });
      files = untar(await gunzip(archive));
      loaded = true;
    } catch (e) {
      if (e.message.includes('too large')) throw e;
      // Said if the files one by one fail too.
      archiveFailed = e.message;
      console.warn(`GitLab's archive of ${path} could not be used: ${e.message}`);
    }
  }
  const skipped = [];
  if (loaded) {
    for (const [p, data] of files) {
      if (!(p in blobs)) files.delete(p);
      else if (data.length > FILE_LIMIT) {
        files.delete(p);
        skipped.push(p);
      }
    }
  } else {
    // The sizes are not in the tree: the raw blob's length tells.
    let done = 0;
    let total = 0;
    await pool(paths, 8, async (p) => {
      let data;
      try {
        data = await api.bytes(`projects/${id}/repository/blobs/${blobs[p]}/raw`);
      } catch (e) {
        throw archiveFailed
          ? new GitLabError(`${e.message} (the project's archive could not be used: ${archiveFailed})`) : e;
      }
      progress(`downloading the files (${++done} of ${paths.length})`);
      total += data.length;
      if (total > PROJECT_LIMIT) throw new GitLabError('The project is too large for the editor');
      if (data.length > FILE_LIMIT) skipped.push(p);
      else files.set(p, data);
    });
  }
  return {
    instance,
    path,
    ref: branch,
    commit,
    webUrl: info.web_url,
    access: Math.max(info.permissions?.project_access?.access_level ?? 0,
      info.permissions?.group_access?.access_level ?? 0),
    files: Object.fromEntries(files),
    blobs,
    skipped,
  };
}

/// The main file of a project's files: a top-level `.tex` file with
/// `\documentclass` (`main.tex` if several), else any `.tex` file.
export function guessMain(texts) {
  const tex = Object.keys(texts).filter((p) => p.endsWith('.tex')).sort();
  const top = tex.filter((p) => !p.includes('/') && /^[^%\n]*\\documentclass/m.test(texts[p]));
  return top.find((p) => p === 'main.tex') ?? top[0]
    ?? tex.find((p) => /^[^%\n]*\\documentclass/m.test(texts[p])) ?? tex[0] ?? '';
}

// ---------------------------------------------------------------------
// Changes, the branch's new commits, and commits

const hex = (bytes) => Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');

/// The git blob id of `bytes`: the SHA-1 of `blob LENGTH\0` and them, as
/// the tree lists it.
export async function blobId(bytes) {
  const head = new TextEncoder().encode(`blob ${bytes.length}\0`);
  const all = new Uint8Array(head.length + bytes.length);
  all.set(head);
  all.set(bytes, head.length);
  return hex(new Uint8Array(await crypto.subtle.digest('SHA-1', all)));
}

/// A file's contents as committed: text (kept with `\n`) with the line
/// endings it had (`eol`), bytes as they are.
export function fileBytes(content, eol = '\n') {
  if (typeof content !== 'string') return content;
  return new TextEncoder().encode(eol === '\r\n' ? content.replace(/\n/g, '\r\n') : content);
}

/// A text file from GitLab as the editor keeps it: `{ text, eol }`, the
/// text with `\n`, `eol` the line ending it had.
export function fileText(bytes) {
  const text = new TextDecoder().decode(bytes);
  return text.includes('\r\n') ? { text: text.replace(/\r\n/g, '\n'), eol: '\r\n' } : { text, eol: '\n' };
}

/// The blob ids of the files as they are, by path, computed again only
/// for the contents that changed.
const known = new Map();
async function idOf(path, content, eol) {
  const k = known.get(path);
  if (k && k.content === content && k.eol === eol) return k.id;
  const id = await blobId(fileBytes(content, eol));
  known.set(path, { content, eol, id });
  return id;
}

/// The changes to a project from GitLab (`source`: its `blobs` at the base,
/// `eol`, `skipped`), from the git blob ids of its files (`files`, text or
/// bytes): `{ list, ids }`, `list` sorted by path, of `{ kind, path, from }`
/// (`kind`: added, modified, deleted, renamed from `from`), `ids` the files'
/// blob ids. A deleted file and an added one with the same contents are a
/// rename. Files not loaded (over the limit) are not deleted.
export async function changes(files, { blobs, eol = {}, skipped = [] }) {
  const ids = {};
  for (const [path, content] of Object.entries(files)) ids[path] = await idOf(path, content, eol[path]);
  const list = [];
  const added = [];
  for (const [path, id] of Object.entries(ids)) {
    if (!(path in blobs)) added.push(path);
    else if (blobs[path] !== id) list.push({ kind: 'modified', path });
  }
  const deleted = Object.keys(blobs).filter((path) => !(path in files) && !skipped.includes(path));
  for (const path of added) {
    const i = deleted.findIndex((d) => blobs[d] === ids[path]);
    if (i < 0) list.push({ kind: 'added', path });
    else list.push({ kind: 'renamed', path, from: deleted.splice(i, 1)[0] });
  }
  for (const path of deleted) list.push({ kind: 'deleted', path });
  list.sort((a, b) => a.path.localeCompare(b.path));
  return { list, ids };
}

/// The paths a change touches.
const touched = (c) => (c.from ? [c.path, c.from] : [c.path]);

function base64(bytes) {
  let out = '';
  for (let i = 0; i < bytes.length; i += 0x8000) out += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(out);
}

/// The commits API's actions for `list` (`changes`).
export function commitActions(list, files, eol = {}) {
  return list.map((c) => {
    if (c.kind === 'deleted') return { action: 'delete', file_path: c.path };
    if (c.kind === 'renamed') return { action: 'move', file_path: c.path, previous_path: c.from };
    return {
      action: c.kind === 'added' ? 'create' : 'update',
      file_path: c.path,
      content: base64(fileBytes(files[c.path], eol[c.path])),
      encoding: 'base64',
    };
  });
}

/// The branch's state (`GET …/branches/:ref`): `{ head, canPush }`.
export async function branchState(api, path, ref) {
  const b = await api.json(`projects/${encodeURIComponent(path)}/repository/branches/${encodeURIComponent(ref)}`);
  return { head: b.commit.id, canPush: b.can_push !== false };
}

/// What the branch's commits since the base mean for the project, with
/// the changes made here (`list`, from `changes`): the files changed only
/// on GitLab are taken in, those changed on both sides merged by line
/// (text files; `merge(base, ours, theirs)` from merge.js), the others in
/// conflict. Nothing is applied; returns `{ head, canPush, upToDate,
/// blobs, taken, merged, conflicts }`: `blobs` the head's blob ids,
/// `taken` the files to take by path (`{ content, eol }`, null to delete),
/// `merged` the merged texts by path, `conflicts` `[{ path, theirs }]`
/// (`theirs` like `taken`'s). `isText(path)` tells text files.
export async function catchUp({ api, source, files, list, isText, merge }) {
  const { path: project, ref, commit: base, blobs, skipped = [] } = source;
  const id = encodeURIComponent(project);
  const { head, canPush } = await branchState(api, project, ref);
  if (head === base) return { head, canPush, upToDate: true, blobs, taken: {}, merged: {}, conflicts: [] };
  const theirs = {};
  for (const e of await api.all(`projects/${id}/repository/tree?ref=${head}&recursive=true`)) {
    if (e.type === 'blob') theirs[e.path] = e.id;
  }
  const ours = new Set(list.flatMap(touched));
  const changedThere = [...new Set([...Object.keys(blobs), ...Object.keys(theirs)])]
    .filter((p) => blobs[p] !== theirs[p] && !skipped.includes(p));
  const fetchFile = async (p, blob) => {
    const bytes = await api.bytes(`projects/${id}/repository/blobs/${blob}/raw`);
    if (!isText(p)) return { content: bytes, eol: '\n' };
    const { text, eol } = fileText(bytes);
    return { content: text, eol };
  };
  const taken = {};
  const merged = {};
  const conflicts = [];
  await pool(changedThere, 8, async (p) => {
    if (!ours.has(p)) {
      taken[p] = theirs[p] ? await fetchFile(p, theirs[p]) : null;
      return;
    }
    // Changed on both sides: the same now, merged, or in conflict.
    const mine = p in files ? await idOf(p, files[p], source.eol?.[p]) : undefined;
    if (mine === theirs[p]) return;
    const their = theirs[p] ? await fetchFile(p, theirs[p]) : null;
    if (their && p in files && blobs[p] && isText(p)) {
      const old = await fetchFile(p, blobs[p]);
      const m = merge(old.content, files[p], their.content);
      if (!m.conflicts) {
        merged[p] = m.text;
        return;
      }
    }
    conflicts.push({ path: p, theirs: their });
  });
  conflicts.sort((a, b) => a.path.localeCompare(b.path));
  return { head, canPush, upToDate: false, blobs: theirs, taken, merged, conflicts };
}

/// Commits `actions` (`commitActions`) to `branch`, or to a new branch
/// `newBranch` from commit `from` with a merge request into `branch`.
/// Returns `{ commit, parent, webUrl, mergeRequest }` (`mergeRequest`:
/// `{ iid, webUrl }`). GitLab's refusals are errors with its words.
export async function commit({ api, path, branch, message, actions, newBranch = '', from = '' }) {
  const id = encodeURIComponent(path);
  const body = { branch: newBranch || branch, commit_message: message, actions };
  if (newBranch) body.start_sha = from;
  const made = await api.json(`projects/${id}/repository/commits`, { method: 'POST', body });
  const result = { commit: made.id, parent: made.parent_ids?.[0] ?? '', webUrl: made.web_url ?? '', mergeRequest: null };
  if (newBranch) {
    const mr = await api.json(`projects/${id}/merge_requests`, {
      method: 'POST',
      body: { source_branch: newBranch, target_branch: branch, title: message.split('\n')[0], remove_source_branch: true },
    });
    result.mergeRequest = { iid: mr.iid, webUrl: mr.web_url };
  }
  return result;
}

/// The base's blob ids after a commit of `list` (`changes`, with `ids`).
export function committedBlobs(blobs, list, ids) {
  const out = { ...blobs };
  for (const c of list) {
    if (c.from) delete out[c.from];
    if (c.kind === 'deleted') delete out[c.path];
    else out[c.path] = ids[c.path];
  }
  return out;
}

// ---------------------------------------------------------------------
// Signing in: OAuth 2 with PKCE, as a non-confidential application

/// The editor's OAuth application on each instance: its id, which is
/// public (registered with the site's address as redirect URI).
export const APPLICATIONS = {
  'https://gitlab.com': '221bc6b62b72520e827f2886855dcfa5b670203ab7d9af375404910778bfbd30',
};

const base64url = (bytes) => btoa(String.fromCharCode(...bytes))
  .replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');

/// A PKCE verifier and its challenge (RFC 7636, S256).
export async function pkce() {
  const verifier = base64url(crypto.getRandomValues(new Uint8Array(32)));
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(verifier)));
  return { verifier, challenge: base64url(digest) };
}

/// A random `state` for the round trip.
export const randomState = () => base64url(crypto.getRandomValues(new Uint8Array(16)));

/// Where the page sends the user to sign in.
export function authorizeUrl({ instance, clientId, redirectUri, scope, state, challenge }) {
  const q = new URLSearchParams({
    client_id: clientId, redirect_uri: redirectUri, response_type: 'code', scope, state,
    code_challenge: challenge, code_challenge_method: 'S256',
  });
  return `${instance}/oauth/authorize?${q}`;
}

/// A token as the editor keeps it, from `/oauth/token`'s answer.
function kept(answer, verifier) {
  const created = (answer.created_at ?? Date.now() / 1000) * 1000;
  return {
    access: answer.access_token,
    refresh: answer.refresh_token ?? '',
    expires: answer.expires_in ? created + answer.expires_in * 1000 : 0,
    scope: answer.scope ?? '',
    verifier,
  };
}

async function tokenRequest(instance, params, fetchImpl = globalThis.fetch.bind(globalThis)) {
  let response;
  try {
    response = await fetchImpl(`${instance}/oauth/token`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
      body: new URLSearchParams(params).toString(),
    });
  } catch (e) {
    throw new GitLabError(`GitLab cannot be reached (${e.message})`);
  }
  const answer = await response.json().catch(() => ({}));
  if (!response.ok || !answer.access_token) {
    throw new GitLabError(`Signing in failed: ${answer.error_description ?? answer.error ?? response.status}`);
  }
  return answer;
}

/// The token for the code GitLab sent back.
export async function exchangeCode({ instance, clientId, redirectUri, code, verifier }, fetchImpl) {
  const answer = await tokenRequest(instance, {
    grant_type: 'authorization_code', client_id: clientId, redirect_uri: redirectUri, code,
    code_verifier: verifier,
  }, fetchImpl);
  return kept(answer, verifier);
}

/// A new token from a token's refresh token (GitLab's access tokens last
/// two hours).
export async function refreshToken({ instance, clientId, redirectUri, token }, fetchImpl) {
  const answer = await tokenRequest(instance, {
    grant_type: 'refresh_token', client_id: clientId, redirect_uri: redirectUri,
    refresh_token: token.refresh, code_verifier: token.verifier,
  }, fetchImpl);
  return kept(answer, token.verifier);
}

/// Whether a kept token must be renewed before use (a minute early).
export const expired = (token, now = Date.now()) => Boolean(token.expires) && now > token.expires - 60000;

/// Revokes a token (signing out); failures are ignored.
export async function revokeToken({ instance, clientId, token }, fetchImpl = globalThis.fetch.bind(globalThis)) {
  try {
    await fetchImpl(`${instance}/oauth/revoke`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
      body: new URLSearchParams({ client_id: clientId, token: token.access }).toString(),
    });
  } catch { /* signed out here anyway */ }
}
