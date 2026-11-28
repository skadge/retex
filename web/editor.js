// The editor page: a project of files kept in the browser, the source of
// one in CodeMirror, and the PDF that retex (worker.js) builds from them,
// drawn by pdf.js, rebuilt as the source changes; or, instead of the
// PDF, the document as HTML or as Markdown (shown as markdown-it makes
// it HTML). The problems, hover, completion and definitions come from
// the language server (lsp.js), which the builds' output is passed to.

import { EXAMPLES, siteFiles } from './examples.js';
import {
  parseLink, projectKey, loadProject as fetchProject, guessMain, GitLabError,
  APPLICATIONS, pkce, randomState, authorizeUrl, exchangeCode, refreshToken, expired, revokeToken,
  Api, changes, catchUp, commit as commitTo, commitActions, committedBlobs,
} from './gitlab.js';
import { merge3 } from './merge.js';
import { projectsPage } from './projects.js';
import { commitDialog } from './commit.js';
import { LanguageServer, pathOf } from './lsp.js';

// Wait for the service worker (index.html); the page loads again first
// when it was not installed yet.
if (!(await window.isolation)) await new Promise(() => {});

const $ = (id) => document.getElementById(id);
const narrow = matchMedia('(max-width: 820px)');

/// Extensions of the files edited as text; the others are kept as bytes.
const TEXT = new Set([
  'tex', 'ltx', 'sty', 'cls', 'clo', 'def', 'cfg', 'fd', 'bib', 'bst', 'bbx', 'cbx',
  'lbx', 'dtx', 'ins', 'ist', 'lua', 'txt', 'md', 'csv', 'dat', 'tikz', 'pgf', 'svg',
]);
const IMAGES = { png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', svg: 'image/svg+xml', gif: 'image/gif', webp: 'image/webp' };
const extension = (path) => path.split('.').pop().toLowerCase();
const isText = (path) => TEXT.has(extension(path));
/// The text files that are TeX sources (or BibTeX's): those the language
/// server reads, with its hints. Markdown, Lua, data and the like are not.
const NOT_TEX = new Set(['lua', 'txt', 'md', 'csv', 'dat', 'svg']);
const isTeX = (path) => isText(path) && !NOT_TEX.has(extension(path));
const BUILD_DELAY = 700;
/// The key of the local project of the editor's first versions, which had
/// only one; new local projects get their own (`newKey`).
const LOCAL = 'current';
const newKey = () => `local:${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
/// The source of a blank project.
const BLANK = '\\documentclass{article}\n\\begin{document}\n\n\\end{document}\n';

// ---------------------------------------------------------------------
// The project, kept in IndexedDB (when the browser allows it)

/// The project; `example`: the example it was made from, if it was (its
/// first build fetches what the example reads, all at once); `key`: where
/// it is stored; `source`: for a project from GitLab, where it comes from
/// (`openGitLab`), else null; `opened`: when it was last opened.
const project = { files: {}, main: '', open: '', example: '', key: LOCAL, source: null, name: '', opened: 0 };

/// The title of a LaTeX source (`\\title{…}` without its commands), or ''.
function titleOf(text) {
  const m = /\\title\s*(?:\[[^\]]*\])?\s*\{((?:[^{}]|\{[^{}]*\})*)\}/.exec(text ?? '');
  if (!m) return '';
  return m[1].replace(/\\\\|~/g, ' ').replace(/\\[a-zA-Z]+\*?/g, '').replace(/[{}$]/g, '')
    .replace(/\s+/g, ' ').trim().slice(0, 80);
}

/// The name a project gets until it is renamed.
function defaultName(p, key) {
  if (p.source) return p.source.path.split('/').pop();
  if (p.example && EXAMPLES[p.example] && key !== LOCAL) return EXAMPLES[p.example].label;
  return titleOf(p.files?.[p.main]) || 'Untitled project';
}

/// What the Projects page shows of a project.
function describe(p, key) {
  const files = Object.values(p.files ?? {});
  const { instance, path, ref, webUrl } = p.source ?? {};
  return {
    name: p.name || defaultName(p, key),
    origin: p.source ? { instance, path, ref, webUrl } : null,
    opened: p.opened ?? 0,
    files: files.length,
    size: files.reduce((n, f) => n + f.length, 0),
  };
}

const store = {
  db: null,
  async open() {
    try {
      this.db = await new Promise((resolve, reject) => {
        const req = indexedDB.open('retex-editor', 3);
        req.onupgradeneeded = () => {
          const db = req.result;
          if (!db.objectStoreNames.contains('projects')) db.createObjectStore('projects');
          // GitLab tokens, by instance.
          if (!db.objectStoreNames.contains('tokens')) db.createObjectStore('tokens');
          // What the Projects page shows of each project (`describe`, and
          // the first page as a small image), so that it loads no files.
          if (!db.objectStoreNames.contains('meta')) db.createObjectStore('meta');
        };
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error);
      });
    } catch {
      this.db = null;
    }
  },
  async request(name, f) {
    if (!this.db) return null;
    try {
      return await new Promise((resolve, reject) => {
        const req = f(this.db.transaction(name).objectStore(name));
        req.onsuccess = () => resolve(req.result ?? null);
        req.onerror = () => reject(req.error);
      });
    } catch {
      return null;
    }
  },
  load(key) {
    return this.request('projects', (s) => s.get(key));
  },
  async keys() {
    return (await this.request('projects', (s) => s.getAllKeys())) ?? [];
  },
  put(name, key, value) {
    try {
      const s = this.db?.transaction(name, 'readwrite').objectStore(name);
      if (value === undefined) s?.delete(key); else s?.put(value, key);
    } catch {
      // Not kept: the page still works.
    }
  },
  /// Saves the project a little later (edits come in bursts); `flush`
  /// before the project is replaced.
  save() {
    trackChanges();
    if (!this.db) return;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.flush(), 400);
  },
  flush() {
    if (this.timer === undefined) return;
    clearTimeout(this.timer);
    this.timer = undefined;
    this.put('projects', project.key, {
      files: project.files, main: project.main, open: project.open, example: project.example,
      source: project.source, name: project.name, opened: project.opened,
    });
    this.putMeta(project.key, { ...describe(project, project.key), thumb: this.metas.get(project.key)?.thumb });
  },
  token(instance) {
    return this.request('tokens', (s) => s.get(instance));
  },
  /// The projects' descriptions, by key (loaded by `loadMetas`).
  metas: new Map(),
  async loadMetas() {
    const keys = (await this.request('meta', (s) => s.getAllKeys())) ?? [];
    const values = (await this.request('meta', (s) => s.getAll())) ?? [];
    this.metas = new Map(keys.map((k, i) => [k, values[i]]));
    // Projects stored before there were descriptions: described once.
    for (const key of await this.keys()) {
      if (this.metas.has(key)) continue;
      const p = await this.load(key);
      if (p) this.putMeta(key, describe(p, key));
    }
  },
  putMeta(key, meta) {
    if (meta) this.metas.set(key, meta); else this.metas.delete(key);
    this.put('meta', key, meta ?? undefined);
  },
  /// Forgets a project (the open one's pending save too).
  remove(key) {
    if (key === project.key) {
      clearTimeout(this.timer);
      this.timer = undefined;
    }
    this.put('projects', key, undefined);
    this.putMeta(key, null);
  },
};

// ---------------------------------------------------------------------
// The build worker

const worker = new Worker('worker.js', { type: 'module' });
const pending = new Map();
let nextId = 0;
worker.onmessage = ({ data }) => {
  if (data.type === 'fetch') {
    showProgress(`downloading ${data.name}`);
    fetchFor(data);
    return;
  }
  if (data.type === 'fetch-copy') {
    copyFor(data);
    return;
  }
  if (data.type === 'progress') {
    showProgress(progressText(data));
    return;
  }
  if (data.type === 'draft') {
    showDraft(data);
    return;
  }
  pending.get(data.id)?.(data);
  pending.delete(data.id);
};

/// Files fetched for the build worker whose size it did not know, until
/// it gives the memory to copy them into (`fetch-copy`).
const fetchedFor = new Map();

/// Fetches a file into the shared memory the build worker waits on (see
/// worker.js): a file of the site, or of the package repository, whose
/// size the worker does not know (`size` undefined): the page then says
/// the size (`control[0]` 3, `control[2]` the size) and copies the bytes
/// when asked (`fetch-copy`), or says the server has no such file (4).
/// Again, a few times, when the network fails (Chrome cancels requests
/// when the machine's network changes); the package server's files once,
/// with a time limit.
async function fetchFor({ url, size, control, data }) {
  // The worker waits while `control[0]` is 0: it is set once, at the end.
  let done = 2;
  const sized = size !== undefined;
  for (let attempt = 0; attempt < (sized ? 6 : 1); attempt++) {
    if (attempt) await new Promise((r) => setTimeout(r, 300 * attempt));
    try {
      const response = await fetch(url, sized ? {} : { signal: AbortSignal.timeout(120000) });
      if (response.ok) {
        const bytes = new Uint8Array(await response.arrayBuffer());
        if (!sized) {
          fetchedFor.set(url, bytes);
          control[2] = bytes.length;
          done = 3;
          break;
        }
        // A download cut short: again.
        if (bytes.length < size) continue;
        new Uint8Array(data).set(bytes.subarray(0, data.byteLength));
        done = 1;
        break;
      }
      control[1] = response.status;
      if (!sized && response.status === 404) done = 4;
      if (response.status < 500) break;
    } catch { /* again */ }
  }
  Atomics.store(control, 0, done);
  Atomics.notify(control, 0);
}

/// Copies a file fetched by [`fetchFor`] into the memory the worker gives
/// for it.
function copyFor({ url, control, data }) {
  const bytes = fetchedFor.get(url);
  fetchedFor.delete(url);
  if (bytes) new Uint8Array(data).set(bytes);
  Atomics.store(control, 0, bytes ? 1 : 2);
  Atomics.notify(control, 0);
}
const call = (message) => new Promise((resolve) => {
  const id = nextId++;
  pending.set(id, resolve);
  worker.postMessage({ id, ...message });
});

// ---------------------------------------------------------------------
// The editor

const editor = CodeMirror($('editor'), {
  mode: 'stex',
  lineNumbers: true,
  lineWrapping: true,
  gutters: ['problems', 'CodeMirror-linenumbers'],
  indentUnit: 2,
  tabSize: 2,
  extraKeys: {
    'Ctrl-S': () => build(true),
    'Cmd-S': () => build(true),
    'Ctrl-.': () => quickFix(),
    'Cmd-.': () => quickFix(),
    'Ctrl-Space': () => showCompletion(),
    F12: () => goToDefinition(editor.getCursor()),
  },
});
const docs = new Map();

function docFor(path) {
  if (!docs.has(path)) {
    const doc = CodeMirror.Doc(project.files[path], 'stex');
    doc.on('change', (_, c) => {
      project.files[path] = doc.getValue();
      // The edit, for the language server: its range in the text before.
      if (isTeX(path)) lsp.change(path, project.files[path], [{
        range: { start: { line: c.from.line, character: c.from.ch }, end: { line: c.to.line, character: c.to.ch } },
        text: c.text.join('\n'),
      }]);
      store.save();
      scheduleBuild();
    });
    docs.set(path, doc);
  }
  return docs.get(path);
}

function openFile(path) {
  project.open = path;
  store.save();
  syncDocuments();
  editor.setOption('readOnly', false);
  $('current-file').textContent = path;
  $('current-file').title = '';
  const binary = !isText(path);
  $('binary-note').hidden = !binary;
  $('editor').hidden = binary;
  $('image-preview').hidden = true;
  if (binary) {
    const data = project.files[path];
    $('binary-note').textContent = `${formatSize(data.length)}, used by the document as it is`;
    const type = IMAGES[extension(path)];
    if (type) {
      const img = $('image-preview').querySelector('img');
      URL.revokeObjectURL(img.src);
      img.src = URL.createObjectURL(new Blob([data], { type }));
      img.alt = path;
      $('image-preview').hidden = false;
    }
  } else {
    hidePopover();
    editor.swapDoc(docFor(path));
    renderGutter();
    editor.refresh();
  }
  renderFiles();
  if (narrow.matches) {
    showView('source');
    if (!$('workspace').classList.contains('no-files')) toggleFiles();
  }
}

// ---------------------------------------------------------------------
// The file list

function formatSize(n) {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

function renderFiles() {
  const list = $('file-list');
  list.replaceChildren();
  const paths = Object.keys(project.files).sort((a, b) => {
    const da = a.includes('/'), db = b.includes('/');
    return da === db ? a.localeCompare(b) : da ? 1 : -1;
  });
  const bad = new Set(problems.filter((p) => p.severity === 'error').map((p) => p.file));
  const edited = new Map(changed.list.filter((c) => c.kind !== 'deleted').map((c) => [c.path, c.kind]));
  let folder = '';
  for (const path of paths) {
    const slash = path.lastIndexOf('/');
    const dir = slash < 0 ? '' : path.slice(0, slash + 1);
    if (dir && dir !== folder) {
      const head = document.createElement('li');
      head.className = 'folder';
      head.textContent = dir;
      list.append(head);
    }
    folder = dir;
    const li = document.createElement('li');
    if (dir) li.classList.add('nested');
    if (path === project.open) li.classList.add('current');
    const button = document.createElement('button');
    button.className = 'file';
    button.type = 'button';
    const name = document.createElement('span');
    name.className = 'name';
    name.textContent = path.slice(dir.length);
    name.title = path;
    button.append(name);
    if (path === project.main) {
      const tag = document.createElement('span');
      tag.className = 'tag';
      tag.textContent = 'main';
      button.append(tag);
    } else if (!isText(path)) {
      const size = document.createElement('span');
      size.className = 'size';
      size.textContent = formatSize(project.files[path].length);
      button.append(size);
    }
    if (edited.has(path)) {
      const mark = document.createElement('span');
      mark.className = 'edited';
      mark.textContent = edited.get(path) === 'modified' ? 'M' : 'A';
      mark.title = edited.get(path) === 'modified' ? 'Changed since the last commit' : 'New since the last commit';
      button.append(mark);
    }
    if (bad.has(path)) {
      const dot = document.createElement('span');
      dot.className = 'bad';
      dot.setAttribute('aria-label', 'has errors');
      button.append(dot);
    }
    button.addEventListener('click', () => openFile(path));
    const more = document.createElement('button');
    more.className = 'more';
    more.type = 'button';
    more.setAttribute('aria-label', `Actions for ${path}`);
    more.textContent = '⋯';
    more.addEventListener('click', (e) => {
      e.stopPropagation();
      showMenu(more, path);
    });
    li.append(button, more);
    list.append(li);
  }
}

let menu = null;
function closeMenu() {
  menu?.remove();
  menu = null;
}
document.addEventListener('click', closeMenu);
document.addEventListener('keydown', (e) => { if (e.key === 'Escape') closeMenu(); });

/// Opens a menu under `anchor`: `fill` adds its items with
/// `item(label, action, { danger, detail })`.
function openMenu(anchor, fill) {
  closeMenu();
  menu = document.createElement('div');
  menu.className = 'menu';
  menu.setAttribute('role', 'menu');
  fill((label, action, { danger, detail } = {}) => {
    const b = document.createElement('button');
    b.type = 'button';
    b.setAttribute('role', 'menuitem');
    b.textContent = label;
    if (detail) {
      const d = document.createElement('span');
      d.className = 'detail';
      d.textContent = detail;
      b.append(d);
    }
    if (danger) b.className = 'danger';
    b.addEventListener('click', () => { closeMenu(); action(); });
    menu.append(b);
  });
  document.body.append(menu);
  const r = anchor.getBoundingClientRect();
  menu.style.left = `${Math.max(8, Math.min(r.left, innerWidth - menu.offsetWidth - 8))}px`;
  menu.style.top = `${r.bottom + 4}px`;
  menu.querySelector('button')?.focus();
}

function showMenu(anchor, path) {
  openMenu(anchor, (item) => {
    if (extension(path) === 'tex' && path !== project.main) item('Build this file', () => setMain(path));
    item('Rename', () => renameFile(path));
    item('Download', () => download(path, project.files[path]));
    item('Delete', () => deleteFile(path), { danger: true });
  });
}

function setMain(path) {
  project.main = path;
  store.save();
  renderFiles();
  build();
}

function cleanPath(path) {
  return path.replace(/\\/g, '/').split('/').filter((p) => p && p !== '.' && p !== '..').join('/');
}

function renameFile(path) {
  const to = cleanPath(prompt('New name (folders with /):', path) ?? '');
  if (!to || to === path) return;
  if (to in project.files && !confirm(`Replace ${to}?`)) return;
  project.files[to] = project.files[path];
  delete project.files[path];
  docs.delete(path);
  docs.delete(to);
  if (project.main === path) project.main = to;
  if (project.open === path) project.open = to;
  store.save();
  openFile(project.open);
  scheduleBuild();
}

function deleteFile(path) {
  if (!confirm(`Delete ${path}?`)) return;
  delete project.files[path];
  docs.delete(path);
  if (project.main === path) project.main = Object.keys(project.files).find((p) => extension(p) === 'tex') ?? '';
  if (project.open === path) project.open = project.main || Object.keys(project.files)[0] || '';
  store.save();
  if (project.open) openFile(project.open); else renderFiles();
  scheduleBuild();
}

function newFile() {
  const path = cleanPath(prompt('Name of the new file (folders with /):', 'chapter.tex') ?? '');
  if (!path) return;
  if (!(path in project.files)) project.files[path] = isText(path) ? '' : new Uint8Array(0);
  store.save();
  openFile(path);
}

async function addFiles(entries) {
  let added = 0;
  for (const { path, file } of entries) {
    const clean = cleanPath(path);
    if (!clean) continue;
    const bytes = new Uint8Array(await file.arrayBuffer());
    project.files[clean] = isText(clean) ? new TextDecoder().decode(bytes) : bytes;
    docs.delete(clean);
    added++;
  }
  if (!added) return;
  if (!project.main) project.main = Object.keys(project.files).find((p) => extension(p) === 'tex') ?? '';
  store.save();
  if (project.open in project.files) openFile(project.open); else openFile(project.main);
  scheduleBuild();
}

/// The files of a drop, folders included (with their paths).
async function droppedFiles(dataTransfer) {
  const out = [];
  const walk = async (entry, prefix) => {
    if (entry.isFile) {
      const file = await new Promise((resolve, reject) => entry.file(resolve, reject));
      out.push({ path: prefix + entry.name, file });
    } else if (entry.isDirectory) {
      const reader = entry.createReader();
      for (;;) {
        const batch = await new Promise((resolve, reject) => reader.readEntries(resolve, reject));
        if (!batch.length) break;
        for (const child of batch) await walk(child, `${prefix}${entry.name}/`);
      }
    }
  };
  const entries = [...dataTransfer.items].map((i) => i.webkitGetAsEntry?.()).filter(Boolean);
  if (entries.length) {
    for (const entry of entries) await walk(entry, '');
  } else {
    for (const file of dataTransfer.files) out.push({ path: file.name, file });
  }
  return out;
}

let dragDepth = 0;
addEventListener('dragenter', (e) => {
  if (![...e.dataTransfer.types].includes('Files')) return;
  dragDepth++;
  $('drop-overlay').hidden = false;
});
addEventListener('dragleave', () => {
  dragDepth = Math.max(0, dragDepth - 1);
  if (!dragDepth) $('drop-overlay').hidden = true;
});
addEventListener('dragover', (e) => e.preventDefault());
addEventListener('drop', async (e) => {
  e.preventDefault();
  dragDepth = 0;
  $('drop-overlay').hidden = true;
  await addFiles(await droppedFiles(e.dataTransfer));
});

// ---------------------------------------------------------------------
// Building

let building = false;
let again = false;
let timer = null;
let ready = false;
let pdfBytes = null;
let problems = [];

// Icons for the status banner and the problems, drawn in currentColor.
const ICONS = {
  busy: '<svg viewBox="0 0 20 20"><circle cx="10" cy="10" r="7" fill="none" stroke="currentColor" stroke-width="2" stroke-dasharray="30 14" stroke-linecap="round"/></svg>',
  ok: '<svg viewBox="0 0 20 20"><circle cx="10" cy="10" r="8" fill="currentColor"/><path d="M6.2 10.3l2.5 2.5 5-5.2" fill="none" stroke="var(--on-icon)" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>',
  error: '<svg viewBox="0 0 20 20"><circle cx="10" cy="10" r="8" fill="currentColor"/><path d="M7.2 7.2l5.6 5.6M12.8 7.2l-5.6 5.6" stroke="var(--on-icon)" stroke-width="1.8" stroke-linecap="round"/></svg>',
  warning: '<svg viewBox="0 0 20 20"><path d="M10 2.5l8 14.5H2z" fill="currentColor" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/><path d="M10 8v4" stroke="var(--on-icon)" stroke-width="1.8" stroke-linecap="round"/><circle cx="10" cy="14.6" r="1.05" fill="var(--on-icon)"/></svg>',
  note: '<svg viewBox="0 0 20 20"><circle cx="10" cy="10" r="7.25" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M10 9v5" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/><circle cx="10" cy="6.4" r="1.05" fill="currentColor"/></svg>',
};
ICONS.hint = '<svg viewBox="0 0 20 20"><path d="M10 2.5a5.5 5.5 0 0 0-3.2 10c.5.4.7.9.7 1.5h5c0-.6.2-1.1.7-1.5A5.5 5.5 0 0 0 10 2.5z" fill="currentColor"/><path d="M7.8 16.2h4.4M8.6 18h2.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/></svg>';
ICONS.other = '<svg viewBox="0 0 20 20"><path d="M10 2.5l8 14.5H2z" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/><path d="M10 8v4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/><circle cx="10" cy="14.6" r="1.05" fill="currentColor"/></svg>';
ICONS.errors = ICONS.error;
ICONS.warnings = ICONS.warning;

const plural = (n, word) => `${n} ${word}${n === 1 ? '' : 's'}`;

function setStatus(state, text) {
  $('status').dataset.state = state;
  $('status-icon').innerHTML = ICONS[state];
  $('status-text').textContent = text;
  $('status-detail').textContent = '';
  $('view-pdf').dataset.state = state;
}

/// What a build is doing, after "Building…": the downloads, and retex's
/// `progress` records (the pass, the pages, the file read in the
/// preamble, the tools between passes).
function showProgress(text) {
  if ($('status').dataset.state === 'busy') $('status-detail').textContent = text;
}

function progressText({ pass, pages, expected, file, note }) {
  const where = pass > 1 ? `pass ${pass}, ` : '';
  if (note?.startsWith('running') || note?.startsWith('downloading') || note?.startsWith('building')) return note;
  if (pages) return `${where}page ${pages}${expected ? ` of ${expected}` : ''}`;
  if (file) return `${where}reading ${file}`;
  return pass > 1 ? `pass ${pass}` : '';
}

function scheduleBuild() {
  clearTimeout(timer);
  timer = setTimeout(build, BUILD_DELAY);
}

/// Builds the project. `requested`: the user asked for it (Build,
/// Ctrl+S), rather than typing.
async function build(requested = false) {
  clearTimeout(timer);
  if (!ready || !project.main) return;
  if (building || exporting) {
    again = true;
    againRequested ||= requested;
    return;
  }
  building = true;
  again = false;
  againRequested = false;
  const format = preview;
  const key = project.key;
  // Until the project shows something, the build is what the page waits
  // for, and says so; a rebuild keeps what the last one said, with a
  // quiet running line.
  const rebuild = shownKey === key && !(firstBuild && !seeded);
  if (rebuild) $('status').toggleAttribute('data-updating', true);
  else setStatus('busy', firstBuild && !seeded ? 'Downloading TeX Live packages and building the LaTeX format (once, a minute or two)…' : 'Building…');
  const doc = format !== 'pdf';
  syncDocuments();
  const id = await lsp.started(project.main);
  drafting = rebuild ? null : key;
  const result = await call({
    type: 'build', files: projectFiles(), main: project.main, example: project.example,
    args: ['--message-format=json', '--symbols', ...(doc ? [`--output-format=${format}`] : ['-synctex=-1'])],
    output: doc ? format : undefined,
    // The first build shows the PDF of each pass as it ends.
    early: !rebuild && !doc,
  });
  drafting = null;
  result.format = format;
  result.key = key;
  // The problems panel opens by itself for these only, not as one types.
  result.loud = requested || !rebuild;
  await lsp.finished(id, result.output ?? '');
  building = false;
  firstBuild = false;
  showResult(result);
  if (again) build(againRequested);
  else exportNext?.();
}
let firstBuild = true;
let againRequested = false;
/// The project whose first build is running: its passes' PDFs are shown
/// as they come (`showDraft`).
let drafting = null;

/// The PDF of a pass of a first build, another pass to follow: shown at
/// once, the status saying that the pages may still change.
function showDraft({ pdf, synctex: sync }) {
  if (drafting !== project.key || preview !== 'pdf') return;
  pdfBytes = pdf;
  pdfKey = project.key;
  synctex = sync ? parseSyncTeX(sync) : null;
  renderPdf(pdf);
  $('status-text').textContent = 'Building… (a first version: numbers and references may still change)';
}
/// The project whose PDF (or document) the preview shows.
let shownKey = null;
/// Whether the site has the format, made with it (worker.js).
let seeded = false;

/// The project's files for the worker (bytes copied: they are transferred).
function projectFiles() {
  const files = {};
  for (const [path, content] of Object.entries(project.files)) {
    files[path] = typeof content === 'string' ? content : content.slice();
  }
  return files;
}

/// What a build did (its problems came from the language server, which
/// was given its output first).
function showResult(result) {
  $('status').toggleAttribute('data-updating', false);
  if (result.error) {
    setStatus('errors', 'The engine stopped unexpectedly');
    showProblems([], result.error);
    return;
  }
  let finished = null;
  const other = [];
  for (const line of result.output.split('\n')) {
    if (!line.trim()) continue;
    if (line.startsWith('{"type":"finished"')) {
      try { finished = JSON.parse(line); } catch { /* not the record */ }
    } else if (!line.startsWith('{"type":')) {
      other.push(line);
    }
  }
  const crashed = result.code === 134 || !finished;
  const built = result.pdf ?? result.file;
  const label = (PREVIEWS[result.format] ?? FORMATS[result.format])?.name ?? 'PDF';
  if (result.pdf) {
    shownKey = result.key;
    pdfBytes = result.pdf;
    pdfKey = result.key;
    synctex = result.synctex ? parseSyncTeX(result.synctex) : null;
    if (preview === 'pdf') {
      $('download').disabled = false;
      renderPdf(result.pdf);
    }
  } else if (result.file && result.format in PREVIEWS) {
    shownKey = result.key;
    documents[result.format] = result;
    if (preview === result.format) {
      $('download').disabled = false;
      renderDoc(result);
    }
  }
  const errors = problems.filter((p) => p.severity === 'error').length;
  const pages = finished?.pages;
  const seconds = (finished?.seconds ?? result.seconds).toFixed(2);
  if (crashed) {
    setStatus('errors', 'The engine stopped unexpectedly');
  } else if (!built) {
    setStatus('errors', `No ${label}: ${plural(errors, 'error')}`);
  } else {
    const warnings = problems.filter((p) => kindOf(p) === 'warning').length;
    const what = `Built ${plural(pages, 'page')} in ${seconds} s`;
    if (errors) setStatus('errors', `${what}, ${plural(errors, 'error')}`);
    else if (warnings) setStatus('warnings', `${what}, ${plural(warnings, 'warning')}`);
    else setStatus('ok', what);
  }
  // Without a result or an error to say why (the command line refused,
  // say), what the engine printed.
  const silent = !errors && !built;
  showProblems(problems, crashed || silent ? other.join('\n') : null);
  if (errors && result.loud && !$('problems').open) $('problems').open = true;
  renderFiles();
}

// ---------------------------------------------------------------------
// The language server (lsp.js): it has the project's text files, and
// publishes the problems of each, from the last build and, for hints,
// from the text as it is typed.

const lsp = new LanguageServer('lsp-worker.js', showDiagnostics);

/// The project's TeX sources, as the language server has them: opened,
/// changed (other than in the editor: taken in from GitLab) or closed.
function syncDocuments() {
  for (const path of lsp.paths()) {
    if (typeof project.files[path] !== 'string' || !isTeX(path)) lsp.close(path);
  }
  for (const [path, content] of Object.entries(project.files)) {
    if (typeof content !== 'string' || !isTeX(path)) continue;
    if (!lsp.has(path)) lsp.open(path, content);
    else if (!lsp.current(path, content)) lsp.change(path, content);
  }
}

/// The problems of each file, as the language server published them.
const published = new Map();
let listTimer = null;

/// A problem as the editor shows it, from an LSP diagnostic of `path`
/// (retex's server gives its parts in `data`).
function problemOf(path, d) {
  const data = d.data ?? {};
  return {
    severity: data.kind ?? ['', 'error', 'warning', 'note', 'note'][d.severity],
    message: data.message ?? d.message,
    help: data.help ?? [],
    notes: data.notes ?? [],
    file: path,
    line: data.placed === false ? null : d.range.start.line + 1,
    range: data.spanned === false ? null : d.range,
    fixes: data.fixes ?? [],
  };
}

function showDiagnostics({ uri, version, diagnostics }) {
  const path = pathOf(uri);
  // For an older text than the editor's: the newer one's come next.
  if (version !== undefined && version !== lsp.version(path)) return;
  if (diagnostics.length) published.set(path, diagnostics.map((d) => problemOf(path, d)));
  else published.delete(path);
  problems = [...published.values()].flat();
  markFile(path);
  // Listed once the publishing pauses (a build's, a burst of typing).
  clearTimeout(listTimer);
  listTimer = setTimeout(() => {
    if (!printed) showProblems(problems, null);
    renderFiles();
  }, 150);
}

// The kinds of problems, in the order they are listed. "Other warnings"
// are those the browser's user can do little about, such as fonts the
// site lacks (it has fewer than TeX Live), replaced by others: they are
// listed last, folded, and leave the status green.
const SEVERITIES = ['error', 'warning', 'hint', 'note', 'other'];
const NAMES = { error: 'error', warning: 'warning', hint: 'hint', note: 'note', other: 'other warning' };
const OTHER_WARNINGS = [/^font shape `.*` is not available/];
const isOther = (p) => p.severity === 'warning' && OTHER_WARNINGS.some((re) => re.test(p.message));
const kindOf = (p) => (isOther(p) ? 'other' : SEVERITIES.includes(p.severity) ? p.severity : 'note');

/// Whether the list shows what the engine printed (it stopped), not
/// problems: kept until the next build.
let printed = false;

function showProblems(list, raw) {
  printed = !!raw;
  const groups = Object.fromEntries(SEVERITIES.map((k) => [k, []]));
  for (const p of list) groups[kindOf(p)].push(p);
  const summary = $('problems-count');
  summary.replaceChildren();
  const ol = $('problem-list');
  ol.replaceChildren();
  if (raw) {
    summary.textContent = 'What the engine printed';
    const pre = document.createElement('pre');
    pre.textContent = raw;
    ol.append(pre);
    $('problems').open = true;
    return;
  }
  if (!list.length) summary.textContent = 'No problems';
  for (const kind of SEVERITIES) {
    const items = groups[kind];
    if (!items.length) continue;
    const chip = document.createElement('a');
    chip.className = `tally ${kind}`;
    chip.href = `#problems-${kind}`;
    chip.innerHTML = ICONS[kind];
    chip.append(plural(items.length, NAMES[kind]));
    chip.addEventListener('click', (event) => {
      event.preventDefault();
      showGroup(kind);
    });
    summary.append(chip);
    if (kind === 'other') {
      const li = document.createElement('li');
      li.className = 'others';
      li.id = 'problems-other';
      const fold = document.createElement('details');
      const head = document.createElement('summary');
      head.innerHTML = ICONS.other;
      head.append(plural(items.length, 'other warning'));
      const why = document.createElement('span');
      why.className = 'help';
      why.textContent = 'Mostly fonts replaced by others: the browser version has fewer fonts than TeX Live.';
      head.append(why);
      const inner = document.createElement('ol');
      for (const p of items) inner.append(problemItem(p, 'other'));
      fold.append(head, inner);
      li.append(fold);
      ol.append(li);
    } else {
      items.forEach((p, i) => {
        const li = problemItem(p, kind);
        if (i === 0) li.id = `problems-${kind}`;
        ol.append(li);
      });
    }
  }
  // The hints retex can fix, all at once.
  const fixable = list.filter((p) => {
    const m = marks.get(p);
    return m?.kind === 'hint' && m.fixes.length === 1 && m.applies(m.fixes[0]);
  }).length;
  if (fixable) {
    const all = document.createElement('button');
    all.type = 'button';
    all.className = 'fix-all';
    all.textContent = `Fix ${plural(fixable, 'hint')}`;
    all.title = 'Apply the fix of every hint that has one';
    all.addEventListener('click', (event) => {
      event.preventDefault();
      fixAllHints();
    });
    summary.append(all);
  }
}

