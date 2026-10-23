// The documents a new project can start from.

export const EXAMPLES = {
  article: {
    label: 'Article',
    main: 'main.tex',
    files: {
      'main.tex': String.raw`\documentclass[11pt]{article}
\usepackage{amsmath,amssymb}
\usepackage{graphicx,xcolor}
\usepackage{booktabs}
\usepackage{hyperref}

\title{Typesetting in the browser}
\author{A. Writer}
\date{\today}

\begin{document}
\maketitle

\begin{abstract}
  This document is typeset by retex, a TeX engine compiled to
  WebAssembly, running in this page. Nothing leaves your computer.
\end{abstract}

\section{Introduction}
Edit this text: the PDF on the right follows as you type. Errors are
marked in the margin of the source, and listed under it.

Drop files on the file list to use them here: figures, styles,
bibliographies, other chapters. For instance:
\begin{itemize}
  \item \verb|\input{chapter}| for \texttt{chapter.tex},
  \item \verb|\includegraphics{figure}| for \texttt{figure.png}.
\end{itemize}

\section{Mathematics}
For every $x \in \mathbb{R}$,
\begin{equation}
  e^{ix} = \cos x + i \sin x,
  \qquad
  \int_{-\infty}^{\infty} e^{-t^2}\,dt = \sqrt{\pi}.
\end{equation}

\section{Tables}
\begin{center}
  \begin{tabular}{llc}
    \toprule
    Package & Purpose & Loaded \\
    \midrule
    amsmath & mathematics & yes \\
    booktabs & tables & yes \\
    hyperref & links & yes \\
    \bottomrule
  \end{tabular}
\end{center}

\end{document}
`,
    },
  },
  beamer: {
    label: 'Beamer slides',
    main: 'slides.tex',
    files: {
      'slides.tex': String.raw`\documentclass{beamer}
\usetheme{Madrid}
\usepackage{tikz}

\title{Slides in the browser}
\author{A. Speaker}
\date{\today}

\begin{document}

\begin{frame}
  \titlepage
\end{frame}

\begin{frame}{Overlays}
  \begin{itemize}
    \item<1-> First point
    \item<2-> Second point, on the next slide
  \end{itemize}
  \begin{block}{A block}
    $a^2 + b^2 = c^2$
  \end{block}
\end{frame}

\begin{frame}{A picture}
  \centering
  \begin{tikzpicture}
    \draw[thick, blue] (0,0) circle (1);
    \draw[->] (-1.5,0) -- (1.5,0);
    \draw[->] (0,-1.5) -- (0,1.5);
  \end{tikzpicture}
\end{frame}

\end{document}
`,
    },
  },
  acmart: {
    label: 'ACM paper',
    main: 'paper.tex',
    files: {
      'paper.tex': String.raw`\documentclass[sigconf]{acmart}

\begin{document}

\title{A Paper Typeset in the Browser}
\author{A. Author}
\affiliation{
  \institution{A University}
  \city{A City}
  \country{A Country}}
\email{author@example.org}

\begin{abstract}
  The abstract of the paper.
\end{abstract}

\maketitle

\section{Introduction}
The text of the paper, with a citation~\cite{knuth}.

\begin{thebibliography}{1}
\bibitem{knuth} Donald E. Knuth. 1984. \emph{The \TeX book}.
  Addison-Wesley.
\end{thebibliography}

\end{document}
`,
    },
  },
  ieee: {
    label: 'IEEE paper',
    main: 'paper.tex',
    files: {
      'paper.tex': String.raw`\documentclass[conference]{IEEEtran}
\usepackage{amsmath,graphicx,cite}

\begin{document}

\title{A Paper Typeset in the Browser}
\author{\IEEEauthorblockN{A. Author}
  \IEEEauthorblockA{A University\\ author@example.org}}

\maketitle

\begin{abstract}
  The abstract of the paper.
\end{abstract}

\section{Introduction}
The text of the paper, with a citation~\cite{knuth}.

\begin{thebibliography}{1}
\bibitem{knuth} D.~E. Knuth, \emph{The \TeX book}. Addison-Wesley, 1984.
\end{thebibliography}

\end{document}
`,
    },
  },
};
