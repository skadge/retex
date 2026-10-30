"""Helpers of the test modules: what TeX Live has, and light checks of the
output formats (no third-party Python package needed)."""

import functools
import io
import re
import shutil
import subprocess
import unittest
import zipfile
import zlib


@functools.lru_cache(maxsize=None)
def kpsewhich(name):
    """The path of the TeX Live file `name`, or None."""
    exe = shutil.which("kpsewhich")
    if exe is None:
        return None
    try:
        out = subprocess.run([exe, name], capture_output=True, text=True, timeout=60).stdout.strip()
    except (OSError, subprocess.SubprocessError):
        return None
    return out or None


def needs(*names):
    """Skips the test unless TeX Live has all the files `names`."""
    missing = [n for n in names if kpsewhich(n) is None]
    return unittest.skipUnless(not missing, "not in TeX Live: " + ", ".join(missing))


def needs_program(name):
    """Skips the test unless the program `name` is on PATH."""
    return unittest.skipUnless(shutil.which(name), name + " not on PATH")


def article(body, preamble=""):
    """An article with `body`."""
    return "\\documentclass{article}\n%s\n\\begin{document}\n%s\n\\end{document}\n" % (preamble, body)


# PDF


def pdf_check(test, pdf):
    """Checks the structure of the PDF file `pdf`: header, end marker, a
    `startxref` offset that points at a cross-reference table or stream."""
    test.assertTrue(pdf.startswith(b"%PDF-1.") or pdf.startswith(b"%PDF-2."), pdf[:16])
    tail = pdf[-1024:]
    test.assertIn(b"%%EOF", tail)
    m = re.search(rb"startxref\s+(\d+)\s+%%EOF\s*$", tail)
    test.assertIsNotNone(m, "no startxref at the end")
    offset = int(m.group(1))
    test.assertLess(offset, len(pdf))
    at = pdf[offset:offset + 32]
    test.assertTrue(at.startswith(b"xref") or re.match(rb"\d+ \d+ obj", at), at)


def pdf_streams(pdf):
    """The decompressed contents of the PDF's Flate streams (and the plain
    ones), object streams included."""
    out = []
    for m in re.finditer(rb"stream\r?\n", pdf):
        start = m.end()
        end = pdf.find(b"endstream", start)
        if end < 0:
            continue
        data = pdf[start:end]
        dict_start = pdf.rfind(b"obj", 0, m.start())
        head = pdf[dict_start:m.start()]
        if b"/FlateDecode" in head:
            try:
                out.append(zlib.decompressobj().decompress(data))
            except zlib.error:
                pass
        elif b"/Filter" not in head:
            out.append(data)
    return out


def pdf_objects(pdf):
    """The PDF's bytes and its decompressed streams, where objects are."""
    return b"\n".join([pdf] + pdf_streams(pdf))


def pdf_page_count(pdf):
    """The page count of the PDF's page tree root (the largest `/Count`
    of a `/Type /Pages` dictionary)."""
    counts = []
    for m in re.finditer(rb"<<((?:(?!>>).)*?/Type\s*/Pages\b(?:(?!>>).)*?)>>", pdf_objects(pdf), re.S):
        c = re.search(rb"/Count\s+(\d+)", m.group(1))
        if c:
            counts.append(int(c.group(1)))
    return max(counts) if counts else None


# OpenDocument


def odf_check(test, data, mimetype):
    """Checks the OpenDocument package `data`; returns its content.xml."""
    test.assertTrue(data.startswith(b"PK"))
    z = zipfile.ZipFile(io.BytesIO(data))
    test.assertIsNone(z.testzip())
    names = z.namelist()
    # The mimetype first, stored, as OpenDocument requires.
    test.assertEqual(names[0], "mimetype")
    test.assertEqual(z.getinfo("mimetype").compress_type, zipfile.ZIP_STORED)
    test.assertEqual(z.read("mimetype").decode(), mimetype)
    test.assertIn("content.xml", names)
    test.assertIn("META-INF/manifest.xml", names)
    content = z.read("content.xml").decode("utf-8")
    import xml.dom.minidom

    xml.dom.minidom.parseString(content)  # well-formed
    return content, z


def xml_text(xml_string):
    """The text of an XML document, tags removed (spaces between)."""
    import html

    return html.unescape(re.sub(r"\s+", " ", re.sub(r"<[^>]*>", " ", xml_string)))
