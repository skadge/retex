# Environmental impact of AI-assisted development (retex and TeXCraft)

This note estimates the electricity used by the language-model inference
behind the development of retex and TeXCraft, both written with Claude Code
(model Claude Opus 5.5). It records the data, the assumptions and the
arithmetic so that the estimate can be repeated and revised. Anthropic does
not publish energy figures per request or per token, so the result is an
order-of-magnitude estimate with a wide range.

Status as of 2026-12-12.

## Data

Claude Code writes one JSONL transcript per session (and one per subagent)
under `~/.claude/projects/<project-path>/`. Every model response in these
files carries the `usage` record returned by the API. The analysis counts
each API response once (keyed by message id and request id, since a
response that contains several content blocks is logged several times) and
sums five quantities:

- uncached input tokens,
- output tokens (thinking tokens included),
- cache reads, i.e. context tokens served from the prompt cache,
- cache writes with a 5-minute lifetime,
- cache writes with a 1-hour lifetime.

All requests ran at standard speed and standard service tier. The API
reports `inference_geo: "global"`, so the data-centre location is unknown.
About 1.1 million tokens of Claude Haiku 5.5 traffic are negligible and
are left out.

### Coverage

Claude Code deletes transcripts after 30 days by default
(`cleanupPeriodDays`; raised to 365 on 2026-12-12). The TeXCraft
transcripts are complete, since its first commit (2026-11-22) and its
oldest transcript fall on the same day. The retex transcripts only start on
2026-11-09, while the repository starts on 2026-10-16. The logged window
holds 414 of the 1,784 commits made up to 2026-12-12 and 33 of the 57
days. The retex figures are therefore extrapolated in two ways:

- by commit count (factor 1784/414 = 4.31), used as the upper bound and as
  the reference figure below because the early weeks were the most active
  in commits;
- by calendar time (factor 57/33 = 1.73), given for comparison.

### Token counts

| | retex (logged) | retex (extrapolated, ×4.31) | TeXCraft |
|---|---:|---:|---:|
| Period | 2026-11-09 to 12-12 | 2026-10-16 to 12-12 | 2026-11-22 to 12-12 |
| API responses | 16,815 | about 72,500 | 25,950 |
| Uncached input | 35,386 | 0.15 M | 54,580 |
| Output | 11.5 M | 49.4 M | 19.8 M |
| Cache reads | 5,189 M | 22,362 M | 6,447 M |
| Cache writes (5 min) | 24.2 M | 104 M | 69.8 M |
| Cache writes (1 h) | 31.8 M | 137 M | 22.9 M |
| **Total** | **5.26 G** | **22.7 G** | **6.56 G** |

Cache reads make up 98 to 99 % of all tokens. In an agentic session every
model call re-reads the whole conversation so far, and these re-reads are
served from the prompt cache.

## Method

Two independent estimates are made, one from published energy-per-token
figures (bottom-up) and one from the API price (top-down). They differ by
about an order of magnitude, and the central estimate is placed between
them.

### Weighting token types

The token types differ widely in compute cost. An output token requires a
full decoding step. Input and cache-write tokens are processed in parallel
during prefill, which costs much less per token. A cache read skips prefill
entirely, and its remaining cost is the attention over the stored context
during decoding plus the memory that holds the cache.

The weights follow the ratios of the Opus 5.5 list prices, on the
assumption that the provider prices roughly in proportion to cost. Prices
are $20 per million output tokens, $4 per million input tokens and $0.20
per million cache reads. All tokens are expressed in output-token
equivalents with these weights:

| Token type | Weight |
|---|---:|
| Output | 1 |
| Uncached input | 0.2 |
| Cache write (5 min or 1 h) | 0.2 |
| Cache read | 0.01 |

Cache writes receive the input weight. The higher price of cache writes
($5 for a 5-minute lifetime, $8 for a 1-hour lifetime) pays for storage,
and the compute is the same prefill as for uncached input.

### Bottom-up estimate

