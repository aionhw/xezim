# Slot-Indexed `ClassObject` & `ClassLayout` — Implementation Plan

Tracking: issue #1711, Part 2 (Performance & Memory Improvements), item A.
Status: **active — M1–M2a complete, M2b-1 done, M2b-2 in progress** (Part 1 and Part 2 items A/B of Issue #1711). M3–M5 pending.

## Goal (from the issue)

Replace the string-keyed `ClassInstance` (`192 B` header + `PropMap` `HashMap<String,
Value>` + 45 global `"<handle>#<prop>"` string tables) with a dense `ClassId`/`SpecId`
and a slot-indexed `ClassObject`:

- per-object memory `~2.8–3.5 KB` / 25–35 heap allocations  →  `32 B` header + flat
  slices (`fields: Box<[Value]>`, `collections: Box<[ObjectCollection]>`);
- per-read/per-write string hashing and per-store `String` allocation → `u16` slot
  indexing with pre-encoded width/signedness;
- per-`new` clone of `base_props` + re-evaluation → pre-folded `default_fields`
  separated from post-`super.new` dynamic initializers (also fixes §8.7 / #3);
- `copy_construct` → direct `ClassObject` clone lowered to `Insn::ShallowCopy`
  (also fixes §8.12 / #4).

## Current architecture (measured)

- `xezim/src/compiler/simulator/class_state.rs` — `ClassInstance { class_name:
  String, properties: PropMap, type_bindings, spec, creation_scope }`, `PropMap`
  wrapper over `HashMap<String, Value>`.
- `xezim/src/compiler/simulator/object_heap.rs` — fixed-page `ObjectHeap`, each slot
  a `Box<ClassInstance>`. Handle = never-reused index.
- Collections / unpacked arrays are NOT stored in `ClassInstance`; `allocate_class_instance`
  formats `"<handle>#<prop>"` / `"<handle>#<prop>[i]"` keys into **45 global tables**
  (`module.arrays`, `queue_vars`, `dynamic_arrays`, `associative_arrays`, `signals`,
  `widths`, …), duplicated in `ClassMetadataKeys` / `ClassStorageKeys` (`heap_gc.rs`).
- `Insn::StoreClassMember` (`bytecode_runtime.rs:3123`) does `fit_class_prop` then
  `o.properties.insert(field.to_string(), ...)` → a fresh `String` per store.
- `Insn::LoadClassMember` / collection element loads hash/probe global tables.

Blast radius: **54 files** reference `.properties`; `ClassInstance` internals
(`.type_bindings`, `.spec`, `.creation_scope`, `.class_name`) are read across dozens
of files including constraint solving, vif binding, coverage, JIT, and checkpoint
serialization.

## Staged milestones (each independently committed + full-suite green)

The rewrite is cross-cutting and cannot land as one safe change. The first milestone
is chosen to build the `ClassLayout`/slot-indexing machinery **without yet changing
the `ClassInstance` representation** (no behavioral change, reference-verified), so it
is safe to land and can be benchmarked against the existing suite.

### M1 (in progress) — Precomputed `ClassLayout` infrastructure (no behavior change)
- Add `ClassId(u32)` / `SpecId(u32)` dense ids and a `ClassLayout` keyed by
  `(class id, field name) → u16 slot`, resolving shadowed `Base::v` vs `Derived::v`
  to distinct slots statically.
- Add `ClassLayoutRegistry` populated during class elaboration (in `xezim` simulator,
  not `xezim-core` — keep changes in this repo). Populate per-class field-name →
  slot maps and a `default_fields: Box<[Value]>` with pre-folded constant defaults
  separated from dynamic post-`super.new` initializers.
- **No runtime behavior change yet**; verify full suite stays green (no regressions)
  and add a unit test asserting the layout resolves shadowing and constant defaults.
- Deliverable: `cargo test` green, new unit test, commit.

### M2 — Slot-addressable class object (per-object `fields`), represented as `ClassInstance`-adjacent
- Add a slots store (`Box<[Value]>`) to `ClassInstance` (kept alongside `PropMap` for
  the transition), backed by `ClassLayout`.
- Redirection: `LoadClassMember`/`StoreClassMember` resolve the field to a slot and
  index `fields[slot]`, eliminating the per-store `String` and hash for the common
  (non-shadowed-at-runtime) case.
- Keep `PropMap` as the fallback for dynamically materialized/param-drive properties.
- Full suite green; benchmark `new`/member-access runtime on the existing bench harness.

  **M2a (done, `4ebcb12e`…`df0c2685`/`b17a266c`)**: mirror ON — reads prefer the
  map, writes mirror to both `fields` and the map; CSP rollback restores both
  (snapshot/restore + identity tag, `b5010535`); whole-map consumers routed
  through `iter_props`/`prop_keys` (`de3a8390`); writing-oracle trace-only
  (`2f83295a`).

  **M2b-1 (done, `16d78915`)**: all Group-(a) instance `.properties` reads routed
  through `read_prop`/`contains_prop`/`prop_keys` (member/eval/solver/vif/agg/
  events/collections/lifetime paths); Group-(b) value params and `<prop>.<member>`
  struct cells stay on the map (no slot; §8.4/§8.5 param-hides-instance corner).
  Checkpoint `save` flushes `fields`→map before encoding. Read-back oracle relaxed
  to trace-only: with routing broad, a shadowed-name read on a derived object
  whose header value-param shares the name legitimately diverges, so an
  unconditional panic false-positives.

  **M2b-2 (next)**: flip `read_prop`/`write_prop` to fields-authoritative for
  slotted keys, stop mapping mirror-stores, make `properties` private, and stop
  seeding the map for slotted keys on construction. Requires M2b-1 completeness
  (done) so no slotted read is left behind.

### M3 — Move collections/arrays off the 45 global tables into per-object `collections`
- Introduce `collections: Box<[ObjectCollection]>` slot-indexed by `ClassLayout`,
  migrating `queue_vars`/`associative_arrays`/`dynamic_arrays`/fixed-array element
  signals for class-held collections.
- Large and risky; may be split further. Reference-verify collection element
  read/write + `copy_construct`.

### M4 — `copy_construct` → `Insn::ShallowCopy` clone of the slot layout
- Implement `copy_construct` over `fields`+`collections` directly (fixes §8.12 / #4
  already addressed for rand/vif in earlier Part-1 commits; here it becomes cheap).
- Lower `new src` to a single-bytecode shallow copy.

### M5 — Pure `ClassObject` (drop `PropMap` fallback) + checkpoint migration
- Remove legacy string tables once all paths run slot-indexed; migrate the checkpoint
  serialization format (currently the sequence of `Slot`s). QA the whole UVM suite.

## Verification harness
- Per-milestone: `cd xezim && cargo test` (full suite baseline 8722 passed / 0 failed).
- Reference (QuestaSim) byte-for-byte on the constructor-order, shallow-copy, and
  collection reproducers in `/tmp/svrun/`.
- `bench/` harness for `new` / member-access runtime + memory (`class_heap_census`).