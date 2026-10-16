"""Generates the small PDF test files of retex-image (run from this directory).

Every file is assembled byte by byte here, so the tests control the exact
syntax (cross-reference tables, xref and object streams, incremental
updates, odd box and rotation values). Expected sizes come from LuaTeX 1.22
(see src/pdf/tests.rs).
"""
import zlib

CONTENT = b"0 0 1 rg 10 10 50 50 re f BT /F1 12 Tf 20 100 Td (Hello) Tj ET"


def classic(objs, root=1, version=b"1.4", info=None, extra=b""):
    """objs: num -> bytes, or (dict entries, data) for a stream."""
    out = bytearray(b"%PDF-" + version + b"\n%\xe2\xe3\xcf\xd3\n")
    offs = {}
    for n in sorted(objs):
        offs[n] = len(out)
        out += obj_bytes(n, objs[n])
    size = max(objs) + 1
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % size
    for n in range(1, size):
        out += (b"%010d 00000 n \n" % offs[n]) if n in offs else b"0000000000 00000 f \n"
    out += b"trailer\n<< /Size %d /Root %d 0 R" % (size, root)
    if info:
        out += b" /Info %d 0 R" % info
    out += extra + b" >>\nstartxref\n%d\n%%%%EOF\n" % xref
    return bytes(out)


def obj_bytes(n, body):
    if isinstance(body, tuple):
        d, data = body
        return b"%d 0 obj\n<< %s /Length %d >>\nstream\n%s\nendstream\nendobj\n" % (n, d, len(data), data)
    return b"%d 0 obj\n%s\nendobj\n" % (n, body)


def png_up(rows, width):
    """PNG 'Up' predictor (type 2) over rows of `width` bytes."""
    out = bytearray()
    prev = bytes(width)
    for r in rows:
        out.append(2)
        out += bytes((a - b) & 255 for a, b in zip(r, prev))
        prev = r
    return bytes(out)


def compressed(direct, in_stm, version=b"1.5"):
    """Objects `direct` written as usual, `in_stm` in one object stream; an
    xref stream with a PNG predictor (as qpdf and others write them)."""
    out = bytearray(b"%PDF-" + version + b"\n%\xe2\xe3\xcf\xd3\n")
    entries = {}
    for n in sorted(direct):
        entries[n] = (1, len(out), 0)
        out += obj_bytes(n, direct[n])
    stm = max(list(direct) + list(in_stm)) + 1
    head, body = b"", b""
    for i, n in enumerate(sorted(in_stm)):
        head += b"%d %d " % (n, len(body))
        body += in_stm[n] + b"\n"
        entries[n] = (2, stm, i)
    entries[stm] = (1, len(out), 0)
    out += obj_bytes(stm, (b"/Type /ObjStm /N %d /First %d /Filter /FlateDecode" % (len(in_stm), len(head)),
                           zlib.compress(head + body)))
    xr = stm + 1
    entries[xr] = (1, len(out), 0)
    rows = []
    for n in range(xr + 1):
        t, f2, f3 = entries.get(n, (0, 0, 0))
        rows.append(bytes([t]) + f2.to_bytes(3, "big") + bytes([f3]))
    data = zlib.compress(png_up(rows, 5))
    out += obj_bytes(xr, (b"/Type /XRef /Size %d /W [1 3 1] /Root 1 0 R /Filter /FlateDecode /DecodeParms << /Columns 5 /Predictor 12 >>" % (xr + 1), data))
    out += b"startxref\n%d\n%%%%EOF\n" % entries[xr][1]
    return bytes(out)


def update(base, objs, size, root=1):
    """Appends an incremental update with a classic table."""
    i = base.rfind(b"startxref\n")
    prev = int(base[i + 10:].split(b"\n")[0])
    out = bytearray(base)
    offs = {}
    for n in sorted(objs):
        offs[n] = len(out)
        out += obj_bytes(n, objs[n])
    x = len(out)
    out += b"xref\n0 1\n0000000000 65535 f \n"
    for n in sorted(offs):
        out += b"%d 1\n%010d 00000 n \n" % (n, offs[n])
    out += b"trailer\n<< /Size %d /Root %d 0 R /Prev %d >>\nstartxref\n%d\n%%%%EOF\n" % (size, root, prev, x)
    return bytes(out)


