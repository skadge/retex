"""Documents and options: inputs, pictures, bibliographies, indexes,
passes, Lua, fonts, TikZ, MetaPost, Unicode, the options of Retex (run by
`cargo xtask python`, in `cargo xtask ci --full`)."""

import os
import pathlib
import shutil
import tempfile
import unittest

import retex
from support import article, kpsewhich, needs, needs_program, pdf_objects

BIB = r"""@book{knuth,
  author = {Donald E. Knuth},
  title = {The {\TeX}book},
  publisher = {Addison-Wesley},
  year = {1984},
}
@article{lamport,
  author = {Leslie Lamport},
  title = {A Document Preparation System},
  journal = {Some Journal},
  year = {1986},
}
"""


def png(name="example-image-a.png"):
    with open(kpsewhich(name), "rb") as f:
        return f.read()


class Sources(unittest.TestCase):
    def test_compile_and_call_agree(self):
        tex = retex.Retex(passes=1)
        src = article("Same either way.")
        self.assertEqual(tex.compile(src).to_markdown(), tex(src).to_markdown())

    def test_module_compile(self):
        doc = retex.compile(article("Module level."), passes=1, job_name="mod")
        self.assertIn("Module level. mod", retex.compile(article(r"Module level. \jobname"), passes=1, job_name="mod").to_markdown())
        self.assertEqual(doc.passes, 1)

    def test_compile_file_path_like(self):
        with tempfile.TemporaryDirectory() as d:
            p = pathlib.Path(d) / "main.tex"
            p.write_text(article(r"Job \jobname."))
            doc = retex.Retex(passes=1).compile_file(p)
            self.assertIn("Job main.", doc.to_markdown())
            # Relative to the current directory.
            cwd = os.getcwd()
            os.chdir(d)
            try:
                doc = retex.Retex(passes=1).compile_file("main.tex")
            finally:
                os.chdir(cwd)
            self.assertIn("Job main.", doc.to_markdown())

    def test_compile_file_job_name(self):
        with tempfile.TemporaryDirectory() as d:
            p = pathlib.Path(d) / "main.tex"
            p.write_text(article(r"Job \jobname."))
            doc = retex.Retex(passes=1, job_name="other").compile_file(p)
            self.assertIn("Job other.", doc.to_markdown())

    def test_compile_file_leaves_no_files(self):
        with tempfile.TemporaryDirectory() as d:
            p = pathlib.Path(d) / "main.tex"
            p.write_text(article(r"\section{S}\label{s}See \ref{s}.\tableofcontents"))
            retex.Retex().compile_file(p)
            self.assertEqual(os.listdir(d), ["main.tex"])

    def test_nested_inputs_next_to_file(self):
        with tempfile.TemporaryDirectory() as d:
            os.makedirs(os.path.join(d, "parts"))
            with open(os.path.join(d, "parts", "a.tex"), "w") as f:
                f.write(r"Part A. \input{parts/b}")
            with open(os.path.join(d, "parts", "b.tex"), "w") as f:
                f.write("Part B.")
            main = os.path.join(d, "main.tex")
            with open(main, "w") as f:
                f.write(article(r"\input{parts/a} \include{parts/c}"))
            with open(os.path.join(d, "parts", "c.tex"), "w") as f:
                f.write("Included C.")
            doc = retex.Retex().compile_file(main)
            self.assertEqual(doc.errors, [])
            md = doc.to_markdown()
            for words in ("Part A.", "Part B.", "Included C."):
                self.assertIn(words, md)

    def test_unicode_source(self):
        text = "Grüße, café, naïve, Œuvre, “quotes” — dash… ½ €"
        doc = retex.Retex(passes=1)(article(text))
        self.assertEqual(doc.errors, [])
        self.assertEqual(doc.warnings, [])
        md = doc.to_markdown()
        for word in ("Grüße", "café", "naïve", "Œuvre", "“quotes”", "—"):
            self.assertIn(word, md)
        self.assertIn("Grüße", doc.to_html())

    # Gap (the program's too): Latin Modern has no Greek, the characters
    # are dropped, and only the log says so ("Missing character"), not a
    # diagnostic.
    @unittest.expectedFailure
    def test_missing_glyphs_reported(self):
        doc = retex.Retex(passes=1)(article("Ελληνικά"))
        self.assertTrue(doc.diagnostics, "no diagnostic for the missing characters")

    @needs("fontspec.sty", "DejaVuSans.ttf")
    def test_unicode_scripts_with_fontspec(self):
        text = "Ελληνικά, кириллица, Grüße"
        doc = retex.Retex(passes=1)(article(text, r"\usepackage{fontspec}\setmainfont{DejaVuSans.ttf}"))
        self.assertEqual(doc.errors, [])
        md = doc.to_markdown()
        for word in ("Ελληνικά", "кириллица", "Grüße"):
            self.assertIn(word, md)
        self.assertIn("кириллица", doc.to_html())

    def test_unicode_file_names(self):
        doc = retex.Retex(passes=1, files={"partie-é.tex": "Accentué."})(article(r"\input{partie-é}"))
        self.assertIn("Accentué.", doc.to_markdown())


