"""retex: compile LaTeX documents from Python.

retex is a TeX engine written in Rust, compatible with LuaLaTeX (its PDF
output is pixel-identical), that runs in this process: no TeX program is
started. It needs a TeX Live installation for the LaTeX packages and
fonts.

    >>> import retex
    >>> tex = retex.Retex()
    >>> doc = tex(r"\\documentclass{article}\\begin{document}Hello!\\end{document}")
    >>> pdf = doc.to_pdf()          # bytes
    >>> svg = doc.to_svg()          # str: every page, stacked
    >>> png = doc.to_png(0, dpi=150)  # bytes: page 0 (the first) as an image
    >>> a = doc.to_numpy()          # the same as a numpy array (H, W, 3)
    >>> doc.save("hello.odt")       # .pdf, .svg, .odt, .odp, .html, .epub, .md, .docx, .pptx

A build runs every pass the document needs (BibTeX, biber and makeindex
included). Its diagnostics are in ``doc.diagnostics`` (``doc.errors``,
``doc.warnings``); a build that writes no output raises ``RetexError``,
with the diagnostics and the log.
"""

from ._retex import Diagnostic, Document, Retex, RetexError, __version__

__all__ = ["Diagnostic", "Document", "Retex", "RetexError", "__version__", "compile"]


def compile(source: str, **options) -> Document:
    """Compiles the document ``source`` with ``Retex(**options)``."""
    return Retex(**options)(source)
