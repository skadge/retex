"""Diagnostics: errors, warnings, their fields, RetexError (run by
`cargo xtask python`, in `cargo xtask ci --full`)."""

import os
import subprocess
import sys
import tempfile
import unittest

import retex
from support import article

SEVERITIES = {"error", "warning", "note", "hint"}


def check_fields(test, d):
    """The types of a Diagnostic's fields."""
    test.assertIsInstance(d, retex.Diagnostic)
    test.assertIn(d.severity, SEVERITIES)
    test.assertIsInstance(d.message, str)
    test.assertTrue(d.message)
    for name in ("origin", "category", "file", "source"):
        v = getattr(d, name)
        test.assertTrue(v is None or isinstance(v, str), (name, v))
    for name in ("line", "column"):
        v = getattr(d, name)
        test.assertTrue(v is None or (isinstance(v, int) and v >= 1), (name, v))
    for name in ("notes", "help"):
        v = getattr(d, name)
        test.assertIsInstance(v, list)
        test.assertTrue(all(isinstance(s, str) for s in v))


class Errors(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.doc = retex.Retex(passes=1)(
            "\\documentclass{article}\n\\begin{document}\nGood line.\n\\oops x\nMore \\alsobad.\n\\end{document}\n"
        )

    def test_undefined_control_sequences(self):
        errors = self.doc.errors
        self.assertEqual(len(errors), 2, errors)
        first, second = errors
        self.assertEqual((first.severity, first.file, first.line), ("error", "document.tex", 4))
        self.assertIn("\\oops", first.message)
        self.assertEqual((second.file, second.line), ("document.tex", 5))
        self.assertIn("\\alsobad", second.message)

    def test_fields(self):
        for d in self.doc.diagnostics:
            check_fields(self, d)
        e = self.doc.errors[0]
        self.assertIsNone(e.origin)  # TeX's own error
        self.assertIsNotNone(e.source)
        self.assertIn("\\oops", e.source)
        self.assertIsNotNone(e.column)

    def test_output_still_written(self):
        self.assertTrue(self.doc.to_pdf().startswith(b"%PDF"))
        self.assertEqual(self.doc.pages, 1)
        self.assertIn("Good line.", self.doc.to_markdown())

    def test_errors_and_warnings_partition(self):
        diags = self.doc.diagnostics
        self.assertEqual(len([d for d in diags if d.severity == "error"]), len(self.doc.errors))
        self.assertEqual(len([d for d in diags if d.severity == "warning"]), len(self.doc.warnings))
        self.assertTrue(all(d.severity == "warning" for d in self.doc.warnings))

    def test_str_and_repr(self):
        e = self.doc.errors[0]
        self.assertTrue(str(e).startswith("document.tex:4: error: "), str(e))
        r = repr(e)
        self.assertTrue(r.startswith("Diagnostic(severity='error', message="), r)
        self.assertTrue(r.endswith("file='document.tex', line=4)"), r)

    def test_repr_counts_errors(self):
        self.assertEqual(repr(self.doc), "<retex.Document: 1 page, 2 errors>")

    def test_frozen(self):
        e = self.doc.errors[0]
        with self.assertRaises(AttributeError):
            e.line = 7
        with self.assertRaises(AttributeError):
            self.doc.pages = 7


class Warnings(unittest.TestCase):
    def test_undefined_reference(self):
        doc = retex.Retex(passes=1)(article(r"See \ref{nowhere} and \cite{nobody}."))
        self.assertEqual(doc.errors, [])
        self.assertEqual(len(doc.warnings), 2, doc.warnings)
        ref, cite = doc.warnings
        for w in doc.warnings:
            check_fields(self, w)
            self.assertEqual((w.file, w.line), ("document.tex", 4))
            self.assertIn(r"\ref{nowhere}", w.source)
            self.assertTrue(w.notes)
            self.assertTrue(w.help)
        self.assertEqual((ref.category, cite.category), ("references", "citations"))
        self.assertIn("nowhere", ref.message)
        self.assertTrue(5 <= ref.column <= 17, ref.column)  # in \ref{nowhere}
        self.assertIn("nobody", cite.message)
        self.assertTrue(23 <= cite.column <= 35, cite.column)  # in \cite{nobody}

    def test_overfull_box(self):
        doc = retex.Retex(passes=1)(article(r"\hbox to 1cm{Much too much text for one centimetre}"))
        self.assertEqual(len(doc.warnings), 1, doc.diagnostics)
        w = doc.warnings[0]
        self.assertIn("margin", w.message)
        self.assertEqual(w.category, "layout")
        self.assertEqual((w.file, w.line), ("document.tex", 4))

    def test_package_warning(self):
        doc = retex.Retex(passes=1)(
            article("x", r"\makeatletter\PackageWarning{mypkg}{Something odd}\makeatother")
        )
        w = [w for w in doc.warnings if "Something odd" in w.message]
        self.assertEqual(len(w), 1, doc.warnings)
        self.assertEqual(w[0].origin, "Package mypkg")
        self.assertEqual(w[0].file, "document.tex")
        self.assertEqual(w[0].line, 2)

    def test_clean_document(self):
        doc = retex.Retex()(article("Nothing to say."))
        self.assertEqual(doc.errors, [])
        self.assertEqual(doc.warnings, [])


class FileNames(unittest.TestCase):
    """Diagnostics name the build's own files by their names, and other
    files by their paths."""

    def test_error_in_given_file(self):
        doc = retex.Retex(passes=1, files={"chapters/one.tex": "Fine.\n\nBroken \\nosuchmacro.\n"})(
            article(r"\input{chapters/one}")
        )
        self.assertEqual(len(doc.errors), 1, doc.errors)
        e = doc.errors[0]
        self.assertEqual((e.file, e.line), ("chapters/one.tex", 3))

    def test_error_with_job_name(self):
        doc = retex.Retex(passes=1, job_name="paper")("\\documentclass{article}\\begin{document}\n\\bad x\n\\end{document}")
        self.assertEqual((doc.errors[0].file, doc.errors[0].line), ("paper.tex", 2))

    def test_error_in_document_file(self):
        with tempfile.TemporaryDirectory() as d:
            main = os.path.join(d, "thesis.tex")
            with open(main, "w") as f:
                f.write("\\documentclass{article}\n\\begin{document}\n\n\\wrong x\n\\end{document}\n")
            doc = retex.Retex(passes=1).compile_file(main)
            e = doc.errors[0]
            self.assertEqual(e.line, 4)
            self.assertIsNotNone(e.file)
            self.assertTrue(e.file.endswith("thesis.tex"), e.file)
            self.assertIn("thesis.tex:4: error:", str(e))


class Failures(unittest.TestCase):
    """Builds that write no output raise RetexError."""

    def assertFails(self, source, **options):
        with self.assertRaises(retex.RetexError) as cm:
            retex.compile(source, **options)
        e = cm.exception
        self.assertIsInstance(e, Exception)
        self.assertIsInstance(e.diagnostics, list)
        self.assertIsInstance(e.log, str)
        for d in e.diagnostics:
            check_fields(self, d)
        self.assertTrue(str(e).startswith("the build failed"), str(e))
        return e

    def test_missing_file(self):
        e = self.assertFails(article(r"\input{no-such-file-anywhere}"), passes=1)
        d = [d for d in e.diagnostics if "no-such-file-anywhere" in d.message]
        self.assertTrue(d, e.diagnostics)
        self.assertEqual(d[0].severity, "error")
        self.assertEqual(d[0].file, "document.tex")
        self.assertIn("no-such-file-anywhere", str(e))

    def test_missing_class(self):
        e = self.assertFails("\\documentclass{nosuchclassatall}\n\\begin{document}x\\end{document}\n", passes=1)
        self.assertIn("nosuchclassatall", " ".join(d.message for d in e.diagnostics))

    def test_no_pages(self):
        e = self.assertFails(article(""), passes=1)
        self.assertIn("no pages of output", e.log.lower())
        self.assertEqual(str(e), "the build failed and wrote no output")

    def test_fatal_lua_error(self):
        # A Lua error is a TeX error: the build goes on.
        doc = retex.Retex(passes=1)(article(r"Before. \directlua{error('lua says no')} After."))
        self.assertEqual(len(doc.errors), 1, doc.errors)
        self.assertIn("lua says no", doc.errors[0].message)
        self.assertEqual(doc.errors[0].line, 4)
        self.assertIn("After.", doc.to_markdown())

    # Lua's os.exit stops the build with RetexError, not the Python
    # process. In a child process, so that the suite survives a regression.
    def test_lua_os_exit(self):
        code = (
            "import retex\n"
            "try:\n"
            "    retex.compile(%r, passes=1)\n"
            "except retex.RetexError:\n"
            "    print('raised')\n"
            "print('survived')\n" % article(r"\directlua{os.exit(3)}")
        )
        with tempfile.TemporaryDirectory() as tmp:
            # The build's temporary directory in it: a process that exits
            # in the middle of a build does not remove it.
            env = dict(os.environ, TMPDIR=tmp, TEMP=tmp, TMP=tmp)
            r = subprocess.run([sys.executable, "-c", code], capture_output=True, text=True, timeout=300, env=env)
        self.assertIn("raised\nsurvived", r.stdout, "exit status %d: %s" % (r.returncode, r.stderr))

    def test_emergency_stop(self):
        e = self.assertFails(article(r"\csname"), passes=1)
        self.assertTrue(e.diagnostics)

    def test_end_of_file_before_end_document(self):
        e = self.assertFails("\\documentclass{article}\\begin{document}\\begin{itemize}\\item x\n", passes=1)
        self.assertIn("Emergency stop", str(e))

    def test_compile_file_missing(self):
        with tempfile.TemporaryDirectory() as d:
            with self.assertRaises(OSError) as cm:
                retex.Retex().compile_file(os.path.join(d, "absent.tex"))
            self.assertIn("absent.tex", str(cm.exception))
            self.assertNotIsInstance(cm.exception, retex.RetexError)

    def test_exception_hierarchy(self):
        self.assertTrue(issubclass(retex.RetexError, Exception))
        self.assertEqual(retex.RetexError.__module__, "retex")


if __name__ == "__main__":
    unittest.main()