class Files(unittest.TestCase):
    def test_str_and_bytes(self):
        tex = retex.Retex(passes=1, files={"a.tex": "From str.", "b.tex": "From bytes.".encode()})
        md = tex(article(r"\input{a} \input{b}")).to_markdown()
        self.assertIn("From str. From bytes.", md)

    def test_subdirectories(self):
        tex = retex.Retex(passes=1, files={"sub/dir/deep.tex": "Deep."})
        self.assertIn("Deep.", tex(article(r"\input{sub/dir/deep}")).to_markdown())

    def test_package(self):
        sty = r"\ProvidesPackage{mine}\newcommand\mine{From my package.}"
        doc = retex.Retex(passes=1, files={"mine.sty": sty})(article(r"\mine", r"\usepackage{mine}"))
        self.assertEqual(doc.errors, [])
        self.assertIn("From my package.", doc.to_markdown())

    def test_bad_values(self):
        with self.assertRaises(TypeError):
            retex.Retex(files={"a.tex": 3})
        with self.assertRaises(TypeError):
            retex.Retex(files={3: "x"})
        with self.assertRaises(TypeError):
            retex.Retex(files=["a.tex"])

    def test_reused_configuration(self):
        tex = retex.Retex(passes=1, files={"v.tex": "Version one."})
        self.assertIn("Version one.", tex(article(r"\input{v}")).to_markdown())
        self.assertIn("Version one.", tex(article(r"\input{v} again")).to_markdown())

    # Bug: with working_dir (or compile_file), the build runs there, and
    # the files given are in the build's temporary directory, where TeX
    # does not look: \input{y} is not found.
    @unittest.expectedFailure
    def test_files_with_working_dir(self):
        with tempfile.TemporaryDirectory() as d:
            with open(os.path.join(d, "x.tex"), "w") as f:
                f.write("From the working directory.")
            tex = retex.Retex(passes=1, working_dir=d, files={"y.tex": "From files."})
            md = tex(article(r"\input{x} \input{y}")).to_markdown()
            self.assertIn("From the working directory. From files.", md)


