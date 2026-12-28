"""The output formats of a Document: PDF, SVG, ODT, ODP, HTML, EPUB, Markdown, DOCX,
and save() (run by `cargo xtask python`, in `cargo xtask ci --full`)."""

import io
import os
import re
import tempfile
import unittest
import xml.dom.minidom
import zipfile

import retex
from support import article, needs, odf_check, pdf_check, pdf_objects, pdf_page_count, xml_text

THREE_PAGES = article(
    r"""
\section{Alpha}\label{alpha}
First page text, see section~\ref{gamma}.
\newpage
\section{Beta}
Second page text with \emph{emphasis} and \textbf{bold}.
\begin{itemize}\item Apple\item Banana\end{itemize}
\newpage
\section{Gamma}\label{gamma}
Third page text. $x^2 + y^2 = z^2$
"""
)


class Pdf(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.doc = retex.Retex()(THREE_PAGES)

    def test_structure(self):
        pdf = self.doc.to_pdf()
        self.assertIsInstance(pdf, bytes)
        pdf_check(self, pdf)

    def test_page_count(self):
        self.assertEqual(self.doc.pages, 3)
        self.assertEqual(pdf_page_count(self.doc.to_pdf()), 3)

    def test_same_bytes_each_time(self):
        self.assertEqual(self.doc.to_pdf(), self.doc.to_pdf())

    def test_cross_reference_resolved(self):
        # The \ref needs a second pass, and resolves.
        self.assertEqual(self.doc.passes, 2)
        self.assertNotIn("??", self.doc.to_markdown())
        self.assertFalse(any("undefined" in w.message.lower() for w in self.doc.warnings))

    def test_repr(self):
        self.assertEqual(repr(self.doc), "<retex.Document: 3 pages, 0 errors>")
        one = retex.compile(article("x"), passes=1)
        self.assertEqual(repr(one), "<retex.Document: 1 page, 0 errors>")

    def test_seconds_and_log(self):
        self.assertGreater(self.doc.seconds, 0)
        self.assertLess(self.doc.seconds, 600)
        self.assertIn("Output written", self.doc.log)
        self.assertIn("(3 pages", self.doc.log)


class Svg(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.doc = retex.Retex()(THREE_PAGES)
        cls.svg = cls.doc.to_svg()

    def test_well_formed(self):
        self.assertIsInstance(self.svg, str)
        dom = xml.dom.minidom.parseString(self.svg.encode("utf-8"))
        self.assertEqual(dom.documentElement.tagName, "svg")
        self.assertEqual(dom.documentElement.getAttribute("xmlns"), "http://www.w3.org/2000/svg")

    def test_a_group_per_page(self):
        root = xml.dom.minidom.parseString(self.svg.encode("utf-8")).documentElement
        pages = [g for g in root.getElementsByTagName("g") if re.fullmatch(r"page\d+", g.getAttribute("id"))]
        self.assertEqual([g.getAttribute("id") for g in pages], ["page1", "page2", "page3"])
        self.assertEqual(len(root.getElementsByTagName("inkscape:page")), 3)

    # Bug: the pages are laid out side by side (Inkscape's pages), but the
    # SVG's viewBox is the first page's: a browser, or Jupyter through
    # _repr_svg_, shows page 1 only, while the documentation says "every
    # page, stacked".
    @unittest.expectedFailure
    def test_all_pages_in_view(self):
        root = xml.dom.minidom.parseString(self.svg.encode("utf-8")).documentElement
        _, _, w, h = (float(v) for v in root.getAttribute("viewBox").split())
        rects = [r for r in root.getElementsByTagName("rect") if r.getAttribute("fill") == "#ffffff"]
        self.assertEqual(len(rects), 3)
        for r in rects:
            self.assertLessEqual(float(r.getAttribute("x")) + float(r.getAttribute("width")), w + 0.01)
            self.assertLessEqual(float(r.getAttribute("y")) + float(r.getAttribute("height")), h + 0.01)

    def test_repr_svg(self):
        self.assertEqual(self.doc._repr_svg_(), self.svg)

    def test_draws_glyphs(self):
        self.assertTrue("<path" in self.svg or "<text" in self.svg or "<use" in self.svg)


class OpenDocument(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.doc = retex.Retex()(THREE_PAGES)

    def test_odt(self):
        data = self.doc.to_odt()
        self.assertIsInstance(data, bytes)
        content, _ = odf_check(self, data, "application/vnd.oasis.opendocument.text")
        text = xml_text(content)
        for words in ("First page text", "Second page text", "Third page text", "Apple", "Banana"):
            self.assertIn(words, text)
        self.assertIn("text:h", content)  # headings as headings

    def test_odp(self):
        data = self.doc.to_odp()
        content, _ = odf_check(self, data, "application/vnd.oasis.opendocument.presentation")
        self.assertEqual(content.count("<draw:page "), 3)
        self.assertIn("Third page text", xml_text(content))

    def test_same_bytes_each_time(self):
        self.assertEqual(self.doc.to_odt(), self.doc.to_odt())

    def test_docx(self):
        data = self.doc.to_docx()
        self.assertIsInstance(data, bytes)
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            self.assertEqual(z.namelist()[0], "[Content_Types].xml")
            document = z.read("word/document.xml").decode("utf-8")
        text = xml_text(document)
        for words in ("First page text", "Second page text", "Third page text", "Apple", "Banana"):
            self.assertIn(words, text)
        self.assertIn('<w:pStyle w:val="Heading1"/>', document)
        self.assertEqual(data, self.doc.to_docx())

    def test_epub(self):
        data = self.doc.to_epub()
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            first = z.infolist()[0]
            self.assertEqual((first.filename, first.compress_type), ("mimetype", zipfile.ZIP_STORED))
            self.assertEqual(z.read("mimetype"), b"application/epub+zip")
            texts = [n for n in z.namelist() if n.endswith(".xhtml") and "nav" not in n]
            text = " ".join(xml_text(z.read(n).decode("utf-8")) for n in texts)
        for words in ("First page text", "Second page text", "Third page text", "Apple", "Banana"):
            self.assertIn(words, text)
        self.assertEqual(data, self.doc.to_epub())

    def test_layout_and_css(self):
        def files(data):
            with zipfile.ZipFile(io.BytesIO(data)) as z:
                return z.namelist()

        fonts = lambda data: any(n.endswith(".woff") for n in files(data))
        self.assertFalse(fonts(self.doc.to_epub()))
        self.assertTrue(fonts(self.doc.to_epub(layout="accurate")))
        self.assertIn("EPUB/media/custom.css", files(self.doc.to_epub(css="p{color:green}")))
        self.assertIn("@font-face", self.doc.to_html())
        simple = self.doc.to_html(layout="simple", css="p{color:green}")
        self.assertNotIn("@font-face", simple)
        self.assertIn("p{color:green}", simple)
        with self.assertRaises(ValueError):
            self.doc.to_html(layout="exact")

    def test_page_references(self):
        doc = retex.compile(
            r"\documentclass{article}\begin{document}A\label{a}. See p.~\pageref{a}.\end{document}"
        )
        self.assertIn(">here</a>", doc.to_html(page_references="replace"))
        self.assertNotIn(">here</a>", doc.to_html())
        self.assertIn("See [here](#a)", doc.to_markdown())
        with self.assertRaises(ValueError):
            doc.to_epub(page_references="no")


class Html(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.doc = retex.Retex()(THREE_PAGES)
        cls.html = cls.doc.to_html()

    def test_document(self):
        self.assertIsInstance(self.html, str)
        self.assertTrue(self.html.lstrip().lower().startswith("<!doctype html"))
        self.assertIn("</html>", self.html)

    def test_text_and_structure(self):
        text = xml_text(self.html)
        for words in ("First page text", "Second page text", "Third page text", "Apple"):
            self.assertIn(words, text)
        self.assertRegex(self.html, r"<h[1-3][ >]")
        self.assertIn("<li", self.html)

    def test_self_contained(self):
        # One file: no links to other local files.
        for ref in re.findall(r'(?:src|href)="([^"#][^"]*)"', self.html):
            self.assertTrue(ref.startswith(("data:", "http:", "https:")), ref)


class Markdown(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.doc = retex.Retex()(THREE_PAGES)

    def test_text(self):
        md = self.doc.to_markdown()
        self.assertRegex(md, r"(?m)^#+ .*Alpha")
        self.assertRegex(md, r"(?m)^#+ .*Gamma")
        self.assertIn("First page text", md)
        self.assertIn("*emphasis*", md)
        self.assertIn("**bold**", md)
        self.assertRegex(md, r"(?m)^[-*] Apple")

    def test_markdown_and_to_markdown_agree(self):
        text, files = self.doc.markdown()
        self.assertEqual(text, self.doc.to_markdown())
        self.assertEqual(text, self.doc.to_markdown(media="media"))
        self.assertIsInstance(files, dict)

    def test_formula_is_a_picture(self):
        text, files = self.doc.markdown(media="eq")
        self.assertEqual(list(files), ["picture1.png"])
        self.assertTrue(files["picture1.png"].startswith(b"\x89PNG"))
        self.assertIn('<img src="eq/picture1.png" alt="x2+ y2= z2"', text)

    def test_reference_is_a_link(self):
        self.assertRegex(self.doc.to_markdown(), r"see section \[3\]\(#gamma\)")


@needs("graphicx.sty", "example-image-a.png")
class Pictures(unittest.TestCase):
    """A document with a picture: the Markdown refers to it under the
    media directory, HTML has it inside."""

    @classmethod
    def setUpClass(cls):
        cls.doc = retex.Retex()(
            article(r"Before.\par\includegraphics[width=3cm]{example-image-a.png}\par After.", r"\usepackage{graphicx}")
        )

    def test_markdown_media(self):
        text, files = self.doc.markdown(media="pics")
        self.assertEqual(len(files), 1, files.keys())
        name, data = next(iter(files.items()))
        self.assertIn("pics/" + name, text)
        self.assertTrue(data.startswith(b"\x89PNG") or data.startswith(b"\xff\xd8") or data.startswith(b"<svg"), data[:8])
        self.assertIn("media/" + name, self.doc.to_markdown())

    def test_html_inline(self):
        self.assertIn("data:image/", self.doc.to_html())

    def test_odt_has_picture(self):
        _, z = odf_check(self, self.doc.to_odt(), "application/vnd.oasis.opendocument.text")
        self.assertTrue(any(n.startswith("Pictures/") for n in z.namelist()), z.namelist())

    def test_save_md_writes_media(self):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "paper.md")
            self.doc.save(path)
            media = os.path.join(d, "paper_files")
            self.assertTrue(os.path.isdir(media))
            names = os.listdir(media)
            self.assertEqual(len(names), 1)
            with open(path, encoding="utf-8") as f:
                self.assertIn("paper_files/" + names[0], f.read())


class Save(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.doc = retex.Retex()(THREE_PAGES)

    def test_each_format(self):
        with tempfile.TemporaryDirectory() as d:
            expected = {
                "pdf": self.doc.to_pdf(),
                "svg": self.doc.to_svg().encode("utf-8"),
                "odt": self.doc.to_odt(),
                "odp": self.doc.to_odp(),
                "docx": self.doc.to_docx(),
                "pptx": self.doc.to_pptx(),
                "epub": self.doc.to_epub(),
                "html": self.doc.to_html().encode("utf-8"),
                "htm": self.doc.to_html().encode("utf-8"),
                "md": self.doc.to_markdown(media="out_files").encode("utf-8"),
            }
            for ext, data in expected.items():
                path = os.path.join(d, "out." + ext)
                self.doc.save(path)
                with open(path, "rb") as f:
                    self.assertEqual(f.read(), data, ext)
            # The formula, a picture, beside the Markdown.
            self.assertEqual(os.listdir(os.path.join(d, "out_files")), ["picture1.png"])
            with open(os.path.join(d, "out_files", "picture1.png"), "rb") as f:
                self.assertEqual(f.read(), self.doc.markdown()[1]["picture1.png"])

    def test_no_media_directory_without_pictures(self):
        doc = retex.Retex(passes=1)(article("Only text."))
        with tempfile.TemporaryDirectory() as d:
            doc.save(os.path.join(d, "t.md"))
            self.assertEqual(os.listdir(d), ["t.md"])

    def test_path_like_and_upper_case(self):
        import pathlib

        with tempfile.TemporaryDirectory() as d:
            p = pathlib.Path(d) / "OUT.PDF"
            self.doc.save(p)
            self.assertEqual(p.read_bytes(), self.doc.to_pdf())

    def test_unknown_extension(self):
        with tempfile.TemporaryDirectory() as d:
            for name in ("out.xlsx", "out", "out.tex", "out.pdf.bak"):
                path = os.path.join(d, name)
                with self.assertRaises(ValueError) as cm:
                    self.doc.save(path)
                self.assertIn("unknown format", str(cm.exception))
                self.assertFalse(os.path.exists(path))

    def test_unwritable_path(self):
        with tempfile.TemporaryDirectory() as d:
            with self.assertRaises(OSError):
                self.doc.save(os.path.join(d, "no", "such", "dir", "out.pdf"))


class Accessible(unittest.TestCase):
    def test_tagged_pdf(self):
        doc = retex.Retex(accessible=True)(article(r"\section{Tagged}Some text."))
        pdf = doc.to_pdf()
        pdf_check(self, pdf)
        self.assertTrue(pdf.startswith(b"%PDF-2.0"))
        objects = pdf_objects(pdf)
        self.assertTrue(b"/StructTreeRoot" in objects)
        self.assertTrue(b"/MarkInfo" in objects)
        # The accessibility checks: no title, here.
        self.assertTrue(any("title" in d.message for d in doc.diagnostics), doc.diagnostics)

    def test_own_metadata_kept(self):
        doc = retex.Retex(accessible=True)("\\DocumentMetadata{}\n" + article("Some text."))
        self.assertFalse(b"/StructTreeRoot" in pdf_objects(doc.to_pdf()))
        self.assertTrue(any("not tagged" in d.message for d in doc.diagnostics), doc.diagnostics)

    def test_untagged_by_default(self):
        doc = retex.Retex(passes=1)(article("Some text."))
        self.assertFalse(b"/StructTreeRoot" in pdf_objects(doc.to_pdf()))


if __name__ == "__main__":
    unittest.main()
