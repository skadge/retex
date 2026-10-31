"""An animated GIF: numpy computes the curves, TikZ draws them, one page per frame."""

import numpy as np

import retex

a = np.linspace(0, 2 * np.pi, 300)
pictures = []
for degrees in range(0, 360, 5):
    t = np.radians(degrees)
    curves = []
    for k in range(6):   # a ribbon of 6 curves, each a little behind the last
        x, y = 2 * np.sin(3 * a + t - k * 0.08), 2 * np.sin(2 * a)
        path = " -- ".join(f"({u:.3f},{v:.3f})" for u, v in zip(x, y))
        hue = (degrees + 15 * k) % 360
        curves.append(rf"\definecolor{{c}}{{Hsb}}{{{hue},0.65,1}}"
                      rf"\draw[c, line width=0.8pt, opacity={1 - k / 8:.2f}] {path};")
    pictures.append(r"\begin{tikzpicture}"
                    r"\fill[black!90] (-2.4,-2.4) rectangle (2.4,2.4);"  # the same size each frame
                    + "\n".join(curves) + r"\end{tikzpicture}")

doc = retex.compile(r"\documentclass[tikz]{standalone}\begin{document}"
                    + "\n".join(pictures) + r"\end{document}")
frames = doc.to_pil(page=None, dpi=72)
frames[0].save("lissajous.gif", save_all=True, append_images=frames[1:],
               duration=60, loop=0)
