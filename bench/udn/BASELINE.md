# bench/udn baseline: xezim 5b13f04

Measured 2026-12-21 on an Apple M4 Max (macOS), release profile as
committed (thin LTO, codegen-units 1), built with
`AR=/usr/bin/ar RANLIB=/usr/bin/ranlib cargo build --release`.
`python3 run.py`: three rounds, each case once per round, median wall
time of `xezim CASE.sv --no-cache`.

Each case: one net, four drivers, 1,000,000 updates, one driver changing
per 1 fs step (round robin). Every case ends with the same sums
(g = 10, j = 3.99999e+06).

| case | median s | above b_none s | x b_pair |
|---|---|---|---|
| b_none | 1.237 | 0 | - |
| b_wreal | 1.534 | 0.297 | 0.69 |
| b_pair | 1.670 | 0.433 | 1.00 |
| b_struct | 2.565 | 1.329 | 3.07 |
| b_structwhole | 2.960 | 1.724 | 3.98 |
| b_struct6 | 6.241 | 5.004 | 11.56 |

The brief's numbers (another machine) were wreal 2.8 s, pair 3.8 s and
struct 16.0 s above baseline, struct 4.2x the pair. Here the absolute
costs are lower and the struct is 3.1x the pair; the order of the cases
is the same.

## Where b_struct's time goes

**The driver side, measured without a net.** The same loop writing four
scalars, one struct field, or a whole struct, with nothing attached:

| driver write | median s | above scalar s |
|---|---|---|
| scalar `j0 = x` | 1.27 | 0 |
| one field `d0.j = x` | 1.76 | 0.50 |
| whole struct `d0 = '{g: 1.0, j: x}` | 2.14 | 0.88 |

A sampled profile (`sample`, 3M updates) puts a field write through
`assign_value` -> `assign_value_inner`, which formats the member's name
as a string (`alloc::fmt::format`), resolves it (`resolve_hier_name`) and
stores through `set_signal_value_by_name`: a by-name write on every
assignment.

**The resolution side.** `XEZIM_PROFILE_REPORT=1`:

| case | member assigns run per update | entry kind |
|---|---|---|
| b_pair | 1 (j) | compiled (`contassign_c` 100%) |
| b_struct | 2 (n.j and n.g) | compiled (`contassign_c` 100%) |
| b_structwhole | 2 | compiled |
| b_struct6 | 6 (every member) | compiled |

The nettype pass resolves a struct net one member at a time
(`n.m = res('{d0, d1, d2, d3}).m`). Each member assign reads every
member of every driver, so writing `d0.j` re-runs the assign for `n.g`
too, though g never changes. In b_struct6 all six member assigns run on
every update.

**Differences from the brief's profile.**
- On 5b13f04 the resolver assigns are compiled here, not interpreted:
  `contassign_ast` never runs in these cases. The interpreted-path finding
  came from d9d09b14 and does not reproduce on this shape at 5b13f04.
- The field write is about 0.5 of b_struct's 1.33 s (38%), not 58%; the
  rest is the two member assigns and their scheduling.
- The driver loop itself (a `case` inside a `for` in an `initial`) runs on
  the statement interpreter in every case, b_none included. That is the
  1.24 s floor every case shares.
