// A WASI (preview 1) host for retex in a Web Worker: the functions the
// module imports, over an in-memory file system whose read-only part (the
// TeX tree) is fetched from the site on first use.
//
// One preopened directory, `/` (fd 3): wasi-libc resolves relative paths
// from its own current directory, `/` at the start.

const ERRNO = {
  SUCCESS: 0, ACCES: 2, BADF: 8, EXIST: 20, INVAL: 28, ISDIR: 31, NOENT: 44,
  NOSYS: 52, NOTDIR: 54, NOTEMPTY: 55, NOTSUP: 58, PERM: 63,
};
const FILETYPE = { DIRECTORY: 3, REGULAR: 4 };
const OFLAGS = { CREAT: 1, DIRECTORY: 2, EXCL: 4, TRUNC: 8 };
const FDFLAGS_APPEND = 1;

/// The end of the program (`proc_exit`), thrown through the module.
export class Exit {
  constructor(code) { this.code = code; }
}

class WasiError extends Error {
  constructor(errno) { super(`errno ${errno}`); this.errno = errno; }
}

/// A file: its bytes (grown as written), or a `fetch` that makes them,
/// with their size (known without fetching them: a file of the TeX tree,
/// listed with its size, keeps the time 0, so that the caches made from
/// it stay valid from page to page).
class File {
  constructor(data, fetch, size) {
    this.data = data ?? new Uint8Array(0);
    this.size = data ? data.length : (size ?? 0);
    this.fetch = fetch;
    this.mtime = fetch ? 0n : BigInt(Date.now()) * 1000000n;
  }
  bytes() {
    if (this.fetch) {
      const data = this.fetch();
      this.fetch = null;
      this.data = data;
      this.size = data.length;
    }
    return this.data;
  }
  write(at, src) {
    this.bytes();
    const end = at + src.length;
    if (end > this.data.length) {
      const grown = new Uint8Array(Math.max(end, this.data.length * 2));
      grown.set(this.data.subarray(0, this.size));
      this.data = grown;
    }
    this.data.set(src, at);
    this.size = Math.max(this.size, end);
    this.mtime = BigInt(Date.now()) * 1000000n;
  }
  truncate(size) {
    this.bytes();
    if (size > this.data.length) this.write(this.size, new Uint8Array(size - this.size));
    this.size = size;
  }
  contents() { return this.bytes().slice(0, this.size); }
}

class Dir {
  constructor() { this.children = new Map(); this.mtime = BigInt(Date.now()) * 1000000n; }
}

/// The file system: directories and files under `/`.
export class FileSystem {
  constructor() {
    this.root = new Dir();
    /// `missing(path)`: called when the module looks up a path that is
    /// not there; it may add the file (a download) and returns whether it
    /// did.
    this.missing = null;
  }

  /// The node at `path`, or the file `missing` adds for it.
  find(path) {
    const node = this.lookup(path);
    if (node || !this.missing) return node;
    // As an absolute path without `.`, `..` and doubled slashes.
    const normal = `/${split(path).join('/')}`;
    return this.missing(normal) ? this.lookup(normal) : undefined;
  }

  /// The node at `path` (absolute, `/`-separated), or undefined.
  lookup(path) {
    let node = this.root;
    for (const part of split(path)) {
      if (!(node instanceof Dir)) return undefined;
      node = node.children.get(part);
      if (!node) return undefined;
    }
    return node;
  }

  /// Makes the directories of `path` and returns the last one.
  mkdirs(path) {
    let node = this.root;
    for (const part of split(path)) {
      let next = node.children.get(part);
      if (!next) { next = new Dir(); node.children.set(part, next); }
      if (!(next instanceof Dir)) throw new WasiError(ERRNO.NOTDIR);
      node = next;
    }
    return node;
  }

  /// Adds a file at `path`, with its bytes or a function fetching them
  /// and their size, and its modification time (nanoseconds) if it has
  /// one already.
  add(path, data, fetch, size, mtime) {
    const parts = split(path);
    const name = parts.pop();
    const file = new File(data, fetch, size);
    if (mtime !== undefined) file.mtime = mtime;
    this.mkdirs(parts.join('/')).children.set(name, file);
  }

  /// Removes the file at `path`, if there is one.
  remove(path) {
    const parts = split(path);
    const name = parts.pop();
    const dir = this.lookup(parts.join('/'));
    if (dir instanceof Dir) dir.children.delete(name);
  }

  /// The files under the directory `path`, at any depth, as
  /// `[path, file]`.
  *files(path) {
    const node = this.lookup(path);
    if (!(node instanceof Dir)) return;
    for (const [name, child] of node.children) {
      const sub = `${path}/${name}`;
      if (child instanceof Dir) yield* this.files(sub); else yield [sub, child];
    }
  }

