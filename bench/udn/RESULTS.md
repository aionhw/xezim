# bench/udn results: struct nettypes on branch udn-struct-fast

Apple M4 Max (macOS), release profile as committed (thin LTO,
codegen-units 1). `python3 run.py --runs N`; each cell is the median wall
time of `xezim CASE.sv --no-cache`, then its cost above b_none. Every case
ends with the same sums (g = 10, j = 3.99999e+06) in every build.
See BASELINE.md for the cases and the baseline profile, taken at 5b13f04.
The branch is rebased onto f6e5cedb (main, 2026-12-21); the before/after
numbers below compare against f6e5cedb.

## Before and after

Wall time, 5 runs, s (median / above b_none):

| case | f6e5cedb | branch | x b_pair before | x b_pair after |
|---|---|---|---|---|
| b_none | 1.224 | 1.241 | - | - |
| b_wreal | 1.417 / 0.193 | 1.449 / 0.208 | 0.53 | 0.55 |
| b_pair | 1.585 / 0.361 | 1.615 / 0.374 | 1.00 | 1.00 |
| b_struct | 2.433 / 1.209 | 1.329 / 0.088 | 3.35 | 0.24 |
| b_structwhole | 2.857 / 1.633 | 1.366 / 0.126 | 4.53 | 0.34 |
| b_struct6 | 6.397 / 5.173 | 2.370 / 1.129 | 14.35 | 3.02 |

Instructions retired (`run.py --instructions`, which reads
`/usr/bin/time -l` on macOS and `perf stat -e instructions` on Linux;
parsing and elaboration included), above b_none, in millions:

| case | f6e5cedb | branch | change | x b_pair after |
|---|---|---|---|---|
| b_none (total) | 27,124 | 27,176 | +0.19% | - |
| b_wreal | 3,959 | 3,969 | +0.25% | 0.63 |
| b_pair | 6,282 | 6,292 | +0.16% | 1.00 |
| b_struct | 23,787 | 2,077 | -91.3% | 0.33 |
| b_structwhole | 31,489 | 3,056 | -90.3% | 0.49 |
| b_struct6 | 118,595 | 23,864 | -79.9% | 3.79 |

Targets: b_struct within 1.3x of b_pair (0.24x by time, 0.33x by
instructions), b_structwhole within 1.5x (0.34x, 0.49x), b_pair no slower
than before.

b_pair and everything else this branch does not speed up pay for the new
checks at the start of an assignment: +0.19% instructions on b_none (52M
over 1,000,000 updates) and +0.6% cycles (median of 3, 5.325G to 5.357G).
In wall time the branch binary is 1-2% slower on b_none and b_pair; run
interleaved with the base (9 rounds), b_pair's cost above b_none is the
same (0.363 s against 0.368 s), so the rest of the wall-time gap is the
whole binary, not b_pair's path.

b_struct costs less than b_pair. Part of that is the benchmark, not the
net: b_pair's drivers are scalar writes, which still take the general
statement path in the interpreted driver loop, while a struct field write
now takes the early path described under step 4.

## By step (cost above b_none, s)

Measured before the rebase, on 5b13f04 and the steps built on it.

| build | runs | b_pair | b_struct | b_structwhole | b_struct6 |
|---|---|---|---|---|---|
| 5b13f04 | 5 | 0.422 | 1.253 | 1.666 | 4.971 |
| 1. field write by id | 3 | 0.358 | 0.801 | 1.601 | 4.485 |
| 2. coalesce resolver members | 3 | 0.377 | 0.697 | 1.457 | 1.691 |
| 3. whole write by id, field-wise split | 5 | 0.335 | 0.489 | 0.163 | 1.595 |
| 4. field write before the statement chain | 5 | 0.360 | 0.130 | 0.173 | 1.232 |
| 5. step aside in class methods (final) | 5 | 0.337 | 0.128 | 0.170 | 1.245 |

### 1. Field write by id

`d0.j = x` went through the general lvalue path: the member's name was
formatted and looked up several times (a class-handle check, a heap mirror
for class properties, then a by-name store). A write to `s.m`, where `s` is
a module-scope unpacked struct recorded by the elaborator and `m` has its
own signal, now stores by signal id with the same conversion and change
notification as a scalar write. The id is cached on the identifier, and
whether the member qualifies is judged once per signal.

It falls back to the general path when a procedural local could be `s`
(any non-empty frame holding `s` or `s.<member>`: a local struct is stored
member-wise), when `s` is a class handle, and for packed or string members.

With no net attached, one field write per step went from 1.76 s to 1.34 s
against 1.27 s for a scalar write.

### 2. One resolver call per update, not one per member (brief's step 2)

