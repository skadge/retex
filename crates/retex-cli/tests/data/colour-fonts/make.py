"""Writes the test fonts of `colour_fonts` (crates/retex-cli/tests/otf.rs).

Run with fontTools installed: `python3 make.py` in this directory.

* sbix-outlines.ttf: glyphs A and B as `sbix` PNG images, in strikes of
  32 and 128 pixels per em (B only in the larger, with origin offsets),
  over empty TrueType outlines; A is 1000 units wide, B 600.
* sbix.ttf: the same without `glyf` and `loca`.
* colrv1.ttf: glyphs C to L as `COLR` version 1 paint graphs (a clip
  box, transforms, a reference to another colour glyph, a composition, a
  gradient) of three outline glyphs; their base glyphs are squares.
* colrv1-paints.ttf: glyphs M to S as paint graphs of radial, sweep and
  repeated linear gradients, compositions (source in, destination out,
  multiply) and the text colour, for drawing in colour.
* svg.ttf: glyphs A and B as SVG glyphs (A with a gradient, B in a
  gzip-compressed document), over square base glyphs.
"""
import struct
import zlib

from fontTools.colorLib.builder import buildCOLR, buildCPAL
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib.tables import otTables as ot
from fontTools.ttLib.tables.sbixGlyph import Glyph
from fontTools.ttLib.tables.sbixStrike import Strike
from fontTools.ttLib import newTable

P = ot.PaintFormat


def png(w, h, rgba):
    raw = b"".join(b"\0" + bytes(rgba) * w for _ in range(h))

    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


def square(x0, y0, x1, y1):
    p = TTGlyphPen(None)
    p.moveTo((x0, y0)); p.lineTo((x0, y1)); p.lineTo((x1, y1)); p.lineTo((x1, y0)); p.closePath()
    return p.glyph()


def font(name, chars, extra=(), outlines=True):
    fb = FontBuilder(1000, isTTF=True)
    order = [".notdef", "space"] + list(chars) + list(extra)
    fb.setupGlyphOrder(order)
    fb.setupCharacterMap({0x20: "space", **{ord(c): c for c in chars}})
    empty = TTGlyphPen(None).glyph()
    glyphs = {n: (square(100, 0, 700, 700) if outlines else empty) for n in order}
    glyphs["space"] = empty
    return fb, order, glyphs


def finish(fb, order, glyphs, name, advances=None):
    fb.setupGlyf(glyphs)
    metrics = {n: (800, 100) for n in order}
    metrics.update(advances or {})
    fb.setupHorizontalMetrics(metrics)
    fb.setupHorizontalHeader(ascent=800, descent=-200)
    fb.setupNameTable({"familyName": name, "styleName": "Regular", "fullName": name + " Regular",
                       "psName": name + "-Regular", "uniqueFontIdentifier": name,
                       "version": "Version 1.000"})
    fb.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200)
    fb.setupPost()


# sbix
fb, order, glyphs = font("RetexSbix", "AB", outlines=False)
finish(fb, order, glyphs, "RetexSbix", {"A": (1000, 0), "B": (600, 0)})
table = newTable("sbix")
table.version, table.flags = 1, 1
strikes = {}
for ppem, res in ((32, 72), (128, 144)):
    s = Strike(ppem=ppem, resolution=res)
    for n in order:
        s.glyphs[n] = Glyph(glyphName=n)
    strikes[ppem] = s
strikes[32].glyphs["A"] = Glyph(glyphName="A", graphicType="png ", originOffsetX=0,
                                originOffsetY=0, imageData=png(32, 32, (0, 200, 0, 255)))
strikes[128].glyphs["A"] = Glyph(glyphName="A", graphicType="png ", originOffsetX=8,
                                 originOffsetY=-16, imageData=png(128, 96, (200, 0, 0, 255)))
strikes[128].glyphs["B"] = Glyph(glyphName="B", graphicType="png ", originOffsetX=0,
                                 originOffsetY=-32, imageData=png(64, 128, (0, 0, 200, 128)))
table.strikes = strikes
fb.font["sbix"] = table
fb.save("sbix-outlines.ttf")
del fb.font["glyf"], fb.font["loca"]
fb.font["maxp"].tableVersion = 0x00005000
fb.save("sbix.ttf")

# COLR version 1
fb, order, glyphs = font("RetexColrv1", "CDEFGHIJKL", extra=("lay1", "lay2", "tri"))
glyphs["lay1"] = square(100, 0, 700, 350)
glyphs["lay2"] = square(100, 350, 700, 700)
p = TTGlyphPen(None)
p.moveTo((0, -100)); p.lineTo((500, 900)); p.lineTo((1000, -100)); p.closePath()
glyphs["tri"] = p.glyph()
finish(fb, order, glyphs, "RetexColrv1")


def solid(i):
    return {"Format": P.PaintSolid, "PaletteIndex": i, "Alpha": 1.0}


def pg(g, i=0):
    return {"Format": P.PaintGlyph, "Glyph": g, "Paint": solid(i)}


