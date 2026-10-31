"""TeX to pixels and back: a glyph, drawn as an image, redrawn as TikZ dots."""

import colorsys

import retex

N = 56   # dots across
glyph = retex.compile(r"""\documentclass[border=4pt]{standalone}
\begin{document}\fontsize{60}{60}\selectfont\itshape\&\end{document}""")
ink = 1 - glyph.to_numpy(dpi=40).mean(axis=2) / 255   # 0 (white) to 1 (black)

# N columns, square cells
cell = ink.shape[1] / N
rows = int(ink.shape[0] / cell)
dots = []
for r in range(rows):
    for c in range(N):
        y0, x0 = int(r * cell), int(c * cell)
        v = ink[y0:int(y0 + cell) + 1, x0:int(x0 + cell) + 1].mean()
        if v > 0.02:
            red, green, blue = colorsys.hsv_to_rgb(0.55 + 0.4 * c / N, 0.8, 0.85)
            colour = f"{{rgb,1:red,{red:.2f};green,{green:.2f};blue,{blue:.2f}}}"
            dots.append(rf"\fill[color={colour}] ({c},{-r}) circle ({0.55 * v**0.5:.3f});")

art = retex.compile(r"""\documentclass[tikz, border=6pt]{standalone}
\begin{document}\begin{tikzpicture}[x=3mm, y=3mm]
""" + "\n".join(dots) + r"""
\end{tikzpicture}\end{document}""")
art.save("halftone.pdf")
art.save("halftone.svg")
art.to_pil(dpi=150).save("halftone.png")
