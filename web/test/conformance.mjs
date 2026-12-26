// The conformance test of the browser module's host ABI (web/package/ABI.md):
// runs retex.wasm under the reference WASI host (web/wasi.js) with the
// minimal environment and each known host's exact argument list, and
// checks the records, the outputs, the snapshot protocol and the exit
// codes. It needs no network and no TeX Live packages: the file system
// has a stub tree, and the documents use a format made by `-ini`.
//
//   node web/test/conformance.mjs MODULE [WASI_JS]
//
// Node 22 or later (Node's own `node:wasi` does not run the module).
// Exits with 1 when a check fails.

import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const [modulePath, wasiPath = fileURLToPath(new URL('../wasi.js', import.meta.url))] =
  process.argv.slice(2);
if (!modulePath) {
  console.error('usage: node conformance.mjs MODULE [WASI_JS]');
  process.exit(2);
}
const { Exit, FileSystem, Wasi } = await import(wasiPath);
const module = await WebAssembly.compile(readFileSync(modulePath));

/// The known hosts: their argument lists, before the main file, and the
/// directory of the project. A flag that one of them passes and the
/// module rejects fails here (#102). The demo (web/worker.js) builds at
/// the root and sets no `PWD`; TeXCraft (`crates/compile/src/web_engine.rs`)
/// builds in the project's directory, which it gives as `PWD`.
const HOSTS = {
  demo: { args: ['--color=never', '--message-format=json', '--symbols', '-synctex=-1'], dir: '/' },
  texcraft: {
    args: ['--color=never', '--message-format=json', '--symbols', '-synctex=-1', '--shell-in-process'],
    dir: '/project',
  },
};

/// Output formats that run retex's Lua support code, and the extensions
/// of their files.
const EXPORTS = [['html', 'html'], ['epub', 'epub'], ['odt', 'odt'], ['markdown', 'md']];

/// The exit codes of `retex_resume` (ABI.md).
const STALE = 75;
const RERUN = 76;

/// The record schema version of `finished`.
const SCHEMA = 2;

const enc = new TextEncoder();
const dec = new TextDecoder();

/// A stub TeX Live under /usr/share/texlive (one of the places the module
/// looks): kpathsea's configuration and a LaTeX kernel file, which tell
/// the module a TeX Live is there. Nothing in it is read by the
/// documents.
function stubTree(fs) {
  const T = '/usr/share/texlive';
  fs.add(
    `${T}/texmf-dist/web2c/texmf.cnf`,
    enc.encode(
      'TEXMFROOT = /usr/share/texlive\nTEXMFDIST = $TEXMFROOT/texmf-dist\nTEXMF = $TEXMFDIST\n' +
        'TEXMFVAR = /cache/texmf-var\nTEXINPUTS = .;$TEXMF/tex//\nTEXFORMATS = .;$TEXMFVAR/web2c\n',
    ),
  );
  fs.add(`${T}/texmf-dist/tex/latex/base/latex.ltx`, enc.encode('\\def\\fmtversion{2025-11-01}\n'));
  fs.add(`${T}/release-texlive.txt`, enc.encode('TeX Live (https://tug.org/texlive) version 2025\n'));
}

/// The format: `\document` reads the auxiliary file, as LaTeX's
/// `\begin{document}` does. The module takes its snapshot at the top of
/// the main loop after `\document` is expanded, so the first command of
/// its expansion runs before the snapshot (`\relax`, as LaTeX's runs
/// assignments before it reads the file).
const FORMAT =
  "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6\n" +
  "\\directlua{tex.enableprimitives('', tex.extraprimitives())}\n" +
  '\\def\\document{\\relax\\openin1=\\jobname.aux \\ifeof1 \\else\\closein1 \\input\\jobname.aux \\fi}\n' +
  '\\dump\n';

/// A document of one page, a rule `width` points wide; `preamble`: a line
/// before `\document`. With `aux`, the page also writes `width` to the
/// auxiliary file, and shows the width the file had: a change of `width`
/// calls for another pass.
function document(width, { preamble = '', aux = false } = {}) {
  return (
    '\\outputmode=1\n' +
    preamble +
    '\\document\n' +
    (aux ? `\\immediate\\openout2=\\jobname.aux \\immediate\\write2{\\gdef\\noexpand\\last{${width}}}\n` : '') +
    `\\shipout\\hbox{\\vrule width ${width}pt height 10pt${aux ? ' \\vrule width \\ifdefined\\last\\last\\else 0\\fi pt height 5pt' : ''}}\n` +
    '\\csname end\\endcsname\n'
  );
}