The brief's step 2 expected the resolver assigns to run on the interpreted
path. At 5b13f04 they already compile (`contassign_c` 100%,
`contassign_ast` 0 in every case here); that finding came from d9d09b14.
The cost was elsewhere. The nettype pass resolves a struct net one member
at a time:

    n.g = res('{d0, d1, d2, d3}).g
    n.j = res('{d0, d1, d2, d3}).j

and each of those reads every member of every driver, so a write to `d0.j`
re-ran the resolver for `n.g` as well: twice per update in b_struct, six
times in b_struct6. xezim already has a pass that merges such a run of
member assigns into one compiled call writing every member. It refused
these because the nettype pass marks their right-hand side as named in the
net's own scope (`rhs_parent_scoped`). It now accepts them, resolving the
names the same way the uncoalesced path does (no scope hint).

It does this only when the resolver compiles in the multi-output form,
which requires it to be pure. A resolver that the compiled form declines,
including any with a side effect, keeps one assign per member and is called
exactly as often as before (pinned by
`impure_resolver_call_count_is_unchanged`).

### 3. Whole write by id, and field-wise split (brief's step 3c)

`s = '{...}` to a module-scope unpacked struct whose members are all `real`
now evaluates every item, in order, and then stores each member by id, so an
item that reads `s` sees its old value (`a = '{g: a.j, j: a.g}` swaps).
Items must name every member once or list them all in order; `default:`,
type keys and integral members (whose items are sized by the member's width,
§10.9.2) keep the general path. That is at most one evaluation and one store
per member, with no struct value built in between.

Field-wise split (`src/compiler/simulator/udn_fieldwise.rs`): after
compiling the merged resolver, its straight-line code is sliced backward
from each member's store. When the slices load disjoint sets of driver
members (as a field-wise sum does), the run is not merged; each member
keeps its own assign, pruned to its slice and sensitive only to the driver
members that slice loads. A write to `d0.j` then re-runs the four-term sum
for `n.j` alone, and `n.g`'s assign does not run. Only programs made of
loads, constants, moves, resizes and arithmetic are sliced; a branch or
anything else leaves the resolver merged. `resolve_norton` is not disjoint
(`j` reads `dj` and `t_ev`), so b_struct6 stays merged.
`XEZIM_NO_UDN_FIELDWISE=1` turns the split off (xezim's switches of this
kind are registered `XEZIM_NO_*` variables rather than plusargs).

### 4. Field write before the statement chain

The step-1 store sat in `assign_value`, which a statement reaches only after
the blocking-assign body's long run of special cases (collections, class
arrays, packed patterns and more). For `s.m = expr` to a `real` member with
an ordinary right-hand side, the body now evaluates the right-hand side as
the general path does (`eval_assign_rhs` at the target width, then the fill
into a real target) and stores by id at its start. Calls, `new`, patterns
and concatenations keep the general path. This also helped b_struct6, whose
drivers write `j`.

## Tests

`cargo test --release --no-fail-fast` (LTO off, codegen-units 16 to keep
the build short) at f6e5cedb and on the rebased branch, on this Mac: 9908
passed and 128 failed before, 9920 passed and the same 128 failed after
(the 12 new passes are the 8 tests in `tests/misc/udn_struct_fast.rs` and 4
unit tests of the slicer). The 128 fail on this machine without the branch:
most are DPI/VPI tests whose C test libraries do not link here. The same
held before the rebase, at 5b13f04 (9812/128 against 9824/128).

With `--features jit` and `XEZIM_JIT=1`: CI's two JIT smoke tests pass;
the new tests plus the resolver, nettype, class-property and pattern tests
that guard the fast paths pass (78 tests); and every bench case prints the
same sums as the interpreter build. The JIT compiles none of the bench
cases' continuous assigns (`XEZIM_JIT_VERBOSE=1`: comb entries compiled
0/2, real-valued), so those runs check the JIT build's interpreter paths,
not native code for the resolver. `cargo clippy --tests` reports nothing on
any line this branch changes (checked before the rebase; the rebase changed
only the slicer's match on the now boxed `BinOpConst`).

## Semantics

- §6.6.7 calls the resolution function whenever a driver changes and uses
  its whole result. The merged call (step 2) is one call per change; the
  field-wise split (step 3) skips the members whose inputs did not change,
  which a pure function cannot make observable. Both apply only to
  resolvers that compile, which is xezim's purity proof (no system tasks,
  no writes outside locals). A resolver that writes a package variable or
  calls `$error` keeps its per-member assigns.
- An impure resolver is called exactly as before, once per member assign
  per update, so its call count and its side effects are unchanged. Only
  pure resolvers take the fast paths.
- §10.9.2: pattern items are evaluated before any member is stored.

## Tried, not kept

- The first local-name check for the field write looked only for `s` in the
  innermost frame. A task-local struct is stored member-wise (`s.g`), so
  the check missed it and `d0.j` inside a task wrote the module's `d0`. The
  check now covers every non-empty frame and `s.*` keys; the case is a
  regression test (`local_struct_shadows_module_struct`).
- The first full test run showed the same mistake for class members:
  inside a class method a struct property (or a property's member) can
  share a module struct's name, and the fast paths wrote the module's
  struct (8 existing tests in the classes, collections and types suites
  failed, e.g. `property_hides_module_variable`,
  `pattern_self_read_scopes`). Both fast paths now step aside whenever a
  class method, static or not, is executing.

## Not done

- Step 3a (no per-call allocation) and 3b (skip a call when a driver's new
  value is bit-identical): the compiled resolvers are straight-line
  register code with no per-call allocation, and every change in these
  cases is a real change, so neither would show here. The targets were met
  without them.
- b_struct6 is still 3.0x b_pair (3.8x by instructions). Its compiled resolver converts every
  value to real by multiplying by 1.0 and resizes each sum; a peephole pass
  over real arithmetic would shorten it, and it would help every compiled
  real expression, so it belongs in its own change.
- The brief's runtime test of a driver added and then removed: a continuous
  driver of a struct nettype cannot be driven to `z` (§6.6.7 nettypes take
  no strength or `z`), and xezim has no other way to disconnect one, so the
  tests cover nets with 0, 1 and 4 drivers instead.