function problemItem(p, kind) {
  const li = document.createElement('li');
  li.className = kind;
  // The row goes to the problem's place; its place is the button for
  // the keyboard (the fixes are buttons too, which a button cannot hold).
  const row = document.createElement('div');
  row.className = 'row';
  const label = document.createElement('span');
  label.className = 'kind';
  label.innerHTML = ICONS[kind];
  label.append(LABELS[kind]);
  const text = document.createElement('span');
  text.className = 'text';
  text.textContent = p.message;
  const help = document.createElement('span');
  help.className = 'help';
  if (p.help?.length) help.append(p.help[0]);
  const m = marks.get(p);
  const fixes = m ? fixButtons(m) : [];
  help.append(...fixes);
  if (help.childNodes.length) text.append(help);
  row.append(label, text);
  if (p.file && p.line) {
    const where = document.createElement('button');
    where.type = 'button';
    where.className = 'where';
    where.textContent = `${p.file}:${p.line}`;
    row.append(where);
    row.classList.add('goes');
    row.addEventListener('click', (event) => {
      if (!event.target.closest('button.fix')) goTo(p);
    });
  }
  li.append(row);
  return li;
}

// Opens the list at the first problem of a kind, below the sticky summary.
function showGroup(kind) {
  const panel = $('problems');
  const first = document.getElementById(`problems-${kind}`);
  if (!first) return;
  panel.open = true;
  if (kind === 'other') first.querySelector('details').open = true;
  panel.scrollTop = first.offsetTop - panel.querySelector(':scope > summary').offsetHeight - 4;
  first.classList.remove('flash');
  void first.offsetWidth;
  first.classList.add('flash');
}

