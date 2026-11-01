r"""The expected outputs of retex-highlight's tests, from TeX Live's latexminted.

    python3 -I tools/minted/oracle.py [--all] [FIXTURE...]

A fixture is a file `crates/retex-highlight/tests/data/LEXER/CASE`: code
for lexer LEXER, with options in `CASE.opts` if it exists (one
`key=value` per line, minted's `pyopt` keys: `escapeinside=||`). This
writes `CASE.minted`, the `.highlight.minted` file latexminted makes of
it, for the fixtures that have none (all of them with `--all`, the given
ones if any).

latexminted runs as minted runs it: in batch mode, on a `.data.minted`
file with all of minted's options, in a temporary directory. Its program
outputs are all this uses (clean-room rule). It needs a Python that
latexminted 0.6 works with (3.14 does not): LATEXMINTED_PYTHON, by
default `uv python find 3.13`.
"""
import os, pathlib, subprocess, sys, tempfile

DEFAULTS = dict(lexer="", commandprefix="PYG", autogobble="false", encoding="utf8",
  extrakeywords="", extrakeywordsconstant="", extrakeywordsdeclaration="",
  extrakeywordsnamespace="", extrakeywordspseudo="", extrakeywordsreserved="",
  extrakeywordstype="", funcnamehighlighting="true", gobble="0", gobblefilter="0",
  keywordcase="none", literalenvname="MintedVerbatim", mathescape="false",
  python3="true", rangeregexmatchnumber="1", rangeregexdotall="false",
  rangeregexmultiline="false", startinline="false", stripall="false", stripnl="false",
  texcl="false", texcomments="false", tokenmerge="true", codetagify="", escapeinside="",
  literatecomment="", rangestartstring="", rangestartafterstring="", rangestopstring="",
  rangestopbeforestring="", rangeregex="")
TIMESTAMP = "20261101104234"
DATA = pathlib.Path(__file__).resolve().parents[2] / 'crates/retex-highlight/tests/data'


def python():
    p = os.environ.get('LATEXMINTED_PYTHON')
    if p:
        return p
    return subprocess.run(['uv', 'python', 'find', '3.13'], capture_output=True,
                          text=True, check=True).stdout.strip()


def q(s):
    return '"' + s.replace('\\', '\\\\').replace('"', '\\"') + '"'


def highlight(lexer, code, opts):
    """The .highlight.minted text, or (None, latexminted's messages)."""
    opts = dict(DEFAULTS, lexer=lexer, **opts)
    with tempfile.TemporaryDirectory() as d:
        body = ['[', '{', '"command": "highlight",', '"code":', '"""\\']
        body.append(code.replace('\\', '\\\\').replace('"', '\\"') + '""",')
        for k, v in opts.items():
            body.append(f'"pyopt.{k}": {q(v)},')
        for k, v in dict(jobname="t", timestamp=TIMESTAMP, currentfilepath="",
                         currentfile="", inputlineno="1", cachepath="_minted/",
                         highlightfilename="X.highlight.minted").items():
            body.append(f'{q(k)}: {q(v)},')
        body += ['},', ']']
        pathlib.Path(d, '_minted').mkdir()
        pathlib.Path(d, '_AAAA.data.minted').write_text('\n'.join(body) + '\n')
        # The variables TeX Live's engines set for the programs they run.
        env = dict(os.environ, SELFAUTOLOC='/usr/bin', SELFAUTODIR='/usr', SELFAUTOPARENT='/')
        r = subprocess.run([python(), '/usr/bin/latexminted', 'batch', '--timestamp',
                            TIMESTAMP, 'AAAA'], cwd=d, env=env, capture_output=True, text=True)
        out = pathlib.Path(d, '_minted', 'X.highlight.minted')
        if out.exists():
            return out.read_text(), None
        msgs = ''.join(f.read_text() for f in pathlib.Path(d).glob('*.message.minted'))
        return None, msgs or r.stderr[-2000:]


def main():
    args = sys.argv[1:]
    every = '--all' in args
    args = [a for a in args if a != '--all']
    fixtures = [pathlib.Path(a).resolve() for a in args] or sorted(
        p for p in DATA.glob('*/*') if p.suffix not in ('.minted', '.opts'))
    for f in fixtures:
        expected = f.with_name(f.name + '.minted')
        if expected.exists() and not (every or args):
            continue
        opts = {}
        o = f.with_name(f.name + '.opts')
        if o.exists():
            for line in o.read_text().splitlines():
                if line.strip():
                    k, v = line.split('=', 1)
                    opts[k] = v
        out, err = highlight(f.parent.name, f.read_text(), opts)
        if out is None:
            print(f'{f}: latexminted failed:\n{err}', file=sys.stderr)
            continue
        expected.write_text(out)
        print(f'wrote {expected.relative_to(DATA)}')


if __name__ == '__main__':
    main()
