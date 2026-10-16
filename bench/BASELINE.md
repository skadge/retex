# lualatex baseline

Measured on the reference machine (8 cores), LuaHBTeX 1.22.0 (TeX Live 2025/Debian),
warm caches (luaotfload font cache and names database already built), five runs.

| input | wall time (s) | max RSS |
|---|---|---|
| `samples/m0.tex` | 0.42–0.46, median 0.44 | ~110 MB |

Target for retex: ≤ 0.044 s on `samples/m0.tex`.