/// A host: the module over one in-memory file system, as a page's
/// worker keeps it between builds.
class Host {
  constructor({ args, dir }) {
    this.args = args;
    this.dir = dir;
    this.fs = new FileSystem();
    this.fs.mkdirs('/cache');
    this.fs.mkdirs('/home');
    stubTree(this.fs);
    // The minimal environment: no PATH or RETEX_TL; PWD only for a
    // project that is not at the root.
    this.env = { HOME: '/home', RETEX_CACHE: '/cache', ...(dir === '/' ? {} : { PWD: dir }) };
    this.fs.mkdirs(dir);
    this.snapshot = null;
  }

  path(name) {
    return this.dir === '/' ? `/${name}` : `${this.dir}/${name}`;
  }

  write(name, text) {
    this.fs.add(this.path(name), enc.encode(text));
  }

  /// One run: from `_start`, or from `image` with `retex_resume`.
  async run(args, image = null) {
    let stdout = '';
    let stderr = '';
    let snapshots = 0;
    const wasi = new Wasi({
      fs: this.fs,
      args: ['retex', ...args],
      env: this.env,
      stdout: (b) => (stdout += dec.decode(b, { stream: true })),
      stderr: (b) => (stderr += dec.decode(b, { stream: true })),
    });
    let instance;
    const imports = wasi.imports();
    imports.retex = {
      snapshot: () => {
        snapshots++;
        this.snapshot = { image: new Uint8Array(instance.exports.memory.buffer).slice(), nextFd: wasi.nextFd };
      },
    };
    instance = await WebAssembly.instantiate(module, imports);
    let code;
    try {
      code = image ? wasi.resume(instance, image.image, image.nextFd) : wasi.start(instance);
    } catch (e) {
      code = e instanceof Exit ? e.code : `trap: ${e.stack ?? e}`;
    }
    return { code, stdout, stderr, snapshots };
  }

  /// A build as the demo's worker runs it: from the snapshot when there
  /// is one (again while it exits with RERUN), from the start when there
  /// is none or it is STALE. Returns the last run, with `resumes`: the
  /// exit codes of the resumed runs.
  async build(main) {
    const args = [...this.args, '-fmt=snap', main];
    const resumes = [];
    if (this.snapshot) {
      let r = await this.run(args, this.snapshot);
      resumes.push(r.code);
      for (let i = 0; r.code === RERUN && i < 10; i++) {
        r = await this.run(args, this.snapshot);
        resumes.push(r.code);
      }
      this.fs.remove('/.retex-resume');
      if (r.code !== STALE) return { ...r, resumes };
      this.snapshot = null;
    }
    return { ...(await this.run(args)), resumes };
  }

  read(name) {
    return this.fs.read(this.path(name));
  }
}

let failures = 0;
function check(what, ok, detail = '') {
  if (ok) {
    console.log(`ok    ${what}`);
  } else {
    failures++;
    console.log(`FAIL  ${what}${detail ? `\n      ${String(detail).split('\n').join('\n      ')}` : ''}`);
  }
}

/// The records of a run's stdout: every line a JSON object with a
/// `type`; `null` when one is not.
function records(stdout) {
  const out = [];
  for (const line of stdout.split('\n')) {
    if (!line) continue;
    try {
      const r = JSON.parse(line);
      if (typeof r?.type !== 'string') return null;
      out.push(r);
    } catch {
      return null;
    }
  }
  return out;
}

/// The widths (in big points) of the rules a PDF draws (`re` operators
/// of uncompressed content: the module writes small streams as they are).
function rules(pdf) {
  const text = new TextDecoder('latin1').decode(pdf);
  return [...text.matchAll(/[-\d.]+ [-\d.]+ ([\d.]+) [\d.]+ re/g)].map((m) => Math.round(Number(m[1])));
}