  /// The bytes of the file at `path`, or undefined.
  read(path) {
    const node = this.lookup(path);
    return node instanceof File ? node.contents() : undefined;
  }
}

function split(path) {
  const out = [];
  for (const p of path.split('/')) {
    if (p === '' || p === '.') continue;
    if (p === '..') out.pop(); else out.push(p);
  }
  return out;
}

/// The imports of one run of the module.
export class Wasi {
  constructor({ fs, args, env, stdout, stderr }) {
    this.fs = fs;
    this.args = args;
    this.env = Object.entries(env).map(([k, v]) => `${k}=${v}`);
    this.stdout = stdout;
    this.stderr = stderr;
    this.memory = null;
    // fd -> { node, path, pos, append, preopen }
    this.fds = new Map([
      [0, { stream: 'stdin' }],
      [1, { stream: 'stdout' }],
      [2, { stream: 'stderr' }],
      [3, { node: fs.root, path: '/', preopen: '/' }],
    ]);
    this.nextFd = 4;
    this.encoder = new TextEncoder();
    this.decoder = new TextDecoder();
  }

  /// Runs the module's `_start`; returns the exit status.
  start(instance) {
    this.memory = instance.exports.memory;
    try {
      instance.exports._start();
      return 0;
    } catch (e) {
      if (e instanceof Exit) return e.code;
      throw e;
    }
  }

  /// Runs the module's `retex_resume` in a new instance whose memory
  /// becomes `image`, a snapshot taken when the instance that took it had
  /// handed out descriptors up to `nextFd` (not given again: the files it
  /// had open are closed by number); returns the exit status.
  resume(instance, image, nextFd) {
    this.memory = instance.exports.memory;
    const pages = Math.ceil((image.byteLength - this.memory.buffer.byteLength) / 65536);
    if (pages > 0) this.memory.grow(pages);
    this.bytes.set(image);
    this.nextFd = Math.max(this.nextFd, nextFd);
    try {
      instance.exports.retex_resume();
      return 0;
    } catch (e) {
      if (e instanceof Exit) return e.code;
      throw e;
    }
  }

  get view() { return new DataView(this.memory.buffer); }
  get bytes() { return new Uint8Array(this.memory.buffer); }

  string(ptr, len) { return this.decoder.decode(this.bytes.subarray(ptr, ptr + len)); }

  /// The node and absolute path of `path` relative to directory `fd`.
  resolve(fd, ptr, len) {
    const dir = this.fds.get(fd);
    if (!dir || !(dir.node instanceof Dir)) throw new WasiError(ERRNO.BADF);
    const rel = this.string(ptr, len);
    const path = rel.startsWith('/') ? rel : `${dir.path}/${rel}`;
    return { path, node: this.fs.find(path) };
  }

  writeFilestat(ptr, node) {
    const v = this.view;
    for (let i = 0; i < 64; i += 8) v.setBigUint64(ptr + i, 0n, true);
    v.setUint8(ptr + 16, node instanceof Dir ? FILETYPE.DIRECTORY : FILETYPE.REGULAR);
    v.setBigUint64(ptr + 24, 1n, true);
    if (node instanceof File) v.setBigUint64(ptr + 32, BigInt(node.size), true);
    v.setBigUint64(ptr + 40, node.mtime, true);
    v.setBigUint64(ptr + 48, node.mtime, true);
    v.setBigUint64(ptr + 56, node.mtime, true);
  }

