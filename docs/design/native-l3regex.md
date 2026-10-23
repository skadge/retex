# Design: expl3's regular expressions, natively

l3regex (expl3's `l3regex.dtx`) compiles a regular expression into an
automaton kept in `\toks` registers and runs it token by token with TeX
macros, the threads in intarrays. mhchem's `\ce` matches dozens of
precompiled regexes per formula, codehigh and tabularray's documentation
match regexes against whole code listings: millions of macro calls per
pass. With the intarray functions native (`retex-lua/src/intarray.rs`),
what remained was l3regex's own macro work. The code is
`retex-engine/src/native/l3regex.rs` and its submodules.

## Level

The natives replace whole operations, at the internal functions every
public one goes through:

| native | behind |
|---|---|
| `\__regex_if_match:nn` | `\regex_match:nnTF`, `:NnTF`, `\regex_if_match…`, `\tl_if_regex_match…` |
| `\__regex_count:nnN` | `\regex_count:nnN`, `:NnN` |
| `\__regex_extract_once:nnN`, `\__regex_extract_all:nnN` | `\regex_extract_once/all:nnN(TF)`, `:NnN(TF)` |
| `\__regex_split:nnN` | `\regex_split:nnN(TF)`, `:NnN(TF)` |
| `\__regex_replace_once_aux:nnN`, `\__regex_replace_all_aux:nnN` | `\regex_replace_once/all:nnN(TF)`, `:NnN(TF)` |

The regex cases go through the same functions: `\regex_match_case:nn(TF)`
through `\__regex_if_match:nn` with `\__regex_case_build:e {…}` as first
argument, `\regex_replace_case_once:nN(TF)` and `…_all:nN(TF)` through
the replacement functions with `\__regex_replacement:e {\tl_item:nn …}`
or `\__regex_case_replacement:e {…}` as second.

Their first argument is `\__regex_build:n {<regex>}` (compiled natively)
or `\__regex_build:N <variable>` (the compiled form TeX stored, read
back); the replacements' second argument is `\__regex_replacement:n
{<text>}`. The conditionals' `\__regex_return:` and the code after the
operation's group (`\tl_set_eq:NN #3 \g__regex_tmp_tl`, `\int_set:Nn #3
{<n>}`, `\__regex_extract_seq:N #3`) run as TeX: the native code leaves
the latter in the input.

Matching regexes natively with a regex engine of our own would have been
simpler, but l3regex has its own semantics in the corners (which of two
empty matches counts, the submatches of repeated and alternative groups,
lazy quantifiers inside groups, its priority order of threads), and the
intarrays it leaves are visible. So the natives reproduce l3regex step
by step instead:

- `syntax.rs` transcribes the compiler (`\__regex_compile:n` with its
  modes, catcode tests, classes, quantifiers, `\c{…}`), and the
  replacement compiler, function by function, producing the same
  compiled form (as a list of items, one per token of the token list TeX
  stores, so a regex variable compiled by TeX reads back into the same
  list);
- `nfa.rs` builds the automaton as `\__regex_build:N` does (the same
  state numbers, the same actions in each state's `\toks` in the same
  order, the same register juggling for repeated groups) and runs it as
  `\__regex_match_one_token:nnN` does: threads in priority order, free
  transitions with the `\g__regex_state_active_intarray` checks, a
  success dropping the lower-priority threads (`\prg_break:`), the tokens
  after a success replayed for the next match.

## What is reproduced

Everything inside the operation's group is local and vanishes; what
remains, and what the natives reproduce exactly:

- `\g__regex_success_bool`, `\g__regex_tmp_tl` (the result, or the
  regex as `\__kernel_str_to_other_fast:n` made it), `\g__regex_balance_tl`
  and the global definition of `\__regex_replacement_balance_one_match:n`;
  with cases `\g__regex_case_int` (set by the automaton's actions as it
  runs), `\g__regex_case_balance_tl` and `\g__regex_case_replacement_tl`
  (the replacements in l3regex's compiled form);
- `\g__tl_analysis_result_tl`, the analysis of the token list
  (`\tl_analysis_map_inline:nn`). The brace in the representation of a
  brace is lowercased: `\__tl_analysis_disable_char:N` sets the
  `\lccode` of every other character it meets to 32, so a `}` that is
  not an end-group token earlier in the list turns the `}` of a later
  begin-group's representation into a character 32 (observed);
- the auxiliaries that mapping functions define globally:
  `\__int_map_<n>:w`, `\__tl_map_<n>:w` (one level per nested replay;
  the end marker is matched outside the analysis map, one level lower),
  `\__tl_analysis_map_inline_<n>:wNw`;
- the intarrays, through `LuaHost::intarray_set`: the final value of
  every entry the TeX code writes (state flags, thread records,
  submatches, brace depths), none other;
- `\lastnamedcs`, the last `\csname` of the TeX code: `\prg_replicate:nn`
  in `\__regex_action_submatch:nN` and `\__regex_extract:`, the
  `\tl_build_…` levels of `\l__regex_matched_analysis_tl` (a new level
  after 5, 25, 125, … additions since `\tl_build_begin:N`, observed), the
  mapping auxiliaries, the flag test of `\__regex_group_end_extract_seq:N`,
  or `\__prg_replicate_first_0:n` after a replacement.

## What declines

The TeX code runs, with its messages, for:

- syntax on which l3regex issues a message (errors and warnings of the
  regex or the replacement), and for `\u` in regexes, `\c{<regex>}` that
  is not a list of names (`\__regex_item_cs:n`, nested matching), category
  groups `\cX(…)` in replacements, submatches or `\c`/`\u` inside `\c{…}`
  of a replacement, `\u` of something other than a parameterless macro;
- results and extracted submatches whose braces do not balance (TeX adds
  braces and an error);
- `\peek_regex…`, which is not native;
- token lists with tokens the analysis would not classify as expected
  (`out_param` tokens), the null control sequence in a `\c{…}` test;
- `\globaldefs`, a pending `\afterassignment`, unusual values of l3regex's
  variables, other definitions of any of the ~450 macros involved
  (l3regex's and the expl3 functions it uses);
- before the first intarray function ran (the Lua tables are reached
  through it), and automata beyond LuaTeX's 65 535 registers.

## Tests

`crates/retex-cli/tests/native_l3regex.rs` runs documents with and
without natives and compares the logs: after each operation it writes the
result (every token with its category, through Lua), the global variables,
the mapping auxiliaries, `\lastnamedcs` and the first entries of the
intarrays. Fixed cases cover every operation, long token lists, chains of
matches (replays nested seven deep), empty matches, `\K`, resetting groups,
caseless matching, the replacement escapes, and the paths that decline;
1 200 random cases mix regexes of the supported syntax (and some that
decline) with token lists of every category. Larger random runs (3 200
cases) were identical too.

## Results

User time per pass on a loaded machine, before (main) and after
(lualatex): tabularray's documentation 91 s to 26 s (120 s); arXiv
2207.01162 (mhchem) 4.1 s to 1.1 s (6.0 s); the l3regex benchmark (200
replacements on a 60-token list) 3.0 s to 0.05 s (3.4 s). PDFs identical
with and without natives. A document that switches expl3's debugging on
and off (tabularray's documentation under another job name) gets other
definitions of the kernel functions, and the natives decline.

## Next steps

- Precompiled regexes: cache the automaton of a regex variable (mhchem
  matches the same constants again and again) and of a regex string.
- `\peek_regex…`, `\u` in regexes, `\c{<regex>}`, category groups in
  replacements.
- `\regex_set:Nn` and friends (compiling only): not hot, but they would
  let the tests compare compiled forms directly.