Published estimates for large models served with batching are around 0.3
Wh for a typical chat query of a few hundred output tokens.
You (2025) estimates 0.3 Wh for GPT-4o, and Google reports a median of
0.24 Wh per Gemini text prompt including idle capacity and data-centre
overhead (Elsworth et al., 2025). Assuming a larger model than these
and the long contexts of agentic use, this analysis takes 0.5 J (low),
1.5 J (central) and 3 J (high) per output-token equivalent at the facility
level, including cooling and power-distribution losses.

### Top-down estimate

The list price of the same usage gives an upper reference. Assumptions:

- the compute cost of serving is 40 to 60 % of the list price (the rest
  covers training, research and margin);
- one accelerator-hour costs $2 to $3;
- one accelerator draws about 1.2 kW at the facility level (accelerator,
  share of the host server, and a power usage effectiveness of about 1.2).

These values are typical of rented GPU capacity. Anthropic also serves
models on TPU and Trainium hardware, whose cost and energy per operation
are not public. The top-down figure is treated as a ceiling, because the
price also pays for costs that do not consume energy in inference.

### Central estimate

The central estimate is the geometric mean of the two central values with
weight 2 for the bottom-up figure and weight 1 for the top-down figure. A
geometric mean suits two figures an order of magnitude apart, and the
weighting reflects that the top-down figure is an upper bound.

## Results

| | retex (logged) | retex (×1.73, by time) | retex (×4.31, by commits) | TeXCraft |
|---|---:|---:|---:|---:|
| Output-token equivalents | 75 M | 129 M | 321 M | 103 M |
| API list-price value | $1,640 | $2,840 | $7,080 | $2,220 |
| Bottom-up, kWh (low to high) | 10 to 62 | 18 to 107 | 45 to 268 | 14 to 86 |
| Bottom-up, central kWh | 31 | 54 | 134 | 43 |
| Top-down, kWh | 263 to 591 | 454 to 1,021 | 1,133 to 2,548 | 355 to 798 |
| **Central estimate** | **72 kWh** | **125 kWh** | **310 kWh** | **100 kWh** |

Taking the commit-based extrapolation for retex, the two projects together
used about **0.4 MWh** of electricity for inference, within a range of
about 0.06 to 3.3 MWh. Cache reads contribute about 70 % of the
output-token equivalents for retex and 63 % for TeXCraft, so the length of
the context carried through each session is the largest single factor.

The CO₂ emissions depend on the electricity mix of the data centres. At
the US average of about 0.37 kg CO₂/kWh, 0.4 MWh corresponds to about
150 kg CO₂. A low-carbon grid such as the French one (about 0.05 kg/kWh)
gives about 20 kg. Renewable-energy purchases by the cloud providers lower
market-based figures and are not taken into account here.

## Comparison with air travel

A modern narrow-body aircraft burns about 3 to 3.5 litres of kerosene per
100 passenger-kilometres, about 0.35 kWh per passenger-kilometre (about
0.3 kWh on long-haul routes). Combustion emits about 90 g CO₂ per
passenger-kilometre. Contrails and nitrogen oxides at altitude add a
warming effect that carbon accounting commonly approximates with a factor
of about 1.7 on the CO₂ figure.

| | Electricity | Equivalent flight (energy) | CO₂ (US grid) | Flight CO₂ / CO₂e |
|---|---:|---:|---:|---:|
| retex | 310 kWh | about 900 km | about 115 kg | 80 kg / 135 kg |
| TeXCraft | 100 kWh | about 280 km | about 37 kg | 25 kg / 43 kg |
| Both | 410 kWh | about 1,200 km | about 150 kg | 105 kg / 180 kg |

The central estimate for both projects corresponds to the energy of one
economy passenger on a one-way flight of about 1,200 km (for example Paris
to Rome). The upper end of the range (3.3 MWh) corresponds to about one
transatlantic return flight. The comparison uses delivered energy. If the
electricity is generated from fossil fuels, the primary energy is 2 to 2.5
times higher, while the CO₂ figures above already account for generation.

