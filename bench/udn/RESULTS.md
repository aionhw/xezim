# bench/udn results: struct nettypes on branch udn-struct-fast

Apple M4 Max (macOS), release profile as committed (thin LTO,
codegen-units 1). `python3 run.py --runs N`; each cell is the median wall
time of `xezim CASE.sv --no-cache`, then its cost above b_none. Every case
ends with the same sums (g = 10, j = 3.99999e+06) in every build.
See BASELINE.md for the cases and the baseline profile.

## Before and after

| case | 5b13f04 (5 runs) | branch (5 runs) | x b_pair before | x b_pair after |
|---|---|---|---|---|
| b_none | 1.228 | 1.224 | - | - |
| b_wreal | 1.498 / 0.270 | 1.419 / 0.195 | 0.64 | 0.58 |
| b_pair | 1.650 / 0.422 | 1.561 / 0.337 | 1.00 | 1.00 |
| b_struct | 2.481 / 1.253 | 1.353 / 0.128 | 2.97 | 0.38 |
| b_structwhole | 2.894 / 1.666 | 1.394 / 0.170 | 3.95 | 0.50 |
| b_struct6 | 6.199 / 4.971 | 2.469 / 1.245 | 11.78 | 3.69 |

Targets: b_struct within 1.3x of b_pair (0.38x), b_structwhole within
1.5x (0.50x), b_pair no slower than before (0.337 s against 0.422 s).

b_struct now costs less than b_pair. Part of that is the benchmark, not
the net: b_pair's drivers are scalar writes, which still take the general
statement path in the interpreted driver loop, while a struct field write
now takes the early path described under step 1.

b_pair's and b_wreal's drop came with the first rebuilt binary (step 1),
which changed nothing on their paths: scalar writes, scalar nets and wreal
are untouched by this branch. Treat it as code layout, not as a gain from
any step here.

## By step (cost above b_none, s)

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
the build short) at 5b13f04 and on the branch, on this Mac: 9812 passed and
128 failed before, 9824 passed and the same 128 failed after (the 12 new
passes are the 8 tests in `tests/misc/udn_struct_fast.rs` and 4 unit tests
of the slicer). The 128 fail on this machine without the branch: most are
DPI/VPI tests whose C test libraries do not link here, and
`interrupt_fst_tail` also fails intermittently at 5b13f04.

With `--features jit` and `XEZIM_JIT=1`: every bench case prints the same
sums, the correctness designs used during the work match 5b13f04 line for
line, and the new tests plus the resolver, nettype, class-property and
pattern tests that guard the fast paths pass (78 tests). `cargo clippy
--tests` reports nothing on any line this branch changes.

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
- b_struct6 is still 3.7x b_pair. Its compiled resolver converts every
  value to real by multiplying by 1.0 and resizes each sum; a peephole pass
  over real arithmetic would shorten it, and it would help every compiled
  real expression, so it belongs in its own change.
- The brief's runtime test of a driver added and then removed: a continuous
  driver of a struct nettype cannot be driven to `z` (§6.6.7 nettypes take
  no strength or `z`), and xezim has no other way to disconnect one, so the
  tests cover nets with 0, 1 and 4 drivers instead.
