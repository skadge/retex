"""The type stubs (`_retex.pyi`) against the module at run time (run by
`cargo xtask python`, in `cargo xtask ci --full`)."""

import ast
import inspect
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

import retex
from retex import _retex
from support import article

STUB = os.path.join(os.path.dirname(retex.__file__), "_retex.pyi")


def stub_tree():
    with open(STUB, encoding="utf-8") as f:
        return ast.parse(f.read())


def stub_classes():
    """{class name: {member name: ast node}} of the stub."""
    out = {}
    for node in stub_tree().body:
        if isinstance(node, ast.ClassDef):
            members = {}
            for item in node.body:
                if isinstance(item, ast.AnnAssign):
                    members[item.target.id] = item
                elif isinstance(item, ast.FunctionDef):
                    members[item.name] = item
            out[node.name] = members
    return out


class Stubs(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.classes = stub_classes()
        cls.doc = retex.compile(article("Stub check."), passes=1)
        cls.diagnostic = retex.compile(article(r"\oops x"), passes=1).errors[0]
        try:
            retex.compile(article(r"\input{absent}"), passes=1)
        except retex.RetexError as e:
            cls.error = e

    def test_installed(self):
        self.assertTrue(os.path.isfile(STUB), STUB)
        self.assertTrue(os.path.isfile(os.path.join(os.path.dirname(retex.__file__), "py.typed")))

    def test_module_names(self):
        tree = stub_tree()
        names = {n.target.id for n in tree.body if isinstance(n, ast.AnnAssign)}
        names |= {n.name for n in tree.body if isinstance(n, (ast.ClassDef, ast.FunctionDef))}
        runtime = {n for n in dir(_retex) if not n.startswith("_")} | {"__version__"}
        self.assertEqual(names, runtime)
        self.assertEqual(set(retex.__all__) - {"compile"}, names)
        self.assertIsInstance(retex.__version__, str)
        self.assertRegex(retex.__version__, r"^\d+\.\d+\.\d+")

    def check_members(self, cls_name, obj, runtime_cls):
        for name, node in self.classes[cls_name].items():
            if name == "__init__":
                continue
            self.assertTrue(hasattr(obj, name), "%s.%s" % (cls_name, name))
            if isinstance(node, ast.FunctionDef):
                self.assertTrue(callable(getattr(obj, name)), name)
        # And the other way: every public member of the runtime class is in
        # the stub.
        public = {n for n in dir(runtime_cls) if not n.startswith("_")}
        public -= set(dir(Exception)) if issubclass(runtime_cls, BaseException) else set()
        self.assertEqual(public - set(self.classes[cls_name]), set(), cls_name)

    def test_document(self):
        self.check_members("Document", self.doc, retex.Document)

    def test_diagnostic(self):
        self.check_members("Diagnostic", self.diagnostic, retex.Diagnostic)

    def test_retex(self):
        self.check_members("Retex", retex.Retex(), retex.Retex)

    def test_retex_error(self):
        self.check_members("RetexError", self.error, retex.RetexError)

    def annotation(self, cls_name, member):
        return ast.unparse(self.classes[cls_name][member].annotation)

    def check_value(self, annotation, value, where):
        simple = {"str": str, "int": int, "float": float, "bytes": bytes, "bool": bool}
        if annotation in simple:
            self.assertIsInstance(value, simple[annotation], where)
            if annotation == "int":
                self.assertNotIsInstance(value, bool, where)
        elif annotation.startswith("Optional["):
            if value is not None:
                self.check_value(annotation[len("Optional["):-1], value, where)
        elif annotation.startswith("list["):
            self.assertIsInstance(value, list, where)
            for v in value:
                self.check_value(annotation[len("list["):-1], v, where)
        elif annotation in ("Diagnostic", "Document"):
            self.assertIsInstance(value, getattr(retex, annotation), where)
        else:
            self.fail("%s: annotation %s not checked" % (where, annotation))

    def test_attribute_types(self):
        cases = [("Document", self.doc), ("Diagnostic", self.diagnostic), ("RetexError", self.error)]
        for cls_name, obj in cases:
            for name, node in self.classes[cls_name].items():
                if isinstance(node, ast.AnnAssign):
                    self.check_value(self.annotation(cls_name, name), getattr(obj, name), cls_name + "." + name)

    def test_return_types(self):
        doc = self.doc
        self.assertIsInstance(doc.to_pdf(), bytes)
        self.assertIsInstance(doc.to_svg(), str)
        self.assertIsInstance(doc.to_odt(), bytes)
        self.assertIsInstance(doc.to_odp(), bytes)
        self.assertIsInstance(doc.to_docx(), bytes)
        self.assertIsInstance(doc.to_pptx(), bytes)
        self.assertIsInstance(doc.to_html(), str)
        self.assertIsInstance(doc.to_epub(), bytes)
        self.assertIsInstance(doc.to_markdown(), str)
        self.assertIsInstance(doc.to_png(dpi=20), bytes)
        self.assertIsInstance(doc.to_png(None, dpi=20), list)
        text, files = doc.markdown()
        self.assertIsInstance(text, str)
        self.assertIsInstance(files, dict)
        with tempfile.TemporaryDirectory() as d:
            self.assertIsNone(doc.save(os.path.join(d, "a.pdf")))
        self.assertIsInstance(retex.Retex(passes=1).compile(article("x")), retex.Document)
        self.assertIsInstance(retex.compile(article("x"), passes=1), retex.Document)

    def test_signatures(self):
        # The stub's parameter names and defaults are the run time's.
        stub = self.classes["Retex"]["__init__"]
        kwonly = [a.arg for a in stub.args.kwonlyargs]
        defaults = [ast.literal_eval(d) for d in stub.args.kw_defaults]
        self.assertEqual(stub.args.args[0].arg, "self")
        self.assertEqual(len(stub.args.args), 1)  # keyword-only
        # Every stub keyword is accepted, with its default.
        retex.Retex(**dict(zip(kwonly, defaults)))
        self.assertEqual(
            kwonly,
            [
                "passes",
                "shell_escape",
                "accessible",
                "working_dir",
                "job_name",
                "files",
                "keep_files",
                "texlive",
                "downloads",
                "bundle",
                "shell",
                "texinputs",
            ],
        )
        for cls_name, cls in (("Document", retex.Document), ("Retex", retex.Retex)):
            for name, node in self.classes[cls_name].items():
                # Slots (__call__) have the generic (*args, **kwargs).
                if not isinstance(node, ast.FunctionDef) or name.startswith("__"):
                    continue
                try:
                    sig = inspect.signature(getattr(cls, name))
                except (TypeError, ValueError):
                    continue  # no text signature
                runtime = [p for p in sig.parameters if p != "self"]
                kwonly = node.args.kwonlyargs
                stubbed = [a.arg for a in node.args.args + kwonly if a.arg != "self"]
                self.assertEqual(runtime, stubbed, "%s.%s" % (cls_name, name))
                given = list(zip(reversed(node.args.args), reversed(node.args.defaults)))
                for p, d in given + list(zip(kwonly, node.args.kw_defaults)):
                    self.assertEqual(sig.parameters[p.arg].default, ast.literal_eval(d), "%s.%s" % (cls_name, name))

    def test_keyword_arguments(self):
        # The stub's names work as keywords.
        self.assertEqual(self.doc.to_markdown(media="m"), self.doc.markdown(media="m")[0])
        with tempfile.TemporaryDirectory() as d:
            self.doc.save(path=os.path.join(d, "a.svg"))
        retex.Retex(passes=1).compile(source=article("x"))

    def test_classes_not_subclassable_or_constructible(self):
        with self.assertRaises(TypeError):
            retex.Document()
        with self.assertRaises(TypeError):
            retex.Diagnostic()


TYPED_USAGE = '''
from pathlib import Path
from typing import Optional

import retex


def build(source: str) -> bytes:
    tex = retex.Retex(passes=2, shell_escape=False, accessible=False, working_dir=Path("."),
                      job_name="j", files={"a.tex": "x", "b.png": b""}, keep_files=None)
    doc: retex.Document = tex(source)
    doc = tex.compile(source)
    doc = tex.compile_file(Path("main.tex"))
    doc = retex.compile(source, passes=1)
    pages: int = doc.pages + doc.passes
    seconds: float = doc.seconds
    log: str = doc.log
    for d in doc.diagnostics + doc.errors + doc.warnings:
        line: Optional[int] = d.line
        file: Optional[str] = d.file
        notes: list[str] = d.notes + d.help
        print(d.severity, d.message, d.origin, d.column, d.source, line, file, notes)
    text, media = doc.markdown(media="m")
    for name, data in media.items():
        print(name, len(data))
    svg: str = doc.to_svg() + doc.to_html() + doc.to_markdown() + text + log
    doc.save("out.pdf")
    doc.save(Path("out.md"))
    try:
        retex.compile(source)
    except retex.RetexError as e:
        print(e.log, [d.message for d in e.diagnostics])
    print(retex.__version__, pages, seconds, svg)
    png: bytes = doc.to_png(0, dpi=72, alpha=True, crop=True)
    pngs: list[bytes] = doc.to_png(None)
    print(len(png), len(pngs))
    return doc.to_pdf() + doc.to_odt() + doc.to_odp()
'''


def type_checker():
    """A command that runs mypy or pyright --strict, or None."""
    for tool in ("mypy", "pyright"):
        exe = shutil.which(tool)
        if exe:
            return [exe, "--strict"]
    try:
        import mypy  # noqa: F401
    except ImportError:
        return None
    return [sys.executable, "-m", "mypy", "--strict"]


class TypeCheck(unittest.TestCase):
    @unittest.skipUnless(type_checker(), "neither mypy nor pyright installed")
    def test_strict(self):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "usage.py")
            with open(path, "w") as f:
                f.write(TYPED_USAGE)
            r = subprocess.run(type_checker() + [path], capture_output=True, text=True, cwd=d)
            self.assertEqual(r.returncode, 0, r.stdout + r.stderr)


if __name__ == "__main__":
    unittest.main()