@needs("graphicx.sty", "example-image-a.png")
class Pictures(unittest.TestCase):
    def test_png_from_files(self):
        doc = retex.Retex(passes=1, files={"logo.png": png()})(
            article(r"\includegraphics[width=2cm]{logo}", r"\usepackage{graphicx}")
        )
        self.assertEqual(doc.errors, [])
        self.assertIn(b"/Subtype /Image", pdf_objects(doc.to_pdf()).replace(b"/Subtype/Image", b"/Subtype /Image"))

    def test_png_from_files_in_markdown(self):
        doc = retex.Retex(passes=1, files={"logo.png": png()})(
            article(r"\includegraphics[width=2cm]{logo}", r"\usepackage{graphicx}")
        )
        _, files = doc.markdown()
        self.assertEqual(len(files), 1)

    def test_png_in_working_dir(self):
        with tempfile.TemporaryDirectory() as d:
            shutil.copy(kpsewhich("example-image-a.png"), os.path.join(d, "pic.png"))
            doc = retex.Retex(passes=1, working_dir=d)(article(r"\includegraphics[width=2cm]{pic}", r"\usepackage{graphicx}"))
            self.assertEqual(doc.errors, [])
            self.assertEqual(len(doc.markdown()[1]), 1)

    @needs("example-image.jpg")
    def test_jpeg_next_to_file(self):
        with tempfile.TemporaryDirectory() as d:
            shutil.copy(kpsewhich("example-image.jpg"), os.path.join(d, "photo.jpg"))
            main = os.path.join(d, "main.tex")
            with open(main, "w") as f:
                f.write(article(r"\includegraphics[width=2cm]{photo}", r"\usepackage{graphicx}"))
            doc = retex.Retex(passes=1).compile_file(main)
            self.assertEqual(doc.errors, [])
            self.assertIn(b"/DCTDecode", doc.to_pdf())
            _, files = doc.markdown()
            self.assertEqual(len(files), 1)

    def test_missing_picture(self):
        try:
            doc = retex.Retex(passes=1)(article(r"\includegraphics{no-such-picture}", r"\usepackage{graphicx}"))
        except retex.RetexError as e:
            diags = e.diagnostics
        else:
            diags = doc.errors
        self.assertTrue(any("no-such-picture" in d.message for d in diags), diags)


class Passes(unittest.TestCase):
    TOC = article(
        r"""\tableofcontents
\section{One}\label{one}
See page~\pageref{two}.
\section{Two}\label{two}
See section~\ref{one}."""
    )

    def test_toc_and_refs_converge(self):
        doc = retex.Retex()(self.TOC)
        self.assertGreaterEqual(doc.passes, 2)
        self.assertLessEqual(doc.passes, 5)
        self.assertEqual(doc.warnings, [])
        md = doc.to_markdown()
        self.assertNotIn("??", md)
        self.assertIn("Contents", md)

    def test_one_pass(self):
        doc = retex.Retex(passes=1)(self.TOC)
        self.assertEqual(doc.passes, 1)
        self.assertTrue(any("undefined" in w.message.lower() for w in doc.warnings), doc.warnings)
        self.assertIn("??", doc.to_markdown())

    def test_limit(self):
        # A document that never settles: its .aux file changes at each pass.
        src = article(
            r"\makeatletter\immediate\write\@auxout{\gdef\string\runs{\the\numexpr\runs+1\relax}}\makeatother Runs \runs.",
            r"\providecommand\runs{0}",
        )
        doc = retex.Retex(passes=3)(src)
        self.assertEqual(doc.passes, 3)
        self.assertIn("Runs 2.", doc.to_markdown().replace("\n", " "))
        self.assertEqual(retex.Retex()(src).passes, 5)

    def test_settled_document(self):
        # The first pass writes the .aux file; the second finds it the same.
        self.assertEqual(retex.Retex()(article("No references.")).passes, 2)

    def test_bad_passes(self):
        with self.assertRaises(ValueError):
            retex.Retex(passes=0)
        with self.assertRaises((OverflowError, TypeError, ValueError)):
            retex.Retex(passes=-1)
        with self.assertRaises(TypeError):
            retex.Retex(passes="2")


@needs("plain.bst")
@needs_program("bibtex")
class BibTeX(unittest.TestCase):
    def test_in_process(self):
        doc = retex.Retex(files={"refs.bib": BIB})(
            article(r"Cite \cite{knuth} and \cite{lamport}.\bibliographystyle{plain}\bibliography{refs}")
        )
        self.assertEqual(doc.errors, [])
        self.assertEqual(doc.warnings, [])
        self.assertGreaterEqual(doc.passes, 3)
        md = doc.to_markdown()
        self.assertIn("Knuth", md)
        self.assertIn("Lamport", md)
        self.assertNotIn("?]", md)

    def test_missing_entry(self):
        doc = retex.Retex(files={"refs.bib": BIB})(
            article(r"\cite{knuth} \cite{ghost}\bibliographystyle{plain}\bibliography{refs}")
        )
        self.assertTrue(any("ghost" in d.message for d in doc.diagnostics), doc.diagnostics)