function goTo(p) {
  if (!(p.file in project.files)) return;
  if (project.open !== p.file) openFile(p.file);
  // Where the problem is now, if the source changed since the build.
  const range = marks.get(p)?.range();
  const line = range ? range.from.line : p.line - 1;
  const from = range?.from ?? { line, ch: 0 };
  const to = range?.to ?? from;
  editor.focus();
  editor.setSelection(from, to);
  editor.scrollIntoView(from, 80);
}

// ---------------------------------------------------------------------
// The problems in the source: an icon in the gutter of their lines, the
// text they are about underlined, and their fixes (retex gives some: an
// ellipsis for three periods, the command meant for a misspelled one),
// applied from the problem's popover or the problem list.
//
// The language server publishes them for the text it has; the editor's
// text may be ahead, so a problem's place is tracked as the text changes
// until the next: its underline is a CodeMirror mark, its fix two
// bookmarks around the text it replaces, which is applied only while that
// text is unchanged.

const MARKED = new Set(['error', 'warning', 'hint']);
const RANK = { error: 0, warning: 1, hint: 2 };
const LABELS = { error: 'Error', warning: 'Warning', hint: 'Hint', note: 'Note', other: 'Warning' };
const marks = new Map();

/// A position of the protocol in CodeMirror's terms (both count UTF-16).
const cmPos = (p) => ({ line: p.line, ch: p.character });

class Mark {
  constructor(p, doc) {
    this.p = p;
    this.doc = doc;
    this.kind = kindOf(p);
    const line = p.line - 1;
    this.handle = doc.getLineHandle(line);
    if (p.range) {
      this.underline = doc.markText(cmPos(p.range.start), cmPos(p.range.end), { className: `squiggle squiggle-${this.kind}` });
    }
    if (this.kind === 'error') doc.addLineClass(this.handle, 'background', 'line-error');
    this.fixes = p.fixes.map((f) => {
      const from = cmPos(f.range.start);
      const to = cmPos(f.range.end);
      return {
        replacement: f.newText,
        original: doc.getRange(from, to),
        // Text typed at either end stays outside.
        start: doc.setBookmark(from, { insertLeft: true }),
        end: doc.setBookmark(to),
      };
    });
  }

  /// The current line (-1 when it was deleted).
  line() {
    return this.doc.getLineNumber(this.handle) ?? -1;
  }

  /// The underlined text now, or the start of the line.
  range() {
    const r = this.underline?.find();
    if (r) return r;
    const line = this.line();
    return line < 0 ? null : { from: { line, ch: 0 }, to: { line, ch: 0 } };
  }

  /// Whether fix `f` still applies: its text is unchanged.
  applies(f) {
    const from = f.start.find(), to = f.end.find();
    return !!from && !!to && this.doc.getRange(from, to) === f.original;
  }

  apply(f) {
    if (!this.applies(f)) return false;
    this.doc.replaceRange(f.replacement, f.start.find(), f.end.find(), '+fix');
    this.clear();
    marks.delete(this.p);
    return true;
  }

  clear() {
    this.underline?.clear();
    this.doc.removeLineClass(this.handle, 'background', 'line-error');
    for (const f of this.fixes) {
      f.start.clear();
      f.end.clear();
    }
  }
}

/// Marks the problems of `path` in its text, as last published.
function markFile(path) {
  for (const [p, m] of marks) {
    if (p.file !== path) continue;
    m.clear();
    marks.delete(p);
  }
  if (isText(path) && typeof project.files[path] === 'string') {
    for (const p of published.get(path) ?? []) {
      if (!MARKED.has(kindOf(p)) || !p.line) continue;
      const doc = docFor(path);
      if (p.line <= doc.lineCount()) marks.set(p, new Mark(p, doc));
    }
  }
  renderGutter();
}

/// No problems marked (another project).
function clearMarks() {
  for (const m of marks.values()) m.clear();
  marks.clear();
  published.clear();
  problems = [];
}

/// The open file's gutter: an icon on each line with problems, for the
/// most serious of them.
function renderGutter() {
  editor.clearGutter('problems');
  const doc = editor.getDoc();
  const lines = new Map();
  for (const m of marks.values()) {
    if (m.doc !== doc) continue;
    const line = m.line();
    if (line < 0) continue;
    if (!lines.has(line)) lines.set(line, []);
    lines.get(line).push(m);
  }
  for (const [line, list] of lines) {
    list.sort((a, b) => RANK[a.kind] - RANK[b.kind]);
    const icon = document.createElement('button');
    icon.type = 'button';
    icon.className = `gutter-problem ${list[0].kind}`;
    icon.innerHTML = ICONS[list[0].kind];
    const what = list.map((m) => `${LABELS[m.kind]}: ${m.p.message}`).join('\n');
    icon.title = what;
    icon.setAttribute('aria-label', what);
    icon.addEventListener('click', (event) => {
      event.stopPropagation();
      showPopover(list, icon.getBoundingClientRect(), true);
    });
    editor.setGutterMarker(line, 'problems', icon);
  }
}

/// The marks of the open file at position `pos` (`{line, ch}`), or on its
/// line when `wholeLine`.
function marksAt(pos, wholeLine) {
  const doc = editor.getDoc();
  const out = [];
  for (const m of marks.values()) {
    if (m.doc !== doc || m.line() !== pos.line) continue;
    const r = m.underline?.find();
    if (wholeLine || (r && r.from.ch <= pos.ch && pos.ch <= r.to.ch)) out.push(m);
  }
  return out.sort((a, b) => RANK[a.kind] - RANK[b.kind]);
}

/// What a fix does, in words: `Insert {}`, `Replace ... with \dots`.
const fixTitle = (f) => (f.original ? `Replace ${f.original} with ${f.replacement}` : `Insert ${f.replacement}`);

/// Small buttons applying the fixes of `m`, set after its help: `Apply
/// hint` for its one fix, or each alternative's text (the commands a
/// misspelled one may be), what they change in their tooltip.
function fixButtons(m, after) {
  const fixes = m.fixes.filter((f) => m.applies(f));
  return fixes.map((f) => {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'fix';
    b.title = fixTitle(f);
    if (fixes.length === 1) {
      b.textContent = m.kind === 'hint' ? 'Apply hint' : 'Apply fix';
    } else {
      const c = document.createElement('code');
      c.textContent = f.replacement;
      b.append(c);
    }
    b.addEventListener('click', (event) => {
      event.stopPropagation();
      if (m.apply(f)) fixed();
      after?.();
    });
    return b;
  });
}

/// After fixes: the problems left, in the gutter and the list (the
/// change starts the next build, which brings the new ones).
function fixed() {
  renderGutter();
  showProblems(problems.filter((p) => marks.has(p) || !MARKED.has(kindOf(p)) || !p.fixes?.length), null);
}

const popover = document.createElement('div');
popover.className = 'problem-popover';
popover.hidden = true;
popover.setAttribute('role', 'dialog');
popover.setAttribute('aria-label', 'Problems');
document.body.append(popover);
let popoverTimer = null;

