## Writing style for the documentation and users manual

Any written text must read as a document written by a human academic, not as
AI-generated text. Apply the following rules consistently when writing or
rewriting any prose in the retex project:

- **Avoid em-dashes** (`---`). Use parentheses for short asides, commas for
  brief qualifiers, or split into separate sentences for longer clauses.
  Em-dashes are the single strongest tell of AI-generated prose; treat them
  as a code-smell.
- **Qualify "first" claims**. Use "to our knowledge", "we are aware of no
  prior", "we are not aware of an existing equivalent" instead of bare
  "first", "novel", "unprecedented".
- **Cut meta-commentary**. Avoid sentences that talk *about* the structure
  of the text ("Taken together…", "We walk through…", "The unifying claim
  behind every advance below…"). Make substantive claims directly.
- **Avoid weasel-words and hyperbole**: "qualitative departure",
  "paradigm shift", "groundbreaking", "pioneers", "revolutionary",
  "severely bottlenecked", "simply not possible", "silently baked in".
  Prefer measured, technical phrasing.
- **Avoid bombastic rhetorical structures**: "This is not X but Y";
  "Not just X but Y"; "X is itself novel". State the substantive claim
  and let it stand on its own.
- **Avoid AI-typical adverbs**: "genuinely", "truly", "fundamentally",
  "indeed", "crucially" (unless precise). Use only where they carry
  technical weight.
- **Use precise terminology**. Prefer technical terms over generic ones
  ("compliance with ethical and legal standards becomes a property of the
  trained model that can be formally verified" beats "trustworthiness is
  baked in").
- **Triadic lists**: don't compulsively use "X, Y, and Z" structures.
  Pairs and single items are fine.
- **Citations**: use `\textcite{...}` when the author is the subject of a
  sentence, `\cite{...}` for parenthetical reference.
- **No marketing voice**: avoid "retex pioneers...", "retex delivers
  the first...", "this unique combination of...", "a distinctly European
  paradigm", "Empowering key actors". Prefer "retex addresses this gap
  with..." or simple factual descriptions of what the project does.
- **Avoid "X rather than Y" praise contrasts** ("part of the method rather
  than an add-on", "steerable by design rather than only post-hoc
  interpretable"). Drop the foil, or use "in addition to" when both hold.
  Keep "rather than" only for technical contrasts ("in a social
  representational space rather than in raw pixel space").
- **Avoid "requires more than X: it requires Y"** and similar set-ups; say
  "also requires Y".
- **Avoid empty evaluative qualifiers and stock phrases**: "where it
  matters", "stringent", "principled", "meaningful", "first-class",
  "opens new possibilities", "yield" used for "give". Delete the word or
  replace it with something checkable (a number, a criterion).
- **Limit colons**. The "claim: elaboration" sentence and the
  "X, Y and Z: ..." construction (a list followed by a colon) are strong
  AI-rhythm tells when repeated. Prefer two sentences or a relative
  clause; keep colons for introducing lists or definitions.
- **Don't repeat an evaluative word in close succession** (e.g.
  "demanding" twice within three lines).
- **Be factual, not performative**. Describe what retex does and what
  the document's properties cause; don't address or coach the reader.
  Avoid "for you to decide", "what needs your care", "what retex does
  for you", "you need no package", and aphoristic contrasts such as
  "makes the file valid, not beautiful". Prefer impersonal, checkable
  statements ("RGB colours outside the paper's range print duller").
  Section and paragraph headings name the topic ("The conversion"),
  not a promise to the reader.
- **No vendor or commercial product names** in the user documentation
  (for example the preflight tool used in testing). Name standards and
  public specifications instead (PDF/X-4, GWG 2022).

When in doubt, ask: would a senior academic write this sentence, or does
it sound like a press release?

