// The documents a new project can start from.

export const EXAMPLES = {
  // The manual (docs/manual), which a first visit opens. Its files are on
  // the site, in `manual/` with their list, `files.txt` (`cargo xtask
  // wasm --site` copies them there): see `siteFiles`.
  manual: {
    label: 'The retex manual',
    main: 'retex-manual.tex',
    site: 'manual/',
    facts: 'and a sandbox',
  },
  article: {
    label: 'Article',
    main: 'main.tex',
    files: {
      'main.tex': String.raw`\documentclass[11pt,a4paper]{article}
\usepackage{retexdemo}
% The references are in refs.bib; biber sorts and formats them, in the
% browser too.
\usepackage[style=numeric-comp, sorting=nyt, maxbibnames=4]{biblatex}
\addbibresource{refs.bib}

\title{\textbf{retex}: a \TeX{} engine that reruns itself,\\
  so that you do not have to}
\author{The retex authors\thanks{And a compiler that refuses to let them
  forget a semicolon.}}
\date{\today}

\begin{document}
\maketitle

\begin{abstract}
  For almost fifty years, \TeX{} users have performed the same ritual:
  compile, read \emph{Rerun to get cross-references right}, compile again,
  and compile a third time out of superstition. We present retex, a
  Lua\LaTeX-compatible engine that performs the ritual on its own, explains
  its errors in complete sentences, and runs in the very browser tab you are
  reading this in. We prove a theorem nobody asked for
  (\cref{thm:deadline}), plot data nobody collected (\cref{fig:plot}), and
  draw a diagram that is, for once, accurate (\cref{fig:pipeline}).
\end{abstract}

\begin{tryit}
  Edit this text: the PDF follows as you type. Break something on purpose
  (delete a closing brace, misspell \verb|\section|) and watch the problems
  panel under the source. The fonts and colours are in
  \texttt{retexdemo.sty}, beside this file. Drop figures, styles or
  bibliographies on the file list to use them: nothing leaves your
  computer. Add an entry to \texttt{refs.bib} and cite it: biber runs on
  its own.
\end{tryit}

\section{Introduction}
The classic \TeX{} workflow, unchanged since \emph{The \TeX{}book}~\cite{texbook}
and dutifully inherited by \LaTeX~\cite{lamport}, is a loop:
\begin{enumerate}
  \item write;
  \item compile;
  \item scroll through four thousand lines of log;
  \item find \texttt{!~Undefined control sequence} on line 3812;
  \item go to 1, slightly older.
\end{enumerate}
retex shortens it. Errors point at the line of \emph{your} file that caused
them, with a hint about what to do next. Passes are repeated until the
cross-references stop changing, which is why the references to
\cref{thm:deadline} and \cref{sec:evaluation} above already work, although
they point forward. And the whole engine, compiled to WebAssembly, typesets
this document inside the page.

\section{Theory}
\begin{definition}[Rerun anxiety]
  The \emph{rerun anxiety} of an author is the number of passes they run
  after the cross-references are already right.
\end{definition}

The number of passes a document needs is the first at which its auxiliary
file stops changing. Authors, however, run more:
\begin{equation}\label{eq:passes}
  P_{\text{retex}} = \min\bigl\{\, n \in \mathbb{N} \bigm|
    \operatorname{aux}_n = \operatorname{aux}_{n-1} \bigr\},
  \qquad
  P_{\text{author}} = P_{\text{retex}}
    + \underbrace{\left\lceil \frac{\text{anxiety}}{\text{trust}}
      \right\rceil}_{\text{“just to be sure”}} .
\end{equation}
Since trust in a \TeX{} engine is famously small, \cref{eq:passes} explains
most of the electricity consumed by academia in the week before a deadline.

\begin{theorem}[The deadline inequality]\label{thm:deadline}
  For every document~$D$ and every author with a deadline~$t_d$,
  \begin{equation}
    \int_{t_0}^{t_d} \frac{\mathrm{d}\,\text{progress}}{\mathrm{d}t}\,
      \mathrm{d}t
    \;\le\;
    \sum_{k=1}^{\infty} \frac{\text{compile}_k}{2^k}
    \;+\; \oint_{\partial\,\text{log}} \text{warnings} \cdot \mathrm{d}\ell
    \;-\; \lim_{\varepsilon \to 0^+} \frac{\text{sleep}(\varepsilon)}{\varepsilon} .
  \end{equation}
\end{theorem}

\begin{proof}
  Left as an exercise to the reviewer, who will in any case ask for a
  longer one.
\end{proof}

The classification of boxes follows directly:
\[
  \mathbf{B} =
  \begin{pmatrix}
    \text{overfull} & \text{underfull} \\[2pt]
    \text{badness } 10\,000 & \text{fine, actually}
  \end{pmatrix},
  \qquad
  \det \mathbf{B} = \text{a long night}.
\]

\section{Architecture}
\Cref{fig:pipeline} shows what happens when you type a letter in the
source. Each part of it is real, which makes this the most trustworthy
figure in the document.

\begin{figure}[ht]
  \centering
  \begin{tikzpicture}[
      node distance = 8mm and 14mm,
      box/.style = {draw=ink, line width=0.8pt, rounded corners=3pt,
        fill=paper, minimum height=10mm, align=center,
        font=\sffamily\small},
      output/.style = {box, fill=white, minimum width=16mm},
      arrow/.style = {-{Stealth[length=2.2mm]}, line width=0.8pt, ink}]
    \node[box] (src) {your\\\texttt{main.tex}};
    \node[box, right=of src, fill=ink, text=white, minimum width=30mm,
      minimum height=16mm] (engine) {\textbf{retex}\\[-1pt]
      \scriptsize Rust, as WebAssembly};
    \node[output, right=of engine, yshift=12mm] (pdf) {PDF};
    \node[output, right=of engine] (svg) {SVG};
    \node[output, right=of engine, yshift=-12mm] (odf) {ODT, ODP};
    \node[box, below=of engine, fill=white, draw=sage, text=sage]
      (tree) {\TeX{} packages, fetched once\\and kept in the browser};
    \draw[arrow] (src) -- (engine);
    \foreach \o in {pdf, svg, odf} \draw[arrow] (engine.east) -- (\o.west);
    \draw[arrow, sage] (tree) -- (engine);
    \draw[arrow, ember] (engine.north west) ++(4mm,0)
      arc[start angle=180, end angle=0, radius=11mm]
      node[pos=0.5, above, font=\sffamily\scriptsize, text=ember]
        {rerun until the references settle};
  \end{tikzpicture}
  \caption{What retex does with your keystrokes.}
  \label{fig:pipeline}
\end{figure}

\section{Evaluation}\label{sec:evaluation}
We compared the time spent reading logs with a classic engine and with
retex, as a function of the length of the document. The results are in
\cref{fig:plot}; the curves are invented, but the feeling is genuine.

\begin{figure}[ht]
  \centering
  \begin{tikzpicture}
    \begin{axis}[
        width=0.82\linewidth, height=6cm,
        axis lines=left, xmin=0, xmax=100, ymin=0, ymax=60,
        xlabel={pages}, ylabel={minutes reading the log},
        label style={font=\sffamily\small},
        tick label style={font=\sffamily\footnotesize},
        legend cell align=left,
        legend style={draw=none, fill=none, font=\sffamily\small,
          at={(0.03,0.97)}, anchor=north west},
        every axis plot/.append style={line width=1.4pt, smooth,
          samples=60}]
      \addplot[ember, domain=0:100, name path=classic] {0.06*x^1.5};
      \addlegendentry{a classic engine}
      \addplot[sage, domain=0:100, name path=retex] {2*ln(1+x)};
      \addlegendentry{retex}
      \addplot[ember, opacity=0.12, forget plot]
        fill between[of=classic and retex, soft clip={domain=22:100}];
      \node[font=\sffamily\small, text=ember] at (axis cs:80,20)
        {time given back};
      \node[pin={[pin edge={ink, thick}, font=\sffamily\scriptsize,
        text=ink, align=center]180:{your thesis,\\the night before}}]
        at (axis cs:85,47) {};
    \end{axis}
  \end{tikzpicture}
  \caption{Minutes spent in the log against the length of the document
    (data made up for this figure).}
  \label{fig:plot}
\end{figure}

What the minutes go to is summed up in \cref{tab:messages}: retex keeps
\TeX's messages, so that searching for them still works, and adds where
they come from and what to do about them.

\begin{table}[ht]
  \centering
  \begin{tabular}{@{}ll@{}}
    \toprule
    \TeX{} says & which means \\
    \midrule
    \texttt{Missing \$ inserted} & an underscore outside of mathematics \\
    \texttt{Undefined control sequence} & a typo, or a package not loaded \\
    \texttt{Overfull \textbackslash hbox} & a word that sticks out of the margin \\
    \texttt{Rerun to get cross-references right} & nothing, any more \\
    \bottomrule
  \end{tabular}
  \caption{\TeX's messages, translated.}
  \label{tab:messages}
\end{table}

\section{Conclusion}
We have shown that a \TeX{} engine can rerun itself, point at your
mistakes, and fit in a browser tab, all without changing a single line of
your documents. Future work includes a sequel~\cite{rerun}, a study of
programs that explain themselves~\cite{literate, goto}, and a theorem about
bibliographies, for which the margin of this document is, as usual, too
narrow. The bibliography below was sorted by biber, which ran in this
browser tab between two passes~\cite{biblatex, luatex}.

\printbibliography

\end{document}
`,
      'refs.bib': String.raw`% The references of the article, formatted by biblatex and biber.
@book{texbook,
  author    = {Donald E. Knuth},
  title     = {The {\TeX}book},
  publisher = {Addison-Wesley},
  year      = {1984},
}
@book{lamport,
  author    = {Leslie Lamport},
  title     = {{\LaTeX}: A Document Preparation System},
  edition   = {2},
  publisher = {Addison-Wesley},
  year      = {1994},
}
@article{literate,
  author  = {Donald E. Knuth},
  title   = {Literate Programming},
  journal = {The Computer Journal},
  volume  = {27},
  number  = {2},
  pages   = {97--111},
  year    = {1984},
}
@article{goto,
  author  = {Edsger W. Dijkstra},
  title   = {Go To Statement Considered Harmful},
  journal = {Communications of the ACM},
  volume  = {11},
  number  = {3},
  pages   = {147--148},
  year    = {1968},
}
@manual{biblatex,
  author = {Philip Kime and Moritz Wemheuer and Philipp Lehman},
  title  = {The \texttt{biblatex} Package},
  note   = {Programmable bibliographies and citations},
  year   = {2024},
}
@manual{luatex,
  author = {{LuaTeX development team}},
  title  = {{Lua\TeX} Reference Manual},
  year   = {2023},
}
@unpublished{rerun,
  author = {{The retex authors}},
  title  = {Rerun to Get Cross-References Right: A Retrospective},
  note   = {To appear, after one more pass},
  year   = {2026},
}
`,
      'retexdemo.sty': String.raw`% The style of the article: fonts, colours, figures and the "Try it" box.
\NeedsTeXFormat{LaTeX2e}
\ProvidesPackage{retexdemo}[2026/10/24 The style of retex's demo article]
\RequirePackage[margin=2.5cm]{geometry}
\RequirePackage{amsmath,amssymb,amsthm}
\RequirePackage{fontspec}
\setmainfont{LibertinusSerif}[
  Extension = .otf, UprightFont = *-Regular, ItalicFont = *-Italic,
  BoldFont = *-Semibold, BoldItalicFont = *-SemiboldItalic]
\setsansfont{LibertinusSans}[
  Extension = .otf, UprightFont = *-Regular, ItalicFont = *-Italic,
  BoldFont = *-Bold]
\setmonofont{Inconsolatazi4}[
  Extension = .otf, UprightFont = *-Regular, BoldFont = *-Bold, Scale = 0.95]
\RequirePackage{xcolor}
\RequirePackage{booktabs}
\RequirePackage{tikz}
\usetikzlibrary{arrows.meta, positioning, calc, shapes.geometric}
\RequirePackage{pgfplots}
\pgfplotsset{compat=1.18}
\usepgfplotslibrary{fillbetween}
\RequirePackage{tcolorbox}

% The colours of this document.
\definecolor{ink}{HTML}{1F3A5F}
\definecolor{ember}{HTML}{D1495B}
\definecolor{sage}{HTML}{588B8B}
\definecolor{paper}{HTML}{EDF2F7}

\newtcolorbox{tryit}{colback=paper, colframe=ink,
  boxrule=0pt, leftrule=3pt, arc=2pt, left=10pt, fonttitle=\sffamily\bfseries,
  coltitle=ink, colbacktitle=paper, title={Try it}, attach title to upper={\quad}}

% Links in the colour of the text, references with their names.
\RequirePackage[colorlinks, allcolors=ink]{hyperref}
\RequirePackage[capitalise, noabbrev]{cleveref}

% Theorems, after cleveref so that it knows their names.
\newtheorem{theorem}{Theorem}
\theoremstyle{definition}
\newtheorem{definition}{Definition}
`,
    },
  },
  beamer: {
    label: 'Beamer slides',
    main: 'slides.tex',
    files: {
      'slides.tex': String.raw`\documentclass{retexslides}
\usepackage{pgfplots}
\pgfplotsset{compat=1.18}
\usetikzlibrary{arrows.meta, positioning}

\title{\TeX{}, in a browser tab}
\subtitle{No installation, no rerun, no excuses}
\author{The retex authors}
\date{\today}

\begin{document}

\begin{frame}[plain]
  \titlepage
\end{frame}

\begin{frame}{Why another \TeX{} engine?}
  \begin{itemize}
    \item<1-> \TeX{} typesets beautifully
    \item<2-> its messages were written for a teletype
      \begin{itemize}
        \item \texttt{! Missing \$ inserted.}
      \end{itemize}
    \item<3-> and it still asks you to run it again
  \end{itemize}
  \vfill
  \uncover<4->{%
    \begin{alertblock}{retex}
      LuaLaTeX documents, unchanged. It reruns itself, points at your
      line, and fits in this page.
    \end{alertblock}}
\end{frame}

\section{How it works}

\begin{frame}{From a keystroke to a page}
  \centering
  \begin{tikzpicture}[
      node distance = 6mm and 12mm,
      box/.style = {rounded corners=3pt, minimum height=12mm,
        minimum width=26mm, align=center, font=\small},
      arrow/.style = {-{Stealth[length=2.4mm]}, line width=1pt}]
    \node[box, fill=mist] (src) {your\\\texttt{slides.tex}};
    \node<2->[box, fill=violet, text=white, right=of src] (engine)
      {\textbf{retex}\\\scriptsize Rust, as WebAssembly};
    \node<3->[box, fill=mist, right=of engine] (pdf) {PDF};
    \node<4->[box, fill=mist, below=of pdf] (odp) {ODP};
    \draw<2->[arrow, slate] (src) -- (engine);
    \draw<3->[arrow, slate] (engine) -- (pdf);
    \draw<4->[arrow, slate] (engine.south east) -- (odp.west);
    \draw<2->[arrow, rose] (engine.north west) ++(5mm, 0)
      arc[start angle=180, end angle=0, radius=8mm]
      node[midway, above, font=\scriptsize, text=rose] {until stable};
  \end{tikzpicture}
  \vfill
  \uncover<4->{\small\color{slate} The export menu turns this deck
    into an Impress presentation, overlays and all.}
\end{frame}

\begin{frame}{The rerun law}
  \begin{block}{Passes, as seen by the engine}
    \centering
    $\displaystyle P = \min\bigl\{\, n \;\big|\; \mathrm{aux}_n
      = \mathrm{aux}_{n-1} \bigr\}$
  \end{block}
  \begin{alertblock}{Passes, as seen by an author}
    \centering
    $\displaystyle P_{\text{author}} = P + \left\lceil
      \frac{\text{anxiety}}{\text{trust}} \right\rceil
      \quad\text{with}\quad \text{trust} \to 0$
  \end{alertblock}
\end{frame}

\begin{frame}[plain]
  \statement{retex already ran it again.\\
    {\color{violet}You may stop pressing the button.}}
\end{frame}

\section{The evidence}

\begin{frame}{What people do while LaTeX compiles}
  \framesubtitle{A survey of nobody, with great confidence}
  \centering
  \begin{tikzpicture}
    \begin{axis}[
        xbar, width=0.82\linewidth, height=0.58\textheight,
        bar width=4.5mm, xmin=0, xmax=50, axis x line=none,
        axis y line*=left, y axis line style={draw=none},
        ytick=data, tick style={draw=none},
        symbolic y coords={read the log, question their choices,
          make tea, check e-mail},
        nodes near coords={\pgfmathprintnumber[assume math mode]{\pgfplotspointmeta}\,\%},
        nodes near coords style={font=\small, text=navy},
        tick label style={font=\small, text=navy},
        enlarge y limits=0.2]
      \addplot[fill=violet, draw=none] coordinates {
        (2,read the log) (18,question their choices)
        (31,make tea) (42,check e-mail)};
    \end{axis}
  \end{tikzpicture}
\end{frame}

\begin{frame}{Try it}
  \begin{columns}[T]
    \begin{column}{0.48\textwidth}
      \begin{itemize}
        \item edit this slide: the preview follows
        \item add \texttt{\string\pause} between two lines
        \item break a brace on purpose, and read the problems panel
        \item the style is in \texttt{retexslides.cls}: change a colour
      \end{itemize}
    \end{column}
    \begin{column}{0.46\textwidth}
      \centering
      \begin{tikzpicture}[scale=0.9]
        \fill[mist, rounded corners=4pt] (0,0) rectangle (6,4);
        \fill[navy, rounded corners=4pt] (0,3.5) rectangle (6,4);
        \fill[navy] (0,3.5) rectangle (6,3.7);
        \foreach \x/\c in {0.3/rose, 0.6/violet, 0.9/slate}
          \fill[\c] (\x,3.75) circle (0.08);
        \fill[white] (0.3,0.3) rectangle (2.9,3.2);
        \foreach \y in {2.9,2.6,...,0.6}
          \fill[slate!40] (0.5,\y) rectangle ({2.2+0.5*sin(\y*400)},\y+0.1);
        \fill[white] (3.1,0.3) rectangle (5.7,3.2);
        \fill[violet] (3.4,2.6) rectangle (5.4,2.9);
        \foreach \y in {2.2,1.9,...,0.6}
          \fill[navy!25] (3.4,\y) rectangle (5.4,\y+0.1);
        \draw[rose, -{Stealth}, thick] (2.95,1.75) -- (3.05,1.75);
      \end{tikzpicture}
    \end{column}
  \end{columns}
\end{frame}

\begin{frame}[plain]
  \statement{Thank you.\\
    {\color{violet}Now edit this slide.}}
\end{frame}

\end{document}
`,
      'retexslides.cls': String.raw`% retexslides: beamer, in 16:9, with Fira Sans, a navy and violet palette,
% a dark title page and section pages, and a progress bar.
\NeedsTeXFormat{LaTeX2e}
\ProvidesClass{retexslides}[2026/10/24 Modern beamer slides]
\DeclareOption*{\PassOptionsToClass{\CurrentOption}{beamer}}
\ProcessOptions\relax
\LoadClass[aspectratio=169, 11pt]{beamer}

\RequirePackage{fontspec}
\RequirePackage{tikz}
\usetikzlibrary{calc}

% Fonts: Fira Sans, light for large text, semibold for titles.
\setsansfont{FiraSans}[
  Extension = .otf, UprightFont = *-Book, ItalicFont = *-BookItalic,
  BoldFont = *-SemiBold, BoldItalicFont = *-SemiBoldItalic]
\setmonofont{FiraMono}[Extension = .otf, UprightFont = *-Regular,
  BoldFont = *-Bold, Scale = 0.9]
\newfontfamily\lightfont{FiraSans}[Extension = .otf, UprightFont = *-Light,
  BoldFont = *-Medium]
\usefonttheme{professionalfonts}

% Colours.
\definecolor{navy}{HTML}{14172E}
\definecolor{violet}{HTML}{6A4CE0}
\definecolor{rose}{HTML}{E5446D}
\definecolor{mist}{HTML}{F3F2FA}
\definecolor{slate}{HTML}{6B6F86}
\setbeamercolor{normal text}{fg=navy, bg=white}
\setbeamercolor{structure}{fg=violet}
\setbeamercolor{alerted text}{fg=rose}
\setbeamercolor{frametitle}{fg=navy}
\setbeamercolor{block title}{fg=violet}
\setbeamercolor{block body}{fg=navy}
\setbeamercolor{block title alerted}{fg=rose}
\setbeamercolor{block title example}{fg=violet}

\setbeamertemplate{navigation symbols}{}
\setbeamersize{text margin left=12mm, text margin right=12mm}

% Frame titles: left, large, with a short rule under them.
\setbeamerfont{frametitle}{size=\LARGE, series=\bfseries}
\setbeamertemplate{frametitle}{%
  \vskip 7mm
  \usebeamerfont{frametitle}\usebeamercolor[fg]{frametitle}%
  \insertframetitle\par
  \vskip 0.5mm
  {\color{violet}\rule{14mm}{1.2pt}}%
  \ifx\insertframesubtitle\@empty\else
    \par\vskip 1mm{\normalsize\lightfont\color{slate}\insertframesubtitle}%
  \fi
  \vskip 1mm}

% The foot: a progress bar along the bottom and the frame number.
\setbeamertemplate{footline}{%
  \begin{tikzpicture}[overlay]
    \fill[mist] (0, 0) rectangle (\paperwidth, 1.2mm);
    \pgfmathsetmacro\progress{\insertframenumber
      / max(\inserttotalframenumber, 1)}
    \fill[violet] (0, 0) rectangle (\progress\paperwidth, 1.2mm);
  \end{tikzpicture}%
  \hfill{\scriptsize\color{slate}\insertframenumber\,/\,%
    \inserttotalframenumber}\hspace{6mm}\vskip 4mm}

% Lists: violet squares, then rose dashes.
\setbeamertemplate{itemize item}{%
  \raisebox{0.25ex}{\color{violet}\rule{1.1ex}{1.1ex}}}
\setbeamertemplate{itemize subitem}{\color{rose}\rule[0.45ex]{1.2ex}{1.2pt}}
\setbeamertemplate{enumerate item}{\color{violet}\bfseries\insertenumlabel.}
\setlength{\leftmargini}{1.6em}
% More air between items (beamer's sizes reset \@listi to \@listI).
\def\@listI{\leftmargin\leftmargini \topsep 1ex \parsep 0pt \itemsep 0.6em}
\let\@listi\@listI
\def\@listii{\leftmargin\leftmarginii \topsep 0.4ex \parsep 0pt \itemsep 0.2em}

% Blocks: a tinted panel with a coloured edge (violet, rose for alerted
% blocks, slate for examples).
\newcommand\retex@blockbegin[1]{%
  \par\vskip 1ex
  \def\retex@edge{#1}%
  \setbox0=\vbox\bgroup
    \hsize=\dimexpr\linewidth-9mm\relax \linewidth=\hsize
    \ifx\insertblocktitle\@empty\else
      {\color{#1}\bfseries\insertblocktitle\par}\vskip 0.6ex
    \fi
    \color{navy}}
\newcommand\retex@blockend{%
  \egroup
  \noindent\begin{tikzpicture}
    \node[fill=mist, inner xsep=4.4mm, inner ysep=3mm, rounded corners=2pt,
      anchor=north west] (p) {\box0};
    \fill[\retex@edge, rounded corners=1pt]
      (p.north west) rectangle ([xshift=1.2mm]p.south west);
  \end{tikzpicture}\par\vskip 1ex}
\setbeamertemplate{block begin}{\retex@blockbegin{violet}}
\setbeamertemplate{block end}{\retex@blockend}
\setbeamertemplate{block alerted begin}{\retex@blockbegin{rose}}
\setbeamertemplate{block alerted end}{\retex@blockend}
\setbeamertemplate{block example begin}{\retex@blockbegin{slate}}
\setbeamertemplate{block example end}{\retex@blockend}

% The title page, and section pages: dark, with a field of circles.
\newcommand\retex@backdrop{%
  \begin{tikzpicture}[remember picture, overlay]
    \fill[navy] (current page.south west) rectangle (current page.north east);
    % Dots that grow and brighten towards the top right corner.
    \foreach \i in {0,...,15} {
      \foreach \j in {0,...,9} {
        \pgfmathsetmacro\f{max(0, 1 - sqrt(\i*\i + \j*\j)/15)}
        \pgfmathsetmacro\r{0.4 + 3.6*\f*(0.6 + 0.4*abs(sin(37*\i + 61*\j)))}
        \pgfmathsetmacro\o{0.15 + 0.75*\f}
        \fill[\ifodd\numexpr\i+\j\relax rose\else violet\fi, opacity=\o]
          ($(current page.north east) + (-\i*6.5mm - 4mm, -\j*6.5mm - 4mm)$)
          circle (\r pt);
      }
    }
  \end{tikzpicture}}

\setbeamertemplate{title page}{%
  \retex@backdrop
  \vbox to \textheight{\vfill
    {\color{rose}\rule{16mm}{1.4pt}\par}
    \vskip 5mm
    {\color{white}\fontsize{30}{34}\selectfont\bfseries\inserttitle\par}
    \vskip 3mm
    {\color{white!70!violet}\large\lightfont\insertsubtitle\par}
    \vskip 12mm
    {\color{white}\insertauthor\par}
    \vskip 1mm
    {\color{white!60!navy}\small\insertdate\par}
    \vskip 6mm}}

\AtBeginSection{%
  \begingroup
  \setbeamertemplate{footline}{}
  \begin{frame}[plain]
    \retex@backdrop
    \vbox to \textheight{\vfill
      {\color{rose}\Large\lightfont\thesection\par}
      \vskip 2mm
      {\color{white}\fontsize{26}{30}\selectfont\bfseries
        \insertsectionhead\par}
      \vfill}
  \end{frame}
  \endgroup}

% A frame of one large statement: \statement{text}.
\newcommand\statement[1]{%
  \vfill{\fontsize{24}{30}\selectfont\lightfont #1\par}\vfill}
`,
    },
  },
  report: {
    label: 'Report with an index',
    main: 'report.tex',
    files: {
      'report.tex': String.raw`\documentclass[11pt,a4paper]{report}
\usepackage[margin=2.5cm]{geometry}
\usepackage{makeidx}
\usepackage{xcolor}
\usepackage[colorlinks, allcolors=blue!50!black]{hyperref}
% \index entries go to report.idx; makeindex sorts them into report.ind,
% which \printindex reads. retex runs makeindex itself, in the browser too.
\makeindex

\title{A Field Guide to \TeX{} Errors}
\author{The retex authors}
\date{\today}

\begin{document}
\maketitle
\tableofcontents

\chapter{Before you compile}
Every \TeX{} session starts with hope\index{hope} and a blank
file\index{file!blank}. This guide helps you keep the first and fill the
second. Each error\index{error|textbf} has a habitat, a call and a remedy.
Look them up in the index at the end: it was made by makeindex, which retex
ran between two passes.

\section{Where errors live}
Errors live in braces\index{braces|see{grouping}} that were never closed,
in macros\index{macro!undefined} that were never defined, and in the space
between a backslash and the letter you meant to type.
Grouping\index{grouping} is the root of most of them.

\chapter{Common species}
\section{The undefined control sequence}
\index{error!undefined control sequence|(}
The most common species. It is recognised by its call,
\texttt{!~Undefined control sequence}, and by the line number it shows,
which is usually the line after the one at fault. Remedies: check the
spelling\index{spelling}, and load the package\index{package!missing} that
defines the command.
\index{error!undefined control sequence|)}

\section{The runaway argument}
\index{error!runaway argument}
A brace\index{braces} opened in a paragraph and closed in another chapter.
retex points at where the argument started, which is where to look.

\section{The overfull box}
\index{box!overfull}\index{badness}
Not an error at all, but a warning\index{warning} that a line sticks out
into the margin. Rewording a sentence usually helps; so does
hyphenation\index{hyphenation}.

\chapter{After you compile}
\section{Rerunning}
\index{rerun}
\LaTeX{} asks for another run when references\index{references} change.
retex reruns on its own until they stop changing\index{fixed point},
and runs makeindex\index{makeindex} and the bibliography tools in between.

\section{Editing the index}
Add \verb|\index{word}| anywhere in the text: the index below updates as you
type. Subentries are written \verb|\index{word!subentry}|, cross-references
\verb|\index{word|\verb+|+\verb|see{other}}|, and page ranges with
\verb+|(+ and \verb+|)+.\index{index!subentry}\index{index!page range}

\printindex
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
The text of the paper, with a citation~\cite{knuth} (BibTeX formats the
references from \texttt{refs.bib}).

\bibliographystyle{ACM-Reference-Format}
\bibliography{refs}

\end{document}
`,
      'refs.bib': String.raw`% The references of the paper, formatted by BibTeX.
@book{knuth,
  author    = {Donald E. Knuth},
  title     = {The {\TeX}book},
  publisher = {Addison-Wesley},
  address   = {Reading, MA},
  year      = {1984},
}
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
The text of the paper, with a citation~\cite{knuth} (BibTeX formats the
references from \texttt{refs.bib}).

\bibliographystyle{IEEEtran}
\bibliography{refs}

\end{document}
`,
      'refs.bib': String.raw`% The references of the paper, formatted by BibTeX.
@book{knuth,
  author    = {Donald E. Knuth},
  title     = {The {\TeX}book},
  publisher = {Addison-Wesley},
  address   = {Reading, MA},
  year      = {1984},
}
`,
    },
  },
  // Kevin Raymond's florilegium (github.com/kevinraymond/florilegium),
  // with his permission: margins of flowers drawn in Lua. Its files are in
  // web/examples/florilegium, on the site in `examples/florilegium/`.
  florilegium: {
    label: 'Flowers drawn in Lua (florilegium)',
    main: 'showcase.tex',
    site: 'examples/florilegium/',
    facts: 'by Kevin Raymond, MIT License',
  },
};

/// The files of an example on the site (`site`), as bytes: `read(path)`
/// resolves to the bytes of a file of the site.
export async function siteFiles(example, read) {
  const list = new TextDecoder().decode(await read(`${example.site}files.txt`));
  const paths = list.split('\n').filter(Boolean);
  const files = {};
  await Promise.all(paths.map(async (path) => { files[path] = await read(example.site + path); }));
  return files;
}
