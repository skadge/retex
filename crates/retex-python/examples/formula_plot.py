"""A LaTeX formula in a matplotlib figure, typeset by LaTeX rather than mathtext."""

import matplotlib.pyplot as plt
import numpy as np
from matplotlib.offsetbox import AnnotationBbox, OffsetImage

import retex

DPI = 300
formula = retex.compile(r"""\documentclass{standalone}
\usepackage{amsmath}
\begin{document}
$\displaystyle \varphi(x) = \frac{1}{\sqrt{2\pi}}\, e^{-x^2/2}$
\end{document}""").to_numpy(dpi=DPI, alpha=True, crop=True)

x = np.linspace(-4, 4, 400)
fig, ax = plt.subplots(figsize=(6, 3.5), dpi=150)
ax.plot(x, np.exp(-x**2 / 2) / np.sqrt(2 * np.pi))
# zoom: the formula's pixels at DPI, drawn at the figure's resolution.
ax.add_artist(AnnotationBbox(OffsetImage(formula, zoom=fig.dpi / DPI),
                             (-2.6, 0.3), frameon=False))
fig.savefig("formula_plot.png")