/// Shows the problems of `list` under (or over) the rectangle `at`;
/// `focus` moves the focus to its first fix (keyboard, clicks).
function showPopover(list, at, focus) {
  clearTimeout(popoverTimer);
  popover.replaceChildren();
  for (const m of list) {
    const item = document.createElement('div');
    item.className = `pop-item ${m.kind}`;
    const head = document.createElement('div');
    head.className = 'pop-head';
    const kind = document.createElement('span');
    kind.className = 'kind';
    kind.innerHTML = ICONS[m.kind];
    kind.append(LABELS[m.kind]);
    const message = document.createElement('span');
    message.textContent = m.p.message;
    head.append(kind, message);
    item.append(head);
    const help = document.createElement('p');
    help.className = 'help';
    help.append((m.p.help ?? []).join(' '), ...fixButtons(m, hidePopover));
    if (help.childNodes.length > 1 || help.textContent) item.append(help);
    popover.append(item);
  }
  hovered = null;
  popover.setAttribute('aria-label', 'Problems');
  placePopover(at);
  if (focus) (popover.querySelector('button.fix') ?? popover).focus?.();
}

function hidePopover() {
  clearTimeout(popoverTimer);
  popover.hidden = true;
  hovered = null;
}

/// Places the popover under (or over) the rectangle `at`.
function placePopover(at) {
  popover.hidden = false;
  const width = Math.min(380, innerWidth - 32);
  popover.style.width = `${width}px`;
  const left = Math.max(16, Math.min(at.left, innerWidth - width - 16));
  popover.style.left = `${left}px`;
  const below = at.bottom + 6;
  const height = popover.offsetHeight;
  popover.style.top = `${below + height < innerHeight - 8 ? below : Math.max(8, at.top - height - 6)}px`;
}

// Hovering underlined text shows its problems; hovering other text, what
// the language server says of it (a command, a label, a citation), after
// a pause. The popover stays while the pointer moves onto it.
const wrapper = editor.getWrapperElement();
let hoverTimer = null;
/// The word whose description the popover shows.
let hovered = null;
wrapper.addEventListener('mousemove', (event) => {
  const span = event.target.closest?.('.squiggle');
  clearTimeout(popoverTimer);
  clearTimeout(hoverTimer);
  const at = () => editor.coordsChar({ left: event.clientX, top: event.clientY }, 'window');
  if (!span) {
    const pos = at();
    if (hovered && !popover.hidden && CodeMirror.cmpPos(hovered.from, pos) <= 0 && CodeMirror.cmpPos(pos, hovered.to) <= 0) return;
    if (!popover.hidden) popoverTimer = setTimeout(hidePopover, 300);
    if (event.target.closest?.('.CodeMirror-line')) hoverTimer = setTimeout(() => showHover(pos), 500);
    return;
  }
  popoverTimer = setTimeout(() => {
    const list = marksAt(at(), false);
    if (list.length) showPopover(list, span.getBoundingClientRect(), false);
  }, popover.hidden ? 350 : 0);
});
wrapper.addEventListener('mouseleave', () => {
  clearTimeout(popoverTimer);
  clearTimeout(hoverTimer);
  if (!popover.hidden) popoverTimer = setTimeout(hidePopover, 300);
});
popover.addEventListener('mouseenter', () => clearTimeout(popoverTimer));
popover.addEventListener('mouseleave', () => {
  if (!popover.contains(document.activeElement)) popoverTimer = setTimeout(hidePopover, 300);
});
popover.addEventListener('keydown', (event) => {
  if (event.key === 'Escape') {
    hidePopover();
    editor.focus();
  }
});
document.addEventListener('mousedown', (event) => {
  if (!popover.hidden && !popover.contains(event.target)) hidePopover();
});
editor.on('change', hidePopover);
editor.on('scroll', hidePopover);

/// Ctrl-. (Cmd-.): the problems at the cursor, or on its line.
function quickFix() {
  const pos = editor.getCursor();
  let list = marksAt(pos, false);
  if (!list.length) list = marksAt(pos, true);
  if (!list.length) return;
  const at = editor.cursorCoords(pos, 'window');
  showPopover(list, { left: at.left, top: at.top, bottom: at.bottom }, true);
}

/// Applies the fix of every hint that has one (hints have at most one;
/// the alternatives of errors are for the user to choose).
function fixAllHints() {
  let n = 0;
  for (const m of [...marks.values()]) {
    if (m.kind === 'hint' && m.fixes.length === 1 && m.apply(m.fixes[0])) n++;
  }
  if (n) fixed();
}

// ---------------------------------------------------------------------
// What the language server knows of the document, from the last build:
// hover, completion, definitions.

/// The open file, if the language server has it (not a file of the TeX
/// tree shown read-only).
const serverFile = () => (!editor.getOption('readOnly') && lsp.has(project.open) ? project.open : null);