@needs("biblatex.sty")
class Biber(unittest.TestCase):
    def test_in_process(self):
        doc = retex.Retex(files={"refs.bib": BIB})(
            article(r"Cite \cite{knuth} and \cite{lamport}.\printbibliography", r"\usepackage{biblatex}\addbibresource{refs.bib}")
        )
        self.assertEqual(doc.errors, [])
        self.assertGreaterEqual(doc.passes, 2)
        md = doc.to_markdown()
        self.assertIn("Knuth", md)
        self.assertIn("Lamport", md)
        self.assertNotIn("[knuth]", md)

    def test_bib_in_working_dir(self):
        with tempfile.TemporaryDirectory() as d:
            with open(os.path.join(d, "refs.bib"), "w") as f:
                f.write(BIB)
            doc = retex.Retex(working_dir=d)(
                article(r"\cite{knuth}\printbibliography", r"\usepackage{biblatex}\addbibresource{refs.bib}")
            )
            self.assertEqual(doc.errors, [])
            self.assertIn("Knuth", doc.to_markdown())
            # The build's files are not left in the working directory.
            self.assertEqual(os.listdir(d), ["refs.bib"])


@needs("makeidx.sty")
class Index(unittest.TestCase):
    def test_makeindex(self):
        doc = retex.Retex()(
            article(r"Zebra\index{zebra} and aardvark\index{aardvark}.\printindex", r"\usepackage{makeidx}\makeindex")
        )
        self.assertEqual(doc.errors, [])
        self.assertEqual(doc.pages, 2)
        md = doc.to_markdown()
        self.assertIn("Index", md)
        self.assertLess(md.index("aardvark", md.index("Index")), md.index("zebra", md.index("Index")))


class Lua(unittest.TestCase):
    def test_directlua(self):
        doc = retex.Retex(passes=1)(article(r"\directlua{tex.sprint('Six times seven is ' .. 6 * 7 .. '.')}"))
        self.assertIn("Six times seven is 42.", doc.to_markdown())

    def test_luacode_environment(self):
        if kpsewhich("luacode.sty") is None:
            self.skipTest("no luacode")
        doc = retex.Retex(passes=1)(
            article("\\begin{luacode}\nfor i = 1, 3 do tex.sprint('L' .. i .. ' ') end\n\\end{luacode}", r"\usepackage{luacode}")
        )
        self.assertIn("L1 L2 L3", doc.to_markdown())

    def test_lua_state_is_fresh(self):
        tex = retex.Retex(passes=1)
        tex(article(r"\directlua{retex_test_global = 'leaked'} Text."))
        md = tex(article(r"\directlua{tex.sprint(tostring(retex_test_global))}")).to_markdown()
        self.assertIn("nil", md)



@needs("shellesc.sty")
class ShellEscape(unittest.TestCase):
    # LuaTeX has no \write18: shellesc's \ShellEscape (os.execute).
    SRC = article(
        r"\ShellEscape{echo Shelled > shelled.tex}\IfFileExists{shelled.tex}{\input{shelled}}{Not shelled.}",
        r"\usepackage{shellesc}",
    )

    @unittest.skipUnless(os.name == "posix", "a POSIX shell")
    def test_on(self):
        self.assertIn("Shelled", retex.Retex(passes=1, shell_escape=True)(self.SRC).to_markdown())

    def test_off(self):
        self.assertIn("Not shelled.", retex.Retex(passes=1)(self.SRC).to_markdown())


