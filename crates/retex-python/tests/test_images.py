"""Pages as images: to_png, to_numpy, to_pil and Jupyter's _repr_png_
(run by `cargo xtask python`, in `cargo xtask ci --full`). The numpy and
Pillow tests are skipped where those packages are not installed."""

import struct
import sys
import unittest
from unittest import mock

import retex
from support import article

try:
    import numpy
except ImportError:
    numpy = None

try:
    import PIL.Image
except ImportError:
    PIL = None

FORMULA = article(
    r"""
\[ \int_0^1 x^2\,dx = \frac13 \]
\newpage
Second page.
""",
    preamble=r"\pagestyle{empty}",
).replace(r"\documentclass{article}", r"\documentclass[a4paper]{article}")

# A4 at 72 dpi: 595.28 x 841.89 points, rounded up.
A4_72 = (842, 596)


def png_size(data):
    """(width, height) of the PNG file `data`."""
    return struct.unpack(">II", data[16:24])


class Png(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.doc = retex.compile(FORMULA, passes=1)

    def test_magic_and_size(self):
        data = self.doc.to_png(dpi=72)
        self.assertIsInstance(data, bytes)
        self.assertTrue(data.startswith(b"\x89PNG\r\n\x1a\n"))
        self.assertEqual(png_size(data), A4_72[::-1])
        # The default resolution: 150 dpi.
        self.assertEqual(png_size(self.doc.to_png()), (1241, 1754))

    def test_every_page(self):
        pages = self.doc.to_png(None, dpi=36)
        self.assertIsInstance(pages, list)
        self.assertEqual(len(pages), 2)
        self.assertTrue(all(p.startswith(b"\x89PNG") for p in pages))

    def test_crop_and_negative_page(self):
        w, h = png_size(self.doc.to_png(0, dpi=72, crop=True))
        self.assertLess(w, 200)
        self.assertLess(h, 60)
        self.assertEqual(self.doc.to_png(-1, dpi=36), self.doc.to_png(1, dpi=36))

    def test_errors(self):
        with self.assertRaises(IndexError):
            self.doc.to_png(2)
        with self.assertRaises(IndexError):
            self.doc.to_png(-3)
        with self.assertRaises(ValueError):
            self.doc.to_png(dpi=0)
        with self.assertRaises(ValueError):
            self.doc.to_png(dpi=float("nan"))

    def test_repr_png(self):
        data = self.doc._repr_png_()
        self.assertTrue(data.startswith(b"\x89PNG"))
        # 96 dpi: 793.7 x 1122.5 pixels.
        self.assertEqual(png_size(data), (794, 1123))


@unittest.skipIf(numpy is None, "numpy not installed")
class Numpy(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.doc = retex.compile(FORMULA, passes=1)

    def test_rgb(self):
        a = self.doc.to_numpy(dpi=72)
        self.assertIsInstance(a, numpy.ndarray)
        self.assertEqual(a.dtype, numpy.uint8)
        self.assertEqual(a.shape, A4_72 + (3,))
        self.assertEqual(a[0, 0].tolist(), [255, 255, 255])
        self.assertGreater(int((a.max(axis=2) < 100).sum()), 20)
        a[0, 0] = 0  # writable

    def test_alpha(self):
        a = self.doc.to_numpy(dpi=72, alpha=True)
        self.assertEqual(a.shape, A4_72 + (4,))
        self.assertEqual(int(a[0, 0, 3]), 0)
        self.assertGreater(int(a[..., 3].max()), 200)
        # On white, the RGB image.
        rgb = self.doc.to_numpy(dpi=72)
        alpha = a[..., 3:].astype(numpy.uint32)
        on_white = (a[..., :3] * alpha + 255 * (255 - alpha) + 127) // 255
        self.assertLessEqual(int(numpy.abs(on_white.astype(int) - rgb).max()), 1)

    def test_crop(self):
        full = self.doc.to_numpy(dpi=72)
        crop = self.doc.to_numpy(dpi=72, crop=True)
        self.assertLess(crop.shape[0], full.shape[0] // 10)
        self.assertLess(crop.shape[1], full.shape[1] // 2)
        self.assertGreater(crop.shape[1], crop.shape[0])
        # The margin is white, the ink inside.
        self.assertTrue((crop[0] == 255).all())
        self.assertLess(int(crop.min()), 100)

    def test_every_page(self):
        pages = self.doc.to_numpy(page=None, dpi=36)
        self.assertEqual(len(pages), 2)
        for p in pages:
            self.assertEqual(p.shape, (421, 298, 3))
        self.assertTrue((pages[1] == self.doc.to_numpy(1, dpi=36)).all())


@unittest.skipIf(PIL is None, "Pillow not installed")
class Pil(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.doc = retex.compile(FORMULA, passes=1)

    def test_image(self):
        im = self.doc.to_pil(dpi=72)
        self.assertIsInstance(im, PIL.Image.Image)
        self.assertEqual(im.mode, "RGB")
        self.assertEqual(im.size, A4_72[::-1])
        self.assertEqual(im.getpixel((0, 0)), (255, 255, 255))
        im = self.doc.to_pil(dpi=72, alpha=True, crop=True)
        self.assertEqual(im.mode, "RGBA")
        self.assertEqual(im.getpixel((0, 0))[3], 0)
        self.assertEqual(len(self.doc.to_pil(None, dpi=36)), 2)


class Missing(unittest.TestCase):
    """Without numpy or Pillow, an ImportError that says what to install."""

    @classmethod
    def setUpClass(cls):
        cls.doc = retex.compile(FORMULA, passes=1)

    def test_no_numpy(self):
        with mock.patch.dict(sys.modules, {"numpy": None}):
            with self.assertRaisesRegex(ImportError, "pip install numpy"):
                self.doc.to_numpy()

    def test_no_pillow(self):
        with mock.patch.dict(sys.modules, {"PIL": None, "PIL.Image": None}):
            with self.assertRaisesRegex(ImportError, "pip install Pillow"):
                self.doc.to_pil()


if __name__ == "__main__":
    unittest.main()