/// Markdown as the server writes it (paragraphs, code blocks, `code`,
/// *emphasis*), as elements.
function markdown(text) {
  const out = [];
  const lines = text.split('\n');
  for (let i = 0; i < lines.length; i++) {
    const fence = lines[i].match(/^(```|~~~)/)?.[1];
    if (fence) {
      const code = [];
      while (++i < lines.length && !lines[i].startsWith(fence)) code.push(lines[i]);
      const pre = document.createElement('pre');
      pre.textContent = code.join('\n');
      out.push(pre);
      continue;
    }
    if (!lines[i].trim()) continue;
    const para = [];
    while (i < lines.length && lines[i].trim() && !/^(```|~~~)/.test(lines[i])) para.push(lines[i++]);
    i--;
    const p = document.createElement('p');
    for (const part of para.join(' ').split(/(`[^`]+`|\*[^*]+\*)/)) {
      if (/^`.+`$/.test(part)) p.append(Object.assign(document.createElement('code'), { textContent: part.slice(1, -1) }));
      else if (/^\*.+\*$/.test(part)) p.append(Object.assign(document.createElement('em'), { textContent: part.slice(1, -1) }));
      else p.append(part);
    }
    out.push(p);
  }
  return out;
}

let hoverSeq = 0;

/// The description of what is at `pos`, in the popover under it.
async function showHover(pos) {
  const path = serverFile();
  if (!path) return;
  const seq = ++hoverSeq;
  const doc = editor.getDoc();
  const r = await lsp.at('textDocument/hover', path, pos);
  const text = r?.contents?.value;
  if (!text || seq !== hoverSeq || editor.getDoc() !== doc || !popover.hidden) return;
  const word = editor.findWordAt(pos);
  popover.replaceChildren();
  const item = document.createElement('div');
  item.className = 'pop-item describe';
  item.append(...markdown(text));
  popover.append(item);
  popover.setAttribute('aria-label', 'Description');
  const from = editor.charCoords(word.anchor, 'window');
  const to = editor.charCoords(word.head, 'window');
  placePopover({ left: from.left, top: from.top, bottom: Math.max(from.bottom, to.bottom) });
  hovered = { from: word.anchor, to: word.head };
}

/// The completions at the cursor, for CodeMirror's show-hint (which
/// asks again as the user types).
async function completions(cm) {
  const path = serverFile();
  if (!path) return null;
  const r = await lsp.at('textDocument/completion', path, cm.getCursor());
  const items = Array.isArray(r) ? r : r?.items ?? [];
  if (!items.length || !lsp.has(path) || project.open !== path) return null;
  const start = items[0].textEdit?.range.start;
  return {
    from: start ? cmPos(start) : cm.getCursor(),
    to: cm.getCursor(),
    list: items.map((it) => ({
      text: it.textEdit?.newText ?? it.label,
      displayText: it.label,
      snippet: it.insertTextFormat === 2,
      detail: it.detail,
      hint: complete,
      render: (el, _, c) => {
        el.append(c.displayText);
        if (c.detail && c.detail !== c.displayText) {
          el.append(Object.assign(document.createElement('span'), { className: 'hint-detail', textContent: c.detail }));
        }
      },
    })),
  };
}

/// Inserts completion `c`; a snippet's placeholders (`$1`, `${1:text}`)
/// become their text, the first selected.
function complete(cm, data, c) {
  if (!c.snippet) {
    cm.replaceRange(c.text, data.from, data.to, 'complete');
    return;
  }
  let text = '';
  const stops = {};
  let last = 0;
  for (const m of c.text.matchAll(/\$\{(\d+)(?::([^}]*))?\}|\$(\d+)/g)) {
    text += c.text.slice(last, m.index);
    const n = m[1] ?? m[3];
    stops[n] ??= [text.length, text.length + (m[2] ?? '').length];
    text += m[2] ?? '';
    last = m.index + m[0].length;
  }
  text += c.text.slice(last);
  const start = cm.indexFromPos(data.from);
  cm.replaceRange(text, data.from, data.to, 'complete');
  const [a, b] = stops[1] ?? stops[0] ?? [text.length, text.length];
  cm.setSelection(cm.posFromIndex(start + a), cm.posFromIndex(start + b));
}

function showCompletion() {
  // Labels have colons (`fig:plot`): only spaces, brackets and commas
  // close the list.
  if (serverFile()) editor.showHint({ hint: completions, completeSingle: false, closeCharacters: /[\s()[\]{},;]/ });
}

// Completion opens as a command, a label or a key is typed.
editor.on('inputRead', (cm, change) => {
  if (cm.state.completionActive || change.origin !== '+input') return;
  if (/^[\\{,A-Za-z]$/.test(change.text.join(''))) setTimeout(showCompletion, 0);
});

/// The text of file `path` of retex's tree (`/cache/texlive/…`), from
/// the build worker, which has the files the builds downloaded.
async function readTree(path) {
  const { bytes } = await call({ type: 'read', path });
  return bytes ? new TextDecoder().decode(bytes) : null;
}

/// A file of the TeX tree, read-only in the editor (a definition).
const treeDocs = new Map();
async function openTreeFile(path, at) {
  if (!treeDocs.has(path)) {
    const text = await readTree(`/${path}`).catch(() => null);
    if (text === null) return;
    treeDocs.set(path, CodeMirror.Doc(text, 'stex'));
  }
  hidePopover();
  $('binary-note').hidden = true;
  $('image-preview').hidden = true;
  $('editor').hidden = false;
  $('current-file').textContent = `${path.split('/').pop()} (read only, from the TeX tree)`;
  $('current-file').title = path;
  editor.swapDoc(treeDocs.get(path));
  editor.setOption('readOnly', true);
  renderGutter();
  editor.refresh();
  editor.focus();
  editor.setSelection(at, { line: at.line, ch: editor.getLine(at.line)?.length ?? 0 });
  editor.scrollIntoView(at, 80);
  if (narrow.matches) showView('source');
}

/// Goes to the definition of what is at `pos`: a command's (in the
/// project, or in the TeX tree), a label's, a key's in the bibliography.
/// Whether there was one.
async function goToDefinition(pos) {
  const path = serverFile();
  if (!path) return false;
  const r = await lsp.at('textDocument/definition', path, pos);
  const loc = Array.isArray(r) ? r[0] : r;
  if (!loc) return false;
  const target = pathOf(loc.uri);
  const from = cmPos(loc.range.start);
  if (target in project.files) {
    if (!isText(target)) return;
    if (project.open !== target) openFile(target);
    editor.focus();
    editor.setSelection(from, cmPos(loc.range.end));
    editor.scrollIntoView(from, 80);
  } else {
    await openTreeFile(target, from);
  }
  return true;
}

// Ctrl-click (Cmd-click): the definition, instead of another cursor;
// where there is none, the line in the PDF.
wrapper.addEventListener('mousedown', async (event) => {
  if (event.button !== 0 || !(event.ctrlKey || event.metaKey)) return;
  if (!event.target.closest?.('.CodeMirror-line')) return;
  event.preventDefault();
  event.stopPropagation();
  const pos = editor.coordsChar({ left: event.clientX, top: event.clientY }, 'window');
  if (serverFile() && await goToDefinition(pos)) return;
  showInPdf(pos.line + 1);
}, true);

// ---------------------------------------------------------------------
// The PDF, drawn by pdf.js: a new rendering replaces the old one when it
// is complete, at the same scroll position.

// pdf.js's worker, from the CDN, checked against its hash (the page may
// keep a GitLab token: it runs only the scripts it expects), then started
// from that copy; the PDFs wait for it.
const pdfWorker = fetch('https://cdnjs.cloudflare.com/ajax/libs/pdf.js/3.11.174/pdf.worker.min.js', {
  integrity: 'sha384-SnzOobpRMLXZ52iJvZm/C0fYw0OQemTXzTjIsdsfMcrCtCEe9qgzxTd3RSklO5x2',
}).then((r) => r.blob()).then((script) => {
  pdfjsLib.GlobalWorkerOptions.workerPort = new Worker(URL.createObjectURL(new Blob([script], { type: 'text/javascript' })));
});
let zoom = 0; // 0: fit the width
let rendering = null;

/// The project the PDF shown was built from.
let pdfKey = '';

/// Keeps a small image of the first page for the Projects page.
async function thumbnail(page, key) {
  const meta = store.metas.get(key);
  if (!meta) return;
  const base = page.getViewport({ scale: 1 });
  const viewport = page.getViewport({ scale: 240 / base.width });
  const small = document.createElement('canvas');
  small.width = Math.round(viewport.width);
  small.height = Math.round(viewport.height);
  const g = small.getContext('2d');
  g.fillStyle = '#FFFFFF';
  g.fillRect(0, 0, small.width, small.height);
  try {
    await page.render({ canvasContext: g, viewport }).promise;
  } catch {
    return;
  }
  const thumb = small.toDataURL('image/webp', 0.8);
  if (thumb !== meta.thumb) store.putMeta(key, { ...meta, thumb });
}

/// The PDF shown: its document, kept open while shown so that pages are
/// drawn as they come into view, and the observers that draw and release
/// them.
let shown = null;

/// Shows a PDF: every page as a sheet of its size, drawn only near the
/// part of the preview in view (drawing all the pages of a long document
/// first took a minute for 219 pages). The pages in view are drawn before
/// the new PDF replaces the old one, at the same scroll position.
async function renderPdf(bytes) {
  const pagesBox = $('pages');
  // Not while hidden (the PDF view on a phone): drawn when shown.
  if (!pagesBox.clientWidth || preview !== 'pdf') return;
  const token = {};
  rendering = token;
  let pdf;
  try {
    await pdfWorker;
    pdf = await pdfjsLib.getDocument({ data: bytes.slice() }).promise;
  } catch (e) {
    return;
  }
  const stale = () => {
    if (rendering === token) return false;
    pdf.destroy();
    return true;
  };
  const width = pagesBox.clientWidth - 48;
  const ratio = devicePixelRatio || 1;
  const pages = [];
  for (let n = 1; n <= pdf.numPages; n++) {
    const page = await pdf.getPage(n);
    if (stale()) return;
    const base = page.getViewport({ scale: 1 });
    const scale = zoom || Math.max(0.3, Math.min(3, width / base.width));
    const view = page.getViewport({ scale });
    const sheet = document.createElement('div');
    sheet.className = 'sheet';
    sheet.dataset.scale = String(scale);
    sheet.style.width = `${Math.floor(view.width)}px`;
    sheet.style.height = `${Math.floor(view.height)}px`;
    sheet.setAttribute('role', 'img');
    sheet.setAttribute('aria-label', `Page ${n}`);
    pages.push({ page, view, sheet, drawn: false, task: null, linked: false });
  }
  const sheets = pages.map((p) => p.sheet);
  const views = pages.map((p) => p.view);
  if (pages.length) thumbnail(pages[0].page, pdfKey);

  /// Draws page `i`: its canvas, and its links the first time.
  const draw = async (i) => {
    const p = pages[i];
    if (p.drawn) return;
    p.drawn = true;
    const viewport = p.page.getViewport({ scale: p.view.scale * ratio });
    const canvas = document.createElement('canvas');
    canvas.width = Math.floor(viewport.width);
    canvas.height = Math.floor(viewport.height);
    canvas.style.width = p.sheet.style.width;
    canvas.style.height = p.sheet.style.height;
    p.task = p.page.render({ canvasContext: canvas.getContext('2d'), viewport });
    try {
      await p.task.promise;
    } catch {
      // Cancelled: released before it was drawn.
      return;
    }
    if (!p.drawn) return;
    p.sheet.prepend(canvas);
    if (p.linked) return;
    p.linked = true;
    for (const link of await linkAnnotations(p.page)) {
      const [x1, y1, x2, y2] = p.view.convertToViewportRectangle(link.rect);
      const a = document.createElement('a');
      a.className = 'pdf-link';
      a.style.left = `${Math.min(x1, x2)}px`;
      a.style.top = `${Math.min(y1, y2)}px`;
      a.style.width = `${Math.abs(x2 - x1)}px`;
      a.style.height = `${Math.abs(y2 - y1)}px`;
      if (link.url) {
        a.href = link.url;
        a.target = '_blank';
        a.rel = 'noopener noreferrer';
        a.title = link.url;
      } else {
        // Internal links: their target page and point, found while the
        // document is open; a click scrolls the preview there.
        a.href = '#';
        resolveDest(pdf, link.dest, views).then((target) => {
          if (!target) {
            a.remove();
            return;
          }
          a.title = `Page ${target.page + 1}`;
          a.addEventListener('click', (e) => {
            e.preventDefault();
            scrollToTarget(target);
          });
        }, () => a.remove());
      }
      p.sheet.append(a);
    }
  };
  /// Releases page `i`'s canvas, far from view.
  const release = (i) => {
    const p = pages[i];
    if (!p.drawn) return;
    p.drawn = false;
    p.task?.cancel();
    p.sheet.querySelector('canvas')?.remove();
  };

  // The pages in view at the current scroll position, drawn first.
  const style = getComputedStyle(pagesBox);
  const gap = parseFloat(style.rowGap) || 0;
  const top = pagesBox.scrollTop;
  const bottom = top + pagesBox.clientHeight;
  let y = parseFloat(style.paddingTop) || 0;
  const first = [];
  for (const [i, p] of pages.entries()) {
    if (y > bottom) break;
    const h = Math.floor(p.view.height);
    if (y + h > top) first.push(i);
    y += h + gap;
  }
  await Promise.all(first.map(draw));
  if (stale() || preview !== 'pdf') return;

  shown?.near.disconnect();
  shown?.far.disconnect();
  shown?.pdf.destroy();
  const index = new Map(sheets.map((sheet, i) => [sheet, i]));
  const near = new IntersectionObserver((entries) => {
    for (const e of entries) if (e.isIntersecting) draw(index.get(e.target));
  }, { root: pagesBox, rootMargin: '100% 0px' });
  const far = new IntersectionObserver((entries) => {
    for (const e of entries) if (!e.isIntersecting) release(index.get(e.target));
  }, { root: pagesBox, rootMargin: '400% 0px' });
  shown = { pdf, near, far };
  pagesBox.classList.remove('document');
  pagesBox.replaceChildren(...sheets);
  pagesBox.scrollTop = top;
  for (const sheet of sheets) {
    near.observe(sheet);
    far.observe(sheet);
  }
  updatePageNumber();
}

async function linkAnnotations(page) {
  try {
    const annotations = await page.getAnnotations({ intent: 'display' });
    return annotations.filter((a) => a.subtype === 'Link' && a.rect && (a.url || a.dest));
  } catch (e) {
    return [];
  }
}

// The page index and the point (in CSS pixels on that page) a
// destination points at; null if it cannot be found.
async function resolveDest(pdf, dest, views) {
  try {
    const explicit = typeof dest === 'string' ? await pdf.getDestination(dest) : dest;
    if (!Array.isArray(explicit)) return null;
    const ref = explicit[0];
    const page = typeof ref === 'number' ? ref : await pdf.getPageIndex(ref);
    const view = views[page];
    if (!view) return null;
    // /XYZ left top zoom, /FitH top, /FitBH top: a point; others: the page.
    const kind = explicit[1] && explicit[1].name;
    let y = null;
    if (kind === 'XYZ' && typeof explicit[3] === 'number') y = explicit[3];
    else if ((kind === 'FitH' || kind === 'FitBH') && typeof explicit[2] === 'number') y = explicit[2];
    const top = y === null ? 0 : Math.max(0, view.convertToViewportPoint(0, y)[1]);
    return { page, top };
  } catch (e) {
    return null;
  }
}

// ---------------------------------------------------------------------
// SyncTeX: from a point of the PDF to its source line (double-click in
// the preview), and from a source line to the PDF (Ctrl- or Cmd-click in
// the source).

let synctex = null;
// SyncTeX positions are in TeX points (sp) from the page's top left
// corner; the preview's are in PDF points times the page's scale.
const SP_PER_BP = 65536 * 72.27 / 72;

/// The pages of a SyncTeX file: for each, its line boxes (hbox records,
/// `(`) with the records of their glyphs, glue and kerns.
function parseSyncTeX(text) {
  const inputs = {};
  const pages = [];
  let page = null;
  const stack = [];
  const record = /^([[(hxkg$])(\d+),(\d+):(-?\d+),(-?\d+)(?::(-?\d+)(?:,(-?\d+),(-?\d+))?)?/;
  for (const line of text.split('\n')) {
    if (line.startsWith('Input:')) {
      const m = /^Input:(\d+):(.*)$/.exec(line);
      if (m) inputs[m[1]] = cleanPath(m[2]);
    } else if (line[0] === '{') {
      page = { boxes: [] };
      pages[parseInt(line.slice(1), 10) - 1] = page;
      stack.length = 0;
    } else if (line[0] === '}') {
      page = null;
    } else if (page && (line[0] === ')' || line[0] === ']')) {
      stack.pop();
    } else if (page) {
      const m = record.exec(line);
      if (!m) continue;
      const r = { kind: m[1], tag: m[2], line: +m[3], h: +m[4], v: +m[5], w: +(m[6] ?? 0), ht: +(m[7] ?? 0), dp: +(m[8] ?? 0) };
      if (r.kind === '[' || r.kind === '(') {
        r.leaves = [];
        stack.push(r);
        if (r.kind === '(') page.boxes.push(r);
      } else {
        const box = stack[stack.length - 1];
        if (box) box.leaves.push(r);
      }
    }
  }
  return { inputs, pages };
}

/// The source line at point (x, y) of page `index` (in PDF points).
function syncFromPdf(index, x, y) {
  const page = synctex?.pages[index];
  if (!page || !page.boxes.length) return null;
  const px = x * SP_PER_BP;
  const py = y * SP_PER_BP;
  // The line box under the point, else the nearest one, the innermost
  // (smallest) on a tie. A box taller than a few lines (made by the output
  // routine, around the page's lines) counts only when no line is near:
  // its line is where the output routine ran.
  const TALL = 30 * SP_PER_BP;
  let best = null;
  let bestScore = Infinity;
  let bestArea = Infinity;
  for (const b of page.boxes) {
    const dy = py < b.v - b.ht ? b.v - b.ht - py : py > b.v + b.dp ? py - b.v - b.dp : 0;
    const dx = px < b.h ? b.h - px : px > b.h + b.w ? px - b.h - b.w : 0;
    const score = dy * 4 + dx + (b.ht + b.dp > TALL ? TALL : 0);
    const area = b.w * (b.ht + b.dp);
    if (score < bestScore || (score === bestScore && area < bestArea)) {
      bestScore = score;
      bestArea = area;
      best = b;
    }
  }
  // In it, the nearest glyph, glue or kern at or left of the point (else
  // right of it), of the box's file and not after the box's own line: a
  // paragraph's lines carry the line where it ended, and nodes made later
  // (by the output routine) the line where that ran.
  const usable = best.leaves.filter((r) => r.line > 0 && (r.tag !== best.tag || !best.line || r.line <= best.line));
  const sameFile = usable.filter((r) => r.tag === best.tag);
  const leaves = sameFile.length ? sameFile : usable;
  let leaf = null;
  for (const r of leaves) {
    const d = r.h <= px ? px - r.h : (r.h - px) * 4;
    if (!leaf || d < leaf.d) leaf = { r, d };
  }
  const r = leaf?.r ?? best;
  const file = synctex.inputs[r.tag];
  return file && r.line > 0 ? { file, line: r.line } : null;
}

/// Where source line `line` of `file` is in the PDF: the page and the
/// rectangle (PDF points) of its first stretch of text.
function syncToPdf(file, line) {
  if (!synctex) return null;
  const tags = Object.keys(synctex.inputs).filter((t) => synctex.inputs[t] === file);
  if (!tags.length) return null;
  // The line itself, else the nearest one below with output, else above.
  for (const want of [...Array(40).keys()].map((d) => line + d).concat([...Array(40).keys()].map((d) => line - d - 1))) {
    for (const [index, page] of synctex.pages.entries()) {
      if (!page) continue;
      let rect = null;
      for (const b of page.boxes) {
        const hits = b.leaves.filter((r) => r.line === want && tags.includes(r.tag));
        if (!hits.length && !(b.line === want && tags.includes(b.tag) && !b.leaves.length)) continue;
        const x1 = hits.length ? Math.min(...hits.map((r) => r.h)) : b.h;
        const x2 = hits.length ? Math.max(...hits.map((r) => r.h + Math.max(r.w, 0))) : b.h + b.w;
        const box = { x1, x2: Math.max(x2, x1 + 4 * SP_PER_BP), y1: b.v - b.ht, y2: b.v + b.dp };
        // The first stretch only: the lines that follow it, not the same
        // source line's text elsewhere on the page (a footnote).
        if (rect && box.y1 - rect.y2 > 6 * SP_PER_BP) continue;
        rect = rect ? { x1: Math.min(rect.x1, box.x1), x2: Math.max(rect.x2, box.x2), y1: Math.min(rect.y1, box.y1), y2: Math.max(rect.y2, box.y2) } : box;
      }
      if (rect) {
        const bp = (v) => v / SP_PER_BP;
        return { page: index, x1: bp(rect.x1), x2: bp(rect.x2), y1: bp(rect.y1), y2: bp(rect.y2) };
      }
    }
  }
  return null;
}

// Double-click in the preview: the source line there.
$('pages').addEventListener('dblclick', (e) => {
  const sheet = e.target.closest?.('.sheet');
  if (!sheet || !synctex) return;
  const sheets = [...$('pages').querySelectorAll('.sheet')];
  const scale = parseFloat(sheet.dataset.scale) || 1;
  const rect = sheet.getBoundingClientRect();
  const target = syncFromPdf(sheets.indexOf(sheet), (e.clientX - rect.left) / scale, (e.clientY - rect.top) / scale);
  if (!target || !(target.file in project.files)) return;
  e.preventDefault();
  if (narrowLayout()) showView('source');
  goTo({ file: target.file, line: target.line, column: 1 });
  const l = target.line - 1;
  editor.addLineClass(l, 'background', 'sync-line');
  setTimeout(() => editor.removeLineClass(l, 'background', 'sync-line'), 1500);
});

/// Line `line` of the open file in the preview (Ctrl-click, without a
/// definition there).
async function showInPdf(line) {
  if (preview !== 'pdf') return;
  const target = syncToPdf(project.open, line);
  if (!target) return;
  // On a phone the preview is a view of its own, drawn when shown.
  if (narrowLayout() && $('workspace').dataset.view !== 'pdf') await showView('pdf');
  const sheet = $('pages').querySelectorAll('.sheet')[target.page];
  if (!sheet) return;
  const scale = parseFloat(sheet.dataset.scale) || 1;
  scrollToTarget({ page: target.page, top: Math.max(0, target.y1 * scale - 60) });
  const mark = document.createElement('div');
  mark.className = 'sync-mark';
  mark.style.left = `${target.x1 * scale - 2}px`;
  mark.style.top = `${target.y1 * scale - 2}px`;
  mark.style.width = `${(target.x2 - target.x1) * scale + 4}px`;
  mark.style.height = `${(target.y2 - target.y1) * scale + 4}px`;
  sheet.append(mark);
  setTimeout(() => mark.remove(), 1800);
}

function narrowLayout() {
  return matchMedia('(max-width: 820px)').matches;
}

function scrollToTarget(target) {
  const box = $('pages');
  const sheet = box.querySelectorAll('.sheet')[target.page];
  if (!sheet) return;
  const offset = sheet.getBoundingClientRect().top - box.getBoundingClientRect().top + box.scrollTop;
  const smooth = !matchMedia('(prefers-reduced-motion: reduce)').matches;
  box.scrollTo({ top: Math.max(0, offset + target.top - 12), behavior: smooth ? 'smooth' : 'auto' });
}

function updatePageNumber() {
  const box = $('pages');
  const pages = [...box.querySelectorAll('.sheet')];
  if (!pages.length) { $('page-number').textContent = ''; return; }
  const middle = box.scrollTop + box.clientHeight / 3;
  let current = 1;
  for (const [i, c] of pages.entries()) if (c.offsetTop <= middle) current = i + 1;
  $('page-number').textContent = `Page ${current} of ${pages.length}`;
}
$('pages').addEventListener('scroll', updatePageNumber, { passive: true });

function setZoom(z) {
  zoom = z;
  $('zoom-fit').setAttribute('aria-pressed', String(!z));
  if (pdfBytes && preview === 'pdf') renderPdf(pdfBytes);
}
$('zoom-fit').addEventListener('click', () => setZoom(0));
$('zoom-in').addEventListener('click', () => setZoom(Math.min(4, currentScale() * 1.2)));
$('zoom-out').addEventListener('click', () => setZoom(Math.max(0.3, currentScale() / 1.2)));
function currentScale() {
  if (zoom) return zoom;
  const sheet = $('pages').querySelector('.sheet');
  return sheet ? parseFloat(sheet.dataset.scale) || 1 : 1;
}
let resizeTimer = null;
new ResizeObserver(() => {
  if (zoom || !pdfBytes || preview !== 'pdf') return;
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(() => renderPdf(pdfBytes), 150);
}).observe($('pages'));

// ---------------------------------------------------------------------
// The document as HTML or Markdown, instead of the PDF: a build of its
// own (`--output-format`), shown in a frame without scripts, at the same
// scroll position when it changes.

const PREVIEWS = {
  pdf: { name: 'PDF' },
  html: { name: 'HTML' },
  md: { name: 'Markdown' },
};
let preview = 'pdf';
try {
  const kept = localStorage.getItem('retex-preview');
  if (kept in PREVIEWS) preview = kept;
} catch { /* not kept */ }
/// The last HTML and Markdown builds, by format.
const documents = {};

function setPreview(format) {
  if (format === preview) return;
  preview = format;
  try { localStorage.setItem('retex-preview', format); } catch { /* not kept */ }
  showPreviewFormat();
  build();
}

function showPreviewFormat() {
  const { name } = PREVIEWS[preview];
  for (const b of $('formats').querySelectorAll('button')) {
    b.setAttribute('aria-checked', String(b.dataset.format === preview));
  }
  $('zoom').hidden = preview !== 'pdf';
  $('page-number').hidden = preview !== 'pdf';
  $('view-pdf').textContent = name;
  $('download').textContent = `Download ${name}`;
  const box = $('pages');
  if (preview === 'pdf' ? pdfBytes : documents[preview]) {
    $('download').disabled = false;
    if (preview === 'pdf') renderPdf(pdfBytes); else renderDoc(documents[preview]);
  } else {
    $('download').disabled = true;
    const empty = document.createElement('p');
    empty.className = 'empty';
    empty.textContent = `The ${name === 'PDF' ? 'PDF' : `${name} document`} appears here after the next build.`;
    box.classList.remove('document');
    box.replaceChildren(empty);
  }
}
for (const b of $('formats').querySelectorAll('button')) {
  b.addEventListener('click', () => setPreview(b.dataset.format));
}
$('formats').addEventListener('keydown', (e) => {
  const keys = Object.keys(PREVIEWS);
  const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
  if (!step) return;
  e.preventDefault();
  const next = keys[(keys.indexOf(preview) + step + keys.length) % keys.length];
  setPreview(next);
  $('formats').querySelector(`[data-format="${next}"]`).focus();
});

async function renderDoc(result) {
  const html = result.format === 'html'
    ? new TextDecoder().decode(result.file)
    : await markdownPage(result);
  if (preview !== result.format) return;
  const box = $('pages');
  let frame = box.querySelector('iframe');
  let top = 0;
  try { top = frame?.contentWindow?.scrollY ?? 0; } catch { /* another document */ }
  if (!frame) {
    frame = document.createElement('iframe');
    // Links in the document, but no scripts.
    frame.setAttribute('sandbox', 'allow-same-origin allow-popups allow-popups-to-escape-sandbox');
    box.classList.add('document');
    box.replaceChildren(frame);
  }
  frame.title = `The document as ${PREVIEWS[result.format].name}`;
  frame.addEventListener('load', () => {
    try { frame.contentWindow.scrollTo(0, top); } catch { /* not kept */ }
  }, { once: true });
  // Links to other sites open in a tab of their own.
  frame.srcdoc = html.replace(/<a href="(https?:)/g, '<a target="_blank" rel="noopener" href="$1');
}

/// A script from the CDN, once, checked against its hash.
const scripts = new Map();
function loadScript(src, integrity) {
  if (!scripts.has(src)) {
    scripts.set(src, new Promise((resolve, reject) => {
      const s = document.createElement('script');
      s.src = src;
      s.integrity = integrity;
      s.crossOrigin = 'anonymous';
      s.onload = resolve;
      s.onerror = () => reject(new Error(`${src} did not load`));
      document.head.append(s);
    }));
  }
  return scripts.get(src);
}

let markdownIt = null;

/// A Markdown build as a page: markdown-it's HTML (with footnotes), the
/// pictures as data URLs.
async function markdownPage(result) {
  let text = new TextDecoder().decode(result.file);
  if (!markdownIt) {
    try {
      await loadScript('https://cdnjs.cloudflare.com/ajax/libs/markdown-it/13.0.2/markdown-it.min.js',
        'sha384-iS/Lm1p6UwCovMGM5zjm6KQXwxbiNjuElmSYQGYKNpbQAFbwI75j/ebYEuxDVbRU');
      await loadScript('https://cdnjs.cloudflare.com/ajax/libs/markdown-it-footnote/4.0.0/markdown-it-footnote.min.js',
        'sha384-7mE/Iobn0ulfWG/11wQHPJLIV11r3mVxTdSnuNIL71f/DM1wFjtMREh+nxliUVdY');
      markdownIt = window.markdownit({ html: true }).use(window.markdownitFootnote);
    } catch {
      return `<!DOCTYPE html><meta charset="utf-8"><pre style="white-space:pre-wrap;font:13px/1.5 monospace;padding:16px">${text.replace(/[&<]/g, (c) => (c === '&' ? '&amp;' : '&lt;'))}</pre>`;
    }
  }
  for (const [path, bytes] of Object.entries(result.media ?? {})) {
    const url = `data:${IMAGES[extension(path)] ?? 'image/png'};base64,${base64(bytes)}`;
    text = text.split(`(${path})`).join(`(${url})`).split(`"${path}"`).join(`"${url}"`);
  }
  return `<!DOCTYPE html><html><head><meta charset="utf-8"><style>${MARKDOWN_CSS}</style></head><body><article>${markdownIt.render(text)}</article></body></html>`;
}

const MARKDOWN_CSS = `
body { margin: 0; background: #fff; color: #1f2328; font: 16px/1.6 system-ui, -apple-system, 'Segoe UI', sans-serif; }
article { max-width: 46rem; margin: 0 auto; padding: 2rem 1.5rem 4rem; }
h1, h2, h3, h4 { line-height: 1.25; margin: 1.6em 0 0.6em; }
h1 { font-size: 2em; padding-bottom: 0.3em; border-bottom: 1px solid #d1d9e0; }
h2 { font-size: 1.5em; padding-bottom: 0.3em; border-bottom: 1px solid #d1d9e0; }
p, ul, ol, table { margin: 0 0 1em; }
a { color: #0969da; }
img { max-width: 100%; vertical-align: middle; }
code { padding: 0.15em 0.35em; background: #eff1f3; border-radius: 4px; font: 0.88em ui-monospace, monospace; }
table { border-collapse: collapse; }
th, td { padding: 6px 13px; border: 1px solid #d1d9e0; }
tr:nth-child(2n) td { background: #f6f8fa; }
.footnotes { font-size: 0.875em; color: #59636e; }
hr { border: 0; border-top: 1px solid #d1d9e0; }
`;

/// Bytes in base64.
function base64(bytes) {
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

/// Files (bytes or text, by path) as a ZIP archive, stored.
function zip(files) {
  const crcTable = new Uint32Array(256).map((_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xEDB88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc32 = (b) => {
    let c = 0xFFFFFFFF;
    for (const x of b) c = crcTable[(c ^ x) & 0xFF] ^ (c >>> 8);
    return (c ^ 0xFFFFFFFF) >>> 0;
  };
  const enc = new TextEncoder();
  const parts = [];
  const central = [];
  let offset = 0;
  for (const [path, content] of Object.entries(files)) {
    const data = typeof content === 'string' ? enc.encode(content) : content;
    const name = enc.encode(path);
    const crc = crc32(data);
    const head = new DataView(new ArrayBuffer(30));
    head.setUint32(0, 0x04034B50, true);
    head.setUint16(4, 20, true);
    head.setUint16(6, 0x0800, true); // UTF-8 names
    head.setUint32(14, crc, true);
    head.setUint32(18, data.length, true);
    head.setUint32(22, data.length, true);
    head.setUint16(26, name.length, true);
    parts.push(new Uint8Array(head.buffer), name, data);
    const entry = new DataView(new ArrayBuffer(46));
    entry.setUint32(0, 0x02014B50, true);
    entry.setUint16(4, 20, true);
    entry.setUint16(6, 20, true);
    entry.setUint16(8, 0x0800, true);
    entry.setUint32(16, crc, true);
    entry.setUint32(20, data.length, true);
    entry.setUint32(24, data.length, true);
    entry.setUint16(28, name.length, true);
    entry.setUint32(42, offset, true);
    central.push(new Uint8Array(entry.buffer), name);
    offset += 30 + name.length + data.length;
  }
  const size = central.reduce((n, p) => n + p.length, 0);
  const end = new DataView(new ArrayBuffer(22));
  end.setUint32(0, 0x06054B50, true);
  end.setUint16(8, Object.keys(files).length, true);
  end.setUint16(10, Object.keys(files).length, true);
  end.setUint32(12, size, true);
  end.setUint32(16, offset, true);
  return new Blob([...parts, ...central, new Uint8Array(end.buffer)], { type: 'application/zip' });
}

// ---------------------------------------------------------------------
// The page's controls

function download(name, data, type) {
  const blob = data instanceof Blob ? data : new Blob([data], { type: type ?? (typeof data === 'string' ? 'text/plain' : 'application/octet-stream') });
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = name.split('/').pop();
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}

$('download').addEventListener('click', () => {
  const base = project.main.replace(/\.tex$/, '');
  if (preview === 'pdf') {
    if (pdfBytes) download(`${base}.pdf`, pdfBytes, 'application/pdf');
    return;
  }
  const r = documents[preview];
  if (!r) return;
  if (preview === 'html') {
    download(`${base}.html`, r.file, 'text/html');
  } else {
    // The Markdown file and its pictures' directory.
    download(`${base}-markdown.zip`, zip({ [`${base.split('/').pop()}.md`]: r.file, ...r.media }));
  }
});

// Other formats: a build of their own, after the current one; the
// preview and the problems stay those of the PDF unless the export fails.
const FORMATS = {
  pdfua: { name: 'accessible PDF', label: 'Accessible PDF', detail: 'Tagged (PDF/UA-2) for screen readers, and what they would miss', type: 'application/pdf' },
  svg: { name: 'SVG', label: 'SVG', detail: 'For Inkscape: all the pages, the text editable', type: 'image/svg+xml' },
  odt: { name: 'ODT', label: 'OpenDocument text', detail: 'For LibreOffice Writer or Word', type: 'application/vnd.oasis.opendocument.text' },
  odp: { name: 'ODP', label: 'OpenDocument presentation', detail: 'For LibreOffice Impress or PowerPoint', type: 'application/vnd.oasis.opendocument.presentation' },
  html: { name: 'HTML', label: 'HTML', detail: 'One web page: the text in its fonts, the figures', type: 'text/html' },
  md: { name: 'Markdown', label: 'Markdown', detail: 'The text and its pictures, in a ZIP file', type: 'application/zip' },
};
let exporting = false;
let exportNext = null;

$('export').addEventListener('click', (e) => {
  e.stopPropagation();
  const slides = /\\documentclass\s*(\[[^\]]*\])?\s*\{beamer\}/.test(project.files[project.main] ?? '');
  // Beamer does not support LaTeX's tagging yet.
  const order = slides ? ['odp', 'odt', 'html', 'md', 'svg'] : ['pdfua', 'odt', 'html', 'md', 'odp', 'svg'];
  openMenu(e.currentTarget, (item) => {
    for (const fmt of order) item(FORMATS[fmt].label, () => exportAs(fmt), { detail: FORMATS[fmt].detail });
  });
});

async function exportAs(fmt) {
  if (!ready || !project.main || exporting) return;
  if (building) {
    exportNext = () => { exportNext = null; exportAs(fmt); };
    return;
  }
  const { name, type } = FORMATS[fmt];
  const before = [$('status').dataset.state, $('status-text').textContent];
  exporting = true;
  setStatus('busy', `Exporting ${name}…`);
  // The accessible PDF is a PDF built with LaTeX's tagging (`--accessible`).
  const accessible = fmt === 'pdfua';
  syncDocuments();
  const id = await lsp.started(project.main);
  const result = await call({
    type: 'build', files: projectFiles(), main: project.main, example: project.example,
    args: ['--message-format=json', accessible ? '--accessible' : `--output-format=${fmt}`],
    output: accessible ? 'pdf' : fmt,
  });
  await lsp.finished(id, result.output ?? '');
  exporting = false;
  result.format = fmt;
  result.loud = true;
  if (result.file && result.code !== 134) {
    const base = project.main.replace(/\.tex$/, '');
    if (accessible) {
      download(`${base}-accessible.pdf`, result.file, type);
      // What screen readers would miss (alternative text, a title): the
      // problems of this build, until the next one.
      showResult(result);
      const n = problems.filter((p) => p.severity === 'error' || kindOf(p) === 'warning').length;
      setStatus(n ? 'warnings' : 'ok', n ? `Accessible PDF downloaded; ${plural(n, 'problem')} for screen readers: see the list` : 'Accessible PDF downloaded');
    } else if (fmt === 'md') {
      download(`${base}-markdown.zip`, zip({ [`${base.split('/').pop()}.md`]: result.file, ...result.media }));
      setStatus(...before);
    } else {
      download(`${base}.${fmt}`, result.file, type);
      setStatus(...before);
    }
  } else {
    showResult(result);
    setStatus('errors', `No ${name}: see the problems`);
  }
  if (again) build();
}
$('build').addEventListener('click', () => build(true));
$('new-file').addEventListener('click', newFile);
$('upload').addEventListener('change', async (e) => {
  await addFiles([...e.target.files].map((file) => ({ path: file.name, file })));
  e.target.value = '';
});

function toggleFiles() {
  const hidden = $('workspace').classList.toggle('no-files');
  $('toggle-files').setAttribute('aria-expanded', String(!hidden));
  if (!narrow.matches) {
    try { localStorage.setItem('retex-files-hidden', hidden ? '1' : ''); } catch { /* not kept */ }
  }
  editor.refresh();
}
$('toggle-files').addEventListener('click', toggleFiles);

function showView(view) {
  $('workspace').dataset.view = view;
  $('view-source').setAttribute('aria-selected', String(view === 'source'));
  $('view-pdf').setAttribute('aria-selected', String(view === 'pdf'));
  if (view === 'source') editor.refresh();
  if (view === 'pdf' && pdfBytes && preview === 'pdf') return renderPdf(pdfBytes);
  return Promise.resolve();
}
$('view-source').addEventListener('click', () => showView('source'));
$('view-pdf').addEventListener('click', () => showView('pdf'));

// The splitter between the source and the PDF.
{
  const splitter = $('splitter');
  const set = (ratio) => {
    ratio = Math.max(0.2, Math.min(0.8, ratio));
    $('workspace').style.setProperty('--source', `${(ratio / (1 - ratio)).toFixed(3)}fr`);
    try { localStorage.setItem('retex-split', String(ratio)); } catch { /* not kept */ }
  };
  splitter.addEventListener('pointerdown', (e) => {
    splitter.setPointerCapture(e.pointerId);
    splitter.classList.add('dragging');
    const source = document.querySelector('.source').getBoundingClientRect();
    const preview = document.querySelector('.preview').getBoundingClientRect();
    const move = (m) => set((m.clientX - source.left) / (preview.right - source.left));
    const up = () => {
      splitter.classList.remove('dragging');
      splitter.removeEventListener('pointermove', move);
      editor.refresh();
    };
    splitter.addEventListener('pointermove', move);
    splitter.addEventListener('pointerup', up, { once: true });
  });
  splitter.addEventListener('keydown', (e) => {
    const source = document.querySelector('.source').getBoundingClientRect().width;
    const preview = document.querySelector('.preview').getBoundingClientRect().width;
    const ratio = source / (source + preview);
    if (e.key === 'ArrowLeft') set(ratio - 0.05);
    if (e.key === 'ArrowRight') set(ratio + 0.05);
  });
  try {
    const saved = Number(localStorage.getItem('retex-split'));
    if (saved) set(saved);
    if (narrow.matches || localStorage.getItem('retex-files-hidden')) toggleFiles();
  } catch { /* defaults */ }
}

/// Makes `p` the project, stored under `key`.
function loadProject(p, key) {
  store.flush();
  project.key = key;
  project.name = p.name || defaultName(p, key);
  project.opened = Date.now();
  project.files = p.files;
  project.main = p.main;
  project.open = p.open in p.files ? p.open : p.main;
  project.example = p.example ?? '';
  project.source = p.source ?? null;
  changed = { list: [], ids: {} };
  behind = null;
  docs.clear();
  clearMarks();
  lsp.reset();
  try { localStorage.setItem('retex-project', key); } catch { /* not kept */ }
  store.save();
  openFile(project.open);
  renderSource();
  $('project-name').textContent = project.name;
  document.title = `${project.name} · retex editor`;
  projects?.refresh();
  // A project from GitLab: whether its branch moved since.
  if (project.source) setTimeout(checkBranch, 1000);
}

/// Opens the stored project `key`.
async function openStored(key) {
  if (key === project.key) return true;
  store.flush();
  const saved = await store.load(key);
  if (!saved) return false;
  loadProject(saved, key);
  build();
  return true;
}

/// A new local project from an example, opened; false if its files could
/// not be fetched.
async function newFromExample(name) {
  const example = EXAMPLES[name];
  let files = { ...example.files };
  if (example.site) {
    try {
      const bytes = await siteFiles(example, async (path) => {
        const r = await fetch(path);
        if (!r.ok) throw new Error(`${path}: ${r.status}`);
        return new Uint8Array(await r.arrayBuffer());
      });
      const text = new TextDecoder();
      files = Object.fromEntries(Object.entries(bytes).map(([p, b]) => [p, isText(p) ? text.decode(b) : b]));
    } catch (e) {
      console.error(`the example ${name}: ${e}`);
      return false;
    }
  }
  loadProject({ files, main: example.main, open: example.main, example: name, name: example.label }, newKey());
  build();
  return true;
}

/// The project of a browser that has none: the manual, or the article if
/// the manual cannot be fetched.
async function firstProject() {
  if (!await newFromExample('manual')) await newFromExample('article');
}

/// Removes a project from this browser; the open one is replaced by the
/// one opened before it, or the manual.
async function removeProject(key) {
  store.remove(key);
  if (key !== project.key) return;
  const last = [...store.metas].filter(([k]) => k !== key).sort((a, b) => b[1].opened - a[1].opened)[0];
  if (!last || !await openStored(last[0])) await firstProject();
}

/// Renames a project.
async function renameProject(key, name) {
  if (key === project.key) {
    project.name = name;
    $('project-name').textContent = name;
    document.title = `${name} · retex editor`;
    store.save();
    store.flush();
    return;
  }
  const saved = await store.load(key);
  if (!saved) return;
  saved.name = name;
  store.put('projects', key, saved);
  store.putMeta(key, { ...store.metas.get(key), name });
}

// ---------------------------------------------------------------------
// Projects from GitLab (docs/design/gitlab.md)

/// Tokens by instance (`{ access, refresh, expires, scope, verifier }`, or
/// `{ access }` for a personal access token), also when the browser keeps
/// nothing.
const tokens = new Map();
async function keptToken(instance) {
  if (!tokens.has(instance)) {
    const t = await store.token(instance);
    // A string: a personal access token, as kept before signing in.
    tokens.set(instance, typeof t === 'string' ? { access: t } : t);
  }
  return tokens.get(instance);
}
function keepToken(instance, token) {
  tokens.set(instance, token);
  store.put('tokens', instance, token ?? undefined);
}

/// The page's address, where GitLab sends the user back after signing in
/// (registered with the application).
const redirectUri = () => location.origin + location.pathname.replace(/index\.html$/, '');

/// The access token for `instance`, renewed if it has expired; '' when
/// not signed in.
async function tokenFor(instance) {
  const token = await keptToken(instance);
  if (!token) return '';
  if (!expired(token)) return token.access;
  try {
    const renewed = await refreshToken({ instance, clientId: APPLICATIONS[instance], redirectUri: redirectUri(), token });
    keepToken(instance, renewed);
    return renewed.access;
  } catch {
    keepToken(instance, null);
    return '';
  }
}

/// Signs in to `instance` with its OAuth application: the page goes to
/// GitLab and comes back (`finishSignIn`), then opens `resume` (a link
/// and a main file). Never returns.
async function signIn(instance, resume, scope = 'read_api') {
  const { verifier, challenge } = await pkce();
  const state = randomState();
  sessionStorage.setItem('retex-sign-in', JSON.stringify({ state, verifier, instance, scope, resume }));
  store.flush();
  setStatus('busy', 'Signing in with GitLab…');
  location.assign(authorizeUrl({
    instance, clientId: APPLICATIONS[instance], redirectUri: redirectUri(), scope, state, challenge,
  }));
  return new Promise(() => {});
}

/// Back from GitLab after signing in: the token kept, the address cleaned;
/// returns what to open then (`signIn`'s `resume`), null if the page was
/// not signing in, false if signing in failed (its message shown).
async function finishSignIn() {
  const params = new URLSearchParams(location.search);
  if (!params.has('state') || !(params.has('code') || params.has('error'))) return null;
  let pending = null;
  try {
    pending = JSON.parse(sessionStorage.getItem('retex-sign-in'));
    sessionStorage.removeItem('retex-sign-in');
  } catch { /* none */ }
  history.replaceState(null, '', location.pathname + location.hash);
  if (!pending || pending.state !== params.get('state')) return null;
  if (params.has('error')) {
    setStatus('errors', params.get('error') === 'access_denied'
      ? 'Signing in was cancelled' : `Signing in failed: ${params.get('error_description') ?? params.get('error')}`);
    return false;
  }
  try {
    setStatus('busy', 'Signing in with GitLab…');
    const token = await exchangeCode({
      instance: pending.instance, clientId: APPLICATIONS[pending.instance], redirectUri: redirectUri(),
      code: params.get('code'), verifier: pending.verifier,
    });
    keepToken(pending.instance, token);
  } catch (e) {
    setStatus('errors', e.message);
    return false;
  }
  return pending.resume;
}

/// After `why` (a project needs an account): signs in with GitLab where
/// the editor has an application, else asks for a personal access token;
/// whether there is a token to try (signing in leaves the page).
async function askSignIn(instance, why, resume, scope = 'read_api') {
  const host = new URL(instance).host;
  if (APPLICATIONS[instance]) {
    if (!confirm(`${why}.\n\nSign in with ${host}?`)) return false;
    return signIn(instance, resume, scope);
  }
  const token = prompt(`${why}.\n\nTo sign in, paste a personal access token for ${host} `
    + `with the ${scope} scope (made at ${instance}/-/user_settings/personal_access_tokens). `
    + 'It is kept in this browser.')?.trim();
  if (!token) return false;
  keepToken(instance, { access: token });
  return true;
}

/// Signs out of `instance`: the token revoked (if from signing in) and
/// forgotten.
async function signOut(instance) {
  const token = await keptToken(instance);
  keepToken(instance, null);
  if (token?.refresh !== undefined && APPLICATIONS[instance]) {
    await revokeToken({ instance, clientId: APPLICATIONS[instance], token });
  }
}

/// A project loaded from GitLab as the editor keeps it: text files as text
/// with `\n` line endings (`source.eol` has those that had `\r\n`), the
/// others as bytes.
function fromGitLab(loaded, main) {
  const files = {};
  const texts = {};
  const eol = {};
  for (const [path, bytes] of Object.entries(loaded.files)) {
    if (!isText(path)) {
      files[path] = bytes;
      continue;
    }
    let text = new TextDecoder().decode(bytes);
    if (text.includes('\r\n')) {
      eol[path] = '\r\n';
      text = text.replace(/\r\n/g, '\n');
    }
    files[path] = texts[path] = text;
  }
  const first = main in files ? main : guessMain(texts);
  const { instance, path, ref, commit, webUrl, access, blobs, skipped } = loaded;
  return {
    files, main: first, open: first, example: '',
    source: { kind: 'gitlab', instance, path, ref, commit, webUrl, access, blobs, eol, skipped },
  };
}

/// Opens a project from GitLab (`parseLink`): the copy kept in this
/// browser if there is one for the branch asked, else from GitLab, asking
/// for a token when needed. Whether it opened.
/// Opens a project of GitLab (`link`), with `main` as its main file if
/// given; `progress(text, failed)` is told what it does, and why it
/// failed. Whether it opened.
async function openGitLab(link, main = '', progress = () => {}) {
  const key = projectKey(link);
  const saved = await store.load(key);
  if (saved && (!link.ref || saved.source?.ref === link.ref)) {
    loadProject(saved, key);
    return true;
  }
  for (;;) {
    setStatus('busy', `Opening ${link.path} from GitLab…`);
    try {
      const told = (text) => {
        showProgress(text);
        progress(text);
      };
      const loaded = await fetchProject(link, { token: await tokenFor(link.instance), progress: told });
      loadProject(fromGitLab(loaded, main), key);
      return true;
    } catch (e) {
      const known = e instanceof GitLabError;
      const message = known ? e.message : `The project could not be opened (${e.message})`;
      setStatus('errors', message);
      progress(message, true);
      if (!known || !/private|sign in|not visible/.test(message)
        || !await askSignIn(link.instance, message, { link, main })) return false;
    }
  }
}

/// The name of a stored project from GitLab, from its key.
function projectName(key) {
  const rest = key.slice('gitlab:'.length);
  return rest.startsWith('https://gitlab.com/') ? rest.slice('https://gitlab.com/'.length) : rest.replace(/^https?:\/\//, '');
}

/// Where the project comes from, under the file list.
function renderSource() {
  const note = $('local-note');
  const source = project.source;
  if (!source) {
    note.textContent = 'Kept in this browser. Nothing is uploaded.';
    showChanges();
    return;
  }
  const link = document.createElement('a');
  link.href = `${source.webUrl}/-/tree/${encodeURIComponent(source.ref)}`;
  link.target = '_blank';
  link.rel = 'noopener';
  link.textContent = projectName(project.key);
  const commit = document.createElement('code');
  commit.textContent = source.commit.slice(0, 8);
  const state = document.createElement('span');
  state.id = 'source-state';
  note.replaceChildren('From ', link, `, branch ${source.ref} at `, commit,
    '. Edits stay in this browser until committed. ', state);
  showChanges();
  if (source.skipped.length) {
    note.append(` Not loaded (over 10 MB): ${source.skipped.join(', ')}.`);
  }
  const forget = document.createElement('button');
  forget.type = 'button';
  forget.className = 'link';
  forget.textContent = 'Remove from this browser';
  forget.addEventListener('click', async () => {
    if (!confirm(`Remove ${projectName(project.key)} from this browser? Edits not committed are lost.`)) return;
    await removeProject(project.key);
  });
  note.append(' ', forget);
  const key = project.key;
  keptToken(source.instance).then((token) => {
    if (project.key !== key) return;
    const account = document.createElement('button');
    account.type = 'button';
    account.className = 'link';
    if (token) {
      account.textContent = 'Sign out of GitLab';
      account.addEventListener('click', async () => {
        await signOut(source.instance);
        renderSource();
      });
    } else {
      account.textContent = 'Sign in to GitLab';
      account.addEventListener('click', async () => {
        const link = { instance: source.instance, path: source.path, ref: source.ref };
        if (APPLICATIONS[source.instance]) signIn(source.instance, { link, main: project.main });
        else if (await askSignIn(source.instance, 'Signing in', { link })) renderSource();
      });
    }
    note.append(' ', account);
  });
}

/// Opens the project of a `?gitlab=` link (then removed from the address,
/// so that a reload opens the last project); whether there was none or it
/// opened.
async function openFromAddress() {
  const params = new URLSearchParams(location.search);
  if (!params.has('gitlab')) return true;
  history.replaceState(null, '', location.pathname + location.hash);
  const link = parseLink(params.get('gitlab'), params.get('ref') ?? '');
  if (!link) {
    setStatus('errors', `Not a GitLab project: ${params.get('gitlab')}`);
    return false;
  }
  return openGitLab(link, params.get('main') ?? '');
}

// ---------------------------------------------------------------------
// Changes and commits (docs/design/gitlab.md)

/// The open project's changes since its base (`changes`: `{ list, ids }`),
/// and the branch's new commits when they could not be taken in at once
/// (`catchUp`'s answer: they change files changed here too).
let changed = { list: [], ids: {} };
let behind = null;
let changesTimer = null;

/// The changes computed again, a little after edits.
function trackChanges() {
  clearTimeout(changesTimer);
  changesTimer = setTimeout(updateChanges, 500);
}

async function updateChanges() {
  clearTimeout(changesTimer);
  const { key, source } = project;
  const c = source ? await changes(project.files, source) : { list: [], ids: {} };
  if (project.key !== key || project.source !== source) return;
  const before = changed.list.map((x) => `${x.kind} ${x.path}`).join('\n');
  changed = c;
  showChanges();
  if (c.list.map((x) => `${x.kind} ${x.path}`).join('\n') !== before) renderFiles();
}

/// The Commit button, and the state under the files.
function showChanges() {
  const button = $('commit');
  const n = changed.list.length;
  button.hidden = !project.source;
  button.disabled = !n && !behind;
  $('commit-count').textContent = n ? String(n) : '';
  button.title = n ? `Commit ${plural(n, 'changed file')} to GitLab` : 'Nothing to commit';
  const state = $('source-state');
  if (!state) return;
  const parts = [];
  if (n) parts.push(`${plural(n, 'file')} changed.`);
  if (behind) parts.push('The branch has new commits that change files changed here: they are merged when you commit.');
  state.textContent = parts.join(' ');
}

/// Takes in the branch's commits (`catchUp`'s answer `r`): its files, the
/// merged ones, and of the files in conflict, those in `theirs`; the base
/// moves to the branch's head.
function takeIn(r, theirs = []) {
  const source = project.source;
  const eol = { ...source.eol };
  const set = (path, file) => {
    if (file === null) {
      delete project.files[path];
      delete eol[path];
    } else {
      project.files[path] = file.content;
      if (file.eol === '\r\n') eol[path] = '\r\n'; else delete eol[path];
    }
    docs.delete(path);
  };
  for (const [path, file] of Object.entries(r.taken)) set(path, file);
  for (const [path, text] of Object.entries(r.merged)) {
    project.files[path] = text;
    docs.delete(path);
  }
  for (const c of r.conflicts) if (theirs.includes(c.path)) set(c.path, c.theirs);
  project.source = { ...source, commit: r.head, blobs: r.blobs, eol };
  behind = null;
  if (!(project.main in project.files)) project.main = Object.keys(project.files).find((p) => extension(p) === 'tex') ?? '';
  if (!(project.open in project.files)) project.open = project.main || Object.keys(project.files)[0] || '';
  store.save();
  if (project.open) openFile(project.open); else renderFiles();
  renderSource();
  scheduleBuild();
}

/// Whether the branch moved: its new commits taken in when they touch no
/// file changed here (and nothing changed while GitLab answered), else
/// kept for the next commit. Signed in only: without an account,
/// gitlab.com allows too few requests.
let checking = false;
async function checkBranch() {
  const source = project.source;
  if (!source || checking || dialog.open || document.hidden) return;
  checking = true;
  const key = project.key;
  try {
    const token = await tokenFor(source.instance);
    if (!token) return;
    await updateChanges();
    const api = new Api(source.instance, token);
    const r = await catchUp({ api, source, files: project.files, list: changed.list, isText, merge: merge3 });
    if (project.key !== key || project.source !== source || r.upToDate) return;
    const now = await changes(project.files, source);
    const mine = new Set(now.list.flatMap((c) => (c.from ? [c.path, c.from] : [c.path])));
    const clash = Object.keys(r.taken).some((p) => mine.has(p));
    if (!r.conflicts.length && !Object.keys(r.merged).length && !clash) takeIn(r);
    else {
      behind = r;
      showChanges();
    }
  } catch {
    // Checked again later.
  } finally {
    checking = false;
  }
}
setInterval(checkBranch, 2 * 60 * 1000);
document.addEventListener('visibilitychange', () => { if (!document.hidden) checkBranch(); });

const dialog = commitDialog();
const link = (href, text) => {
  const a = document.createElement('a');
  a.href = href;
  a.target = '_blank';
  a.rel = 'noopener';
  a.textContent = text;
  return a;
};

/// Commits the changes: signed in with the `api` scope, the branch's new
/// commits taken in (or merged, or the conflicts settled), then to the
/// branch, or to a new branch with a merge request.
async function openCommit() {
  const source = project.source;
  if (!source || dialog.open) return;
  const resume = { link: { instance: source.instance, path: source.path, ref: source.ref }, main: project.main, commit: true };
  store.flush();
  let token = await tokenFor(source.instance);
  const kept = await keptToken(source.instance);
  if (!token) {
    if (!await askSignIn(source.instance, 'Committing needs you to sign in to GitLab', resume, 'api')) return;
    token = await tokenFor(source.instance);
  } else if (kept?.refresh !== undefined && !kept.scope.split(/\s+/).includes('api')) {
    // Signed in for reading only (`read_api`).
    if (!confirm('Committing needs GitLab’s permission to change your projects (the “api” scope): '
      + 'you signed in for reading only.\n\nSign in with GitLab again to give it?')) return;
    signIn(source.instance, resume, 'api');
    return;
  }
  if ((source.access ?? 0) < 30) {
    dialog.done('You cannot commit to this project',
      'Your role in it on GitLab does not allow commits: a maintainer can make you a Developer. Your edits stay in this browser.');
    return;
  }
  const name = projectName(project.key);
  dialog.checking(name, source.ref);
  const api = new Api(source.instance, token);
  let r;
  try {
    await updateChanges();
    r = await catchUp({ api, source, files: project.files, list: changed.list, isText, merge: merge3 });
  } catch (e) {
    dialog.done('The branch could not be checked', e.message);
    return;
  }
  if (!dialog.open || project.source !== source) return;
  const took = Object.keys(r.taken);
  const merged = Object.keys(r.merged);
  if (!r.upToDate && !r.conflicts.length) {
    takeIn(r);
    await updateChanges();
  }
  if (!changed.list.length && !r.conflicts.length) {
    dialog.done('Nothing to commit', took.length || merged.length
      ? 'The branch had new commits: the project now has their changes, and nothing of its own to commit.'
      : `The project is as on GitLab, where ${source.ref} is at ${project.source.commit.slice(0, 8)}.`);
    return;
  }
  let answer = await dialog.ask({
    project: name, branch: source.ref, list: changed.list, took, merged,
    conflicts: r.conflicts.map((c) => c.path), canPush: r.canPush, why: 'it is protected',
  });
  while (answer) {
    const { message, newBranch, theirs } = answer;
    // To the branch: its new commits first, with the conflicts settled.
    if (!newBranch && r.conflicts.length) {
      takeIn(r, theirs);
      r = { ...r, conflicts: [] };
      await updateChanges();
    }
    const current = project.source;
    const { list, ids } = changed;
    if (!list.length) {
      dialog.done('Nothing to commit', 'With the versions taken from the branch, nothing differs from it.');
      return;
    }
    dialog.busy(`Committing to ${newBranch || current.ref}…`);
    try {
      const made = await commitTo({
        api, path: current.path, branch: current.ref, message,
        actions: commitActions(list, project.files, current.eol), newBranch, from: current.commit,
      });
      project.source = { ...current, ref: newBranch || current.ref, commit: made.commit, blobs: committedBlobs(current.blobs, list, ids) };
      behind = null;
      store.save();
      renderSource();
      await updateChanges();
      const commitLink = link(made.webUrl || `${current.webUrl}/-/commit/${made.commit}`, made.commit.slice(0, 8));
      if (made.mergeRequest) {
        dialog.done('Merge request opened', `Committed ${plural(list.length, 'file')} to the new branch ${newBranch} (`, commitLink,
          '), with ', link(made.mergeRequest.webUrl, `merge request !${made.mergeRequest.iid}`),
          ` into ${current.ref}. The editor now follows ${newBranch}.`);
      } else {
        // Someone committed between the check and the commit: their
        // changes to these files are under it.
        const raced = made.parent && made.parent !== current.commit;
        dialog.done('Committed', `Committed ${plural(list.length, 'file')} to ${current.ref}: `, commitLink, '.',
          raced ? ' Someone else committed to the branch at the same moment: check on GitLab that the commit keeps their changes.' : '');
      }
      return;
    } catch (e) {
      const refused = !newBranch && (e.status === 403 || /not allowed|protected/i.test(e.message));
      answer = await dialog.retry(refused ? `${e.message}. Commit to a new branch instead.` : e.message, { newBranch: refused });
    }
  }
}
$('commit').addEventListener('click', openCommit);

// ---------------------------------------------------------------------
// The Projects page

/// The Projects page (projects.js).
const projects = projectsPage({
  list: async () => {
    store.flush();
    if (!store.metas.has(project.key)) store.metas.set(project.key, describe(project, project.key));
    return [...store.metas].map(([key, meta]) => ({ key, ...meta }));
  },
  current: () => project.key,
  open: async (key) => {
    if (await openStored(key)) projects.close();
  },
  rename: renameProject,
  remove: removeProject,
  fromExample: async (name) => {
    if (await newFromExample(name)) projects.close();
  },
  blank: () => {
    loadProject({ files: { 'main.tex': BLANK }, main: 'main.tex', open: 'main.tex', name: 'Untitled project' }, newKey());
    build();
    projects.close();
  },
  openGitLab: async (link, progress) => {
    const ok = await openGitLab(link, '', progress);
    if (ok) {
      projects.close();
      build();
    }
    return ok;
  },
  tokenFor,
  signIn: (instance) => signIn(instance, { page: true }),
  signOut,
  menu: openMenu,
  // The project of a visit that landed on this page is built when the
  // editor is shown.
  closed: () => {
    if (ready && !pdfBytes && !building) build();
  },
});

// ---------------------------------------------------------------------
// Start

(async () => {
  await store.open();
  await store.loadMetas();
  showPreviewFormat();
  const engine = call({ type: 'init' });
  let key = LOCAL;
  try { key = localStorage.getItem('retex-project') || LOCAL; } catch { /* the local one */ }
  if (!store.metas.has(key)) {
    // The project opened last.
    key = [...store.metas].sort((a, b) => b[1].opened - a[1].opened)[0]?.[0] ?? key;
  }
  // A first visit's project is the manual, shown when the Projects page
  // is left.
  const firstVisit = !store.metas.size;
  const saved = await store.load(key);
  if (saved && Object.keys(saved.files).length) loadProject(saved, key);
  else await firstProject();
  // A project that failed to open leaves its message, not a build.
  const resume = await finishSignIn();
  const linked = resume?.link || new URLSearchParams(location.search).has('gitlab');
  const opened = resume === false ? false
    : resume?.link ? await openGitLab(resume.link, resume.main) : await openFromAddress();
  // The editor lands on the Projects page, unless the address opened a
  // project (a first visit too: the manual is among the examples).
  const landing = !linked && resume !== false;
  if (landing && location.hash !== '#projects') {
    history.replaceState(null, '', `${location.pathname}${location.search}#projects`);
    dispatchEvent(new HashChangeEvent('hashchange'));
  }
  if (opened || firstVisit) setStatus('busy', 'Loading the engine…');
  if (opened && resume?.commit) openCommit();
  const init = await engine;
  if (init.error) {
    setStatus('errors', 'The engine could not be loaded');
    showProblems([], init.error);
    return;
  }
  seeded = init.seeded;
  ready = true;
  if ((opened || firstVisit) && location.hash !== '#projects') build();
})();