class Options(unittest.TestCase):
    def test_repr(self):
        self.assertEqual(repr(retex.Retex()), "Retex()")
        r = repr(retex.Retex(passes=2, shell_escape=True, accessible=True, working_dir="/w", job_name="j", keep_files="k"))
        self.assertEqual(
            r, "Retex(passes=2, shell_escape=True, accessible=True, working_dir='/w', job_name='j', keep_files='k')"
        )
        # The names of the files, not their contents.
        r = repr(retex.Retex(files={"big.png": b"x" * 100000, "a.tex": "y"}))
        self.assertEqual(r, "Retex(files=['big.png', 'a.tex'])")

    def test_job_name(self):
        doc = retex.Retex(passes=1, job_name="custom")(article(r"\jobname"))
        self.assertIn("custom", doc.to_markdown())

    def test_job_name_default(self):
        self.assertIn("document", retex.Retex(passes=1)(article(r"\jobname")).to_markdown())

    def test_keep_files(self):
        with tempfile.TemporaryDirectory() as d:
            keep = os.path.join(d, "build")
            doc = retex.Retex(keep_files=keep, job_name="kept")(article(r"\section{A}\label{a}\ref{a}"))
            names = set(os.listdir(keep))
            for name in ("kept.tex", "kept.aux", "kept.log", "kept.pdf"):
                self.assertIn(name, names)
            with open(os.path.join(keep, "kept.pdf"), "rb") as f:
                self.assertEqual(f.read(), doc.to_pdf())

    def test_keep_files_path_like(self):
        with tempfile.TemporaryDirectory() as d:
            keep = pathlib.Path(d) / "a" / "b"
            retex.Retex(passes=1, keep_files=keep)(article("x"))
            self.assertTrue((keep / "document.pdf").is_file())

    def test_working_dir_path_like(self):
        with tempfile.TemporaryDirectory() as d:
            (pathlib.Path(d) / "p.tex").write_text("From a path.")
            doc = retex.Retex(passes=1, working_dir=pathlib.Path(d))(article(r"\input{p}"))
            self.assertIn("From a path.", doc.to_markdown())

    def test_working_dir_missing(self):
        with tempfile.TemporaryDirectory() as d:
            with self.assertRaises(OSError):
                retex.Retex(passes=1, working_dir=os.path.join(d, "absent"))(article("x"))

    def test_positional_arguments_refused(self):
        with self.assertRaises(TypeError):
            retex.Retex(2)

    def test_unknown_option(self):
        with self.assertRaises(TypeError):
            retex.Retex(timeout=3)


@needs("fontspec.sty", "texgyrepagella-regular.otf")
class Fonts(unittest.TestCase):
    def test_opentype(self):
        doc = retex.Retex(passes=1)(
            article("Pagella ﬁne ligatures: office, ffi.", r"\usepackage{fontspec}\setmainfont{TeX Gyre Pagella}")
        )
        self.assertEqual(doc.errors, [])
        self.assertIn(b"Pagella", pdf_objects(doc.to_pdf()))
        self.assertIn("ligatures", doc.to_markdown())

    def test_font_file_by_name(self):
        doc = retex.Retex(passes=1)(
            article("By file name.", r"\usepackage{fontspec}\setmainfont{texgyrepagella-regular.otf}")
        )
        self.assertEqual(doc.errors, [])
        self.assertIn(b"Pagella", pdf_objects(doc.to_pdf()))

    def test_missing_font(self):
        try:
            doc = retex.Retex(passes=1)(article("x", r"\usepackage{fontspec}\setmainfont{No Such Font Whatsoever}"))
        except retex.RetexError as e:
            diags = e.diagnostics
        else:
            diags = doc.diagnostics
        self.assertTrue(any("No Such Font Whatsoever" in d.message for d in diags), diags)


@needs("tikz.sty")
class TikZ(unittest.TestCase):
    def test_picture(self):
        doc = retex.Retex(passes=1)(
            article(r"\begin{tikzpicture}\draw[red] (0,0) circle (1); \node at (0,0) {Inside};\end{tikzpicture}", r"\usepackage{tikz}")
        )
        self.assertEqual(doc.errors, [])
        svg = doc.to_svg()
        self.assertIn("<path", svg)
        md, files = doc.markdown()
        self.assertTrue(files or "Inside" in md)


@needs("luamplib.sty")
class MetaPost(unittest.TestCase):
    def test_luamplib(self):
        doc = retex.Retex(passes=1)(
            article(
                "\\begin{mplibcode}\nbeginfig(1); draw fullcircle scaled 2cm withcolor blue; endfig;\n\\end{mplibcode}",
                r"\usepackage{luamplib}",
            )
        )
        self.assertEqual(doc.errors, [])
        self.assertIn("<path", doc.to_svg())


