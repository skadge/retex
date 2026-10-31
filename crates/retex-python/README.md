# retex for Python

Compile LaTeX documents from Python, to PDF, SVG, ODT, ODP, HTML and
Markdown, with [retex](https://gitlab.com/severin-lemaignan/retex), a
TeX engine written in Rust whose output is pixel-identical to LuaLaTeX's.
retex runs in the Python process: no TeX program is started.

```python
import retex

tex = retex.Retex()
doc = tex(r"""
\documentclass{article}
\begin{document}
Hello, \LaTeX{} from Python! $e^{i\pi} + 1 = 0$
\end{document}
""")

pdf = doc.to_pdf()        # bytes
svg = doc.to_svg()        # str: every page, stacked
odt = doc.to_odt()        # bytes
html = doc.to_html()      # str: one file, fonts and pictures in it
md = doc.to_markdown()    # str
doc.save("hello.pdf")     # or .svg, .odt, .odp, .html, .md
```

A build runs every pass the document needs, BibTeX, biber and makeindex
included. What it reported is in `doc.diagnostics`, `doc.errors` and
`doc.warnings`; a build that writes no output raises `retex.RetexError`,
whose `diagnostics` and `log` say why. In Jupyter, a document shows as
its pages (an SVG image; front ends that take PNG images show the first
page at 96 dpi).

Pages as images, drawn in the process (from the page's SVG, with
[resvg](https://github.com/linebender/resvg)):

```python
png = doc.to_png()                 # bytes: the first page at 150 dpi
a = doc.to_numpy(page=0, dpi=300)  # numpy array, uint8, (height, width, 3)
a = doc.to_numpy(alpha=True)       # (height, width, 4), transparent background
pages = doc.to_numpy(page=None)    # a list, one array per page
im = doc.to_pil(crop=True)         # a PIL image, cut down to the ink
```

Pages are numbered from 0 (negative numbers count from the end).
`crop=True` keeps what the page paints, with a margin of 2 points: for
a formula, with `\pagestyle{empty}` or the `standalone` class so that
the page number is not part of it. numpy and Pillow are needed only by
`to_numpy` and `to_pil`. JPEG images are not drawn yet.

Options, all keyword arguments of `Retex`:

| option | meaning |
|---|---|
| `passes` | at most this many passes (default 5; 1 runs TeX once) |
| `shell_escape` | let `\write18` run programs (default `False`) |
| `accessible` | tagged PDF, checked for accessibility (PDF/UA-2) |
| `working_dir` | where the document's own files (pictures, `.bib`) are |
| `job_name` | the job name (default `document`) |
| `files` | `{name: str or bytes}`: files the document reads |
| `keep_files` | keep the build's files (log, `.aux`) in this directory |

`Retex.compile_file(path)` compiles a `.tex` file, its directory being
the working directory.

retex needs a TeX Live installation (2025 or 2026) for the LaTeX
packages and fonts. Builds release the GIL; they run one at a time in a
process, and change the current directory while they run.

Build the wheel with [maturin](https://www.maturin.rs/): `maturin build
--release` in this directory; `cargo xtask python` builds it and runs
`tests/`. For PyPI, a manylinux wheel: `maturin build --release --zig
--compatibility manylinux_2_28` (with [zig](https://ziglang.org/) on
`PATH`).
