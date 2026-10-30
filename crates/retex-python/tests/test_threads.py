"""Threads and the process: builds from several threads, the GIL, many
builds in a row (run by `cargo xtask python`, in `cargo xtask ci --full`)."""

import gc
import os
import sys
import tempfile
import threading
import time
import unittest
from concurrent.futures import ThreadPoolExecutor

import retex
from support import article


def rss_kib():
    """The resident set size of this process now, in KiB (Linux), or None."""
    try:
        with open("/proc/self/status") as f:
            for line in f:
                if line.startswith("VmRSS:"):
                    return int(line.split()[1])
    except OSError:
        return None
    return None


class Threads(unittest.TestCase):
    def test_pool(self):
        # Builds of several threads: each gets its own document.
        def work(i):
            tex = retex.Retex(passes=1, job_name="job%d" % i, files={"n.tex": "Number %d." % i})
            doc = tex(article(r"\input{n} \jobname"))
            return doc.to_markdown().strip(), doc.to_pdf()

        with ThreadPoolExecutor(max_workers=6) as pool:
            results = list(pool.map(work, range(12)))
        for i, (md, pdf) in enumerate(results):
            self.assertEqual(md, "Number %d. job%d" % (i, i))
            self.assertTrue(pdf.startswith(b"%PDF"))

    def test_shared_configuration(self):
        tex = retex.Retex(passes=1)

        def work(i):
            return tex(article("Shared %d" % i)).to_markdown().strip()

        with ThreadPoolExecutor(max_workers=4) as pool:
            self.assertEqual(list(pool.map(work, range(8))), ["Shared %d" % i for i in range(8)])

    def test_shared_document(self):
        # One Document converted from several threads at once: the marked
        # build runs once.
        doc = retex.Retex(passes=1)(article(r"\section{Shared}Text."))
        with ThreadPoolExecutor(max_workers=4) as pool:
            outs = list(pool.map(lambda f: f(), [doc.to_markdown, doc.to_html, doc.to_odt, doc.to_svg] * 2))
        self.assertEqual(outs[0], outs[4])
        self.assertEqual(outs[1], outs[5])
        self.assertIn("Shared", outs[0])

    def test_builds_serialize(self):
        # Builds wait for each other: together they take at least the sum
        # of their times.
        spans = []
        lock = threading.Lock()

        def work(i):
            t0 = time.monotonic()
            doc = retex.Retex(passes=1)(article("Serial %d" % i))
            t1 = time.monotonic()
            with lock:
                spans.append((t0, t1, doc.seconds))
            return doc

        with ThreadPoolExecutor(max_workers=4) as pool:
            list(pool.map(work, range(4)))
        total = sum(s for _, _, s in spans)
        wall = max(t1 for _, t1, _ in spans) - min(t0 for t0, _, _ in spans)
        self.assertGreaterEqual(wall, total * 0.9)

    def test_cwd_restored(self):
        cwd = os.getcwd()
        with tempfile.TemporaryDirectory() as d:
            with open(os.path.join(d, "in.tex"), "w") as f:
                f.write("In the directory.")

            def work(i):
                if i % 3 == 0:
                    try:
                        retex.compile(article(r"\input{absent}"), passes=1)
                    except retex.RetexError:
                        return "failed"
                if i % 3 == 1:
                    return retex.Retex(passes=1, working_dir=d)(article(r"\input{in}")).to_markdown().strip()
                return retex.Retex(passes=1)(article("Text %d" % i)).to_markdown().strip()

            with ThreadPoolExecutor(max_workers=3) as pool:
                results = list(pool.map(work, range(9)))
        self.assertEqual(os.getcwd(), cwd)
        self.assertEqual(results[0], "failed")
        self.assertEqual(results[1], "In the directory.")
        self.assertEqual(results[2], "Text 2")

    def test_gil_released(self):
        # Another Python thread makes progress during a build.
        ticks = [0]
        stop = threading.Event()

        def count():
            while not stop.is_set():
                ticks[0] += 1
                time.sleep(0.001)

        t = threading.Thread(target=count)
        t.start()
        try:
            before = ticks[0]
            doc = retex.Retex()(article(r"\section{A}\label{a}\ref{a}\tableofcontents"))
            during = ticks[0] - before
            before = ticks[0]
            doc.to_html()
            during_convert = ticks[0] - before
        finally:
            stop.set()
            t.join()
        # A build takes at least tens of milliseconds: hundreds of ticks
        # if the GIL is released, about none if it is held.
        self.assertGreater(during, 10, "ticks during a build of %.2fs" % doc.seconds)
        self.assertGreater(during_convert, 10)

    def test_exceptions_in_threads(self):
        def work(i):
            try:
                retex.compile(article(r"\input{absent-%d}" % i), passes=1)
            except retex.RetexError as e:
                return " ".join(d.message for d in e.diagnostics)
            return ""

        with ThreadPoolExecutor(max_workers=3) as pool:
            messages = list(pool.map(work, range(6)))
        for i, m in enumerate(messages):
            self.assertIn("absent-%d" % i, m)