  imports() {
    const wrap = (f) => (...a) => {
      try {
        return f(...a) ?? ERRNO.SUCCESS;
      } catch (e) {
        if (e instanceof WasiError) return e.errno;
        throw e;
      }
    };
    const vec = (list, ptrs, buf) => {
      const v = this.view;
      let at = buf;
      list.forEach((s, i) => {
        const b = this.encoder.encode(`${s}\0`);
        v.setUint32(ptrs + 4 * i, at, true);
        this.bytes.set(b, at);
        at += b.length;
      });
    };
    const sizes = (list, count, size) => {
      this.view.setUint32(count, list.length, true);
      this.view.setUint32(size, list.reduce((n, s) => n + this.encoder.encode(s).length + 1, 0), true);
    };
    const file = (fd) => {
      const f = this.fds.get(fd);
      if (!f) throw new WasiError(ERRNO.BADF);
      return f;
    };
    const iovecs = (ptr, len) => {
      const v = this.view;
      const out = [];
      for (let i = 0; i < len; i++) {
        out.push([v.getUint32(ptr + 8 * i, true), v.getUint32(ptr + 8 * i + 4, true)]);
      }
      return out;
    };
    const fns = {
      args_get: (ptrs, buf) => vec(this.args, ptrs, buf),
      args_sizes_get: (count, size) => sizes(this.args, count, size),
      environ_get: (ptrs, buf) => vec(this.env, ptrs, buf),
      environ_sizes_get: (count, size) => sizes(this.env, count, size),
      clock_time_get: (id, _precision, ptr) => {
        const ns = id === 0
          ? BigInt(Date.now()) * 1000000n
          : BigInt(Math.round(performance.now() * 1e6));
        this.view.setBigUint64(ptr, ns, true);
      },
      random_get: (ptr, len) => {
        for (let at = 0; at < len; at += 65536) {
          crypto.getRandomValues(this.bytes.subarray(ptr + at, ptr + Math.min(len, at + 65536)));
        }
      },
      sched_yield: () => {},
      proc_exit: (code) => { throw new Exit(code); },
      poll_oneoff: (subs, events, n, nevents) => {
        // Only clocks are waited for (sleeps): they are over at once.
        const v = this.view;
        for (let i = 0; i < n; i++) {
          const s = subs + 48 * i;
          const e = events + 32 * i;
          v.setBigUint64(e, v.getBigUint64(s, true), true);
          v.setUint16(e + 8, 0, true);
          v.setUint8(e + 10, v.getUint8(s + 8));
        }
        v.setUint32(nevents, n, true);
      },
      fd_prestat_get: (fd, ptr) => {
        const f = this.fds.get(fd);
        if (!f || !f.preopen) return ERRNO.BADF;
        this.view.setUint8(ptr, 0);
        this.view.setUint32(ptr + 4, this.encoder.encode(f.preopen).length, true);
      },
      fd_prestat_dir_name: (fd, ptr, len) => {
        const f = this.fds.get(fd);
        if (!f || !f.preopen) return ERRNO.BADF;
        this.bytes.set(this.encoder.encode(f.preopen).subarray(0, len), ptr);
      },
      fd_fdstat_get: (fd, ptr) => {
        const f = file(fd);
        const v = this.view;
        const type = f.stream ? 2 : f.node instanceof Dir ? FILETYPE.DIRECTORY : FILETYPE.REGULAR;
        v.setUint8(ptr, type);
        v.setUint16(ptr + 2, f.append ? FDFLAGS_APPEND : 0, true);
        v.setBigUint64(ptr + 8, 0xffffffffn, true);
        v.setBigUint64(ptr + 16, 0xffffffffn, true);
      },
      fd_fdstat_set_flags: (fd, flags) => { file(fd).append = (flags & FDFLAGS_APPEND) !== 0; },
      fd_filestat_get: (fd, ptr) => {
        const f = file(fd);
        if (f.stream) {
          for (let i = 0; i < 64; i += 8) this.view.setBigUint64(ptr + i, 0n, true);
          this.view.setUint8(ptr + 16, 2);
          return;
        }
        this.writeFilestat(ptr, f.node);
      },
      // The modification time (the figure cache trims by age); the access
      // time is not kept.
      fd_filestat_set_times: (fd, _atim, mtim, flags) => {
        const f = file(fd);
        if (f.stream) return;
        if (flags & 8) f.node.mtime = BigInt(Date.now()) * 1000000n;
        else if (flags & 4) f.node.mtime = BigInt(mtim);
      },
      fd_filestat_set_size: (fd, size) => {
        const f = file(fd);
        if (!(f.node instanceof File)) return ERRNO.BADF;
        f.node.truncate(Number(size));
      },
      fd_close: (fd) => {
        const f = file(fd);
        if (f.preopen) return ERRNO.BADF;
        this.fds.delete(fd);
      },
      fd_renumber: (from, to) => {
        const f = file(from);
        this.fds.set(to, f);
        this.fds.delete(from);
      },
      fd_read: (fd, iovs, len, nread) => {
        const f = file(fd);
        let total = 0;
        if (f.stream) { this.view.setUint32(nread, 0, true); return; }
        if (!(f.node instanceof File)) return ERRNO.ISDIR;
        const data = f.node.bytes();
        for (const [ptr, n] of iovecs(iovs, len)) {
          const k = Math.max(0, Math.min(n, f.node.size - f.pos));
          this.bytes.set(data.subarray(f.pos, f.pos + k), ptr);
          f.pos += k;
          total += k;
          if (k < n) break;
        }
        this.view.setUint32(nread, total, true);
      },
      fd_write: (fd, iovs, len, nwritten) => {
        const f = file(fd);
        let total = 0;
        for (const [ptr, n] of iovecs(iovs, len)) {
          const chunk = this.bytes.slice(ptr, ptr + n);
          if (f.stream === 'stdout') this.stdout(chunk);
          else if (f.stream === 'stderr') this.stderr(chunk);
          else if (f.node instanceof File) {
            if (f.append) f.pos = f.node.size;
            f.node.write(f.pos, chunk);
            f.pos += n;
          } else return ERRNO.BADF;
          total += n;
        }
        this.view.setUint32(nwritten, total, true);
      },
      fd_seek: (fd, offset, whence, ptr) => {
        const f = file(fd);
        if (!(f.node instanceof File)) return ERRNO.BADF;
        const base = [0, f.pos, f.node.size][whence];
        if (base === undefined) return ERRNO.INVAL;
        const pos = base + Number(offset);
        if (pos < 0) return ERRNO.INVAL;
        f.pos = pos;
        this.view.setBigUint64(ptr, BigInt(pos), true);
      },
      fd_readdir: (fd, buf, len, cookie, ptr) => {
        const f = file(fd);
        if (!(f.node instanceof Dir)) return ERRNO.NOTDIR;
        const entries = [...f.node.children.entries()];
        const v = this.view;
        let at = 0;
        for (let i = Number(cookie); i < entries.length; i++) {
          const [name, node] = entries[i];
          const nb = this.encoder.encode(name);
          const head = new DataView(new ArrayBuffer(24));
          head.setBigUint64(0, BigInt(i + 1), true);
          head.setBigUint64(8, BigInt(i + 1), true);
          head.setUint32(16, nb.length, true);
          head.setUint8(20, node instanceof Dir ? FILETYPE.DIRECTORY : FILETYPE.REGULAR);
          const entry = new Uint8Array(24 + nb.length);
          entry.set(new Uint8Array(head.buffer), 0);
          entry.set(nb, 24);
          const k = Math.min(entry.length, len - at);
          this.bytes.set(entry.subarray(0, k), buf + at);
          at += k;
          if (at >= len) break;
        }
        v.setUint32(ptr, at, true);
      },
      path_open: (dirfd, _dirflags, ptr, len, oflags, _rb, _ri, fdflags, fdptr) => {
        let { path, node } = this.resolve(dirfd, ptr, len);
        if (node && (oflags & OFLAGS.EXCL) && (oflags & OFLAGS.CREAT)) return ERRNO.EXIST;
        if (!node) {
          if (!(oflags & OFLAGS.CREAT)) return ERRNO.NOENT;
          const parts = split(path);
          const name = parts.pop();
          const parent = this.fs.lookup(`/${parts.join('/')}`);
          if (!(parent instanceof Dir)) return ERRNO.NOENT;
          node = new File();
          parent.children.set(name, node);
        }
        if ((oflags & OFLAGS.DIRECTORY) && !(node instanceof Dir)) return ERRNO.NOTDIR;
        if ((oflags & OFLAGS.TRUNC) && node instanceof File) node.truncate(0);
        const fd = this.nextFd++;
        this.fds.set(fd, { node, path: `/${split(path).join('/')}`, pos: 0, append: (fdflags & FDFLAGS_APPEND) !== 0 });
        this.view.setUint32(fdptr, fd, true);
      },
      path_filestat_get: (fd, _flags, ptr, len, buf) => {
        const { node } = this.resolve(fd, ptr, len);
        if (!node) return ERRNO.NOENT;
        this.writeFilestat(buf, node);
      },
      path_create_directory: (fd, ptr, len) => {
        const { path, node } = this.resolve(fd, ptr, len);
        if (node) return ERRNO.EXIST;
        this.fs.mkdirs(path);
      },
      path_remove_directory: (fd, ptr, len) => {
        const { path, node } = this.resolve(fd, ptr, len);
        if (!(node instanceof Dir)) return node ? ERRNO.NOTDIR : ERRNO.NOENT;
        if (node.children.size) return ERRNO.NOTEMPTY;
        this.detach(path);
      },
      path_unlink_file: (fd, ptr, len) => {
        const { path, node } = this.resolve(fd, ptr, len);
        if (!node) return ERRNO.NOENT;
        if (node instanceof Dir) return ERRNO.ISDIR;
        this.detach(path);
      },
      path_rename: (fd, ptr, len, fd2, ptr2, len2) => {
        const from = this.resolve(fd, ptr, len);
        const to = this.resolve(fd2, ptr2, len2);
        if (!from.node) return ERRNO.NOENT;
        const parts = split(to.path);
        const name = parts.pop();
        const parent = this.fs.lookup(`/${parts.join('/')}`);
        if (!(parent instanceof Dir)) return ERRNO.NOENT;
        this.detach(from.path);
        parent.children.set(name, from.node);
      },
      path_readlink: () => ERRNO.INVAL,
      path_link: () => ERRNO.NOTSUP,
    };
    const wasi = {};
    for (const [name, f] of Object.entries(fns)) wasi[name] = wrap(f);
    return { wasi_snapshot_preview1: wasi };
  }

  detach(path) {
    const parts = split(path);
    const name = parts.pop();
    this.fs.lookup(`/${parts.join('/')}`).children.delete(name);
  }
}
