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

/// An error to show as it is.
export class GitLabError extends Error {}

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

  /// The response to `GET /api/v4/PATH`, retried when the network fails
  /// and, twice, a minute after GitLab's limit on requests (unless `wait`
  /// is false); an error in words otherwise.
  async request(path, { wait = true } = {}) {
    const headers = this.token ? { Authorization: `Bearer ${this.token}` } : {};
    let response;
    for (let attempt = 0, limited = 0; ; attempt++) {
      await this.pace();
      try {
        response = await this.fetch(`${this.base}/${path}`, { headers });
      } catch (e) {
        if (attempt === 2) throw new GitLabError(`GitLab cannot be reached (${e.message})`);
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
    if (response.status === 404 || response.status === 401) {
      throw new GitLabError(this.token
        ? 'Not found, or not visible to your GitLab account'
        : 'Not found: the project does not exist or is private');
    }
    if (response.status === 403) throw new GitLabError('GitLab refused the request (403)');
    if (response.status === 429) {
      // Retry-After is not among the headers GitLab lets a page read
      // (Node sees it).
      const after = Number(response.headers.get('Retry-After'));
      const minutes = Math.ceil(after / 60);
      const when = !after ? 'later' : minutes <= 1 ? 'in a minute' : `in ${minutes} minutes`;
      throw new GitLabError(this.token
        ? `Too many requests to GitLab: try again ${when}`
        : `GitLab limits requests without an account: try again ${when}, or sign in`);
    }
    throw new GitLabError(`GitLab answered ${response.status} ${response.statusText}`);
  }

  async json(path) {
    return (await this.request(path)).json();
  }

  async bytes(path, options) {
    return new Uint8Array(await (await this.request(path, options)).arrayBuffer());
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
      const archive = await api.bytes(`projects/${id}/repository/archive.tar.gz?sha=${commit}`, { wait: false });
      if (archive.length > PROJECT_LIMIT) throw new GitLabError('The project is too large for the editor');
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
