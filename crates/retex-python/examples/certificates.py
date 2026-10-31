"""One PDF per name: a template, filled in and compiled in a loop."""

import retex

TEMPLATE = r"""\documentclass{article}
\usepackage[a5paper, landscape, margin=1.5cm]{geometry}
\usepackage{tikz}
\pagestyle{empty}
\begin{document}
\centering\vspace*{\fill}
\begin{tikzpicture}[remember picture, overlay]
  \draw[line width=3pt, teal]
    ([shift={(1cm,1cm)}]current page.south west)
    rectangle ([shift={(-1cm,-1cm)}]current page.north east);
\end{tikzpicture}%
{\Huge\scshape Certificate of completion}\par\bigskip
{\large awarded to}\par\medskip
{\fontsize{30}{36}\selectfont\itshape @NAME@}\par\bigskip
{\large for the course \emph{@COURSE@}}\par
\vspace*{\fill}
\end{document}
"""

tex = retex.Retex(passes=2)   # remember picture needs a second pass
for name in ["Ada Lovelace", "Alan Turing", "Grace Hopper"]:
    source = TEMPLATE.replace("@NAME@", name).replace("@COURSE@", "Typesetting with TeX")
    tex(source).save(f"certificate-{name.split()[-1].lower()}.pdf")