def boxes():
    """Page boxes, fallbacks and rotations (13 pages)."""
    pages = [
        b"/MediaBox [0 0 200 300]",
        b"/MediaBox [10 20 210 330] /CropBox [15 25 180 300] /BleedBox [12 22 200 320] /TrimBox [20 30 170 290] /ArtBox [30 40 160 280]",
        b"/MediaBox [0 0 200 300] /Rotate 90",
        b"/MediaBox [0 0 200 300] /CropBox [-10 -10 250 350]",
        b"/MediaBox [0 0 200 300] /TrimBox [20 30 170 290]",
        b"/MediaBox [0 0 200 300] /CropBox [180 290 20 30]",
        b"/MediaBox [0 0 200 300] /Rotate 270 /CropBox [15 25 180 300]",
        b"/MediaBox [0 0 200.5 300.25] /Rotate -90",
        b"/MediaBox [0 0 200 300] /Rotate 45",
        b"/MediaBox [0 0 200 300] /BleedBox [-5 -5 180 300] /CropBox [10 10 190 290]",
        b"/MediaBox [0 0 200 300] /CropBox [300 400 500 600]",
        b"/MediaBox [0 0 200 300] /Rotate 180 /CropBox [15 25 180 300]",
        b"/MediaBox [0 0 300.123456789 400.00001] /Rotate 450",
    ]
    objs = {1: b"<< /Type /Catalog /Pages 2 0 R >>", 3: (b"", CONTENT),
            4: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"}
    kids = []
    for i, p in enumerate(pages):
        n = 10 + i
        kids.append(b"%d 0 R" % n)
        objs[n] = b"<< /Type /Page /Parent 2 0 R " + p + b" /Contents 3 0 R /Resources << /Font << /F1 4 0 R >> >> >>"
    objs[2] = b"<< /Type /Pages /Kids [" + b" ".join(kids) + b"] /Count %d >>" % len(pages)
    return classic(objs)


def inherit():
    """Attributes inherited from Pages nodes; /Rotate is not inherited."""
    return classic({
        1: b"<< /Type /Catalog /Pages 2 0 R >>",
        2: b"<< /Type /Pages /Kids [5 0 R 3 0 R] /Count 3 /MediaBox [0 0 100 100] /TrimBox [10 10 50 50] /BleedBox [5 5 60 60] /ArtBox [20 20 40 40] /Rotate 90 /Resources << /ProcSet [/PDF] >> >>",
        5: b"<< /Type /Pages /Parent 2 0 R /Kids [6 0 R 7 0 R] /Count 2 /CropBox [1 2 81 92] >>",
        6: b"<< /Type /Page /Parent 5 0 R /Contents 4 0 R >>",
        7: b"<< /Type /Page /Parent 5 0 R /Contents 4 0 R /MediaBox 8 0 R /Rotate 9 0 R >>",
        3: b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Rotate 90 >>",
        4: (b"", b"0 0 1 rg 10 10 50 50 re f"),
        8: b"[0 0 77.5 100]",
        9: b"90",
    }, version=b"1.6")


def objstm():
    """Xref stream (PNG predictor) and an object stream, then an
    incremental update with a classic table."""
    base = compressed(
        {4: (b"/Filter /FlateDecode", zlib.compress(b"0 0 1 rg 10 10 50 50 re f"))},
        {1: b"<< /Type /Catalog /Pages 2 0 R >>",
         2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
         3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 140] /Contents 4 0 R /Resources << >> >>"})
    return update(base, {
        2: b"<< /Type /Pages /Kids [3 0 R 8 0 R] /Count 2 >>",
        8: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 77 88] /Contents 4 0 R /Resources << >> >>",
    }, 9)


def copy():
    """Objects to copy: inherited resources, two content streams, page
    keys, odd numbers and strings, a missing object, an Info dictionary."""
    return classic({
        1: b"<< /Type /Catalog /Pages 2 0 R >>",
        2: b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 300 200] /Resources << /Font << /F1 10 0 R /F2 11 0 R >> /XObject << /X1 12 0 R >> /ExtGState << /G1 << /CA 0.50 /ca .5 /Foo -.25 /Bar 3. >> >> /ColorSpace << /CS1 [/ICCBased 13 0 R] >> /ProcSet [/PDF/Text] >> /Rotate 90 >>",
        3: b"<< /Type /Page /Parent 2 0 R /Contents [5 0 R 6 0 R] /Group << /S /Transparency /CS /DeviceRGB /I true >> /Metadata 20 0 R /PieceInfo << /X << /LastModified (D:2020) /Private 21 0 R >> >> /LastModified (D:2020) /Annots [22 0 R] >>",
        4: b"<< /Type /Page /Parent 2 0 R /Contents 6 0 R /Rotate 0 /Resources << /Font << /F2 11 0 R >> >> /CropBox [10 10 290 190] >>",
        5: (b"", b"q 1 0 0 rg 0 0 100 100 re f Q"),
        6: (b"/Filter /FlateDecode", zlib.compress(b"BT /F1 12 Tf 20 50 Td (Hi\\) there) Tj /F2 10 Tf <48656C6C6F> Tj ET /X1 Do")),
        10: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FontDescriptor 14 0 R /Odd /A#20B /Str (a\\(b) /Hex <48 65> /Arr [1 2.0 -3.50 true null false] /Self 10 0 R /Page 3 0 R >>",
        11: b"<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Widths 16 0 R /FirstChar 32 /LastChar 33 >>",
        12: (b"/Type /XObject /Subtype /Image /Width 2 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8", b"\x00\xff"),
        13: (b"/N 1 /Alternate /DeviceGray", b"fakeicc"),
        14: b"<< /Type /FontDescriptor /FontName /Helvetica /Flags 32 /FontFile 15 0 R /Missing 99 0 R >>",
        15: (b"/Length1 3", b"abc"),
        16: b"[ 250 333 ]",
        20: (b"/Type /Metadata /Subtype /XML", b"<x/>"),
        21: b"<< /A 1 >>",
        22: b"<< /Type /Annot /Subtype /Text /Rect [0 0 10 10] /Contents (note) >>",
        30: b"<< /Title (Test doc) /Producer (rawpdf) >>",
    }, info=30)


open("copy.pdf", "wb").write(copy())
open("boxes.pdf", "wb").write(boxes())
open("inherit.pdf", "wb").write(inherit())
open("objstm.pdf", "wb").write(objstm())