## Limitations

- The energy per token of Claude models is not published. The two methods
  differ by a factor of about 10, and this is the dominant uncertainty.
- The weighting of token types by price assumes that prices track cost.
  If cache reads cost relatively more energy than their price suggests,
  the estimate rises, since they dominate the token count.
- The retex figures before 2026-11-09 are extrapolated and not measured.
- Not included: the training of the model, the manufacture of the
  hardware, water used for cooling, network transfer, and the local
  machine that runs builds, test suites and corpus comparisons. The local
  share is not necessarily small, given the number of full gate and
  corpus runs.

## Reproduction

The script below reads the transcripts and prints the tables above. Its
arguments are pairs of project directory and extrapolation factor.

```sh
P=~/.claude/projects
python3 impact.py $P/<retex project dir> 4.309 $P/<texcraft project dir> 1
```

```python
import json, glob, math, os, sys, collections
PRICE = dict(input=4.0, output=20.0, cache_read=0.20, cw5m=5.0, cw1h=8.0)  # USD per 1M tokens, Opus 5.5
W = dict(input=0.2, output=1.0, cache_read=0.01, cw5m=0.2, cw1h=0.2)       # output-token equivalents
J_PER_TOKEN = (0.5, 1.5, 3.0)                                              # low, central, high
COMPUTE_SHARE = (0.4, 0.5, 0.6); USD_PER_ACC_H = (3.0, 2.5, 2.0); KW_PER_ACC = 1.2

def usage(project_dir):
    seen, t = set(), collections.Counter()
    for f in glob.glob(os.path.join(project_dir, '**', '*.jsonl'), recursive=True):
        for line in open(f, errors='replace'):
            try: d = json.loads(line)
            except ValueError: continue
            m = d.get('message') or {}
            u = m.get('usage')
            if d.get('type') != 'assistant' or not u: continue
            key = (m.get('id'), d.get('requestId'))
            if key in seen: continue
            seen.add(key)
            cc = u.get('cache_creation') or {}
            t['input'] += u.get('input_tokens') or 0
            t['output'] += u.get('output_tokens') or 0
            t['cache_read'] += u.get('cache_read_input_tokens') or 0
            t['cw5m'] += cc.get('ephemeral_5m_input_tokens') or 0
            t['cw1h'] += cc.get('ephemeral_1h_input_tokens') or 0
            t['calls'] += 1
    return t

def estimate(t, scale=1.0):
    t = {k: v * scale for k, v in t.items()}
    eq = sum(W[k] * t[k] for k in W)
    usd = sum(PRICE[k] * t[k] / 1e6 for k in PRICE)
    bu = [eq * j / 3.6e6 for j in J_PER_TOKEN]                      # kWh
    td = [usd * s / p * KW_PER_ACC for s, p in zip(COMPUTE_SHARE, USD_PER_ACC_H)]
    central = math.exp((2 * math.log(bu[1]) + math.log(td[1])) / 3)
    return t, eq, usd, bu, td, central

if __name__ == '__main__':
    for d, scale in zip(sys.argv[1::2], sys.argv[2::2]):
        t, eq, usd, bu, td, c = estimate(usage(d), float(scale))
        print(os.path.basename(d), 'scale', scale)
        for k in ('input','output','cache_read','cw5m','cw1h','calls'): print(f'  {k:11}{t[k]:>18,.0f}')
        print(f'  total tokens {sum(t[k] for k in W):,.0f}')
        print(f'  output-equivalents {eq:,.0f}  list price ${usd:,.0f}')
        print('  bottom-up kWh', [round(x) for x in bu], ' top-down kWh', [round(x) for x in td], ' central kWh', round(c))
```

## References

- J. You, "How much energy does ChatGPT use?", Epoch AI,
  Gradient Updates, February 2025.
- C. Elsworth et al., "Measuring the environmental impact of
  delivering AI at Google scale", Google, August 2025.