@needs("beamer.cls")
class Beamer(unittest.TestCase):
    def test_slides(self):
        doc = retex.Retex()(
            "\\documentclass{beamer}\n\\begin{document}\n"
            "\\begin{frame}{First}One\\end{frame}\n\\begin{frame}{Second}Two\\end{frame}\n"
            "\\end{document}\n"
        )
        self.assertEqual(doc.errors, [])
        self.assertEqual(doc.pages, 2)
        from support import odf_check, xml_text

        content, _ = odf_check(self, doc.to_odp(), "application/vnd.oasis.opendocument.presentation")
        self.assertEqual(content.count("<draw:page "), 2)
        self.assertIn("Second", xml_text(content))


@needs("amsmath.sty")
class Mathematics(unittest.TestCase):
    def test_amsmath(self):
        doc = retex.Retex(passes=1)(
            article(r"\begin{align}a&=b+c\\ d&=\int_0^1 f(x)\,dx\end{align}", r"\usepackage{amsmath}")
        )
        self.assertEqual(doc.errors, [])
        self.assertEqual(doc.pages, 1)


class Robustness(unittest.TestCase):
    def test_empty_source(self):
        with self.assertRaises(retex.RetexError):
            retex.compile("", passes=1)

    def test_whitespace_source(self):
        with self.assertRaises(retex.RetexError):
            retex.compile("   \n\n", passes=1)

    def test_lualatex_format(self):
        # Documents are LaTeX documents (the lualatex format).
        with self.assertRaises(retex.RetexError) as cm:
            retex.compile("Plain \\TeX\\ text.\\bye\n", passes=1)
        self.assertIn("before \\begin{document}", str(cm.exception))

    def test_bytes_refused(self):
        with self.assertRaises(TypeError):
            retex.compile(article("x").encode())
        with self.assertRaises(TypeError):
            retex.Retex().compile(None)

    def test_nul_and_control_characters(self):
        doc = retex.Retex(passes=1)(article("a\x00b \x07c"))
        self.assertTrue(doc.to_pdf().startswith(b"%PDF"))

    def test_lone_surrogate_refused(self):
        with self.assertRaises(UnicodeEncodeError):
            retex.compile(article("\ud800"), passes=1)

    def test_large_document(self):
        para = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor. " * 8
        body = "\n".join(r"\section{S%d}%s" % (i, para) for i in range(400))
        doc = retex.Retex(passes=1)(article(body))
        self.assertEqual(doc.errors, [])
        self.assertGreater(doc.pages, 40)
        from support import pdf_page_count

        self.assertEqual(pdf_page_count(doc.to_pdf()), doc.pages)

    def test_deep_recursion(self):
        # TeX's recursion on its own large stack, not Python's thread's.
        doc = retex.Retex(passes=1)(article(r"\def\nest#1{\ifnum#1>0 {\expandafter\nest\expandafter{\the\numexpr#1-1}}\fi}\nest{3000}x"))
        self.assertTrue(doc.to_pdf().startswith(b"%PDF"))

    def test_infinite_loop_is_bounded(self):
        # No timeout option: a loop that grows the input stack ends with
        # TeX's capacity error, not a hang.
        with self.assertRaises(retex.RetexError) as cm:
            retex.compile(article(r"\def\a{\a x}\a"), passes=1)
        self.assertTrue(cm.exception.diagnostics)

    def test_cwd_unchanged_after_errors(self):
        cwd = os.getcwd()
        with self.assertRaises(retex.RetexError):
            retex.compile(article(r"\input{absent-file}"), passes=1)
        self.assertEqual(os.getcwd(), cwd)
        retex.compile(article(r"\oops x"), passes=1)
        self.assertEqual(os.getcwd(), cwd)
        with tempfile.TemporaryDirectory() as d:
            with self.assertRaises(OSError):
                retex.Retex(working_dir=os.path.join(d, "absent"))(article("x"))
        self.assertEqual(os.getcwd(), cwd)

    def test_no_temporary_files_left(self):
        tmp = tempfile.gettempdir()
        before = {n for n in os.listdir(tmp) if n.startswith("retex-%d-" % os.getpid())}
        retex.compile(article(r"\section{A}\label{a}\ref{a}"))
        with self.assertRaises(retex.RetexError):
            retex.compile(article(r"\input{absent-file}"), passes=1)
        after = {n for n in os.listdir(tmp) if n.startswith("retex-%d-" % os.getpid())}
        self.assertEqual(after - before, set())


if __name__ == "__main__":
    unittest.main()
