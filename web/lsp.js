// The editor's side of the language server (docs/design/lsp.md). The
// server, retex-lsp compiled to WebAssembly, runs in a worker of its own
// (lsp-worker.js). The page speaks LSP to it, keeps it up to date with
// the project's text files, and passes it what each build wrote; it
// answers with LSP messages: the problems of each file
// (`publishDiagnostics`), hover, completion and definitions.

/// The URI of a file of the project: the build worker has them at the
/// root, as `file:///path`, percent-encoded as the server writes URIs.
export function uriOf(path) {
  let out = 'file:///';
  for (const b of new TextEncoder().encode(path)) {
    const c = String.fromCharCode(b);
    out += /[A-Za-z0-9\-._~/]/.test(c) ? c : `%${b.toString(16).toUpperCase().padStart(2, '0')}`;
  }
  return out;
}

/// The path of a URI: a file of the project (`chapters/one.tex`), or of
/// the TeX tree (`texlive/texmf-dist/…`).
export function pathOf(uri) {
  if (!uri.startsWith('file:///')) return uri;
  try {
    return decodeURIComponent(uri.slice('file:///'.length));
  } catch {
    return uri.slice('file:///'.length);
  }
}

/// How many times a server that stops is started again.
const RESTARTS = 3;

export class LanguageServer {
  /// `onDiagnostics(params)`: the problems of a file, as LSP publishes
  /// them (with the document's version, for an open one).
  constructor(url, onDiagnostics) {
    this.url = url;
    this.onDiagnostics = onDiagnostics;
    this.seq = 0;
    this.nextId = 0;
    this.restarts = 0;
    this.start();
  }

  /// A new server: the open documents opened again.
  start() {
    this.worker?.terminate();
    for (const resolve of this.waiting?.values() ?? []) resolve([]);
    for (const resolve of this.requests?.values() ?? []) resolve(null);
    this.waiting = new Map();
    this.requests = new Map();
    const docs = this.docs;
    this.docs = new Map();
    this.worker = new Worker(this.url, { type: 'module' });
    this.worker.onmessage = ({ data }) => this.answer(data);
    this.worker.onerror = (e) => this.failed(e.message);
    this.request('initialize', {
      processId: null,
      rootUri: 'file:///',
      capabilities: {
        general: { positionEncodings: ['utf-16'] },
        textDocument: { completion: { completionItem: { snippetSupport: true } } },
      },
    });
    this.notify('initialized', {});
    for (const [path, { text }] of docs ?? []) this.open(path, text);
  }

  /// A new server, without documents (another project).
  reset() {
    this.docs = new Map();
    this.restarts = 0;
    this.start();
  }

  /// Sends one input to the server; resolves to its outputs, once their
  /// messages are handled.
  send(input) {
    if (this.restarts > RESTARTS) return Promise.resolve([]);
    const seq = this.seq++;
    return new Promise((resolve) => {
      this.waiting.set(seq, resolve);
      this.worker.postMessage({ seq, input: JSON.stringify(input) });
    });
  }

  answer({ seq, outputs, error }) {
    const resolve = this.waiting.get(seq);
    this.waiting.delete(seq);
    if (error) {
      resolve?.([]);
      this.failed(error);
      return;
    }
    const list = JSON.parse(outputs);
    for (const o of list) {
      const m = o.message;
      if (!m) continue;
      if (m.method === 'textDocument/publishDiagnostics') {
        this.onDiagnostics(m.params);
      } else if (m.id !== undefined && !m.method) {
        this.requests.get(m.id)?.(m.result ?? null);
        this.requests.delete(m.id);
      }
    }
    resolve?.(list);
  }

  failed(why) {
    console.error(`language server: ${why}`);
    if (++this.restarts > RESTARTS) return;
    this.start();
  }

  /// An LSP request: resolves to its result (`null` if the server
  /// stopped).
  request(method, params) {
    if (this.restarts > RESTARTS) return Promise.resolve(null);
    const id = this.nextId++;
    const result = new Promise((resolve) => this.requests.set(id, resolve));
    this.send({ message: { jsonrpc: '2.0', id, method, params } });
    return result;
  }

  notify(method, params) {
    return this.send({ message: { jsonrpc: '2.0', method, params } });
  }

  // The documents: the project's text files, as the editor has them.

  /// The version of the document at `path` the server has.
  version(path) {
    return this.docs.get(path)?.version;
  }

  has(path) {
    return this.docs.has(path);
  }

  /// Whether the server has `text` for `path`.
  current(path, text) {
    return this.docs.get(path)?.text === text;
  }

  paths() {
    return [...this.docs.keys()];
  }

  open(path, text) {
    const doc = { text, version: 1 };
    this.docs.set(path, doc);
    const languageId = path.endsWith('.bib') ? 'bibtex' : 'latex';
    this.notify('textDocument/didOpen', { textDocument: { uri: uriOf(path), languageId, version: 1, text } });
  }

  /// The document at `path` is now `text`: `changes` are the edits that
  /// made it, as LSP writes them (ranges in the text before each), or
  /// none for the whole text.
  change(path, text, changes = null) {
    const doc = this.docs.get(path);
    if (!doc) return this.open(path, text);
    doc.text = text;
    doc.version++;
    return this.notify('textDocument/didChange', {
      textDocument: { uri: uriOf(path), version: doc.version },
      contentChanges: changes ?? [{ text }],
    });
  }

  close(path) {
    if (!this.docs.delete(path)) return;
    this.notify('textDocument/didClose', { textDocument: { uri: uriOf(path) } });
  }

  // Builds: the editor runs them (worker.js) and passes their output.

  /// A build of `main` starts (from the root, where the build worker
  /// has the files): its number for the server.
  async started(main) {
    const outputs = await this.notify('textDocument/didSave', { textDocument: { uri: uriOf(main) } });
    const id = outputs.find((o) => o.build)?.build.id;
    if (id === undefined) return null;
    this.send({ started: { id, main: uriOf(main), dir: 'file:///' } });
    return id;
  }

  /// Build `id` ended, having written `text`: resolves once the server
  /// has published the problems it found.
  finished(id, text) {
    if (id === null) return Promise.resolve();
    this.send({ output: { id, text } });
    return this.send({ finished: id });
  }

  // Requests at a position (`{line, ch}`, as CodeMirror counts: UTF-16).

  at(method, path, pos, extra = {}) {
    return this.request(method, {
      textDocument: { uri: uriOf(path) },
      position: { line: pos.line, character: pos.ch },
      ...extra,
    });
  }
}
