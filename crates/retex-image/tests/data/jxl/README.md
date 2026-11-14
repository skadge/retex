Synthetic JPEG XL images for the tests of `src/jxl.rs`, made for retex
(CC0) with libjxl through Python's `pillow-jxl-plugin`: a 64×40 gradient
whose pixel (x, y) is (4x, 6y, 128), saved lossless (`rgb-lossless.jxl`),
lossy at quality 80 (`rgb-lossy.jxl`), with an alpha channel equal to 4x
(`rgba.jxl`), and as gray (`gray.jxl`).

`dpcm-jpeg.jxl` is `../dpcm.jpg` transcoded losslessly (with JPEG
reconstruction data): it gives back that JPEG, byte for byte.

`cmyk.jxl` is a lossless CMYK image whose stored samples at (x, y) are
(4x, 6y, 128, 2x), made with `cjxl -d 0` from a PAM file (`TUPLTYPE RGB`
then `TUPLTYPE Black`) and a minimal CMYK profile written by
`make-cmyk-icc.py` (CC0), as cjxl needs one for a CMYK image.