class ManyBuilds(unittest.TestCase):
    def test_no_state_leaks(self):
        tex = retex.Retex(passes=1)
        tex(article(r"\gdef\leaked{LEAKED}\global\let\section\relax\setcounter{page}{41} Text.", r"\newcommand\mine{x}"))
        # The next build starts afresh: no \leaked, \mine definable again,
        # \section as LaTeX defines it, page numbers from 1.
        doc = tex(
            article(
                r"\ifdefined\leaked Defined.\else Undefined.\fi\ \section{Sec}\thepage",
                r"\newcommand\mine{y}",
            )
        )
        self.assertEqual(doc.errors, [])
        md = doc.to_markdown()
        self.assertIn("Undefined.", md)
        self.assertRegex(md, r"(?m)^#+ .*Sec")
        self.assertIn("1", md)

    def test_no_aux_leaks(self):
        # Labels of a build are not in the next one's .aux file.
        tex = retex.Retex()
        tex(article(r"\section{A}\label{only-in-first}"))
        doc = tex(article(r"\ref{only-in-first}"))
        self.assertTrue(any("only-in-first" in w.message for w in doc.warnings), doc.warnings)

    def test_after_failure(self):
        with self.assertRaises(retex.RetexError):
            retex.compile(article(r"\input{absent}"), passes=1)
        doc = retex.compile(article(r"\catcode`\@=11 \makeatother Fine."), passes=1)
        self.assertEqual(doc.errors, [])
        self.assertIn("Fine.", doc.to_markdown())
        # An error left in the middle of a group does not leak either.
        retex.compile(article(r"\begingroup\bfseries\oops x"), passes=1)
        doc = retex.compile(article("Normal."), passes=1)
        self.assertEqual(doc.errors, [])

    def test_memory_stable(self):
        rss = rss_kib()
        if rss is None:
            self.skipTest("no /proc/self/status")
        tex = retex.Retex(passes=1)
        src = article(r"\section{Memory}" + "Some text to typeset. " * 200)

        def batch(n):
            for _ in range(n):
                doc = tex(src)
                doc.to_pdf()
                del doc
            gc.collect()

        batch(5)  # warm up: fonts, caches
        start = rss_kib()
        batch(20)
        grown = rss_kib() - start
        # 20 builds of a page: a few MiB at most, not a copy of TeX's
        # memory per build.
        self.assertLess(grown, 64 * 1024, "RSS grew by %d KiB over 20 builds" % grown)

    def test_documents_outlive_builds(self):
        docs = [retex.compile(article("Doc %d" % i), passes=1) for i in range(5)]
        for i, doc in enumerate(docs):
            self.assertEqual(doc.to_markdown().strip(), "Doc %d" % i)


@unittest.skipUnless(sys.platform.startswith("linux"), "Linux")
class FileDescriptors(unittest.TestCase):
    def test_no_leak(self):
        def count():
            return len(os.listdir("/proc/self/fd"))

        retex.compile(article("warm up"), passes=1)
        before = count()
        for i in range(10):
            retex.compile(article(r"\section{A}\label{a}\ref{a} %d" % i)).to_odt()
        self.assertLessEqual(count(), before + 2)


if __name__ == "__main__":
    unittest.main()