fb.font["COLR"] = buildCOLR({
    "C": pg("lay1"),
    "D": {"Format": P.PaintTranslate, "dx": 0, "dy": -200, "Paint": pg("lay2")},
    "E": {"Format": P.PaintScaleAroundCenter, "scaleX": 1.0, "scaleY": 1.5, "centerX": 400,
          "centerY": 175, "Paint": pg("lay1")},
    "F": {"Format": P.PaintColrGlyph, "Glyph": "D"},
    "G": {"Format": P.PaintComposite, "CompositeMode": "SRC_OVER", "SourcePaint": pg("lay2"),
          "BackdropPaint": pg("tri", 1)},
    "H": {"Format": P.PaintRotateAroundCenter, "angle": 45, "centerX": 400, "centerY": 175,
          "Paint": pg("lay1")},
    "I": {"Format": P.PaintGlyph, "Glyph": "tri", "Paint": {
        "Format": P.PaintLinearGradient, "ColorLine": {"ColorStop": [(0.0, 0), (1.0, 1)]},
        "x0": 0, "y0": 0, "x1": 500, "y1": 0, "x2": 0, "y2": 100}},
    "J": {"Format": P.PaintRotateAroundCenter, "angle": 45, "centerX": 500, "centerY": 400,
          "Paint": pg("tri")},
    "K": {"Format": P.PaintSkew, "xSkewAngle": 0, "ySkewAngle": 45, "Paint": pg("lay1")},
    "L": {"Format": P.PaintScale, "scaleX": 0.5, "scaleY": 0.5, "Paint": {
        "Format": P.PaintTranslate, "dx": 0, "dy": 100, "Paint": pg("lay2")}},
}, version=1, clipBoxes={"C": (0, -300, 800, 900)})
fb.font["CPAL"] = buildCPAL([[(1, 0, 0, 1), (0, 0, 1, 1)]])
fb.save("colrv1.ttf")

# COLR version 1, the paints drawn in colour
fb, order, glyphs = font("RetexColrv1Paints", "MNOPQRS", extra=("full", "tri"))
glyphs["full"] = square(100, 0, 700, 700)
p = TTGlyphPen(None)
p.moveTo((0, -100)); p.lineTo((500, 900)); p.lineTo((1000, -100)); p.closePath()
glyphs["tri"] = p.glyph()
finish(fb, order, glyphs, "RetexColrv1Paints")


def line(*stops, extend="pad"):
    return {"Extend": extend, "ColorStop": list(stops)}


def comp(mode):
    return {"Format": P.PaintComposite, "CompositeMode": mode, "SourcePaint": pg("full", 1),
            "BackdropPaint": pg("tri", 0)}


fb.font["COLR"] = buildCOLR({
    "M": {"Format": P.PaintGlyph, "Glyph": "full", "Paint": {
        "Format": P.PaintRadialGradient, "ColorLine": line((0.0, 0), (1.0, 1)),
        "x0": 300, "y0": 400, "r0": 0, "x1": 400, "y1": 350, "r1": 300}},
    "N": {"Format": P.PaintGlyph, "Glyph": "full", "Paint": {
        "Format": P.PaintSweepGradient, "ColorLine": line((0.0, 0), (0.5, 1), (1.0, 0)),
        "centerX": 400, "centerY": 350, "startAngle": 0, "endAngle": 360}},
    "O": comp("SRC_IN"),
    "P": comp("DEST_OUT"),
    "Q": comp("MULTIPLY"),
    "R": {"Format": P.PaintGlyph, "Glyph": "full", "Paint": {
        "Format": P.PaintLinearGradient,
        "ColorLine": line((-0.5, 0), (1.5, 1), extend="repeat"),
        "x0": 100, "y0": 0, "x1": 300, "y1": 0, "x2": 100, "y2": 100}},
    "S": {"Format": P.PaintGlyph, "Glyph": "tri", "Paint": solid(0xFFFF)},
}, version=1)
fb.font["CPAL"] = buildCPAL([[(1, 0, 0, 1), (0, 0, 1, 1)]])
fb.save("colrv1-paints.ttf")

# SVG glyphs
import gzip

from fontTools.ttLib.tables.DefaultTable import DefaultTable

fb, order, glyphs = font("RetexSvg", "AB")
finish(fb, order, glyphs, "RetexSvg")
a = order.index("A")
b = order.index("B")
doc_a = (f'<svg xmlns="http://www.w3.org/2000/svg"><defs><linearGradient id="g" x1="0" x2="1">'
         f'<stop offset="0" stop-color="#ff0000"/><stop offset="1" stop-color="#0000ff"/>'
         f'</linearGradient></defs><g id="glyph{a}"><rect x="100" y="-700" width="600" '
         f'height="700" fill="url(#g)"/></g></svg>')
doc_b = (f'<svg xmlns="http://www.w3.org/2000/svg"><circle id="glyph{b}" cx="400" cy="-300" '
         f'r="300" fill="#00a000"/></svg>')
# The table written by hand: its documents, B's compressed with gzip.
docs = [(a, doc_a.encode()), (b, gzip.compress(doc_b.encode(), mtime=0))]
records, body, at = b"", b"", 2 + 12 * len(docs)
for gid, d in docs:
    records += struct.pack(">HHII", gid, gid, at + len(body), len(d))
    body += d
table = DefaultTable("SVG ")
table.data = struct.pack(">HII", 0, 10, 0) + struct.pack(">H", len(docs)) + records + body
fb.font["SVG "] = table
fb.save("svg.ttf")