/// Checks a run that should have built `doc.pdf` with rules of `widths`.
function checkBuilt(host, name, r, widths) {
  check(`${name}: exit status 0`, r.code === 0, `${r.code}\n${r.stdout}${r.stderr}`);
  const recs = records(r.stdout);
  check(`${name}: stdout is JSON records`, recs !== null, r.stdout.slice(0, 500));
  const finished = recs?.filter((x) => x.type === 'finished') ?? [];
  check(`${name}: one finished record, status ok`, finished.length === 1 && finished[0].status === 'ok', JSON.stringify(finished));
  check(`${name}: record schema ${SCHEMA}`, finished[0]?.version === SCHEMA, JSON.stringify(finished[0]?.version));
  check(`${name}: finished is the last record`, recs?.at(-1)?.type === 'finished');
  // The documents are clean: a warning is a flag the module did not
  // take (it says "unrecognized option" and goes on, #102) or a fault.
  const noisy = recs?.filter((x) => x.type === 'diagnostic' && x.severity !== 'note') ?? [];
  check(`${name}: no warning or error`, noisy.length === 0, noisy.map((x) => x.message).join('\n'));
  // A flag the module does not take is said on stderr, as text, even
  // with JSON records; a clean build writes nothing there.
  check(`${name}: nothing on stderr`, r.stderr === '', r.stderr);
  const pdf = host.read('doc.pdf');
  check(`${name}: doc.pdf written`, pdf && dec.decode(pdf.subarray(0, 5)) === '%PDF-');
  if (pdf) {
    const got = rules(pdf);
    check(`${name}: the page's rules`, JSON.stringify(got) === JSON.stringify(widths), `${JSON.stringify(got)} for ${JSON.stringify(widths)}`);
  }
  const synctex = host.args.includes('-synctex=-1');
  check(`${name}: doc.synctex ${synctex ? 'written' : 'not written'}`, Boolean(host.read('doc.synctex')) === synctex);
}

const pt = (w) => Math.round((w * 72) / 72.27);

for (const [name, spec] of Object.entries(HOSTS)) {
  const host = new Host(spec);
  host.write('snap.ini', FORMAT);
  const fmt = await host.run(['-ini', '-interaction=nonstopmode', 'snap.ini']);
  check(`${name}: the format is made`, fmt.code === 0 && host.read('snap.fmt'), `${fmt.code}\n${fmt.stdout}${fmt.stderr}`);

  // The first build: from the start, a snapshot at `\document`.
  host.write('doc.tex', document(100));
  let r = await host.build('doc.tex');
  checkBuilt(host, `${name} first build`, r, [pt(100)]);
  check(`${name} first build: one snapshot`, r.snapshots === 1 && host.snapshot, r.snapshots);

  // An edit after `\document`: resumed from the snapshot.
  host.write('doc.tex', document(200));
  r = await host.build('doc.tex');
  checkBuilt(host, `${name} resumed build`, r, [pt(200)]);
  check(`${name} resumed build: resumed, exit 0`, JSON.stringify(r.resumes) === '[0]', JSON.stringify(r.resumes));
  check(`${name} resumed build: /.retex-resume removed by the host`, !host.fs.read('/.retex-resume'));

  // An edit before `\document`: the snapshot is stale (75), the build
  // runs from the start and takes a new one.
  host.write('doc.tex', document(300, { preamble: '\\def\\unused{}\n' }));
  r = await host.build('doc.tex');
  checkBuilt(host, `${name} preamble edit`, r, [pt(300)]);
  check(`${name} preamble edit: resume exits ${STALE}`, JSON.stringify(r.resumes) === `[${STALE}]`, JSON.stringify(r.resumes));
  check(`${name} preamble edit: a new snapshot`, r.snapshots === 1, r.snapshots);

  // A document whose auxiliary file changes: the resumed pass calls for
  // another (76), which reads the new file.
  host.write('doc.tex', document(300, { preamble: '\\def\\unused{}\n', aux: true }));
  r = await host.build('doc.tex');
  host.write('doc.tex', document(400, { preamble: '\\def\\unused{}\n', aux: true }));
  r = await host.build('doc.tex');
  checkBuilt(host, `${name} another pass`, r, [pt(400), pt(400)]);
  check(`${name} another pass: resume exits ${RERUN}, then 0`, JSON.stringify(r.resumes) === `[${RERUN},0]`, JSON.stringify(r.resumes));
}

// The exports, each in a host of its own: the module writes its support
// code into the empty cache (#117). That code is written for LaTeX, which
// the stub tree lacks, so the build reports errors (exit status 1); it
// must still finish and write its file.
for (const [format, ext] of EXPORTS) {
  const name = `${format} from an empty cache`;
  const host = new Host(HOSTS.demo);
  host.write('snap.ini', FORMAT);
  await host.run(['-ini', '-interaction=nonstopmode', 'snap.ini']);
  host.write('doc.tex', document(100));
  const r = await host.run([...host.args, `--output-format=${format}`, '-fmt=snap', 'doc.tex']);
  const finished = records(r.stdout)?.at(-1)?.type === 'finished';
  check(`${name}: finished`, finished && (r.code === 0 || r.code === 1), `${r.code}\n${r.stderr}`);
  check(`${name}: doc.${ext} written`, host.read(`doc.${ext}`)?.length > 0);
}

console.log(failures ? `\n${failures} check(s) failed` : '\nall checks passed');
process.exit(failures ? 1 : 0);
