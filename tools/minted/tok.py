"""Dumps the tokens of Pygments, merged as minted merges them.

    python3 -I tools/minted/tok.py LEXER FILE

TeX Live's Pygments (the one latexminted bundles), through its public API
only (clean-room rule): what a lexer of retex-highlight must give back.
"""
import sys
sys.path.insert(0, '/usr/share/texlive/texmf-dist/scripts/minted/pygments-2.19.1-py3-none-any.whl')
from pygments.lexers import get_lexer_by_name
from pygments.token import STANDARD_TYPES
lexer, path = sys.argv[1:3]
lx = get_lexer_by_name(lexer, stripnl=False, ensurenl=True)
lx.add_filter('tokenmerge')
def short(t):
    parts = []
    while t.parent is not None:
        parts.append(STANDARD_TYPES.get(t, '?' + str(t)))
        t = t.parent
    return '+'.join(reversed(parts))
for t, v in lx.get_tokens(open(path).read()):
    print(f'{short(t):10} {v!r}')
