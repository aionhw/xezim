# Natural real-number-model forms

Pairs of designs that do the same work, one written the natural way and one
in the form generators have used to avoid a slow path. Each item's natural
form should cost no more than its workaround.

| item | natural form | workaround form |
|---|---|---|
| `n1` | block-local `real a, b;` in `always @(t) begin : blk` (§6.21) | the same variables at module scope |
| `n2` | a function returning an unpacked struct, passed to a function taking one (§7.2, §13.5) | one function on plain real inputs |
| `n2b` | a function with an `inout real` formal (§13.5.2) | the same update returned as the value |
| `n3` | `d = f(...)` with `f` returning a struct (§10.6) | `d`'s members assigned one by one |
| `n4` | `return` from inside a `for` loop (§13.4.1) | a flag ends the loop and the function returns once |
| `n5` | `n++` in a nettype resolution function (§6.6.7, §11.4.2) | `n = n + 1` |
| `n7` | a package's struct nettype named `pkg::net` without an import (§26.3) | the same nettype with `import pkg::*` |
| `n8` | package functions over an open-array formal `real tab[]`, called with a fixed-size module array and passing the formal on, reading `tab.size()` (§7.5, §7.12, §13.5) | the lookup over the module array with its length a constant |
| `n9` | `return mk(...)` from a struct-returning function, its result assigned whole (§7.2, §10.6, §13.4.1) | the same arithmetic on plain reals |
| `n10` | a while loop in a function over an open-array and a struct formal, passing the struct formal whole to another function (§7.2, §12.7.4, §13.5) | the same walk on plain reals with the current written out |
| `n11` | `n9`'s calls in a module instance, their results assigned whole to the instance's struct variables (§7.2, §10.4, §23.3) | the same instance on plain reals |

```bash
bench/rnm_natural/run.py                          # target/release/xezim
bench/rnm_natural/run.py -x <xezim> --only n2,n5 --reps 3
```

`run.py` reports ns and instructions retired per wake (or per update of the
resolved net), the median of `--reps` runs with the setup (`-GN=0`)
subtracted, and the natural/workaround instruction ratio. Instructions are the
stable metric on a loaded machine. The check line each design prints must be
the same for both forms and between builds.

`tests/perf/rnm_natural_forms.rs` runs the same pairs and asserts, on
deterministic counters, that the natural form takes no more interpreter
fallbacks and no more AST continuous-assign settles than the workaround.
