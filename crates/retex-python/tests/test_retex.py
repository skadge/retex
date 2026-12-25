"""Tests of the retex Python package (run with the wheel installed:
``python -m unittest discover -s tests``)."""

import os
import tempfile
import threading
import unittest

import retex

HELLO = r"""\documentclass{article}
\begin{document}
\section{Greeting}
Hello from Python! See section~\ref{s}.
\section{Second}\label{s}
\end{document}
"""


class Prepare(unittest.TestCase):
    def test_prepare_then_compile(self):
        tex = retex.Retex()
        self.assertIsNone(tex.prepare())
        self.assertEqual(tex(HELLO).pages, 1)


class Formats(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.doc = retex.Retex()(HELLO)

    def test_pdf(self):
        self.assertTrue(self.doc.to_pdf().startswith(b"%PDF-"))
        self.assertEqual(self.doc.pages, 1)
        self.assertEqual(self.doc.passes, 2)
        self.assertEqual(self.doc.errors, [])
        self.assertIn("Output written", self.doc.log)

    def test_svg(self):
        self.assertIn("<svg", self.doc.to_svg())
        self.assertEqual(self.doc._repr_svg_(), self.doc.to_svg())

    def test_opendocument(self):
        self.assertTrue(self.doc.to_odt().startswith(b"PK"))
        self.assertTrue(self.doc.to_odp().startswith(b"PK"))

    def test_html_and_markdown(self):
        self.assertIn("Hello from Python!", self.doc.to_html())
        md = self.doc.to_markdown()
        self.assertIn("Hello from Python! See section [2](#s).", md)
        text, files = self.doc.markdown(media="pics")
        self.assertEqual(text, md)
        self.assertEqual(files, {})

    def test_save(self):
        with tempfile.TemporaryDirectory() as d:
            for ext in ("pdf", "svg", "odt", "odp", "html", "epub", "md", "docx", "pptx"):
                path = os.path.join(d, "out." + ext)
                self.doc.save(path)
                self.assertGreater(os.path.getsize(path), 0, ext)
            with self.assertRaises(ValueError):
                self.doc.save(os.path.join(d, "out.rtf"))


class Builds(unittest.TestCase):
    def test_errors_are_diagnostics(self):
        doc = retex.Retex()("\\documentclass{article}\n\\begin{document}\n\\oops x\n\\end{document}\n")
        self.assertEqual(len(doc.errors), 1)
        e = doc.errors[0]
        self.assertEqual((e.severity, e.file, e.line), ("error", "document.tex", 3))
        self.assertIn("\\oops", e.message)
        self.assertIn("document.tex:3: error:", str(e))

    def test_no_output_raises(self):
        with self.assertRaises(retex.RetexError) as cm:
            retex.compile("\\documentclass{article}\n\\input{missing-file}\n", passes=1)
        self.assertTrue(any("missing-file" in d.message for d in cm.exception.diagnostics))
        self.assertIsInstance(cm.exception.log, str)

    def test_files_and_job_name(self):
        tex = retex.Retex(passes=1, job_name="report", files={"part.tex": "From a given file.", "data.txt": b"raw"})
        doc = tex(r"\documentclass{article}\begin{document}\input{part} \jobname\end{document}")
        self.assertIn("From a given file. report", doc.to_markdown())

    def test_compile_file_and_working_dir(self):
        with tempfile.TemporaryDirectory() as d:
            with open(os.path.join(d, "part.tex"), "w") as f:
                f.write("Next to the main file.")
            main = os.path.join(d, "main.tex")
            with open(main, "w") as f:
                f.write(r"\documentclass{article}\begin{document}\input{part}\end{document}")
            cwd = os.getcwd()
            self.assertIn("Next to the main file.", retex.Retex(passes=1).compile_file(main).to_markdown())
            self.assertEqual(os.getcwd(), cwd)
            doc = retex.Retex(passes=1, working_dir=d)(r"\documentclass{article}\begin{document}\input{part}\end{document}")
            self.assertIn("Next to the main file.", doc.to_markdown())

    def test_threads(self):
        results = []

        def work(i):
            doc = retex.Retex(passes=1)(r"\documentclass{article}\begin{document}Thread %d\end{document}" % i)
            results.append(doc.to_markdown().strip())

        threads = [threading.Thread(target=work, args=(i,)) for i in range(4)]
        for t in threads:
            t.start()
        for t in threads:
            t.join()
        self.assertEqual(sorted(results), ["Thread %d" % i for i in range(4)])

    def test_bad_options(self):
        with self.assertRaises(ValueError):
            retex.Retex(passes=0)
        with self.assertRaises(TypeError):
            retex.Retex(nonsense=1)


if __name__ == "__main__":
    unittest.main()
