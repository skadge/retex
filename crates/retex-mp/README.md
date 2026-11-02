# retex-mp

MetaPost for retex. It implements the MetaPost language and the `mplib`
library that LuaTeX embeds (and luamplib uses), in process. Ported from MetaPost 2.11
(`mp.w`, `mpmath.w`, `mpmathdouble.w`, `mpmathdecimal.w`, by John Hobby and
Taco Hoekwater, in the public domain), on top of METAFONT (`mf.web`,
D. E. Knuth). The decimal number system's arithmetic is written from the
General Decimal Arithmetic specification (Mike Cowlishaw), the one IBM's
decNumber implements; its numbers have at most 38 digits.
