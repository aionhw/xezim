# xezim technical notes

Release notes, verified workloads and compliance results. The user guide is
in [docs/user-guide.md](docs/user-guide.md); building and contributing are in
[docs/building.md](docs/building.md) and [CONTRIBUTING.md](CONTRIBUTING.md).

# What's new in 0.12

### Unreleased

#### Class conformance (IEEE 1800-2023 Chapter 8)

**Correctness**

* Bit, part and element selects on an *untyped package localparam* keep the
  element width inside a class method, including in a concatenation
  (`{p::N[3], p::N[0]}`) (§7.4.1, #3217). Empty packed dimensions resolve to
  a `(w-1,0)` range instead of overflowing the width inference (§7.4).
* A packed-array method formal keeps its declared element width when read and
  written (`logic [3:0][7:0] bytes; bytes[1] = 22`, §7.4.3, #3172).
* A method-local 4-state variable is no longer scrubbed to 2 state by a
  like-named module variable; it keeps its x/z bits (§3.5.5, §6.21, #3202).
  A 2-state *static* class property and a 2-state struct member inside a class
  property-*do* scrub x/z on store (§6.24.3, #3201).
* A class property's operand width and signedness outside method mode — in a
  free function or an `always` block — now come from the property's declared
  type, so a comparison against a wider constant is evaluated at the declared
  width (§11.6.1, #3175). Unsignedness carries into conditional and arithmetic
  expressions (§11.8.1, §11.8.2, #3176).
* A signed value written to a part-select of a class property or a struct
  member is sign-extended to the select width before the store (§11.4.5,
  #3188), also when the select targets an array element inside a class
  property's struct (§7.2, #3185).
* Packed-struct fields inside a class's queue or dynamic array read and write
  at the field width (§7.2, #3177). A fixed-size-array class property used as
  a streaming-concatenation target spans its full packed bit width (§11.4.14,
  #3181).
* A clocking-block input read through a virtual interface held by another
  class object (`cfg.vif.cb.a`) returns the clocking-sampled value, matching
  a read directly on the virtual interface; the bytecode path now reads the
  same sample the interpreter does (§14.13, §25.9, #2978). It compiles and
  runs at the speed of a compiled method instead of falling back to the
  interpreter each iteration.
* A `typedef` of a package class (`p::B`) keeps the package qualifier when the
  name is shadowed by a local class, so a static member reached through the
  typedef dispatches to the package class (§8.24, #3154-alias). `type(this)`
  resolves to the lexical enclosing class (§8.19), and a typed constructor
  `Ext#(.K(7))::new(.a(1))` binds both the named parameter and the named
  constructor argument (§8.24, R-C4).
* Each object owns an independent random-number stream seeded from its
  creating thread at `new`; randomizing a sibling no longer perturbs another
  object (§18.14, #3193). An unassigned `virtual` interface property reads
  `null` (§25.9, #3155), and reassigning a virtual-interface formal re-binds
  a waiting clocking-array waiter parked on the old target (§9.4.3, #3154).
* `$cast` through a *null-valued handle variable* succeeds (setting the
  destination null) to align with the reference simulators, a documented
  divergence from the strict LRM reading of §8.16; a cast from a non-null
  incompatible object still fails (WP-6, C5).
* A class value argument wider than its parameter is converted to the
  declared parameter type; `$bits` of a specialization and the widths of class
  parameters and formals follow the specialization's type arguments (§6.20.2,
  §8.25, WP-5).

**Performance**

* High-traffic class-metadata caches (`prop_width`, raw-property-type,
  collection-index, `is_static_method`, method-definition and nonvirtual-
  target memos) are keyed by a dense `ClassId` / `(ClassId, method-slot)`
  instead of re-hashing the class-name string on every lookup (WP-9, M2). The
  memos are derived caches and are rebuilt (not serialized) across a
  checkpoint restore.
* A clocking-block read through an object-held virtual interface compiles to
  a single sample read; on a hot 100k-iteration method loop it runs about
  40–180× faster than the previous per-iteration interpreter fallback (WP-9,
  #2978).

**Interface / VPI**

* `vpiClassDefn` iterators report local parameters and virtual methods as
  children, matching the VPI class-object layout (IEEE 1800 Annex H, WP-1).

#### Simulator-wide fixes merged from upstream

- **Correctness** — Package constant selects keep their inferred width in
  methods. Unknown indices yield X and partially out-of-range reads retain
  the in-range bits (§11.5.1, §26.3).
- **Correctness** — A method's local variables and queue arguments shadow
  outer declarations. Nested calls preserve the element class of a queue
  and the width of each property in a concatenation (§23.9, §11.6).
- **Correctness** — Fixed arrays of queues or dynamic arrays pass their
  rows by value. String queue arguments sort lexicographically (§13.5.1,
  §7.12.2).
- **Correctness** — A discarded `$cast` function result is silent on failure.
  Sizing a conditional arm no longer reads through a null object in a
  nested property chain (§6.24.2, §11.4.11).
- **Correctness** — A multiclocked property starts on its semantic leading
  clock (§16.16.1). A typed sequence or property formal converts an input
  actual before substitution (§16.8.1). Procedural assertions accept
  `const'(expr)` (§6.24.1, §16.14.6.1).
- **Correctness** — A typed coverpoint converts its sampled expression
  (§19.5.7). Covergroups can sample on task entry and return (§19.3).
  Cross bins can select tuples from a cross function and use a `matches`
  count (§19.6.1.2–4).
- **Correctness** — An ANSI port can give its external name and internal
  expression separately (§23.2.2.2). An enum initializer can use an earlier
  member of its enum (§6.19). `randsequence()` starts with the first
  production (§18.17).
- **Correctness** — Reject reversed fixed part-selects (§11.5.1). A typed
  assignment pattern can unpack a value on the left of an assignment
  (§10.9). Output and inout arrays copy back entire dynamic rows (§13.5.2).
  Two-state static locals and their packed fields clear X and Z bits (§6.11.2).
- **Correctness** — Method formals use their own packed dimensions even
  when a module variable has the same name (§7.4.1, §23.9). An early
  return of an unpacked struct keeps its result fields (§13.4.1). Constant
  expressions use the declared widths of built-in types (§20.6.2).
- **Correctness** — A VHDL condition evaluates its temporary expressions
  before the branch. Static aggregates keep positional elements preceding
  `others`. Runtime slice positions preserve a constant slice width.
- **Correctness** — UPF repeaters react when a supply becomes partially on.
  Retention updates keep the asynchronous set/reset policy. Supply and
  timescale diagnostics use a stable order.
- **Performance** — Compile eligible functions with array and unpacked
  struct arguments, locals or results. Calls in casts preserve side effects.
  Continuous assignments can access packed fields of array elements in
  bytecode. Concurrent assertions compile more sampled-value operands.
- **Performance** — Skip fork frame lookups for childless processes. Avoid
  rechecking eligible waits until a clocking input or a task-local queue
  changes. VHDL text input reads vector digits together.

Thanks to akashlevy, davekeeshan, Dragon-Git, shabbarvejlani, vrajeshprakhya
and Weiyet for contributions to the simulator, core and parser.

### 0.12.0 — mixed-language simulation and SystemVerilog correctness (December 2026)

#### Run VHDL and SystemVerilog together

Xezim 0.12.0 brings VHDL simulation into the standard build. Existing
Verilog and SystemVerilog commands work unchanged. Pass `--ena-vhd` to
run a VHDL testbench or connect SystemVerilog and VHDL in one simulation.
The standalone parser uses the same flag.

Try these examples from the repository root with `xezim` on your path.

```bash
xezim --ena-vhd tests/vhdl/designs/nested_record_drivers.vhd
xezim --ena-vhd tests/vhdl/mixed/mixed_packed_record_array.sv \
    tests/vhdl/mixed/mixed_packed_record_array.vhd
```

The first example reports `PASS` at 5 ns. In the second, SystemVerilog reads
a VHDL record array by hierarchical name and prints its contents, including
unknown and high-impedance values.

VHDL-2008 is the default. Use `--std=19` for
[selected VHDL-2019 features](docs/vhdl-guide.md#vhdl-2019).

#### What changes for SystemVerilog users

- **Ports.** An omitted input, a blank positional argument or an unmatched
  `.*` connection uses the input's declared default. An explicit `.rst()`
  leaves the input open even alongside `.*`. For example, an undriven
  `input wire rst = 1'b1` reads as `1` when omitted and `z` with `.rst()`.
  [See the connection examples](docs/user-guide.md#input-port-defaults).
- **Classes and structs.** Parameterized classes keep the correct property
  width when two parameter values have the same digits but different
  widths or signedness. Struct copies and delayed nonblocking assignments
  preserve collection members. Comparisons account for X and Z values.
- **Method calls.** Nested calls keep unpacked struct fields when execution
  switches to bytecode. A method reading a package array and a class static
  with the same name uses each array's declared element width and direction.
  [Run the example](docs/user-guide.md#scoped-packed-reads).
- **Constant expressions.** A variable that hides a constant keeps its live
  value in compiled code. Block parameters can use constant real and string
  expressions for part-select bounds. A parameter initializer that reads
  simulation time now produces an error.
- **Assertions.** Eligible concurrent assertion expressions compile on
  first use. Signed operands now extend correctly in wider expressions. A blocking
  `expect` can retry across the clock cycles in its final delay range.
- **Verification.** UPF isolation respects port-specific clamp values.
  Coverage databases preserve counts for `$coverage_merge` and covergroup
  samples for `$load_coverage_db`.

#### Performance and debugging

- VHDL simulations skip idle signal groups. Mixed designs avoid copying
  unchanged inputs and skip unnecessary calls across the language boundary.
- More loops, open-array arguments and nested struct returns run as
  compiled code. RTL and memory models skip redundant parameter lookups.
- VPI creates module path and timing check objects on demand. On a
  5,000-cell test with 16 paths and checks per cell, memory for the VPI
  model at first access fell from 237 MB to 26 MB.
- Use [`--tee`](docs/user-guide.md#saving-a-transcript) to save a transcript
  or [`XEZIM_OOM_TRACE`](docs/user-guide.md#diagnosing-memory-growth) to
  track memory growth during elaboration.

#### Upgrading from 0.11.x

**Recompile saved designs and regenerate checkpoints from source.** Restore
checkpoints with the same build that saved them. The new format preserves
suspended event controls and distinct pending struct assignments. The
automatic design cache rebuilds on first use.

Pass `--ena-vhd` on every invocation involving VHDL, including when loading
a compiled design. See the [upgrade guide](docs/user-guide.md#upgrading-to-0120)
for details.

#### 0.12.0 regression results

The optimized [release regression](CONTRIBUTING.md#release-regression)
passed 13,986 tests with zero failures.

| Suite | Passed | Ignored |
|---|---:|---:|
| Simulator | 11,934 | 3 |
| VHDL and mixed language | 141 | 0 |
| Core | 1,507 | 2 |
| Parser | 404 | 0 |

The [Accellera 2020.3.2 source test](docs/uvm-guide.md) passed separately.
The other four ignored tests cover external VHDL inputs, a clocking event
guard in a fork and a statement-local dimension query.

Thank you to the [contributors](CONTRIBUTORS.md#highlights-for-0120) who
implemented these changes, reduced failing designs to small examples,
reviewed patches and added regression tests.

#### Detailed changes

- **Correctness** — A member such as `status.ready` remains a live read
  when another scope declares a parameter or enum literal named `ready`.
  Changes to the member can select a different array element (§23.9, #3134).
- **Correctness** — Calls that pass an unpacked struct retain its members
  when a function or method becomes hot. This includes nested results and
  class type parameters bound to unpacked structs (§7.2, §13.5.1, #3133).
- **Correctness** — Indexed packed values keep their package or class
  qualifier when a local variable has the same name (§26.3, #2852).
  Methods also preserve packed element widths and ascending ranges when
  a class static and a package variable share a name (§7.4.1, §8.9).
  Method locals, results and properties sized with `$bits(T)` use the
  specialization's type argument (§8.25, #3067).
- **Correctness** — A class extending a module type parameter inherits
  the base class selected by each instance (§8.13, #2970).
- **Correctness** — Part-select bounds may use block parameters derived
  from constant real or string expressions. Reading simulation time in a
  parameter initializer is an error, including inside a cast (§11.2.1,
  §11.5.1, §20.3, [core #831](https://github.com/aionhw/xezim-core/issues/831)
  and [core #832](https://github.com/aionhw/xezim-core/issues/832)).
- **Correctness** — An input without a matching `.*` connection takes its
  declared default, evaluated with the instance's parameters. A blank
  positional argument also uses the default. An explicit `.name()` leaves
  the input open, even alongside `.*`. An implicit `.name` still requires
  a matching signal (IEEE 1800-2023 §§23.2.2.4 and 23.3.2.1–4).
- **Correctness** — A virtual method called by a base constructor dispatches
  to the derived override before the derived property initializers run.
  Nonvirtual calls keep the base implementation (§8.20).
- **Correctness** — A final cycle-delay range in a blocking `expect` can
  retry on subsequent clock events. Actions that use `break` or `continue`
  retain their enclosing loop as the target (§16.17).

- **Correctness** — A name that is a variable where it is used is read as one
  wherever compiled code looks for a constant, also when another module, a
  package or another instance has a parameter or an enum label of that name
  (§23.9, #3134): an index or a bound (`v[SEL]`), a case label, the exponent of
  `**`, the left operand of `&&`. So is a formal, a loop variable, a member of
  a structure (`s.EN`) or a class property. The value of the constant was used.
- **Correctness** — A combinational block that reads an array element whose
  index is a member of a variable (`un[s.LO]`) runs again when the member
  changes, also when a parameter is named like the member (§9.2.2.2.1).
- **Performance** — A `typedef` in a method body that names the type it named
  the last time leaves the design's type tables alone, and with them the plans
  of method calls, structure layouts and names of collection members that are
  kept from them (§6.18). Each run of the typedef dropped all of that, and
  building it again takes time in proportion to the number of classes. An
  enum, a structure, an array typedef and a type that names a type parameter,
  a parameterized class or another typedef are still entered each time.
- **Performance** — The receiver of a member access (`peer.v`) is looked for
  among the typedefs of every class only when some class declares one of that
  name (§8.23). Each class asked every other class once for each such name.
- **Correctness** — A class property whose packed range reads a class parameter
  (`logic [W-1:0] v`) has its own width in each specialization (§8.25). The
  width was remembered under the text of the parameter values, so `3'd5` and
  `8'd5`, or a signed and an unsigned value with the same digits, shared one
  entry: with `$bits(P)` in the range, the specialization stored to first set
  the width of the other, and stores to its objects were cut off or padded.
  Regenerate checkpoints from older builds.
- **Performance** — A store to such a property copies no parameter value once
  the width of its specialization is known (§8.25). Each store wrote every
  value parameter of the class out as decimal text to look the width up.
- **Performance** — The booleans of a concurrent assertion's sequences are
  compiled the first time they are evaluated, and later evaluations run the
  program (§16.7). The interpreter looked up every name and worked out every
  width again at each clock tick. A boolean stays with the interpreter when it
  uses a sequence's local variable, a sampled-value function, a function that
  isn't inlined, a name through `$root`, a clocking block, a class or a virtual
  interface (`cb.d`, `S::d`, `vif.d`), an automatic variable, a string, a real,
  or a dynamic, associative or queue array, and in some cases of `===`, fill
  literals and selects. At a tick where the index of a select has x or z bits
  or is out of the range (§11.5.1), the interpreter evaluates the boolean. The
  first four runs of a program also run the interpreter; if they disagree, the
  boolean stays with the interpreter and `[PURE-DIVERGE]` is printed.
  `XEZIM_PURE_EXPRS=0` compiles none, `XEZIM_PURE_VERIFY=1` checks every
  evaluation, `XEZIM_PURE_SITES=1` names each boolean that isn't compiled and
  why, and `XEZIM_PROFILE_TIMING=1` prints the counts.
- **Correctness** — A signed signal, local variable or `$past`/`$sampled` value
  in an assertion's boolean is extended by its sign next to a wider operand, as
  in `(-a) > u` (§11.8.1, §16.5.1). `$rose`, `$fell`, `$stable`, `$changed`,
  `$onehot`, `$onehot0` and `$isunknown` make the expression around them
  unsigned, and `$countones` is signed (§16.9.3, §20.9). A size cast has the
  sign of its operand, and a cast to an integral type or a typedef that type's
  sign, also in interpreted code (§6.24.1).
- **Correctness** — A cast to an unsigned type (`time'(u)`, `bit'(u)`) makes the
  compiled expression around it unsigned (§6.24.1, §11.8.1). In
  `sb + time'(u)`, a signed `sb` was extended by its sign.
- VHDL simulation skips idle groups of signals and pending array or record
  updates during delta cycles. Processes watching slices of the same bus
  share an event check. Independent zero-delay drivers of disjoint array elements
  share pending storage. Static loop bounds also let the compiler remove
  redundant checks in address decoding and readback loops (#1169).
  Mixed-language simulations check input changes without copying every
  port into a function call. Designs with no timed work also skip idle
  calls across the language boundary. Recompile saved VHDL designs to
  use these optimizations.

- **Correctness** — Part-select writes to local arrays in automatic functions
  use the current array bounds, even when another function uses the same
  name for a smaller array (#3071). Regenerate checkpoints from older builds.

- **Correctness** — A method formal whose type names an unpacked array, a
  queue, a dynamic or an associative array (`typedef int row_t [3];`) keeps
  its elements in every call (§6.18, §13.5). They read zero once the method
  had been compiled, after some 30 calls.
- **Correctness** — A struct local or formal of a class method hides a
  collection of its class with the same name (§23.9). In a parameterized
  class, and when another class or the module had a collection of that name
  too, writes to its members were lost and they read 0.
- **Performance** — A process loop that uses static integral variables of its
  process's blocks runs compiled wherever it stands (§6.21, §9.3.4): after a
  delay or an event control, in a nested block, and where the module has a
  variable of that name. Each variable is held in a register and written back
  where the loop ends. Only a loop in the declaring block, with no wait
  before it, ran compiled.
- **Performance** — A process loop whose assignment takes a whole `$urandom` or
  `$urandom_range` call as its right side runs compiled (§18.13.1, §18.13.2).
  The call runs in the interpreter and draws the same numbers from the same
  process's generator (§18.14.1).
- **Correctness** — A blocking store to an element of a two-dimensional array
  of strings keeps the string's own length (§6.16, §7.4.2). Through an index
  that isn't constant, a compiled one padded it to 1,024 bits.
- **Correctness** — In a design with a clocking block, a concurrent assertion
  reads a member of a packed structure that arrives through a port
  (§23.3.3, §16.5.1). It read the whole structure.
- **Performance** — A function that counts with `n++` (or updates a local
  with an assignment expression statement) inlines as `n = n + 1` does, so
  a nettype resolution function written that way compiles (§6.6.7,
  §11.4.2). A function returning a scalar from unpacked-struct formals or
  locals inlines over their members, including when its actual is a call
  to a pure function returning the struct (§7.2, §13.5).
- **Performance** — A call that passes a whole fixed-size array of up to 32
  elements to an open-array input formal (`input real tab[]`) inlines, and
  so does a call inside that function passing the formal on (§7.6, §13.5).
  The body reads `tab.size()` as the element count (§7.12). A
  struct-returning function whose result is another struct-returning call
  (`return g(...)`, `d = g(...)`), and a function passing its struct formal
  whole to another, inline over the struct's members (§7.2, §13.5). Each of
  these calls ran in the interpreter.
- **Performance** — In a module instance, a struct-returning function's
  result assigned whole to one of the instance's struct variables
  (`d = f(...)`, `d <= f(...)`) compiles to a store of each member (§7.2,
  §10.4). The struct's members are signals with no container signal, so the
  statement ran in the interpreter, where it compiled at the top level.

- **Performance** — Method compilation shares class hierarchy and string return
  information, borrows package enum constants and resolves static receivers on
  demand. Names that cannot match an interface alias bypass its lookup cache.

- **Class methods** — Bytecode now handles lexical time units, instance
  event triggers and concatenation of instance handle queues into local
  queues. Static calls through class typedefs and explicit specializations
  support more argument types, including instance fields passed by reference
  to explicit specializations. Width inference avoids running static
  functions twice in nested arithmetic for fixed-width integral returns.

- **Performance** — The bytecode compiler now handles static calls through
  class typedefs, zero-argument calls on explicit specializations, scope
  formatting with `%m`, local sequence copies into instance queues and
  iteration over static string queues.

- **Correctness** — Returning an unpacked struct directly from a class
  property preserves its scalar fields alongside collection members, including
  X and Z bits. Restoring a checkpoint keeps distinct captured values in
  pending nonblocking assignments.

- **Performance** — Compiled package functions can load parameters from
  their declaring package. Compiled methods can call static functions with
  fixed-width input arguments and resolve zero-argument calls through type
  parameters. Calls that need reference writeback retain interpreter binding.
- **Correctness** — A virtual method called from a base constructor
  dispatches to the derived override (§8.7, §8.20).

- **Correctness** — A constraint guard whose evaluation errors (a read
  through a null handle) now fails the constraint, so `randomize()`
  returns 0, instead of making an implication vacuously true (§18.5.13).
  A definite operand still overrides the error: FALSE && ERROR is FALSE
  and TRUE || ERROR is TRUE.
- **Correctness** — `$swrite`/`$sformat` into an unpacked `byte`
  array writes the characters left-justified (§21.3.3).

- **Correctness** — An increment or decrement match item (`x++`, `++x`,
  `x--`) on a `local output` formal now flows its updated value out into
  the actual argument, as an assignment match item does (§16.10). The
  accumulating-variable counting idiom keeps its count.
- **Performance** — A local of a method or task (`i`) is no longer searched for
  among the design's signals and generate iterations of the same name (§23.9,
  §27.4). In a class declared in an instantiated module, that search ran at
  every comparison of the local.
- **Correctness** — `$readmemb`/`$readmemh` convert X/Z data to 0 in
  2-state elements, error and stop on an enumerated value out of range
  or a digit outside the task's radix, and reject a real filename
  (§21.4, §21.4.2), instead of loading silently.
- **Correctness** — A failed `vpi_handle_by_name` (no such object) and a
  `vpi_get` on a NULL handle are now reported by `vpi_chk_error` instead
  of failing silently (§36.10.1, §38.2).
- **Correctness** — Any number of `$fmonitor` tasks can be active at
  once, beside the single `$monitor` (§21.3.2); `$fclose` cancels its
  descriptor's monitor, and output to a closed descriptor is an error
  (§21.3.1).
- **Correctness** — `%l`/`%L` print the `library.cell` binding of the
  containing module instance (§33.7) instead of the literal text, and
  `vpi_get_str` answers `vpiLibrary`/`vpiCell`/`vpiConfig` for a module
  (the defines are in `vpi_user.h` now).
- **Correctness** — `$past` of an automatic variable in a procedural
  concurrent assertion is its current value, and `$past(b[i])` with an
  automatic index reads the past value of `b` at that index (§16.5.1).
- **Correctness** — A `default disable iff` extends to assertions in nested
  module declarations, with its signals resolving in the declaring scope
  (§16.15). Child instances keep their own defaults.
- **Correctness** — A process suspended while waiting on an event
  control is resensitized to that control by `resume()` (§9.7); a
  trigger or edge during suspension no longer advances it past the wait.
  Regenerate older checkpoints to use the new suspended-process state.
- **Randomization** — `super.member` in a class or inline constraint now
  names the inherited random variable, so `randomize() with {super.x < 5}`
  solves like the plain and `this.` spellings (§8.15, §18.7).
- **Correctness** — A string literal assigned to an unpacked array of
  8-bit elements spreads one character per element (§5.9), zero-filling
  the rest, instead of leaving every element zero.
- **Correctness** — `$fseek` honors a signed offset from the current
  position or EOF and returns -1 on error; `$ftell` on a closed or bad
  descriptor returns -1 with `$ferror` reporting the cause (§21.3.5).
- **Correctness** — `%u`/`%z` scan unformatted binary/vecval data in
  `$fscanf`/`$sscanf`; `$sscanf` returns -1 on empty or x/z-bearing
  input and accepts an unpacked byte-array source (§21.3.4.3). `%z`
  writes each vecval word aval-first, as `s_vpi_vecval` lays it out
  (§21.2.1.2, §38.15).

- **Performance** — Direct signal copies and fanout connections skip
  unnecessary lookups during combinational settling, including in designs
  with large compiled blocks.

- **Performance** — Partial nonblocking assignments build and merge write
  masks in 64-bit chunks. Unselected bits keep their live values when the
  assignment commits (§10.4.2).
- A specify module path into an `output logic` driven by a continuous
  assignment or gate now delays the output (§30.4, §30.5); it was ignored.

- Merged covergroup type coverage (`type_option.merge_instances`) unions
  the instances' bins by bin name (§19.11.3), a merged bin needs the
  maximum `at_least` of its instances (§19.11.1), a coverpoint's type
  coverage without merging weights instances by the coverpoint's
  `option.weight`, and `option.get_inst_coverage` enables per-instance
  coverage under merging (§19.7).
- **Performance** — Signal reads in RTL and memory models skip redundant
  function and class parameter lookups. Unqualified names still resolve
  in the active instance (§23.8).

- **Performance** — Repeated class construction reuses property width and
  base constructor checks. Classes without a base or property initializers
  avoid building an initialization list for every object (§8.7).

- **Performance** — Loops that write indexed bits of packed struct fields
  can stay in bytecode. Out-of-range writes leave adjacent fields unchanged
  (§7.4.6). The constraint solver uses each object's class parameters to
  resolve multidimensional array indices such as `a[0][N-1]` (§8.25, §18.4).
- **Performance** — A class method that compares a class-handle member of an
  unpacked-struct input formal with `==`, `!=`, `===` or `!==` compiles
  (§8.4, §11.4.5, §13.5.2). The factory's type-pair match, called for each
  registered override on every create once a type override exists, now runs
  compiled: a testbench creating objects under three type overrides runs
  18% fewer instructions. A member access through the handle, a write to it
  or passing it to a call still runs on the interpreter.
- **Correctness** — A typed unpacked-array pattern item of an unpacked array
  concatenation contributes every element, including when its declared bounds
  do not start at zero (§10.10, §10.10.1).

- **Correctness** — A dynamic array or queue assigned to a fixed-size
  subarray (`A[1] = B`) copies left-to-right, with a run-time error and no
  copy on a size mismatch (§7.6); the copy was silently dropped.
- **Correctness** — A sequential UDP's `initial` state survives a data
  terminal's first real value at t=0 when a hold row matches that transition
  (§29.7); it became x, including through an instance delay.
- **Correctness** — Type-reference equality follows matching types
  (§6.23, §6.22.1): array bounds and kind, anonymous struct identity and
  size-cast result types distinguish types that compared equal, in compiled
  code as well as the interpreter.
- **Correctness** — `always @(q.size())` and other collection-method event
  controls refire when the collection resizes or an element changes (§9.4.2).

- **Performance** — Bytecode handles more class struct copies, indexed packed fields, dynamic
  array allocation, queue appends and package array accesses. Compiled
  `foreach` respects descending class array bounds (§12.7.3). Scalar
  `case inside` evaluates the selector once and tests items in order (§12.5.4).
  Compiled methods also handle nested collection loops, typed fixed-array
  writes, scalar struct accessors and scoped clock formatting. Whole-array
  copies preserve real values and unpacked struct members (§7.6). Class
  member nonblocking assignments retain scheduled updates (§10.4.2).

- Compiled class methods follow indexed virtual interface bindings, copy
  and rebind handles, and read or update interface signals (§25.9). Packed
  element writes, literal array slice assignments, real accumulators and
  bare `randomize()` calls also stay in bytecode for supported shapes.

- A VPI lookup finds a VHDL name in any case, so cocotb can use the name as
  the entity declares it. Only the lower-case spelling was found
  (IEEE 1076 §15.4.2, #2967).
- Associative arrays preserve nested struct defaults, copy associative
  members by value and share storage between union fields. Wide indices
  retain their high bits, and X/Z conversion follows the declared index
  type (#2911).
- A timed process stays compiled when it calls a function whose `ref`
  actual is the caller's own `ref` or `inout` formal or a block local, or
  an automatic function that writes module variables; such calls inline
  instead of running on the interpreter (§13.4, §13.5.2). A nested
  random-number helper of this shape runs about 12x faster.
- A process state machine whose `$display` reads a block local no longer
  runs the statements before it a second time on the two-state executor.
- `$rtoi`, `$itor`, `$shortrealtobits` and `$bitstoshortreal` compile to
  bytecode instead of calling the interpreter on every evaluation (§20.5).
  `$bitstoreal` and `$realtobits` on the two-state executor read and write
  the bit pattern; they converted it to and from a real value.

- `foreach` checks use the nearest declaration for array dimensions and
  read-only indices. Inner blocks can reuse index names. Jump checks cover
  nested classes and distinguish sequence exits from loop control.

- A `foreach` index may share a name with a qualified array member.
  Duplicate indices and collisions with an unqualified array are rejected.

- Deferred static array writes retain the class specialization that scheduled
  them. Class methods can share names with collection methods. Clocked blocks
  report output once when a later read encounters an unknown value.
- Enum initializers use the base type’s width. Class and package declarations
  reject out-of-range enum values.
- Conditional module paths preserve operand widths. Runtime SDF annotations
  apply to vector drivers and individual bits use the delay of their own edge.

- Packed member selects preserve their declared dimensions through array
  elements, hierarchical paths and reference arguments. Dynamic reads of
  nested packed fields can run in bytecode. Delayed bit assignments skip
  updates when another bit of the input vector changes.
- Class specializations retain enclosing arguments and take precedence over
  unrelated typedefs. Process random streams are independent. Assertion
  controls respect scope and violation diagnostics report the source file.
- UPF queries preserve creation scopes and supply identities. VPI element
  lookup and iteration agree on descending array indices.

- Coverage controls and queries select a module, instance or hierarchy by
  coverage type. Native JSON databases carry counts for `$coverage_merge`
  and covergroup samples for `$load_coverage_db` (§19.9, §40.3.2). UCIS XML
  is an export format. Checkpoints from older builds must be regenerated.
- Constant selects on concatenated inputs keep only the selected parts.
  Block parameters can supply bounds inside nested programs. Instance
  binds now resolve before final `defparam` validation, and structure
  parameter fields can supply override values.

**Correctness**

- `@(seq)`, `seq.triggered` and a sequence operand of an assertion work for a
  sequence of an instance, an interface, a generate block, a clocking block or a
  package, and for an instance with arguments (§9.4.2.4, §16.8, §16.13.6). The
  wait never ended and the assertion never matched.
- A package class can be the type argument of a class in a typedef or an
  `extends` clause, and class arguments that read parameters of the module, a
  string expression or a type are bound for each instance (xezim-core, §8.25,
  §23.9, §26.3). The class used its default.
- An object of a class whose type argument is a typedef named through its
  package (`G#(p::st)`) shares the statics of `G#(p::st)::` and of a typedef
  of that specialization; it had a store of its own (§8.25, §26.3).
- `$rose`, `$fell`, `$stable`, `$changed` and `$past` in procedural code
  follow a clock of their own of any form, such as `@(posedge ack iff en)`,
  a list or a clocking block, and work in a declaration, an immediate
  assertion and a loop condition (§16.9.3). They gave 0 there.
- `$global_clock` is the whole event of the global clocking, with its guard
  and every term (§14.14).
- A port connected to a member of a packed structure or to an array element
  (`.q(a.y)`, `.q(a[1])`) reads the parent's data when the child declares its
  own `a` (§23.3.3, §7.2.1). A continuous assignment, a combinational block
  or an event of the child read the child's `a` without a message.
- A clocking block takes any event as its clocking event: one with `iff`, a
  list, an edge of a select or an expression, any change of a value and a
  named event (§14.3, §9.4.2). A guard was ignored, a value without an edge
  ticked at rising edges only, and the other forms had no event.
- A clocking block whose clock changes after the event of another block, as
  in `always @(c1) v <= !v;` with `clocking c2 @(v)`, has its event in the
  same time slot (§4.4.2, §14.3). A process waiting for it ran forever.
- Clocking blocks honor event lists and guards. Edge-skewed output drives
  follow the original clock. Concurrent assertions can use a block or its
  sampled inputs as clocks (§14.3, §14.4, §16.13).
- Sampled-value functions retain explicit clock guards and event lists
  (§16.9.3). A disabled assertion or procedure drops its pending deferred
  reports (§16.4.4). `wait_order` checks events triggered earlier in the
  current time slot (§15.5.4).
- Class specializations resolve type and value arguments in the caller's
  scope (§8.25). A class using a later class as a property type needs a
  forward declaration (§8.27). Virtual interface collection arguments
  passed by reference update the bound instance (§13.5.2, §25.9).
- A class that extends a specialization whose own base takes a computed
  argument (`class M #(int U) extends B#(U + 1)`, `class L extends M#(6)`)
  shares the statics of `B#(7)`; it had a store of its own (§8.13, §8.25).
- Packed member port connections retain the parent scope, and interface
  arrays of packed structs retain their declared index direction. Selecting
  a signed element in native code preserves its width (§7.4.1, §23.3.3).
- Nested arrays inside unpacked structs preserve row sizes across assignments
  and calls (§7.6). An explicit argument direction starts a new implicit type
  (§13.5). Integral `$fgets` destinations consume only the bytes they can
  hold (§21.3.4.2).
- The constraint solver handles disjoint masks containing complemented
  operands. Calls through `process::self` accept omitted argument lists.
- Connected capacitive nets share charge according to their declared sizes
  (§6.6.4.1). Annotating a net delay leaves unrelated vector assignments
  eligible for compilation (§32.9).
- Power-aware simulation restores retained state after an uncontrolled
  power cycle and invalidates a copy saved while power is off. Power-up
  reevaluates level-sensitive logic without clocking flip-flops
  (IEEE 1801-2024 §6.49, §9.6.7, §9.7).


- An enum coverpoint's automatic bins are one per named constant (§19.5.3):
  sampling one of three values reports 33.33% (not 64 bins over the base
  type's width), `option.auto_bin_max` no longer caps an enum coverpoint,
  and a crossed enum variable's implicit coverpoint bins by cardinality too.
- Disabling a procedural concurrent assertion by label, or the outermost
  scope of its procedure, now clears its pending instances from the
  procedural assertion queue (§16.14.6.2, §16.14.6.4); matured instances
  are unaffected.
- An embedded covergroup samples on its clocking event: a member signal
  (`@m_z`), an edge of a member (`@(posedge clk)`), a member event
  (`@m_e`), a member object's event (`@(o.ev)`), and a `ref event`
  formal used as the event (`@(e)`) all sample without a manual
  `sample()` (§19.3, §19.4). They previously recorded nothing, or
  sampled on an unrelated same-named module signal.
- A `string` member of an unpacked-struct formal keeps the length of a
  longer text written to it in the interpreter (`x.kind = "ZZ"` read back
  `"Z"` when the actual's member was one character). This applies to input,
  output, inout and ref formals of class methods and of module tasks and
  functions, including nested and array members (§6.16, §7.2, §13.5.1).
- Static class queues, arrays and structs of unpacked structs keep the member
  values of their initializers, in plain and parameterized classes, and of
  patterns assigned to them later (§7.2, §8.9, §8.25, §10.9.1, §10.10).
- A single-bit write to a packed element of an unpacked struct member persists through fixed-array, queue and associative-array struct elements; part-select and indexed-part-select paths keep their existing handling (§7.4.5, §11.5.1).
- Native coverage databases preserve branch, condition, expression and FSM
  transition counts. Full loads validate the counter layout before changing
  live counts and accept older files without these groups.
- A module path condition is evaluated at its own width, so `if (~b)`
  disables the path while `b` is 1 (§11.6.1, §30.4.4.1).
- An assignment pattern for a class member with three or more unpacked
  dimensions (`int n[][][]`) keeps its innermost rows, which were stored
  empty and rejected later writes. Items and rows copied from whole arrays
  (`c.n = '{z, z}`, `c.n[0] = z`) keep their rows too (§7.5, §7.6, §10.9.1).
- Copying a whole unpacked struct out of a class object (`v = c.s`,
  `v = c.arr[1]`, `v = c.s.inner`, `return s`) copies its queue, dynamic
  and associative array members. The target kept its old contents (§7.2.1, §7.6).
- A whole struct assigned with `<=` to an element of a static queue, dynamic or
  associative array of a class (`C::q[0] <= v`) is stored. It was dropped, and
  a pattern for an element of a static dynamic array of structs with queue
  members (`C::d[0] = '{1, '{2, 3}}`) stored wrong values (§8.9, §10.4.2).
- A nonblocking assignment of a whole unpacked struct (`v <= w`, `c.s <= v`,
  `v <= f()`) updates its queue, dynamic and associative array members, with
  the values they had when the statement ran (§7.2.1, §10.4.2).
- A struct argument or local named like a module variable leaves that variable's
  queue and dynamic array members unchanged after the call (§13.5, §23.9).
- A struct argument or local of a waiting task keeps its queue, dynamic and
  associative array members apart from other processes. A module variable of its
  name showed them, and two running calls of a task mixed them (§6.21, §13.3.1).
- A struct argument of a class method, and an object's struct passed to any
  subroutine, carries its queue, dynamic and associative array members in and
  out. They arrived empty and were not copied back (§7.2.1, §13.5).
- An array, queue or associative array of structs that is a member of a
  class object's struct keeps the dynamic members of its elements
  (`c.s.arr[1].d.push_back(1)`, `c.s.q.push_back(v)`), also when the whole
  struct is copied. `c.s.q[0].k = 1` is stored, and `v = c.q.pop_front()`
  brings the popped element's dynamic members (§7.2.1, §7.6, §7.10.2).
- Unpacked structs compare member by member wherever they are stored
  (`c.s == v`, `c.q[0] == v`, `v == f()`), with their queues, dynamic,
  associative and fixed arrays and nested structs; so do whole arrays of
  structs. Such a comparison gave x or 0, or ignored the queues (§7.2, §11.4.5).
- A struct used as an item of an assignment pattern (`q = '{v, w}`,
  `f = '{default: v}`, `n = '{i: v, z: 1}`, `q <= '{v}`) keeps its queue,
  dynamic and associative array members. They arrived empty (§7.2.1, §10.9).
- Assigning a whole struct to a struct member of a class object's struct
  (`c.n.i = p`, `c.n.i <= p`, `n.i = o.n.i`) stores it. Only a pattern or a
  call was stored, without its queue, dynamic and associative array members
  (§7.2, §7.2.1, §10.4.2).
- A struct used as an item of an assignment pattern passed to a queue or
  dynamic array argument (`show('{v, w})`) arrives with its members. They
  arrived empty (§7.2.1, §10.9, §13.5).
- An argument declared with a typedef of an array of structs
  (`typedef st stq[$]`) is bound as that array, not as one struct (§6.18,
  §13.5).
- The queue members of a struct argument are set up on every call. From the
  second call on, `z.d[$]` and `%p` read 0 (§7.10, §13.5).
- An assignment pattern for a variable whose typedef is an array of structs
  or vectors (`typedef st stq[$]; stq q; q = '{v};`) is accepted with one
  item per element. It was rejected unless the array had as many elements as
  the struct had members. A wrong count for a fixed array is now an error
  through a typedef too (§6.18, §10.9.1, §10.9.2).
- A queue of arrays of unpacked structs (`st q[$][$]`, `st q[$][2]`) keeps
  the structs of a pushed or inserted pattern, concatenation, fixed array or
  function result, and of the arrays that a push, insert, pop or delete
  moves. They read 0, or their array became empty (§7.4.5, §7.10.2, §10.9.1).
- A fixed array variable pushed into a queue of arrays with a descending
  range (`int q[$][1:0]`) is no longer reversed (§7.6).
- A whole struct or row of structs assigned below a multi-dimensional array
  that an object holds (`c.q[0][1] = v`, `c.q[0] = '{v, w}`, `c.q[0][1] <= v`)
  is stored. It was dropped. Such an element can also be compared, and
  returned with its queue members (§7.2, §7.4.5, §7.10.1, §10.9.1).
- `$typename` uses the declared class specialization for packed property
  ranges and type arguments, even on null handles. Associative properties
  retain their integral key types (§8.25, §20.6.1).
- A value argument is converted to the declared type of its parameter: with
  `class B #(bit [3:0] V)`, `B#(20)` and `B#(4)` are one specialization with
  one set of static members (§6.20.2, §8.25).
- A class's own queue, dynamic or associative array is used when a variable
  outside the class has the same name. Methods and handles could read or
  overwrite that variable (§8.4, §8.6, §8.9, §23.9).
- `$sdf_annotate` delays a net that a compiled continuous assignment or
  part-select drives, as `--sdf` does (§32.4.4, §32.9).
- Deleted queue and dynamic array elements return their struct members'
  type defaults. Member writes leave the collection empty (§7.4.6, §7.10.1).
- A class that extends a specialization (`class D extends G#(int, 2)`) sets up
  that specialization's static queues, dynamic and associative arrays, and
  statics initialized by a call or `new`, before time 0. The first
  `G#(int, 2)::q` emptied what a `D` object had stored, and a static object
  was never built (§6.21, §8.9, §8.13, §8.25).
- Bits of an SDF-delayed net that have drivers of their own each take the
  rise or fall delay of their own transition (§28.16, §32.4.4).
- Static class collections of arrays (`static int q[$][$]`) keep every row
  and its elements, from initializers, patterns, pushes and `new[]`. `%p` of
  a static collection named bare in a method prints it instead of `null`.
  Copying one member collection of arrays to another copies the rows
  (§7.4.5, §7.6, §8.9).
- A static class collection and an object's collection of the same name in
  another class are separate: struct elements written in the other class's
  methods are no longer lost or stored in the static one. `foreach` over a
  static queue in a method of a parameterized or package class visits its
  elements, and `first`, `next` and string-queue concatenation find a static
  collection whose name two classes declare. A package struct variable named
  like a class keeps its queue members (§8.6, §8.9, §8.25, §23.9, §26.3).
- UPF isolation with `-isolation_supply {}` checks the primary rails at
  the cell location, including `-location parent` (IEEE 1801 §6.48).
  Cyclic supply handle references now produce a diagnostic.
- An assignment pattern that reads its own queue, dynamic or associative
  array (`q = '{q[1], q[0]}`) keeps the members of struct elements and the
  contents of array elements (§10.4.1, §10.9.1). A pattern item selected by
  `$` or by a method call (`q[$]`, `q[q.size() - 1]`) copies its struct.
- A wide numeric index and its equivalent integer select the same element
  of a fixed-size class array in both interpreted and compiled methods (§7.4.6).
- The first name of a hierarchical name (`b.y`) that a module does not
  declare is searched upward from the instance only (§23.8), in processes,
  continuous assignments, functions and tasks. A scope that only an
  instance below a sibling has is now an elaboration error. It was read
  from that instance, and when several instances had one, from one of them.
- Bit-stream casts pack and unpack dynamically sized members member by
  member: the first queue or dynamic-array member of the destination
  struct takes the bits the fixed members leave, and a cast from a
  class handle or an associative array packs its members or entries
  (§6.24.3, §11.4.14).
- Attached subroutine calls run for every sequence match ending at a
  property's earliest matching tick, including both `or` operands ending
  together and every earliest-tick `first_match` match (§16.9.7, §16.9.8,
  §16.11).
- Sequence methods `triggered` and `matched` now report the end point of
  unclocked and argument-carrying sequence instances, formal-argument
  sequences and procedural readings, with local variables flowing out of
  the application (§16.9.11, §16.10, §16.13.5, §16.13.6). Checkpoints
  from older builds must be regenerated.
- `$` in a select of a nested queue or dynamic array of a class object
  (`q[$][1]`, `q[0][$]`, `obj.q[$]`) is the last index of the collection it
  selects from. Such reads returned 0 or an empty row (§7.10.1).
- `wait_order` resolves hierarchical event names with constant indices and distinguishes triggers in
  the same time slot (§15.5.4). Static properties in assertions and
  `$sampled` keep their value before the first write in each slot (§16.5.1).
- `push_back`, `push_front` and `insert` on a queue of arrays copy a row or
  queue of a class object, which gave an empty row, and read their argument
  before the rows move or a row is popped (§7.10.2, §13.5.1).
- Static handles use the owning specialization for construction and
  member access through typedefs (§8.25). `%p` quotes string results
  from built-in methods, conditional expressions and formatting calls.
- Streaming `{<<S{...}} = rhs` unpack now distributes the INVERSE slice
  permutation. `reverse_slices` is self-inverse only when the slice size
  divides the stream width exactly; with a short final partial chunk (a
  width not a multiple of S) packing and unpacking use genuinely
different permutations, so a 97-bit stream with `{<<7{}}` previously
landed the unpack target equal to the pack instead of its inverse
(§11.4.14.2/§11.4.14.3). New `Value::inverse_slices` reduces to
`reverse_slices` in the no-remainder case.
- Collections (fixed arrays, associative arrays, queues) whose element
type is an untagged union stream each element as its FIRST member only
(the remaining members are alternate views of the same storage), and an
assoc-array union element's member write `ua[k].m = v` persists (an
untagged UNPACKED union is now a member-spread agg element; packed
unions stay scalar-like) (§11.4.14.1, §7.10).
- A member of a TAGGED union can now be written with dot notation when it
  is the current tag (`t.Byte = 8'h3C` replaces that member's payload in
  place, tag bits unchanged); writing a member whose tag is not active is
  a run-time error rather than a compile-time rejection (§7.3.2/§11.9).
- `inside` over an unpacked collection whose singular ELEMENTS are
  themselves unpacked arrays (a dynamic array or queue of fixed rows,
  e.g. `row_t a[]` with `row_t = logic[3:0][0:1]`) now searches down to the
  scalar-leaves, so a value inside one row matches the whole array (§11.4.13).
- A single packed dimension is a scalar vector, not an array, so a module
  assignment pattern for an unpacked-array typedef (`logic[3:0] qt[2] =
  '{...}`) is no longer counted against the vector width; the count check
  applies only to true multi-dimensional packed arrays (§10.9).
- shortreal arithmetic and ?: results now round to f32 (single precision)
  when an operand/arm is shortreal and no real operand is present; a real
  operand keeps the result real (§11.3.1, §11.4.11): big + one = 16777216.0
  but big + r1 = 16777217.0, f ? s : 16777217 = 16777216.0.
- Streaming resize into an unpacked target LEFT-justifies a partial last
  byte ({>>{12'habc}} into byte d[] gives ab c0, not ab 0c) and the FIRST
  dynamic array of an unpack absorbs the spare bits, later flexible rows
  staying empty (§11.4.14.2/.3). A with-range unpack that reaches past a
  fixed array's declared start CONSUMES the out-of-range byte, reports a
  bounds error, and leaves the highest entries untouched (§11.4.14.4).
  A non-blocking assignment whose LHS is a streaming concatenation
  ({>>{a,b,c}} <= v, {<<byte{result}} <= value) now distributes the streamed
  bits into per-target deferred updates instead of being dropped (§11.4.14).
- `$timeunit` and `$timeprecision` fold in constant expressions, and enum
  built-in methods of a VARIABLE identifier are constant.
- `--relax-tagged-member` (or `XEZIM_RELAX_TAGGED_MEMBER=1`) downgrades the
  run-time tag-mismatch error when a tagged-union member is read or
  dot-written out of tag to a warning, so the write takes effect (switching
  the active member) and the run continues (§7.3.2, §11.9) — reference
  tools report the same error as suppressible rather than aborting.
- A whole associative-array variable used in a conditional snapshots as a
  real Assoc aggregate and an ambiguous result clears a pre-populated
  target's stale entries; an ambiguous conditional on a whole unpacked
  struct honors a member's declared in-place initializer (rec_t { int a = 9;
  ... } gives a=9) instead of a flat per-member bit merge (§11.4.11).
- A runtime indexed part-select store (a[base +: w] / a[base -: w]) on a
  packed vector with a negative low bound rebases the base sign-extended
  to 32 bits, so a negative index no longer clobbers bits far out of the
  vector or the written signal (§11.5.1).

- Queue element assignments append unpacked structs at the current size.
  Copied queue arguments retain their bounds and interface queues passed by
  reference keep their storage (§7.10.1, §13.5). Nested array writes use
  the element width for concatenation and formatted input.
- Conditional expressions preserve complete handles and strings (§11.4.11).
  Reads of collections declared with a type parameter use the actual
  specialization when the shared method plan cannot determine the type.

- Compiled class methods preserve the handle width in conditional assignments
  and queue pops. A module task takes precedence over a package function
  of the same name, including with wildcard imports (§23.9, §26.3).
- Writing an unpacked-array member's element through a new associative-array
  key allocates the struct row first, so `num()`, `exists()` and the member
  read observe the entry (§7.8.6).
- A descending fixed array found by name and one found by scope iteration use
  the same lowest-index storage element, so `vpi_compare_objects` recognizes
  them as the same array (§38.3).
- Plain and `priority` `case ... matches` execute the first passing
  alternative without evaluating later guards; `unique` cases still scan all
  alternatives to report overlap (§12.6.1).
- A signed `casez`/`casex` selector narrower than its label sign-extends to
  the label width on the two-state executor, so a negative selector matches
  the wider label as required (§12.5, §11.8.2).
- Array query functions report the declared packed dimensions of queue,
  dynamic and associative array elements, and the declared range of string
  array properties (§20.7).
- Array query functions report the declared dimensions of a static array
  property reached through a handle, `this` or a subclass (§8.9, §20.7).
- `$typename` prints a descending unpacked dimension of a class property in
  its declared direction (§7.4.2, §20.6.1).
- `$typename` names the declared type of a property reached through `this`,
  `super` or a class scope, and of queue, dynamic, associative and
  parameter-sized array properties (§8.23, §8.25, §20.6.1).
- Constrained random enum properties stay within the declared set of named
  values (§18.3). Continuous assignments use signed vector labels and only
  update the overlapping part of an out-of-range select (§11.5.1).

- Return the Preponed-region value from `$sampled` of a static variable
  of a block or task in procedural code, not the current value
  (§16.9.3, §6.21).
- Class array writes ignore invalid indices and preserve dynamic array
  lengths. Unpacked structures support computed indices and wide associative
  keys (§7.4.5, §7.4.6, §7.8.4).
- A write outside the declared range of a fixed-size array property is
  ignored (§7.4.6).
- A write to a member of an unpacked-struct element that its fixed-size
  array, dynamic array or queue does not have is ignored (§7.4.6, §7.10.1).
- Combinational reads of single bits in queues and dynamic arrays update
  after packed writes. Associative `exists()` reads track insertion and
  deletion (§7.9.3, §9.2.2.2.1, §10.3.2).
- A conditional operator whose operands are class handles, or `null`, keeps
  the selected handle when an operand reads a collection element
  (`aa.exists(k) ? aa[k] : null`). Compiled methods resized it to one bit and
  returned another object, so UVM 1.2 instance overrides were not applied
  (§8.4, §11.4.11).

- A `wait (cond)` resumes when a write made `cond` true, also when the writer
  then releases another process that makes it false again, with a mailbox call,
  its own end under a `join` or `kill()` (§4.7, §9.4.3). The wait was lost.
- SDF `INTERCONNECT` uses separate rise and fall delays, including a
  zero rise with a nonzero fall (§32.4.4). Starting coverage on a partially
  instrumented hierarchy reports `SV_COV_PARTIAL` (§40.3.2.1).
- A function's implicit result shadows an enclosing net (§13.4.1).
  Queue pops into class handles keep their type when a caller has an
  integral local with the same name (§7.10.2, §23.9).
- In a compiled method, `b = c ? m[k] : null` and other conditionals and
  comparisons of handles, strings and elements of a type parameter use the
  whole value (§8.4, §11.4.11). They kept one bit of it, so the factory
  of UVM 1.2 ignored instance overrides.
- Scalar remainder constraints sample across the solution space without
  favoring the smallest residue (§18.5.10).

- Equality operators compare queue, dynamic array and fixed unpacked array
  slices element by element. Both operands can be slices, as in
  `q[0:7] == q[1:8]` (§7.4.3, §7.10.1, §11.4.5).
- A write outside the declared range of a fixed-size array local to a
  block or subroutine is ignored (§7.4.6).
- Streaming concatenations use the bit width of a type given as the slice
  size. For example, `{<<bit[3:0]{a}}` reverses the order of four-bit
  groups without reversing bits inside each group (§11.4.14).
- A continuous assignment can wake an event control again in the same
  time step even when a separate process uses `wait`. This keeps chains
  of combinational stages up to date (§9.2, §9.4.2, §10.3).
- `svGetCallerInfo` returns the file and line of the import call that is
  running (Annex H.9.3). It always returned 0.
- Under a UPF retention strategy with save and restore controls, a retained
  register reads X from power-down until the restore event loads the saved
  copy (IEEE 1801 §6.49, §9.7). It read its held value while off. A save
  pulse that ends in the time step the domain powers down still counts, and
  no save warning is printed for the save signal's initial value.
- A drive takes the output skew of its own clocking block in an instance, in
  a generate block and beside a block of the same name in another scope
  (§14.4). It landed at the clocking event with no skew.
- `-s cfg` naming a configuration elaborates its design with its instance,
  cell and nested-configuration bindings and its parameter values (§33.4).
  Every source file is in the library `work`; library maps are not read.
  The configuration was set aside, and `-s cfg` failed.
- An element of an array of virtual interfaces of several dimensions, of
  such an array in a structure, or of an array of structures that hold one
  is bound by `=`, and `x <= i` binds a virtual interface in the NBA region
  (§7.2, §10.4.2, §25.9, §25.10). Accesses through them read x or 0.
- `first_match(s)` of a sequence that admits an empty match has only that
  match, so as an antecedent it starts no consequent (§16.9.8, §16.12.7).
- `$printtimescale(b_dat.c1)` reports the time unit and precision of the
  module that the hierarchical path names, not the caller's: an element of
  an instance or generate array, a path found upward and the root module
  included (§20.4.1, §23.8).
- Keep the rows of a queue of queues assigned from an unpacked array
  concatenation (`q = {r1, row_t'{1, 2}, q}`): an item of the element type
  is one element, and an array of rows contributes its rows (§10.10).
- An element of a signed array that combinational logic drives
  (`assign m[1] = a`) is sign-extended in a wider signed expression, such as
  `m[1] * b` (§6.11.3, §11.8.1). On the two-state executor it was read as
  unsigned.
- Bind a fixed-size unpacked-array formal whose actual is reached through
  an element select (`q[0]`, `ops[i].taken`) to a copy of that array; the
  callee read all zeros, and an `inout` formal wrote the zeros back
  (§7.5, §7.8, §7.10, §13.5.1).
- A simple name in a combinational block or a continuous assignment belongs
  to the scope that holds it after a hierarchical name in the same process
  (§23.6, §23.9). With a variable `a` in the module and a member `a` in the
  interface, `ar[0].a = a; ar[1].a = !a;` read `ar[0].a`, and so did a member
  of a packed structure `a.x` in any process of the top module, and the
  arguments of a function called in another instance (`y = u.f(a)`).
- A store to an associative array through a class handle (`h.a[k] = v`) in a
  subroutine keeps its entry when the key does not fit in 64 bits, such as a
  string of more than 8 characters (§7.8, §7.8.2). It was lost, so
  `uvm_create_random_seed()` returned 0 on every call (#2657).
- An array element can be written with an index that is itself a part-select
  (`mem[addr[5:0]] = data`, `h.a[k[0 +: 4]] = v`) while a class object or a
  static class variable exists. The run ended with a stack overflow (§7.4.5,
  §11.5.1, #2659).
- `$sscanf` returns -1 when the string ends before the first conversion, as
  for an empty string (§21.3.4.3). It returned 0.
- A delayed continuous assignment (`assign #1 n[1][3:0] = d`) drives a target
  that is part of an unpacked array element, of an unpacked structure or of a
  member of either, also in an element of an array of interfaces or modules
  (§7.2.1, §7.4, §10.3.3, §23.3.2). It left the target at its initial value.
- A delayed continuous assignment to a 2-state target stores 0 for an x or z
  bit, as an undelayed one does (§6.11.2, §10.7).
- With some bits of a net forced, the other bits follow the net's delayed
  drivers (§10.3.3, §10.6.2). They kept their value until the release (#2565).
- `$showvars` and toggle coverage leave out the nets elaboration adds to
  carry the delays of a net with several drivers (`u$drv0`), as waveform
  dumps and VPI scope listings do.
- An event control through a virtual interface names the instance the
  variable holds when the wait starts (§9.4.2, §25.9). A process that waits
  in a loop kept the instance of its first wait after `vif` was assigned
  again, and a pending `wait (vif.a)` did not look again.
- Assigning an element of a module's array of virtual interfaces
  (`x[1] = bus`) in a compiled process, or any virtual interface in an
  `always` block with an edge, binds it (§25.10). The store copied a value
  only, so `@(posedge x[1].a)` never returned.
- Two `case` items with the same label: the first one is taken (§12.5). Where
  every arm assigns a constant to one variable, the last one was.
- A static method called through a null array element, function result or
  object member runs (§8.10, §8.23). The call was skipped and gave 0.
- A `'1` label of a `case` has the width of the widest of the labels and the
  selector (§5.7.1, §12.5), so it does not match a narrower selector. It took
  the selector's width, or was read as 1 in a `case` of constant labels.
- `@(posedge cb.x)`, `@(negedge cb.x)` and `@(edge cb.x)` on a clocking block
  input wait for that edge of the sampled value (§9.4.2, §14.4, §14.13). They
  returned at any change of it, so a monitor waiting for the negedge of
  `vif.cb.rst_n` stopped when reset ended. An input of a two-state type
  starts at 0, so a first sample of 0 is no event.
- An event control on a bit or part select in a class method
  (`@(posedge vif.v[3])`, `@(vif.cb.v[idx])`) judges the selected value
  (§9.4.2, §25.9). It judged the least significant bit of the whole vector, or
  returned at once for a clocking block of the class's own module.
- A `case` whose labels and assigned values are constants compares every bit
  of a selector wider than 64 bits (§12.5). It compared the low 64.
- A block whose x or z constant is read only on a path that a branch can skip,
  such as the `'x` default arm of a `casez` multiplexer, runs on the two-state
  executor (§5.7.1, §12.5.1). An evaluation that reaches the constant before
  it stores anything goes back to the four-state VM, which computes the x.
  Such a block always ran on the VM, at about twice the time for a multiplexer
  that never takes that arm.
- A name declared twice in a module, interface, package, class, generate block or
  structure is an error, whatever the two declarations are (§3.13). One of
  them was dropped without a message. `--relax-duplicate-decls` accepts it as before.
- A nonblocking assignment of an x or z constant to a bit or part select in a
  clocked block (`u[6] <= 1'bx`, `m[7:4] <= 4'b1x0z`) stores the x and z bits
  (§10.4.2, §11.5.1). When the block ran on the two-state executor it stored
  0.
- An SDF `IOPATH` to an `output reg` written by a procedure sets the delay of
  the output. It was counted as annotated and the output kept its specify
  delay (§32.4.1).
- `randomize()` solves a constraint on `/` or `%` of a signed variable, such as
  `a / 8 == 5; a % 8 == 3;` (§11.4.3, §18.5). It returned 0.
- A `for` loop in a class method whose counter is a class property
  (`for (i = 0; i < n; i++)`) steps the property when the module has a
  variable of the same name. Once compiled, the loop stepped the module's
  variable and never ended (§8.10, §12.7.1).
- A class function whose return type is a type parameter (`function T get();`)
  returns the type bound to `T` (§8.25, §13.4.1). A value wider than 32 bits
  was cut once the method was compiled, after 32 calls, and in every mode when
  the body assigned to the function's name or returned a sum that needed the
  wider type. `uvm_config_db#(T)::get`, `uvm_pool` and `uvm_queue` return such
  values. The function's name also has the bound type inside the body:
  `get = v;` with a real `T` rounded, `make = new(i);` left the handle null,
  and with a struct `T` the members went to module variables of the same names
  (§6.12.1, §7.2, §8.7).
- A `real` local of a compiled block or function, and a real function's
  result, start at the real 0.0. They started as an integral 0, which a
  path that never assigned them returned as an integer (§6.12, Table 6-7,
  §13.4.1).
- A class or typedef that a variable, member, parameter or class reference uses
  ahead of its declaration is an error, and so is a `local` or `protected` typedef
  outside its class (§6.18, §8.18). `--relax-use-before-decl` accepts the first.
- `C::MEMBER` names a member of an enum written in a `parameter` or
  `localparam` of class `C`. It was rejected as not a member of the class
  (§6.19, §8.23).
- What reads a net that nothing drives takes its undriven value when a force
  of the net is released. It kept the forced value (§6.6.1, §10.6.2).
- An event control on an expression of class properties (`@(c.p + c.q[1])`,
  `@(c.b[2])`), on an edge of a virtual interface expression in parentheses,
  or, in a task, on an expression of signals of an instance wakes
  (§9.4.2, §25.9). It never did.
- A store of one element into a packed local of a compiled function
  (`t[k] = v` on `logic [3:0][3:0][7:0] t`) writes that element only. A
  signed value was widened with its sign and filled the elements above, and
  a z in the other elements became x (§6.3.1, §11.5.1, §11.6.1).
- An element of a compiled function's local array keeps the sign of its
  type, enums, packed structs and packed arrays included: after
  `byte a [2]; a[1] = 8'h81;`, `int'(a[1])` is -127, not 129. A 2-state
  element read at an x or out-of-range index gives 0 (§6.19, §7.2.1, §7.4,
  §7.4.6, §11.8.1).
- A 2-state packed array or struct (`bit [3:0][7:0]`) that is a local, an
  argument, a result or a local array's element in compiled code holds no x
  or z (§6.11.1, §7.2.1, §13.4.1).
- An element of an unpacked array, and a select into one, has the element's
  declared width and range. In compiled code an element of a function's or
  block's local array, and a packed element inside a module's array (`d[0][1]`
  on `logic [1:0][8:0] d [2]`), counted as one bit in an expression, so
  `(q[0] + q[1]) >> 7` was 0; `d[0]` counted as 9 bits, and `q[0][1]` on such
  a local array read one bit. A subroutine's local or formal array, queue,
  dynamic or associative array of `logic [0:8]` was indexed as `[8:0]` in
  every mode (§7.4.1, §7.4.5, §11.6.1).
- An element of a subroutine's or block's array with two or more unpacked
  dimensions takes its declared width, sign and state count when written, as
  one of a one-dimensional array does. `q[1][0] = 8'hff` on a local or formal
  `logic [3:0] q [2][2]` held eight bits (§7.4.5, §10.7).
- `%p` prints the name of an enumeration and a string in quotes for class
  properties, struct members, elements, method results and string expressions
  (§21.2.1.7). It printed their numbers.
- Give a queue, array or associative array its own storage when a derived
  class declares a property of the same name: the base class's methods,
  constraints and handles use the base's collection, the derived class's use
  the derived one (§8.14).
- Write extended VCD files with `$dumpports`, `$dumpportsoff`, `$dumpportson`,
  `$dumpportsall`, `$dumpportsflush` and `$dumpportslimit` (§21.7.3, §21.7.4).
- Honour `` `delay_mode_zero `` and `` `delay_mode_unit `` for the modules that
  follow them; a `+delay_mode_*` option overrides them (Annex E.6, E.7).
- A type that nothing declares is an error also for a port, a net, a structure
  member, a typedef, a parameter, the index of an associative array and a name in
  a package (`p::foo_t`) (§6.18, §7.8, §26.3). It was taken as one bit or an int.
- Annotate SDF `PATHPULSE` and `PATHPULSEPERCENT` entries as the pulse limits
  of the matching module paths; they take precedence over `PATHPULSE$` and turn
  pulse filtering on for those paths. `SCOND` and `CCOND` of a two-port timing
  check must match the conditions of its data and reference events (§30.7.3,
  §32.4.1, §32.4.2).
- Run every interleaving of a `rand join`, weighted by its expression, and let
  a production recurse 256 levels deep, with an error past that (§18.17.5,
  §18.17).
- Streaming concatenations and bit-stream casts take and fill unpacked
  structures held in an array, a queue, an associative array or a class
  property, and cast one to and from a vector or an array (§11.4.14,
  §6.24.3). They gave 0 or changed nothing.
- Suppress `$skew`, `$timeskew` and `$fullskew` checks whose timestamp event had
  a false condition, and keep a `$fullskew` window active as its flags say
  (§31.4.1 to §31.4.3). `+neg_tchk` honours negative limits of `$setuphold` and
  `$recrem` by delaying the reference and data signals (§31.9).
- Apply a module path delay to an output whose bits have drivers of their own
  (part-select assignments and gates): they changed at once (§30.4).
- Use the larger of a module path delay and the distributed delays inside the
  module, instead of their sum (§30.6).
- Call VPI callbacks at the start and end of a thread, for the assertion system
  controls, and around a save and a restart, with `vpi_put_data` and
  `vpi_get_data` (§38.36, §39.4.1, §37.44). `vpi_iterate(vpiStmt, ...)` gives
  statement handles, which `cbStmt` accepts (§37.60, §38.36.1.1).
- Evaluate the 16 programmable logic array tasks, `$async$and$array` to
  `$sync$nor$plane` (§20.16).
- `C #(leaf)::st = new(6)` with `static T st` constructs a `leaf`, and members
  below it are read and written, also through a typedef of the specialization
  (§8.9, §8.25). The property stayed unusable.
- Handles of `C#(2 + 2)`, `C#(LP)`, `C#(.V(4))` and `C#(4)` can be assigned to
  each other when the values are equal; they were rejected as distinct
  specializations because the arguments are written differently (§8.25).
- Take transitions of `ignore_bins` and `illegal_bins` out of the other
  transition bins of the coverpoint (§19.5.5, §19.5.6).
- `$getpattern` returns its memory element, `$log` and `$nolog` copy the output
  to a file, and `$key` creates its file (Annex D).
- Read `MTM_SPEC`, `SCALE_FACTORS` and `SCALE_TYPE` from the configuration file
  argument of `$sdf_annotate`; the call's own arguments override them (§32.9).
- Keep the declared widths of a function's or task's formals, locals and
  result where the calling module has wider signals of those names, in
  compiled and in interpreted calls: with an 8-bit formal `w`, `~w == 4'h3`
  inverted the 14 bits of the module's `w` (§6.21, §13.4).
- A known 1 in the condition of `?:` selects the first arm when other bits
  of the condition are x or z. Compiled continuous assignments and clocked
  blocks merged the two arms (§11.4.11).
- `$sampled` and concurrent assertions read a static class property from before
  the time step, like any variable (§16.5.1, §16.9.3). They read the value that
  the clocked block had just written.
- Parse and evaluate IEEE 1800-2023 §12.6.2/.3 `cond_predicate` chains —
  pattern `matches` clauses and `&&&`-joined sequential-conjunction predicates —
  in both `if` conditions and conditional `?:` predicates. Each successful clause
  makes its `.name` pattern bindings visible to the remaining clauses and to the
  then-branch / `?:` consequent (never into else), with short-circuiting on a
  definite false clause and an ambiguous-X Boolean filter still exposing its
  bindings. `a && &b` (whitespace-separated) is still parsed as logical-AND plus
  an unary reduction, not as a `&&&` predicate.
- Reject illegal IEEE 1800-2023 §12.8 jump statements: `break`/`continue`
  outside a loop and inside a fork-join controlling an enclosing loop, and
  `return` outside a task/function or inside a fork-join (matching
  reference-simulator diagnostics); `randsequence`'s lowered `break` is exempt
  and loops nested in a fork still accept their own break/continue.
- Report IEEE 1800-2023 §12.4.2/.2.1 unique/unique0/priority-`if` violations
  (overlapping conditions, and no-true-with-no-trailing-else) and fix the
  §12.5.3 `priority case` false positive (overlapping case items are allowed;
  only unique/unique0 flag multiple matches). Compiled code runs the checks
  itself, in combinational and clocked blocks alike, so a qualified `if`/`case`
  stays off the interpreter. A selector with x or z bits that matches no item
  of a compiled `unique casex` is reported once. Per §12.4.2.1/§12.5.3.1 the
  reports are now deferred to the Observed region: they are queued per-process at
  execution time and mature only once the Active region set settles, unless a
  flush point (a process resume after an `@event`/`wait`, or an
  `always_comb`/`always_latch` dependent-signal re-execution) clears the queue
  first — making the checks immune to zero-delay glitches such as the transient
  `a`/`not_a` overlap in the LRM example.
- Admit the members of an anonymous enum used as a class parameter or
  `localparam` type (`parameter enum {PA, PB} P = PA`) as class-scope constants so `Cls::PA`
  and a bare `PA` in a method resolve instead of being rejected as "not a member
  of the class" (§6.19, §8.25).
- Preserve signed expression widths and merge unknown conditional outcomes
  using the declared operand type, including strings and class handles
  (§11.4.11, §11.6, §11.8).
- A member below an element of a clockvar (`cb.s.n[1].a`) reads the sample, is
  driven at the clocking event and can be waited on, and a clockvar can be bound
  to one (§14.3, §14.5, §14.13, §14.16). The read gave 0 and the drive was lost.
- Keep imported subroutines in their declaring package and resolve
  hierarchical array queries through generated instances (§20.7, §23.6,
  §26.3).
- Wake listeners on class property changes, including stores from compiled
  methods. Commit partial nonblocking updates in scheduling order
  (§4.6, §9.4.2, §10.4.2).
- Resolve class-array assignment targets through their declared storage,
  size property declarations in the enclosing module instance, and bind
  associative key types to the receiver's specialization (§7.8.5, §8.9,
  §8.25, §23.9).
- Preserve the string type through nested collection selects and update
  packed fields of unpacked struct collection elements (§6.16, §7.2.2,
  §7.4.5, §11.5.1).
- Validate UPF supply, isolation, and retention options and restrict
  PARTIAL_ON translation to supply-set and domain state evaluation
  (IEEE 1801 §6.14, §6.26, §6.41, §6.46, §6.49).
- Preserve signed and wide bit-select indices, including driver targets,
  event controls, and array element writes. Avoid overflowing signed
  constant division and remainder during elaboration (§5.7.1, §11.4.3,
  §11.5.1).
- Keep the unreleased bits of a forced net driven by its forcing expression
  after a partial release (§10.6.2).
- A force from `vpi_put_value` reaches what reads the signal. It and
  `uvm_hdl_force` replace a `force` made through another name of a
  port-connected net (§10.6.2, §23.3.3.7, §38.34).
- Construct class handles in event-controlled assignments and clear the
  old rows when a dynamic collection is replaced (§7.5.1, §8.7).
- Record associative-array entries created by struct writes and preserve
  unpacked struct keys through nested rows and `foreach` loops
  (§7.8.5, §7.8.6, §12.7.3).
- The elements of a `randc` array go through every value that the constraints
  leave before one repeats, and constraints between the elements are solved
  (§18.4.2). Values repeated, and an ordering of the elements made
  `randomize()` return 0.
- Read and write hierarchical multidimensional arrays from subroutines.
  Wake waiters on an automatic variable when it changes in a parent frame
  or through a `ref` formal (§7.4.5, §9.4.3, §13.5.2, §23.6).
- Resolve string collection writes by the selected class property, even
  when a struct field has the same name (§6.16, §7.4).
- A `string` member of a struct in a queue, dynamic array or
  static array of a class takes the whole text assigned to it. The text was
  cut or padded to the length of the member's present one (`c.q[0].s = "abc"`
  over `"z"` stored `"c"`), as was a nonblocking write to one in any
  associative array (§6.16, §7.2, §10.4.2).
- Keep nested interface global clocks in their declaring scope, resolve
  constant-function fields using the local declaration, and lower fixed
  unpacked array conditionals element by element (§7.6, §11.4.11, §13.4.3,
  §14.14).
- Preserve packed typedef widths in UPF retention, exclude continuously
  driven signals from snapshot writeback, and resolve isolation lane
  indices in the instantiating generate scope. Declare supply nets by
  their own names even when a port has the same name (IEEE 1801 §6.21,
  §6.41, §6.49, §9.7).
- Retain the packed shape of struct members selected through unpacked
  subroutine formals and traverse typedef-declared collections by their
  unpacked bounds in compiled `foreach` loops (§7.2, §12.7.3, §13.5.1).
- Resolve static class constants and packed property types using the
  declaring specialization, including collection elements (§8.25).
- Validate named ports in selected generate branches, retain lexical names
  for nested definitions, and apply the declared element type to unpacked
  input defaults (§7.6, §10.9.1, §23.2.2.4, §23.4, §27.4).
- Propagate driver strengths across chained resistive switches and corrupt
  parameter-sized unpacked arrays when their UPF domain turns off
  (IEEE 1800 §28.8, §28.14 and IEEE 1801 §9.4).
- Keep anonymous class enum members in their class scope and preserve X/Z
  bits in enum values. Require integral numbers in enum name ranges
  (§6.19, §8.23, Annex A.2.4).
- Check procedural assertions per instance, preserve attempt-local values
  through `until`, and sample `$past` in sequence match items (§16.9.3,
  §16.10, §16.14.6).
- Link out-of-block class methods before creating instance copies and validate
  compilation-unit definitions (§8.24). Resolve class constants and property
  dimensions in their declaring specialization (§6.19, §8.25).
- Resolve packed-member and inout port selections at their declared bounds.
  Deliver time-zero events for pulled nets and concatenated input actuals.
- Diagnose unsupported switch and supply options in UPF and evaluate declared
  power states at time zero (IEEE 1801 §6.5, §6.22, §9.3).
- Give each attempt of a sequence used as an event control (`@(seq)`) its
  own local variables. All attempts, of every sequence with a variable of
  that name, shared one, and initialisers did not run, so events were
  missed or happened without a match; a warning named `$sva_local`
  (§9.4.2.4, §16.10).
- Evaluate the global clocking future sampled value functions
  (`$future_gclk`, `$rising_gclk`, `$falling_gclk`, `$steady_gclk`,
  `$changing_gclk`). An assertion that uses them is decided, and runs its
  action block, at the next global clock tick (§16.9.4).
- Read a character from an index into a `string` parameter in a constant
  expression: `localparam byte C = P[1]` of `"abc"` is `"b"`, not bit 1 of
  the text (#2272).
- Resolve UDP terminal indices using SystemVerilog expression widths.
- Resolve each continuous unpacked-slice driver per element and model trireg
  charge decay.
- Evaluate independent UPF supply handles and voltage-specific PST states.
  Apply isolation exclusions per lane.
- Forget a collected object's packed property shapes when a sweep frees its
  handle. An object that took the handle could read its packed properties
  with the old object's dimensions or signedness (§7.4.1, §8.4).
- Run an interpreted `forever` to its natural end instead of stopping it
  after a hard-coded 100,000 passes: a `forever` that counts past 100,000
  to a real control `break` used to cut short (or, with a leaked `break`
  flag, run nothing after the loop). It now shares the opt-in
  `XEZIM_LOOP_LIMIT=<n>` guard with `for`/`while`/`do-while`: a loop still
  running after `n` passes ends the simulation with an error naming it,
  and an explicit `XEZIM_LOOP_LIMIT=0` (like an unset value) disables the
  guard (§12.7).
- The parser rejects member selections on class constructors such as
  `(new txn).set_a(7)`. An escaped identifier named `\new` remains a
  valid receiver (§5.6.1, §8.7).
- Chained calls resolve members using the declared return type. The
  compiler diagnoses missing members and selections on scalar or
  `void` results. Nonvirtual methods use the declared class even when
  the object belongs to a subclass (§6.13, §8.14, §8.16).
- Access checks for `local` and `protected` members also apply through
  indexed collections (§8.18).
- Calls such as `h.c.set_v(5)` bind `this` to the class handle stored in
  the unpacked structure member, including anonymous structures and
  structures declared at module scope (§7.2, §8.6, §8.11).
- Preserve equal strings and handles in unknown conditionals while evaluating
  both arms. Accept wide positive streaming slice sizes and reject tagged
  union parameter initializers in child instances (§6.20, §11.4.11, §11.4.14).
- Keep division, remainder and power results four-state when their operands
  alone cannot rule out an unknown result (§11.4.3).
- Give a package constant its own width and sign beside a narrower operand
  (§11.6.1, §11.8.1, §26.3). `(a + b) > pkg::LIMIT` over 3-bit `a` and `b`
  added at 3 bits, so 5 + 5 compared as 2. Read `pkg::ENUM` of a signed enum
  as signed. Let a class property hide a package of the same name in a method
  (§8.11): `cfg.m` read the constant `cfg::m`.

- Wake an edge-triggered block on a VPI deposit that matures in the
  Active region, such as a zero-delay `vpiInertialDelay` write from
  `cbReadWriteSynch` (cocotb's default writes). Such a write was taken for
  the block's own write, so `always_ff @(posedge clk or negedge rst_n)`
  driven over VPI stayed X (§9.4.2, §38.34, #2265; regression in 0.11.8).
- Wake an `always @(*)` block when a VPI write reaches it through a
  continuous assignment. The assignment's write was taken for the block's
  own if that block had run last, so logic behind an `assign` ignored a
  cocotb write (§9.4.2, §10.3; regression in 0.11.8).
- Honor `showcancelled`, `noshowcancelled`, `pulsestyle_onevent` and
  `pulsestyle_ondetect`: a pulse whose trailing edge would reach a path
  output before its leading edge shows as x. They were ignored (§30.7.4).
- Add `+pathpulse`, which applies the `PATHPULSE$` reject and error limits of
  specify blocks (§30.7.1). Without it they are ignored, as before. An
  ordinary specparam declared in one list with a `PATHPULSE$a$b` is no longer
  lost.
- Keep `$unsigned` on signed bitwise results so a wider assignment zero-extends
  the value, including when one operand is a signed constant (§11.8.1).
- Accept a covergroup `iff` guard without parentheses on a coverpoint, a
  bin, a cross and a cross bin (`cross ca, cb iff sof === 1;`, §19.5,
  §19.6), as the reference simulator does; the guard is honored in
  sampling exactly as the parenthesized form is, on transition,
  `default`, `wildcard`, `ignore_bins` and `illegal_bins` bins too.
  Strict mode (the default) warns about the nonstandard spelling;
  `--no-strict` silences the warning.
- Apply scoped UPF files independently to every selected instance. Resolve
  supply connections across instance boundaries and preserve distinct supply
  names.
- Resolve power-switch states from their individual inputs and controls,
  including partial power and error states. Respect the isolation supply
  and clamp the selected output lanes.
- Restore saved retention values and honor explicit exclusions from
  retention.
- Use the full shift count and zero-fill unsigned arithmetic right shifts in
  the Cranelift JIT (§11.4.10, #2258, #2263).
- Run calls with writable formals once in audited conditions (§12.4, §13.5, #2252).
- Snapshot only the initialized time words in VPI array writes (§38.35, #2255).
- An array member of a structure that a class property, an array element or a
  queue holds is a DPI open-array actual (§35.5.6.1, §7.2). The C code got one
  element.
- Declare supply nets and ports in the scope of their named power domain
  (IEEE 1801 §6.20, #2253).
- Stop the named task activation when `disable` uses an instance path,
  then resume its caller (§9.6.2, §25.7.4, #2259).
- Keep forks the caller started before entering a disabled task, including
  descendants adopted while the task ran (§9.6.2).
- Read only the selected payload of a C time record and initialize VPI
  time and delay outputs directly (§38.10, §38.34, §38.36).
- Let a VPI worker inspect the active system task or function's arguments
  and set the function result while the invoking routine waits (§38.33).
- A function that returns a member of an interface instance (`return
  bus.data;`) gives the value of the member (§13.4.1, §25.9). It gave a
  number that stands for the interface.
- Answer worker VPI time, timescale and scheduled-event queries from shared
  timing state, without borrowing the simulator (§38.13, §38.34, §38.35).
- Let VPI workers cancel delayed writes through the scheduler's shared
  queue. Scheduled-event handles are scoped to their simulation (§38.34).
- Let VPI workers inspect and remove callback registrations through owned
  metadata and a shared callback queue (§38.35, §38.36).
- Accept positive object-free `cbAfterDelay` requests from VPI workers
  through the callback queue (§38.36.2).
- Extend the worker callback queue to future timed callbacks, next-time
  callbacks and registrations that only need handle metadata (§38.36).
- `u.cfg.vif.data` reads and writes through the virtual interface of an object
  that the instance `u` holds, also for an array of objects (§23.6, §25.9). The
  assignment `u.cfg.vif = bus` bound nothing.
- Validate same-slot timer registrations from workers against the published
  slot-start and read-only phase (§38.36.2).
- Answer VPI worker queries for the simulator arguments and module default
  net types from the callback context (§37.3, Clause 38).
- Record worker VPI errors directly when no `cbPLIError` callback is registered
  (§38.36.3).
- Read signal slots, slices and packed memory words from parked callbacks
  through shared signal storage (§38.16).
- Queue worker VPI deposits specified in simulation ticks directly through
  the delayed-write scheduler (§38.34).
- Streaming concatenation targets a fixed-size unpacked array as a
  fixed-width target rather than a flexible absorber: its element count is
  counted toward the target total, so a source too short to fill it is a
  width error, and a fixed array in a non-final position leaves the bits its
  own elements do not absorb to the targets after it. A stream wider than
  the fixed targets is legal and discards the excess low-order bits
  (§11.4.14.3).
- Algebraic constant-fold and strength-reduction rewrites (`x + 0`, `x - 0`,
  `x * 1`, `x * 0`, `x * 2**k`, `x ** 1`, `x / 2**k`, `x % 2**k`) fire only
  when the operand is provably 2-state; on any x/z bit they leave the
  all-x result IEEE 1800-2023 §11.4.3 requires. A constant `0 - x` is no
  longer rewritten to `x`.
- A signed value plus an unsigned constant zero keeps its signedness, so
  `(-8'sd5 + 8'd0) < 0` evaluates to `0`, and constant folding drops the
  folded register from the constant table on every rewrite path.
- Two-state lowering fixes: a positive `>>>` by an amount at least the width
  yields `0` (not the all-ones fill), an arithmetic right shift no longer
  shifts by 64 in a no-op guard, and `0 ** negative` yields all-x per
  Table 11-4 instead of `0`.

- A flop that the edge gate skips while its inputs hold runs again at its next
  edge once another process stores into what it writes: a whole, bit, part or
  member store, a store from a task, or the release of part of a forced output.
  It kept the stored value until one of its inputs changed. Its own stores and
  NBAs leave it asleep, so an idle bank of flops stays skipped (§4.9.4,
  §10.4.2).

- A `force` of part of a variable holds until its release: a bit- or
  part-select, a member of a packed struct, or part of an unpacked array
  element. The forced bits keep the forced value against every store and the
  others take stores. §10.6.2 bars such a target; xezim accepts it, as Icarus
  and Verilator do. It held only until the next store. It also works for
  selects into several packed dimensions, for a member of a concatenation
  target, and beside a procedural `assign` (§10.6.1, §10.6.2).
- A force's or release's indices are taken once, when the statement runs, and
  its expression is evaluated again only when something it reads changes. An
  x index, or a bit outside the declared range, forces nothing (§10.6.2,
  §11.5.1).
- A `release` of part of a vector or of a struct member gives those bits back
  to the continuous assignment that drives them (§10.6.2, #2509).
- A `release` re-evaluates only the released signal's own drivers. It re-ran
  every process that reads what those drivers read (§10.6.2).
- A force of part of an input port connected to a variable outlasts the
  variable's stores, also for a port with several packed dimensions and in a
  concatenation target (§10.6.2, §23.3.3.2). A force of a whole port updates
  the gates the port drives, and reports `cbForce` and `cbRelease` (§38.36.1).
- A function result that is a fixed array of two or more dimensions can be
  indexed (`f()[1][2]`), passed as an argument, returned by a class method and
  written through the name of the function (§13.4.1, §7.4.5).
- A force of a whole signal from `vpi_put_value` or `uvm_hdl_force`, or of a
  whole unpacked struct, replaces a part force, and a later part force replaces
  it on its own bits only. A procedural `assign` below a force from C drives
  the signal again at the release (§10.6.1, §10.6.2, §38.34).
- A force from `vpi_put_value` of a bit, a range or a packed struct member
  holds those bits only, and its release gives back those bits only, under each
  name of a port-connected net (§10.6.2, §23.3.3.7, §38.34, #2547). It held
  the whole signal, and its release ended every force of it. A bit of a 2-state
  variable forced so to `x` or `z` holds 0 (§6.11).
- A force or `release` of part of a net made in a clocked block, or while the
  design settles (in `always_comb`, or in a function a continuous assignment
  calls), leaves the other bits to the drivers (§10.6.2). They kept the value
  they had.
- A force of part of a net that is updated while a task with a local variable of
  the net's name runs writes the net. It wrote the local (§10.6.2).
- A release of a port-connected net by `uvm_hdl_release` or `vpi_put_value`
  gives every name of the net its driven value at once. Reads in the same time
  step saw the forced value (§10.6.2, §23.3.3.7, §38.34).
- A whole array assigned to or from an array member of a structure in a block, a
  subroutine or an object pairs the elements from the left, for descending and
  for multi-dimensional members (§7.6, §7.4.2).
- `d = obj.s.f;` copies such a member into a dynamic array or a queue (§7.6). The
  target was empty.
- A release from `vpi_put_value` of a net that nothing drives gives it `z`, or
  the pull of a `tri0` or `tri1`. It kept the forced value (§6.6.1, §10.6.2,
  §38.34, #2582).
- A release made from C while the design settles, or by a `release` statement
  in the same settle as a call to C, gives a net its drivers' value. It left the
  net at the forced value or `z` until a driver's input changed (§10.6.2).
- A force or procedural `assign` whose expression calls a function that stores
  a variable runs to its end. It overflowed the stack or hung (§10.6.1,
  §10.6.2).

**Performance**

- Annotate an SDF file from its parsed cells, which share the ports, delay
  lists and limits that they repeat. Every entry was copied into a second
  table first (§32.4, §32.9).
- Compile a class method whose formal is a type parameter bound to an
  unpacked struct (`uvm_analysis_port#(T)::write(T t)`,
  `uvm_analysis_imp::write`) when the body only passes the formal whole to
  method calls. Each such call binds the struct by name from the method's
  frame, so every subscriber still gets its own copy of every member
  (§8.25, §13.5.1, §13.5.2). These methods ran on the interpreter; a UVM
  mixed-signal testbench that writes a struct through an analysis port on
  every boundary crossing runs in 5% fewer instructions.
- Compile a class method that reads members of an unpacked-struct input
  formal (`t.kind`, `t.v`, `t.inner.a`), whether the formal is declared as
  the struct (a scoreboard's `write(xact_t t)`) or is a type parameter
  bound to it. Each member the body names is a register seeded from the
  frame entry the argument binder fills, so a write to it stays in the
  callee (§7.2, §13.5.1, §13.5.2). A member that is an unpacked array, a
  dynamic member, an enum, a class handle or a packed struct, and a body
  that both reads members and passes the formal whole, keep the
  interpreter. The UVM mixed-signal testbench above runs in 16%
  fewer instructions.
- A loop in a process block compiles when it uses a static variable the
  block declares before it, as in `initial begin logic [31:0] rnd; for
  (...) rnd = ...; end`. The loop reads the variable into a register and
  writes it back when the loop ends. Before, the loop ran on the
  interpreter, as it did not find the name (§6.21).
- Compile module subroutines that do real arithmetic. A task whose locals
  include a two-dimensional array (`real m [0:2][0:1]`) or that stores into a
  2-D module array at run-time indices (`m[i][j] = v`) now inlines into the
  calling block; a function that calls a real math function (`$exp`, `$sqrt`)
  inlines; a function with an `inout` formal inlines; and a function or method
  with a `real` result or `real` formals (output and inout included) runs as a
  compiled method when the interpreter calls it (§7.4.2, §13.4, §13.5,
  §20.8.2). Each such call ran on the interpreter: an event-driven model
  whose block calls such a task, a real function and an inout function per
  wake (`bench/timed/t3_real_task_calls.sv`) runs in 26x fewer instructions.
- Inline a task whose locals are named like a module variable, a variable
  of another module or the calling block's own locals; the body is its own
  scope (§13.4, §6.21). Inline a function that writes module variables or
  calls a task where its call runs exactly once (an `if` condition, the
  right-hand side of an assignment to a variable), outside comb blocks
  (§13.4, §11.4.7). Each such call ran on the interpreter: a generated loop
  filter driven by a recorded charge-pump current runs in about 15x fewer
  simulation instructions.
- Keep the VPI object model in compact records, and make the objects of a
  module path or timing check when a VPI client first asks for them. The first
  VPI call of a gate-level design makes the model of every cell instance: for
  5,000 cells with 16 paths and checks each it took 237 MB and now takes 26 MB
  (§37, #2612).
- The bytecode compiler can run module helper functions that access their
  own instance's variables or call a child instance's function. Calls
  across instances use the callee's scope and timescale (§13.4, §20.3,
  §23.8).
- Evaluate a path or timing check condition made of one-bit signals and
  comparisons with `1'b0` and `1'b1` (`CP==1'b1 && D==1'b0`) from the
  signals, without an expression for each. The paths and checks of the
  5,000 cells below now take 67 MB (§30.4.4, §31.7).
- Share the module paths and timing checks of a cell between its instances,
  and make their conditions when they are first evaluated. The simulator kept
  a copy for each instance: for 5,000 cells with eight conditional paths and
  eight checks each, they took 159 MB and now take 134 MB (§30.4, §31).
- Find the checks an SDF `TIMINGCHECK` entry names by instance and by cell
  type. Every entry scanned every timing check of the design, so annotation
  time grew with the square of a gate-level design's size (§32.4.2).
- Compile a `for` loop of more than 64 iterations whose body stores to a
  constant part-select of a signal (`out[W-1:0] = arr[j];`, §11.5.1,
  §12.7.1). Every iteration ran on the interpreter. A read mux over a
  256-entry packed array took about 1.1 ms per evaluation and now takes under
  20 µs.
- A write of a signal wider than 64 bits wakes only the combinational readers
  of the parts that changed (§4.5, §9.2.2.2). Whole-signal stores, copies,
  two-word windows, fills and the four-state VM's stores reported every part
  they covered, so a reader of one field of a wide record or struct ran again
  whenever any other field moved. `XEZIM_SENS_CHECK=1` runs every skipped
  reader again after each settle and stops the run at a stale value.
- A function whose body calls a real math function (`$exp`, `$sqrt`,
  `$tanh`, ...) is pure in its arguments and is inlined into the calling
  block. Each call ran on the AST interpreter (§13.4, §20.8.2).
- Event-driven real blocks with unpacked real arrays indexed in loops
  (`acc = acc + m[i][k] * x[k]`), inlined real functions, signed `/` and `%`,
  negative constants, `integer` locals and an error report on a path the
  block rarely takes run on the two-state executor. They ran on the
  four-state VM (§6.12, §7.4, §11.4.2, §12.7).
- `XEZIM_TS_JIT=1` (a `--features jit` build, opt-in) runs hot edge-block and
  combinational streams of the two-state executor as native code. That
  covers control flow, loops, reals, array elements, NBAs and delayed NBAs.
  Same-shaped streams share one body, and whole stores to quiet variables
  write in place. A bail hands the activation back to the executor, so
  the output is the executor's.
- A block that reads and then stores an unpacked array of more than a few
  hundred elements runs on the two-state executor: each store into such an
  array saves the element it overwrites, for a bail to put back. Such a
  block, a bank of pole states updated in loops for example, stayed on the
  four-state VM (§7.4, §6.12). Under `XEZIM_TS_JIT=1` an edge block whose
  loops run long becomes native code once the loop work it has done would
  pay for compiling it, rather than after 32 activations per instruction.

- Compile calls of functions that select a formal, local or result declared
  with an ascending range or one that does not end at 0 (`input [0:7] a;`).
  Each select is mapped to its bit position when the call is inlined
  (§7.4.1, §13.4). Selects that can't be mapped exactly, such as a part-select
  with a run-time base, keep the interpreter.
- Compile blocking stores through two or more selects of a packed local or
  formal (`b[x][y][z] = v`, `r[x][y][7:0] = v`, `r[x][y] ^= m`). Such a store
  sent the whole function to the interpreter at every call (§7.4.1, §11.5.1).
  A signed local, the function's result variable, an ascending or offset
  range and a run-time part-select base still do.
- Lower the fixed cost of a process wake: skip the combinational settle
  when no written signal has a continuous-assignment reader, go straight to
  the waiter drain in an edge pass with no edge to detect, and commit matured
  delayed nonblocking updates without splitting their queue. Event-floor
  micro-benchmarks (`bench/event_floor/`) run 4–13% fewer instructions per
  wake.
- Lower it further: a lean edge pass for a detect over a few changed signals,
  no call into an idle region drain, a FIFO for delayed nonblocking updates
  scheduled in time order, and no Active-region pass over a time step that
  only commits delayed updates. The event-floor micro-benchmarks run 10–32%
  fewer instructions per wake (`XEZIM_EDGE_SMALL_PASS=0` and
  `XEZIM_QUIET_TICK=0` turn the first and last off for A/B checks).
- Lower it again: an edge block's compiled delayed write or time read takes
  its scope's timescale from a lookup made once per block, with no `log10`,
  and such a block skips the scope set-up an AST fallback needs; a process
  resumes without probing its empty bookkeeping tables; and the hot paths
  read an inline signal value's planes without a call. The event-floor
  micro-benchmarks (`bench/event_floor/`) run 2–10% fewer instructions per
  wake, and a clocked RTL pipeline and an NBA fan-out 3% fewer per cycle.
- Digital RTL shapes: a negative signed constant (`v > 0 ? 1 : -1`,
  `x + -8'sd1`) lowers to the two-state executor, sign-extended where the
  expression is signed and wider (§11.8.2); a delay-loop process whose
  delays are integral (`always begin #1 phi1 = 1; #4 phi1 = 0; ... end`)
  resumes in two-state code; and a whole-variable nonblocking or matured
  delayed update commits without the general write's conversion and force
  checks. A clocked RTL pipeline runs 4% fewer instructions per cycle, an
  NBA fan-out 5% fewer, and a clocked block of 64 nonblocking counters 13%
  fewer.
- Process resumes and quiet time steps: a process FSM the timing wheel wakes
  resumes without the general process wrapper's bookkeeping, and installs
  its name scope only when something reads it; an edge pass with nothing to
  detect is skipped; and a time step whose only work is such a resume or a
  clock generator toggle, and whose writes reach no edge-sensitive block in
  their static fanout, ends without the time step's other regions (§4.4.2).
  A clocked RTL pipeline on a two-phase clock process runs 10% fewer
  instructions per cycle, the clock process alone 28% fewer, and an
  `always #5 clk = ~clk` generator alone 30% fewer (`XEZIM_LEAN_RESUME=0`
  turns the lean resume and the early end off for A/B checks).
- Timed wakes: the timing wheel keeps each process's event count and event
  locations in one record, hashed once when the process is scheduled and
  once when it is popped (up to seven hash probes per delay-loop wake
  before). A time step whose only work is a process the lean resume does not
  take (a real-valued delay loop run on the bytecode VM, an AST process) also
  ends early now when that process leaves every later region idle (§4.4.2),
  and a process state machine's activation skips a settle with nothing to
  evaluate. A real-valued `always begin #(d); ... end` loop runs 12% fewer
  instructions per wake (17% with an empty body), a two-state delay loop 8%
  fewer, and a clocked pipeline on a two-phase clock process 4% fewer per
  cycle (`XEZIM_LEAN_RESUME=0` turns the early end and the settle shortcut
  off for A/B checks).
- Timed stimulus replay: an `initial` process that replays recorded
  real-valued stimulus (`repeat (n) begin #d x = $bitstoreal(v[k]);
  $fwrite(fd, ...); k++; end` runs, rows sharing one wait, a `for` over a
  table of real delays), with a delay loop that writes a real variable,
  runs as a process state machine by default, in a design where no gate or
  UDP reads what it writes. `$bitstoreal` and `$realtobits` compile
  (§20.5), and a process's `$fwrite`/`$fdisplay` with a literal format of
  `%e`/`%f`/`%g` (any flags, width and precision) and the integral
  specifiers fills its text in compiled code (§21.3.1). `%g` converts its
  value once, and `%e`/`%g` write in place. Such a replay logging two reals
  per row runs about 9k instructions per row instead of 41k, and 12k instead
  of 88k when its delays come from a table (the log is byte-identical).
- A `release` or `deassign` returns at once while no `force` and no procedural
  `assign` is active anywhere (§10.6.1, §10.6.2). A testbench that releases
  idle forces at every clock no longer resolves each target.
- Compile `$time`, `$stime` and `$realtime` reads, so a timed process that
  reads the time can run as a process state machine under
  `XEZIM_PROC_FSM=1` (§20.3).
- Compile the real math functions (`$exp`, `$sqrt`, `$pow`, ...) and
  `lhs <= #(d) rhs` to a whole variable, so an event-driven block that
  re-arms itself with a delayed nonblocking assignment, and a timed loop
  that calls them, run without interpreter fallbacks (§20.8.2, §9.4.5).
  The delayed assignment also runs on the two-state executor, so an integer
  block that re-arms itself stays there.
- Run real arithmetic on the two-state executor: an event-driven block of
  `real` variables, `$realtime`, real math functions and delayed
  nonblocking assignments no longer falls back to the four-state VM. An
  exact-update block of about 100 real operations per wake runs in half the
  instructions (§6.12, §20.3, §20.8.2).
  `XEZIM_REAL_MATH_BYTECODE=0` and `XEZIM_NBA_DELAY_BYTECODE=0` restore the
  interpreter for A/B checks.
- Compile edge blocks with `real` arithmetic, `$time`/`$stime`/`$realtime`,
  the real math functions and `lhs <= #(d) rhs` to native code under
  `XEZIM_JIT=1` (`--features jit`). Every register gets a static real or
  integral type; a block that cannot be typed stays on the VM. Real `<=`,
  `**`, `==` against a real constant and real-to-integer moves compile
  too. Native registers live in machine registers, and a store to a plain
  `real` is compared and written in native code, its bookkeeping batched
  until the next instruction that could observe it. Continuous assignments
  and `always_comb` blocks with real values compile too, unless they read
  the time or schedule a delayed write. An event-driven exact-update block
  runs about 2.6x faster per wake than on the VM (§6.12, §20.3, §20.8.2,
  §9.4.5, §10.4.2).
- Compile on demand under `XEZIM_JIT=1`: a block runs on the VM until it
  has woken `XEZIM_JIT_HOT` times (default 64), and the blocks that got hot
  in a time slot are compiled together at its end, with one finalize per
  batch. Elaboration compiles nothing, and a block that never gets hot is
  never compiled; a block the gates refuse is not tried again.
  `XEZIM_JIT_EAGER=1` compiles every block at elaboration, as before.
- Under `XEZIM_JIT=1`, edge blocks of the same shape (the instances of one
  module) share one native body, which reads the signal ids and
  parameter-derived constants that differ between them from a per-block
  map. A design that repeats a module 2,000 times runs one copy of its code
  instead of 2,000 that missed the instruction cache on every wake: native
  code was 16% slower than the VM there and is now 5% faster, and its
  compile batch takes 14 ms instead of 0.5 s. `XEZIM_JIT_SHARE=0` compiles
  each block separately.
- Under `XEZIM_JIT=1`, stores cost what they cost without the JIT until
  native code needs them to cost more. The plane mirror that native code
  reads is allocated at the first on-demand compile batch, not at
  elaboration, so a run where no block gets hot keeps no mirror (it cost the
  delay-loop bench 2% per event). Once it exists, a store to a signal with
  no edge-block reader or waiter refreshes it and stops there instead of
  taking the full write-observer path. A native whole store to an inline
  integral signal updates the signal in place, as the two-state executor's
  stores do, instead of building a `Value` for `write_sig!` (about 6% fewer
  instructions per event on the integer-block bench).
- Keep compilation-unit binds in one elaboration pass when their only
  blockers are in definitions outside the selected design (§23.10.1,
  §23.11, #721).
- Answer `vpiSize` for whole packed signals from elaboration metadata
  without building the VPI object model (§37.17, #1723).
- Order supported fixed-bit driver chains using their packed-bit dependencies,
  with compact joins for high fan-in whole-vector readers.
- Compile single-delay continuous drivers, more packed-member reads and stores,
  and loops that call package functions.
- Recheck a parked associative-property wait when that collection changes.
- Share UDP definitions and compact UDP lookup tables.
- Avoid mirroring the full signal table for each `$monitor` time slot.
- Look up the member names `std::randomize(v)` checks for once per run,
  not by scanning every signal name of the design on each call (§18.12).
- Visit each type-wide bind target once per directive and resolution pass,
  even when a local bind is declared in many instances (§23.11, #721).

**Command line**

- Preserve the terminating signal's exit status when saving the transcript
  with `--tee`.
- FST scopes identify their design units. The `--control` option uses a
  Unix socket for run control and signal inspection.
- Collect atomic guard outcomes with `--code-coverage=condition`.
- Use `--relax-format-zero-pad` to enable zero fill for C-style decimal
  widths such as `%02d`. The default follows IEEE 1800 §21.2.1.3.
- Use `--always-rerun-late-inputs` to re-evaluate selected level-sensitive
  blocks after a later input changes in the same settle.
- Use `--late-zero-delays` to update the target of a continuous assignment
  with an explicit zero delay after the other events of the Active region
  and before `#0` waits and nonblocking assignments (§4.7, §10.3.3).
- Recompile artifacts and regenerate checkpoints for the updated format.

- **BREAKING:** a `.v`/`.vh` file is now read with the Verilog-2005
  keyword set (§22.14), so a name SystemVerilog later reserved (`int`,
  `logic`, …) is an identifier there; `.sv`/`.svh` files stay
  SystemVerilog and a mixed list works per file. A `.v` file that uses
  SystemVerilog constructs (`logic` declarations, `always_ff`, …) now
  fails to parse and needs `-sv`/`--sv` (every file as SystemVerilog);
  `--v2001`/`-v2001` forces the Verilog-2001 set for every file. An
  explicit `--keywords` choice wins over the extension and over `-sv`.

# What's new in 0.11

### 0.11.8 — power-aware simulation, scheduling, and SystemVerilog conformance (December 2026)

UPF power-down resets unretained collections on every transition. Class
array bounds follow each specialization, and interface task exports support
`extern forkjoin`. SDF annotation handles more delay constructs and applies
runtime scale and log arguments. The simulator also reduces delayed-update
work and supports VPI calls from a worker thread during a callback.

Recompile `.xez` and `.xzc` designs saved with earlier releases. A
`-v` or `-y` library file starts with command-line defines. Use
`--carry-src-macros` if it needs macros from source files, and
`--carry-lib-macros` if it needs macros from earlier library files.

**Command line**

- Accept version aliases, uncapped runs, compatibility defaults, and additional coverage and preprocessor options (#2055, #2056, #2058).
- Add an experimental VUnit adapter for Verilog and SystemVerilog (#2073).
- `--vpi-start-sampled-defaults` (`XEZIM_VPI_START_SAMPLED_DEFAULTS=1`) makes
  a value a VPI routine writes from `cbStartOfSimulation`, such as cocotb's
  `Immediate` write, the default sampled value of the bits it wrote, so an
  assertion attempt at a time-0 clock edge reads it (§16.5.1, #2109). Off by default.
- `--sva-or-settle-early` (`XEZIM_SVA_OR_SETTLE_EARLY=1`) settles a property
  `or` as soon as one operand holds vacuously while the other is pending: a
  nonvacuous success if the pending operand is already known to be
  nonvacuous, else a vacuous one. By default the attempt waits for the
  pending operand, whose result decides the vacuity (§16.12.4, §16.14.8, #2232).
- `--time0-arm-all-roots-first` (`XEZIM_TIME0_ARM_ALL_ROOTS_FIRST=1`) arms
  the event-headed `always` blocks of every top-level module before the other
  time-0 processes of any top, so an `always @(e)` in one top sees an
  `initial` block in another top write `e` at time 0 (§4.7, §9.2, #2235). Off by
  default: each top still starts as one block.

**Performance**

- Select static construction-counter dispatch once so normal combinational topology building avoids diagnostic TLS hooks.
- Report fixed-bit topology construction work and overlapping live storage via
  the existing `XEZIM_COMPILE_PHASES` diagnostics, including the single-writer
  shortcut and permutation validation.
- Reduce temporary fixed-bit ordering storage by consuming write facts once and
  retaining compact centered-index nodes and endpoint projections.
- Release the handle of a one-shot VPI callback when it has fired. A client
  that never frees them, such as cocotb, no longer grows by about 290 bytes
  per callback (§38.36, #2094).
- Skip blocks of delayed updates with no due entries and index single pending updates (#2068).
- Answer common VPI queries about directly declared integral signals from
  elaborated metadata without building the whole-design object model (#1723).
- Retain combinational ordering for independent readers of nets with more than
  1,024 writers without adding an edge for every writer-reader pair (#1837).

**Correctness**

- Build `pool[key] = new` with the class its type-parameter element type
  binds (`T pool[KEY]` in `pool_c #(string, queue_c #(item_c))`), not with the
  type arguments of another scope's variable of the same name; the element got
  the wrong type binding and the class-object collector freed objects it still
  held (§8.25, §8.7).
- Stream an unpacked struct member by member in a streaming concatenation,
  as an operand (`d = {>> {st}}`), as an operand of a streaming target
  (`{>> {st}} = v`) and as the target of a stream (`st = {>> {v}}`); each gave
  zeros (§11.4.14.1, §11.4.14.3).
- Write a property through an element of a local class-handle array in a
  static task or function (`C a[2]; a[0].addr = 5;`); the write was dropped
  because the array's scoped name hid its element class (§8.4, §13.3.1).
- Solve `randc` variables that constraints tie to each other (`c == b; b < d;`)
  jointly with the rest of the set, each held to its cycle's unused values, so
  `randomize()` no longer fails on a satisfiable set (§18.4.2, §18.5).
- An empty match of an implication or followed-by antecedent
  (`a[*0:2] |-> b`, `a[*0] #-# b`) starts no consequent; only its nonempty
  matches do, so the property no longer fails at every clock while `a` is
  low (§16.12.7, Annex F).
- `s.triggered` and `s.matched` of a named sequence declared in an
  instantiated module, read inside that module, see its matches; they were
  always false there and worked only in the top module (§16.13.6, #1989).
- A subroutine called from a sequence match item runs in the scope of the
  assertion evaluating it, as its action block does: `%m` there names the
  instance and the assertion's label (`t.u1.ap`) instead of the hierarchy
  root or whatever process ran last (§21.2.1.7, §16.11).
- Give the action blocks of a procedural concurrent assertion the
  automatic variables it captured when its instance was queued, such as
  the variable of an enclosing `for` loop, instead of x (§16.14.6.1).
- Return the Preponed-region value from `$sampled` in procedural code
  (`initial` and `always` blocks, functions and tasks), not the value after
  an update earlier in the time slot, as in assertions (§16.9.3, §16.5.1).
  held (§8.25, §8.7). `this.x = new` and `this.x[i] = new` of such a property
  keep the binding's own type arguments too (§8.11).
- Order supported zero-delay fixed-bit continuous-assignment chains by actual
  packed-bit dependencies, including chains wider than the default settle budget
  (§10.3, §11.5.1). Preserve runtime subscriptions and legacy handling of
  unreviewed procedural, delayed and opaque paths; invalidate prepared ordering caches.
- Resolve each index parameter of a fixed-bit continuous assignment in the
  entry's own scope outwards, and stop tracking constant index facts after any
  branch in an analysed entry (§10.3, §11.5.1).
- Keep a bus that is written bit by bit and read whole by many entries on the
  legacy join instead of expanding it into the writer x reader product
  (§10.3, §11.5.1); invalidate prepared ordering caches again.
- A package import inside a block or a subroutine is a declaration, not a
  statement (§26.3, A.2.8): a constructor may import a package before
  `super.new` (§8.15), and the block still runs compiled.
- Use the object's specialized bounds and declared order for fixed unpacked
  class properties, including fixed arrays of queues and array queries
  (§7.4.2, §8.25, §20.7, core #504).
- Empty unretained queues, dynamic arrays and associative arrays on each UPF
  power-down, including rows in fixed arrays (IEEE 1801 §4.4, #2234).
- Run every exported definition of an `extern forkjoin` interface task
  (§25.7.4, core #518).
- Settle writes from an instance's static initializers before time zero
  (§6.21, §10.3.2, #2218).
- Fold constant reductions to their single-bit result in compiled selects
  and replication counts (§11.4.9, #2220).
- Preserve dynamic and queue-end indices in root-qualified array reads and
  writes (§23.6, §7.10.1, #2223).
- Resolve top- and unit-qualified collection selects in reads, nonblocking
  writes, and queue methods (§3.12.1, §7.10, §10.4.2, §23.6, #2225–#2228).
- Let library callers set a fresh coverage output path before each
  simulation (#2222).
- Resolve ordinary interface tasks defined by a connected module and
  diagnose multiple exports (§25.7, #514 in core).

- Preserve single evaluation of calls and side-effect selects in unpacked
  concatenation operands, and include every element returned by a method
  called through another function (§10.10, §11.3.2, §13.4.1, #2213, #2215, #2217).
- Copy associative-array concatenation operands before writing any rows,
  in the destination's declared order (§7.6, §7.8, §10.10, #2210, #2211).
- Build a fresh VPI object model for each library simulation, including
  sequential calls on the same thread (§37, §38, #2212).
- Use converted parameter values and generate-block local declarations to
  choose UPF corruption targets (§6.20.2, §23.9, §27.4, §27.5,
  core #510 and #511).
- Retain the NUL byte of an empty string inside nested integral constant
  concatenations (§11.10.3, core #512).
- Initialize packed typedef and packed struct checker free variables with
  an unconstrained draw (§17.7.2, core #513).

- Print the result of a string method (`toupper`, `tolower`, `substr`) or
  of an enumeration's `name()` as text when a display task gives it no
  format specification (§21.2.1.2, §6.16, §6.19.5.6), and that of a class
  method that returns `string`, called through a handle.
- Keep an input port's declared packed shape when its actual is a
  multi-dimensional packed element select; the formal keeps its own net
  driven by the connection assign instead of substituting the actual
  (§7.4.1, §23.3.3, core #461).

- `$sdf_annotate` honours its `scale_factors`, `scale_type` and `log_file`
  arguments: the SDF values are scaled (`FROM_MTM`, `FROM_MINIMUM`,
  `FROM_TYPICAL`, `FROM_MAXIMUM`) before `mtm_spec` picks one, and the log
  file gets a line for each annotated construct. A malformed scale argument
  is reported and ignored. Scaling and log generation avoid extra copies of
  the SDF and its annotation log (§32.9, #2241).

- Preserve continuous assignments to array elements of nested unpacked
  structs, including packed selects and module-qualified targets
  (§7.4.2, §10.3.2, §23.8).

- Run a program's `#0` continuations and event wakeups before the program's
  nonblocking updates, as the Re-Inactive region requires (§4.5, §24.3.1).

- Accept `super.new()` as the first statement of a `begin ... end` block
  that opens a constructor body; it is still the first statement executed
  (§8.15).

- Do not run an `always` block with an explicit event list again for a
  change made by its own blocking write while it ran (§9.4.2).

- Fold a time literal or a real constant expression over module parameters
  in a class specialization typedef (`typedef A #(.TT(48ns)) a_t;`,
  `.TT(6*CyclTime*0.8)`) to the scaled value instead of the class's default
  (§8.25, §5.8, §23.10).
- Fold a class specialization's value argument written over module
  parameters or `$bits` of a type (`typedef B #(M*8) t;`, `typedef C
  #(DATA_W) t;` with a class parameter also named `DATA_W`, `extends mem
  #($bits(addr_t))`) instead of giving the class its default or sizing its
  types wrong (§8.25, §20.6.2, §23.10).

- Return every element of a multi-dimensional fixed unpacked array from a
  function (`typedef int arr_t [2][3]; function arr_t f();`), to procedural
  and continuous assignments; the caller read zeros (§13.4, §7.6).

- Keep an automatic task local's declared type while another process waits
  in a task whose formal has the same name (§6.21, §13.3).

- Narrow a constraint disjunction to its feasible branches, so `randomize()`
  no longer fails when a class also has an unrelated constraint block (§18.5).

- Give an array of interface instances a `vpiInterfaceArray` VPI object with
  its size, elements and indexed access (§37.10).

- Size a class's packed properties and method locals written with its own
  value parameter (`logic [DATA_W-1:0] p;`) from each specialization when
  the module that uses the class declares a parameter of the same name; the
  module's value was taken (§8.25, §6.20.2).

- Construct the element in `arr[i] = new(...)` when the array's element type
  is a typedef or type parameter of a module instance (`typedef P#(W) lp;
  lp d[2];`); the element stayed null (§8.7, §6.18, §23.10).

- Bind a virtual-interface variable assigned through a hierarchical name
  (`top.vif = a;`) and resolve members reached through one (`hb.v.d`)
  (§23.6, §25.9).

- Keep every bit of a member written into a packed-struct local in a
  compiled process or inlined function (`T ret; ret.data = x.data;` with a
  64-bit `data`); the value was cut to 32 bits (§7.2.1, §6.20.3, §13.4).

- Drive the nets of a concatenation connected to an inout port from bit- and
  part-selects of the port; those drivers were lost (§11.5.1, §23.3.3.3).

- Keep a VPI deposit on a net of a concatenated assign target, or on a net
  connected to an element of an instance array, until the driver of that net
  changes value (§23.3.3.5, §38.34).

- A static method called through a null class property (`own.get_type()`) runs the static of the property's declared class when the design has more than one top module; it ran the enclosing class's same-named static, or returned an empty value (§8.10, §8.23).

- A fixed-size array member of an unpacked-struct formal assigned to a dynamic array (`loc = i.sd;`, `o.d = i.sd;`) copies every element and sizes the target; it gave one element or none (§7.6, §13.5.1).

- In a class method, an unpacked-struct formal hides a property of the same name: `s.n = 8` with a formal `s` writes the formal, not `this.s`, for `input`, `output` and `inout` formals (§13.3, §23.9).

- Split a constraint relation over the arms of a conditional operator whose
  condition reads random variables, so a soft constraint that conflicts with
  `m0 >= ((lo >= 0) ? lo : 0)` is dropped instead of failing randomize()
  (§11.4.11, §18.5.14.1).

- Treat a function call in a constraint as a state value that depends only on
  its arguments, so a bound like `m1 <= f(hi)` no longer makes a satisfiable
  constraint set fail to randomize (§18.5.12).

- Wake a static event control on either name of an event merged by a
  declaration initializer (`event done = ack;`) when the other name is
  triggered (§6.17, §15.5.5).

- Evaluate the right-hand side of a sequence match item's local variable
  assignment with sampled values (§16.10, §16.5.1).

- A named connection to a port the module does not have is reported for an
  instance inside a generate loop or generate `if` too; the connection was
  dropped and the design ran (§23.3.2.2).

- Print `%t` in the design's smallest time precision when no
  `$timeformat` call set the units, also when that precision is coarser
  than 1 ns (§20.4.3, §21.2.1.3).

- Skip the armed-edge shadow check of a flop whose read snapshot is not
  valid (a read wider than 64 bits), so `XEZIM_ARMED_EDGE_SHADOW=1` no
  longer stops a correct run with a false miss (§9.4.2).

- A task or function local named like an input port that was left out as
  unobserved (`for (int i = ...)` next to an elided port `i`) no longer prints
  the warning that results depending on the port may be wrong (§13.3, §23.3.3).

- A row of a subroutine-local queue of queues passed by value (`show(lq[0])`) now reaches the callee as that row; the callee saw an empty queue while `foreach` ran over the bits of its element type (§13.5.1, §7.10).

- `qq.push_back(f())` into a queue of queues, where `f` returns a queue, appends a copy of the returned queue; it appended an empty queue (§7.10.2.4, §13.4.1).

- When two packages export a subroutine under the same C name, a call from C reaches the export of the current scope: the package of the context import that called C, or the package `svSetScope` selected; it always reached the first package (§35.5.3).

- Resume a `wait (cond)` that a write made true before the process a
  later `semaphore.put()` of the same process hands the key to, so
  UVM's pipelined sequencer hand-off no longer loses the wakeup
  (§4.7, §9.4.3, §15.3).

- Print a class property declared `string`, by the keyword or a typedef,
  selected through a handle (`$display("%p", o.s)`) as a quoted string, not
  as the integer of its bytes (§21.2.1.7).

- Fold a specialization argument that names a constant of a non-parameterized
  class (`db #(P::w)`) to its value, so `db #(P::w)` and `db #(16)` are one
  specialization with one set of static members (§8.23, §8.25).

- A method assignment to a collection property (`data = dat;`) writes the property when the calling task has an automatic local of the same name; it wrote the caller's local and left the property empty (§23.9).

- Wait on an event control whose expression combines virtual-interface
  members with operators (`@(posedge vif.clk && vif.en)`) instead of
  returning at once (§9.4.2, §25.9).

- A hierarchical task call in a method of a class declared inside a module (`b.get(x)`) runs the task of the instance that holds the class when the method is started from a process outside that instance; it returned at once without running (§23.8, §8.3).

- Print the scope of the block that holds a `final` procedure for `%m`,
  not the scope of the process that called `$finish` (§9.2.3, §21.2.1.7).

- `$high(d)`, `$left(d)` and the other array queries of a parameter-sized
  variable in a module below the top fold in a continuous assignment or an
  always_comb; a bit select `d[$high(d)]` there read x (§20.7, §23.10).

- An enum label in a case item of a module below the top names that module's
  constant again; with another module declaring a label of the same name, the
  compiled case compared against the other module's value (§6.19, §12.5).

- A part-select target whose bounds are casts (`a[unsigned'(63):unsigned'(0)] = ...`,
  `c[int'(63):0]`) in a continuous assignment or an always_comb writes every bit
  again; the compiled store took a 32-bit default width and wrote only the low
  32 bits (§11.5.1, §6.24.1).

- Print a single space for a null argument in a display task
  (`$display("a", , "b")` prints `a b`, not `a0b`) (§21.2.1).

- Keep the forced value of a released variable that only procedural
  blocks (`always_comb`, `always @*`) write until the next procedural
  assignment, instead of recomputing it at the release (§10.6.2).

- With a top chosen by `-s`, the conditional generate branches of a module the
  top does not reach are not checked against the module's parameter defaults; a
  branch legal only under an instantiation's overrides stopped the run with
  "is not a member of the struct or union" (§23.3.1, §27.5).

- Re-evaluate static deferred assertions when their inputs change, start them
  at time zero, and preserve report ownership, action scope, and reference
  arguments through Observed, Reactive, and Postponed (§16.4, #1997).
- Run an `always_comb` once at time zero also when no other event is
  scheduled at time zero (§9.2.2.2.2).
- Select row `a[i]` in `$root.top.a[i][k]` when `i` is `$`, a variable or a
  call (made once), in reads and in blocking and nonblocking writes; the row
  select was dropped, so `a[k]` was read or written (§23.6, §7.10.1).
- Retain mailbox message types through `try_get` and `try_peek` and preserve the pending message on a mismatch (§15.4, #2092).
- Deliver a parameterized mailbox's message to `try_get` and `try_peek`
  whatever the type of the `put` argument it was converted from. An integer
  put to `mailbox #(real)`, a real or enum put to `mailbox #(int)` and a
  string literal put to a packed mailbox stayed in the box, and the call
  returned -1 (§15.4.9).
- Preserve full rows through unpacked array concatenation, evaluate selectors and receivers once, and diagnose unpacked operands nested in packed braces (§10.10, #2098, #2107).
- Keep DPI buffers live through native calls and run the library simulator on its calling thread. Pass VPI write notification through the live simulator borrow (#2099, #2101, #2102).
- Limit artifact and checkpoint decoding, contain restored output paths, and stage checkpoint, cache, DPI and waveform files in exclusive directories (#2103).
- Commit a batch of zero-delay inertial VPI puts before invoking its value-change callbacks (§38.34, #2106).
- Update the continuous assignments and `always_comb` blocks that read a
  module variable written by a static variable initializer in an instance's
  `initial` block before time zero, as for the top module (§6.21, §10.3.2).
- Fold a constant reduction used as a select index, part-select width or
  replication count in a continuous assignment or `always_comb` to its
  one-bit result, not to its operand (§11.4.9).

- Preserve unpacked array types in virtual overrides and identify the first
  static-task ref formal in declaration order (core #455, #449).
- Keep nested global clocking and block-local names in their own scopes.
  Check ref uses through expressions inside detached forks (core #445, #444, #448).
- Treat input defaults as connection defaults. Evaluate and delay a
  strength-marked concatenation driver once for all its leaves (core #450, #447).
- Schedule writes to positional assignment-pattern targets as NBAs (#2076).
- Capture object random state without consuming a draw or resetting its
  distribution schedule (#2105).
- Validate DPI export names and respect the UVM HDL formal width in the
  bundled DPI driver (#2104).
- Set the coverage work-area path without changing the process environment (#2100).
- Keep read-only level-sensitive blocks in the observer pass when the
  levelized settle is requested (#2108).
- Accept VPI calls from another thread while the simulator waits in a VPI
  routine, as cocotb's `bridge` makes them. Since 68b74813 they failed: the
  time read as 0, and reading a signal crashed cocotb (§38, #2096).

- Apply default distribution weights to values outside the listed ranges,
  including unsigned 64-bit properties (core #457, #2088).
- Apply pull strength to strong values passed by resistive MOS switches
  (core #459, #2089).
- Preserve queued mailbox message types when a bounded put suspends (#2093).
- Apply UPF power-down corruption to generated storage and instance arrays
  (core #460).

- Preserve clock filters in defaulted properties and sample past global-clock
  functions on the declared event (core #453, #2082, #2086).
- Delay procedural module outputs across port connections, preserve wide random
  checker initializers, and expand delay-directive macro arguments (core #440,
  #442, #2070, #2074).
- Keep VPI object handles valid for in-flight calls and reject simulator access
  outside its owning thread (#2079).

- Evaluate Accellera UVM 2020.3.2 through its SystemVerilog functions,
  factories, sequence methods and enumerations. Resolve package-qualified
  typedefs and forward class references in virtual method signatures.
- Keep property and sequence declarations in clocking blocks and use their declared clock (core #435, #2067).
- Annotate SDF PORT, NETDELAY and DEVICE delays and report skipped constructs (core #438, #2072).
- Resolve relative and absolute UPF names and support power-domain updates (core #436).

- Preserve packed ranges on non-ANSI typedef ports, sign-extend dynamic select indices, and size conditional branches to their common width (#2046, #2048, #2061).
- Resolve class method types and named string returns in their declaration scopes. Preserve inherited cast sizes, package constants in child generates, and shadowed constant-function locals (#2038, #2050, core #413, #418, #420, #424).
- Track sampled clockvar fields and nested generate signals in event and assignment dependencies (#2042, #2044).
- Preserve arithmetic width in random constraints and tolerance ranges. Pass typed values between randsequence productions (#2040, core #412, #429).
- Resolve each net driven by a concatenated module output and accept open ordered UDP inputs (core #422, #426).
- Apply typed UPF corruption defaults, input isolation, retention exclusions, and additive isolation updates (#2051, #2059, #2062, #2063).

- Preserve independent assignment, net and SDF interconnect delay stages, and carry structural delay modes into compiled artifacts (§6.7.1, §10.3.3, §32.4.4, #2000, #2033, core #391).
- Deliver startup transitions to suspendable event-controlled processes and run held assertions when propagation converges at the settle limit (§9.2.2.1, §9.4.2, #2018, #2036).
- Resolve constant expressions and wildcard ports in their lexical scopes. Bind cross-file extern headers and preserve alias slices, widths and wired resolution (§10.11, §13.4.3, §23.4, §23.5, core #390, #407–#409).
- Check child procedural drivers and short-circuit writes in static net resolvers (§6.6.7, §9.2.2.2, #2017, core #411).
- Keep first-slot UPF initializations when supplies turn on, guard random object-array index bounds, and attribute package task assertions to their declaration files (#2008, #2032, #2034).
- Set the RNG from seed switches without adding an HDL-visible plusarg (#2035).

- Keep the whole concatenation width when refreshing procedural force and assign
  expressions. Evaluate a side-effecting index once for an expression increment
  (§10.6.2, §11.4.2, #2001, #2005).
- Accept connected UPF supply ports in the HDL supply functions and honor
  repeated switch controls, explicit off states, and isolation controls
  (#2007, #2021, #2022, #2023, #2024).
- Apply UPF variable substitution as commands execute and corrupt fixed-size
  unpacked array elements at power-down (#2020, #2031).
- Ignore `$exit` outside a program initial procedure and handle scaled
  random constraints with wrapping arithmetic (§24.7, §18.5, #2010, #1984).

- Honor `highz1`/`highz0` (and other explicit) drive strengths on a lone
  bit/part-select or concatenation continuous-assign LHS, lowering them to
  `$__sres` strength resolution like the whole-net case; a strength-marked
  concatenation LHS is split into per-part size-cast strength-marked
  assignments. `assign (highz1, strong0) w[0] = 1'b1;` now resolves to z
  where the highz drive loses (§10.3.4).

- Expand unpacked-array elements inside an unpacked-array concatenation (UAC)
  used to bind a module-instance port: `.p({v3, 40, 50})` with
  `v3 = '{10,20,30}` connects the port as `10,20,30,40,50`.
  `.p({v2, v4})` flattens both arrays. Nested concatenations and patterns
  are self-determined single elements (§10.10.3).

- Initialize unpacked-array parameters from positional initializers,
  including class parameters backed by an unpacked typedef: `class CP
  #(parameter ust_t P = '{10, 20})` now binds `P[0]=10, P[1]=20` and a
  plain `{10, 20}` concatenation form works too. They previously evaluated
  to a zero-filled array (§6.20.2).
- Reject an array assignment-pattern index key that folds to an unknown
  (X/Z) value instead of silently treating it as index 0 — the reference
  simulator reports an out-of-range index label. Non-constant and
  out-of-range integer keys were already rejected (§10.9.1).

- Support `type(expr)'{...}` and `type(data_type)'{...}` typed assignment
  patterns (IEEE 1800-2023 §10.9). The `type(...)` operator prefix was
  previously dropped, so `type(x)'{4'hA, 4'h5, ...}` failed to parse with an
  `expected Semicolon, found ApostropheLBrace` error; it now resolves the
  operand's type and evaluates the packed pattern (`type(x)'{16'hA51C}` →
  `a51c`, `type(x)'{4'hA,4'h5,4'hC,4'hD}` for a 16-bit x → `a5cd`).
  `integer'{...}` / `int'{...}` built-in type patterns were already parsed
  and stay working.
- Track a duplicate struct-member key in an assignment pattern as a
  last-wins override, matching the reference simulator, rather than
  rejecting the pattern. Duplicate *array index* keys remain rejected, and
  unknown/uncovered struct members still error (§10.9.2).
- Bind `virtual interface` and `event` array/queue elements when the array
  is assigned from an unpacked-array concatenation or an ordered assignment
  pattern (`vq = '{i1, null, i2}`, `eq = {e1, e2}`). Element handles now
  update the interface/event binding tables so `vq[0] != null` and
  `@(eq[i])` fire, instead of only the null / unused elements working (§10.10).
- Enforce §6.5 driver conflicts on ANSI module ports: an `output logic x = 0`
  port initializer is a procedural write, so a continuous `assign x = a;` to
  that port variable is now rejected, in top modules and when the module is
  inlined into a parent. Generate-block initializer+continuous-assign and
  other already-checked conflict shapes are unchanged (§10.3.2).

- Support untyped positional LHS assignment patterns `'{l1, l2, ...} = rhs`
  for destructuring arrays, structs and packed values into a list of
  lvalues (IEEE 1800-2023 §10.9). They were previously blanket-rejected;
  now the array/struct element values are captured before any target is
  written and each target gets a normal width/sign-fitting assign. Keyed,
  typed, replicated, continuous-assign LHS patterns and pattern-to-pattern
  assignments remain rejected, matching the reference simulator.

- Enforce IEEE 1800-2023 §9.3.2 fork rules in every subroutine kind, not just
  plain module tasks: a `return` inside any `fork..join*` is now rejected in
  module functions, package subroutines and class methods; a `ref` formal used
  inside a `fork..join_any`/`fork..join_none` block is rejected for class and
  package subroutines too; and `fork..join`/`fork..join_any` inside a package
  or class-method function is rejected just as it already was in a module
  function.

- Apply independent SDF interconnect delays to selected receiver-port bits
  (§32.4.4, #1944).
- Marshal DPI byte and shortint scalars at their declared C widths and
  validate opaque scope handles against the active simulation (§35.5.6, #1933).
- Keep registered VPI routines and their callsite user data within the
  simulation that loaded them (§38.33, #1932).
- Apply a module path delay to an `output reg` port through the net its
  port connection drives (§30.4, #2069).
- Handle empty-matching repetitions beside sequence delays (§16.9.2.1, #2064).

- Keep relational operand signedness when folding select indices and widths
  (§11.6.1, §11.8.1, #1921).
- Apply synchronous drives to members of packed-struct clockvars, including
  renamed clockvars and writes through virtual interfaces (§7.2, §14.16, #1968).
- Use private temporary build directories for AOT and DPI output, and enable
  profiling without mutating the process environment (#1938, #1939).
- Copy class handles through type-parameter formals using the receiver's
  specialization (§8.25, §13.5.1, #1899).
- Reject blocking controls in final procedures and preserve array parameter
  bounds and assignment-pattern type keys (§9.2.3, §10.9.1, §10.10, #1715,
  aionhw/xezim-core#392, aionhw/xezim-core#394).
- Fold packed assignment patterns in constant functions and retain the
  declared clockvar name when an interface input connects to another signal
  (§10.9.2, §13.4.3, §14.3, #1900, xezim-core#347).
- Diagnose undeclared interface members in port connections and undeclared
  clocking inputs (§14.3, §23.8, #1896).
- Propagate disjoint bit constraints over packed random vectors, including
  vectors wider than 64 bits (§11.4.8, §18.6.1, #1898).
- Resolve class types in package subroutine formals and format string
  results of package functions as text (§6.22.1, §21.2.1, §26.3, #1909, #1910).
- Evaluate the first index of a multidimensional associative-array read
  once (§7.8.1, §11.4.2, #1870).
- Select characters from string-returning calls and preserve fixed class-array
  row reads in compiled comparisons (§6.16.3, §7.4.5, #1824, #1891).
- Solve equality counts over random arrays, including a randomly chosen value
  to count (§7.12.3, §18.6.1, #1889).
- Report an explicit finish from a `final` procedure even when the event
  queue drained on its own (§9.2.3, #1715).
- Bind cached randomization solutions to the current object's fixed arrays,
  solve sums over index windows, and recognize one-hot integer constraints
  (§7.12.3, §11.4.8, §18.6.1, #1887, #1888, #1890).
- Read coverpoint and cross options through a covergroup instance (§19.7).
- Read a coverpoint's or a cross's `comment` as empty unless it is set;
  the covergroup's `comment` is not its default (§19.7, Table 19-2).
- Honor array slices in uniqueness constraints and include object-array
  members selected by a random index in the joint solve (§18.5.5, §18.5.9).
- Apply VPI deposits across port-connected nets and honor a force through
  either name (§23.3.3.7, §38.34).
- Inherit parameter defaults and port declarations from extern prototypes
  for wildcard module and interface headers (§23.5).
- Preserve declared widths and signed wide constants when folding package
  and compilation-unit typedefs (§6.20.2, §11.4.12).
- Take the else branch for unknown conditions and end a do-while when
  its condition is unknown (§12.4, §12.7.5).
- Use the inlined callee's own packed layout and preserve sampled
  clocking input struct members (§7.2, §13.4, §14.13).
- Recognize parameter-sized unpacked dimensions in assignment checks and
  subroutine formals (§7.4.2, §13.5).
- Resolve constant-function calls and implicit generate port connections
  in their declaring scopes, size struct member queries, and preserve
  element widths in packed parameter part-selects (§7.4.6, §13.4.3, §20.6.2, §23.9).
- `force` of a member of a packed-struct net (`force w.a = 1`, `force w.hdr.v = 3'b101`, a member of an interface net included) holds those bits against the net's drivers and leaves the other members to them, like a part-select of the net; `release` hands the member back to its drivers at once. The force was a plain write that the next driver change overwrote, and a release kept the forced value (§7.2.1, §10.6.2)
- Read memory data directly from strings with `$sreadmemb` and `$sreadmemh` (Annex D).
- A member of an unpacked-struct argument or local of the calling subroutine in an inline constraint (`it.randomize() with { it.a == rw.addr; }`) reads the caller's value; it read 0, so the constraint pinned the rand variable to 0. A class method's argument, one typed by a class type parameter, a `ref` argument, a module function's argument and a function local were all affected; a packed struct and an initial-block local were right (§18.7)
- A `dist` weight in a constraint of a `rand` sub-object is read in the sub-object (`b dist {0 :/ 100 - pct, 1 :/ pct}` reads the child's `pct`), also when the enclosing object's solve takes the child's constraints in; the weight was read in the enclosing object, from a same-named variable there or from nothing, so the distribution was wrong. A `dist` of the enclosing object on a child's variable whose weight names an enclosing variable stays with the enclosing solve (§18.5.4, §18.5.9)
- An event control on a concatenation or replication of class properties (`@({a, cfg.p})`, `@({2{cfg.p}})`, `@(posedge {a, cfg.p})`), in a class task or at module scope through handles, waits for a change of its value (an edge on its LSB); it armed on no signal and returned at once (§9.4.2, §11.4.12)
- Honor non-ANSI output initializers and size array query results as `int`
  (§23.2.2.4, §20.6.2, §20.7).
- Size locals using procedural-block parameters, preserve checker event edges
  and `first_match` items, and route wildcard-imported unpacked struct writes
  to member storage (§6.20.1, §7.2, §16.10, §17.2, §26.3).
- Report unmatched SDF annotation targets and accept IOPATH RETAIN groups.

- A pulse narrower than an SDF `INTERCONNECT` (wire) delay is filtered at the receiving port, as a path delay filters one, through `$sdf_annotate` and `--sdf`, for scalar and vector ports. The receiver took the pulse's leading value and kept it: the return to the old value was dropped as no change while the leading edge was still pending. A delay put on a zero-delay gate or continuous assignment with `vpi_put_delays` filters the same way, and a gate driving one bit of a vector net joins the net's pending update instead of replacing the other bits' (§28.16, §30.7, §32.4.4, §38.32, #1941)
- A method call through a class property whose name is also the name of a visible class (`scoreboard.add_item(...)` on a property `scoreboard`, while a class `scoreboard` is imported from another package) calls the method on the object the property holds, for an own or an inherited property, from a function or a task and in an expression; the call was taken for a class-scope call and rejected with "Illegal to access non-static method ... outside its class scope", and an inherited such property naming a parameterized class was reported as needing a parameter value list (§8.11, §8.13, §8.23)
- Level-sensitive blocks that watch different bits of one vector (`always @(clk or w[0])` beside `always @(clk or w[1])`, a bit beside the whole vector, or a latch module instantiated once per bit of a bus) no longer merge into one edge block; the merged block woke only on the first member's bits, so a change on another member's bits alone was missed (§9.4.2)
- A base-class method that writes through a property typed by the class's type parameter, where a subclass binds that parameter to a typedef (`class agent_td extends base_agent #(.DRIVER_T(drv_t))`, then `driver.cfg = cfg;` in a method of `base_agent`), stores the write in the object the property holds; the write was dropped, so the member read back null or 0. Every OpenTitan-style UVM agent saw its driver's `cfg` null in `run_phase` (§6.18, §8.13, §8.25)
- A clocking block reached through a modport of a virtual interface (`@(vif.mp.cb)`, `@(cfg.vif.mp.cb iff ...)`, `@(vif.mp.cb.d)`) is the bound instance's block: the wait returned at once and a `forever` around it spun at time 0, and a clocking drive through the modport (`vif.mp.cb.o <= 1`) was lost (§14.13, §25.5, §25.9)
- An assertion compiled inside an inlined callee is reported and controlled at the callee's declaring scope: the inliner records the call-site spelling each inline was reached through (`i0.f_bare`, `cpkg.pkg_fn` — the winning table key is often the bare second attempt, which loses the declaring instance/package), so the failure report names `top.i0.f_bare` / `cpkg.pkg_fn` instead of the caller-relative `top.f_bare`, and a named block inside the body still appends to the chain; a class or subroutine declared at compilation-unit scope renders at unit scope, under no instance, wherever it is reached; `$assertcontrol` selects the static scope an unlabelled procedural assertion is declared in (a `$assertoff` naming the enclosing function selects nothing) while a labelled one matches on its label through the named-block wrapper; a parent resuming from a blocked `fork..join` keeps the deferred reports it queued before blocking, maturing them in the same slot's Rejection region; and a predicate that writes — an increment, an assignment, a call — runs exactly once per evaluation and not at all inside an `$assertoff`/`$assertkill` window, where the compiler pre-computed it (running the write even while off) and a partial lowering made the interpreter re-run it a second time (§3.12.1, §9.3.1, §16.4.2, §16.5, §20.12, #1949, #1954, #1955, #1991)
- A clocking event inside a sequence takes effect: in `@(posedge c1) a ##1 @(posedge c2) b`, `b` is sampled at the first tick of `c2` after `a` matched at `c1`, and with `##0` the inner clock's first tick at or after that match. The inner clock was dropped and the whole sequence ran on `c1`. A clock change inside an implication or after a leading delay still runs on the leading clock (§16.13.1, §16.13.2, #2002)
- An array of instances binds the slice of a 2-D port actual that belongs to each element again: the splitter's shape lookups did not resolve a typedef, so a packed dimension list inherited through one (`goop_t [0:3][0:3]`, a `slab_t`, the dims inside the typedef, enum and struct bases, unpacked dims from `un_arr_t`, a typedef'd row formal) looked shapeless and the whole actual went to every cup — only one row of the output was ever driven — and a non-ANSI port list yielded no formal widths at all, so an unpacked actual behind it read back x (§7.4, §23.2.2.1, §23.3.2, §23.3.3.5, #1940)
- `s.triggered` on a named sequence with its own clock (`sequence s; @(posedge clk) a ##1 b; endsequence`) is true in the time step in which a match of `s` ends, from the Observed region on, so `wait (s.triggered)` resumes then and a property that reads it at that tick sees the match; it read x and the wait never resumed. `s.matched` read by a property on another clock (`cover property (@(posedge c2) s.matched)`) is true at the first tick of that clock after the match ends, once per match; it read x. A sequence with formal arguments or without a clock of its own is unchanged (§16.13.6)
- A part-select written past an associative array's key (`m[1][3:2] = 16'h1122`) creates the absent element and fills its unwritten bits with the element type's own default — `x` for a 4-state element, `0` for a 2-state one — where the write was dropped or silently 0-filled: a collection local hid a same-named class property, a typedef of a packed aggregate read as a class-handle collection, a lone or non-zero-based packed dimension of the element type (`typedef bit [7:4] noodle_t; typedef noodle_t map_t [int];`) resolved to no dimension at all, and a nonblocking part-select write to a subroutine-local collection committed through the wrong storage (§7.4.1, §7.8.6, §8.4, §10.4, #1907)
- `$exit` in a program ends only that program: its processes and their descendants terminate, the other programs run on, and the run ends by the implicit `$finish` once every program has exited. It ended the whole run at once, so a second program stopped short (§24.7, §24.3, #1923)
- A block whose body branches on its clock's level (`always @(cen or clk) if (clk === 1'b1 && last_clk === 1'b0) ...`) runs on every clock event again; the edge engine skipped a fire as redundant after another input of the sensitivity list changed, and the memory write in the body was lost (§9.4.2, #1878, contributed by davekeeshan)
- A row of a multi-dimensional unpacked array driven by a whole unpacked array of the same shape (`assign dst[1] = src;`, with a one- or multi-dimensional `src`) drives each element of the row, pairing elements by position in every dimension; the row read x (§7.6, §10.3, §10.7, #1865, contributed by kkkkkkul)
- An immediate or deferred `assert`/`cover` in an edge-triggered `always` or an `always_comb` of a module in another file is reported in `xezim_cov.json` at its own file and line, where it took the file of the process that ran last (§16.3, §16.4, #1855, contributed by shabbarvejlani)
- A parameter set from a constant function folds at elaboration under a part-select (`f()[3:0]`), a member select of the call (`f().sub_node_id`, `g(0).mid.s`, signed members keep their sign) and a function body that writes a nested struct member (`f.mid.u = 2'd2`), and a part-select of a parameter may bound a dimension (`logic [C[9:7]:0] v`). Each of these left the value 0 for every elaboration-time use, so a shifted mask came out `1` instead of `1 << 11` (§7.2.1, §11.5.1, §13.4.3, core#341, contributed by kkkkkkul)
- A function or class method that returns a class handle and ends without a `return` or an assignment to its name returns `null`, the default of its return type; it returned an `x` handle, so `if (h == null)` skipped its branch. UVM's `uvm_factory::find_wrapper_by_name` ends this way for a type name that was never registered (§8.4, §13.4.1, #1913)
- A forced 1-bit destination of a continuous connection (an output port's parent signal, `assign y = a;`, a `buf`) keeps its force when the connection's source is forced or changes; it took the source's value before, while 2-bit connections kept the force (§10.6.2, #1894)
- Preprocessor, elaboration, aggregate, array, class, `ref`, DPI-C, SVA, and coverage fixes: search explicit `-I`/`+incdir+` directories before the including file's directory (#1849); skip include fragments silently during speculative `-y` library scans without emitting parse diagnostics (#1863); admit packed `struct` typedefs and nested typedef casts in constant functions so packed-struct `localparam`s retain their bit values under part/member selects (core#341); distribute conditional (`?:`) unpacked-struct expressions across leaves in continuous assignments, resolved nettypes, and port actuals (#1861); reject uncovered struct members in assignment patterns by default in strict mode while preserving zero-fill with `--no-strict` (#1864); return `0` on out-of-bounds or `x`/`z` indices for 2-state arrays across interpreter, 4-state/2-state bytecode VMs, JIT, and AOT (#1879); coerce `x`/`z` bits to `0` on top-level 2-state output ports (#1880); return full element width `'x` on `x`-indexed reads of 4-state arrays in parameterized instances (#1882); preserve outer `return_value` across static-method class-property initializers (#1856); support `foreach` over queue properties of local class-handle array elements (#1859) and assignment patterns written to queue properties through array elements (#1860); alias `ref` formals of functions and class methods directly to caller storage with exactness/overlap guards for compiled methods and inlining (#1867); scope `$unit` DPI-C unpacked-array typedefs and shadowed `$unit` DPI exports against module/generate shadowing (#1858); support DPI-C open-array unpacked slices (`a[1:3]`, `a[i+:3]`, `desc[3:1]`) and sub-array rows (`m[1]`) (#1862); propagate `x` for `inside` with unknown left-operand bits while respecting unsigned range bounds (#1866); evaluate SVA `not <bool>` via `$sva_not` so `not x` holds (#1868); track `$past` inside `inside` and range expressions in concurrent assertions (#1881); keep single-item level-sensitive `always @ clk` firing only on `clk` (#1877); and apply procedural writes to covergroup instance `option.at_least`, `option.weight`, and `option.auto_bin_max` (#1883) (§6.6.7, §6.8, §6.11.2, §7.4.5–§7.4.6, §8.9, §9.4.2, §10.3, §10.9–§10.10, §11.4.11, §11.4.13, §12.7.3, §13.5.2, §16.9.3, §16.12.3, §19.7, §22.4, §23.2.2.3, §35.5.6.1).
- `$bits` of an array query or size function (`$size`, `$left`, `$right`, `$high`, `$low`, `$increment`, `$dimensions`, `$clog2`) is 32, so `logic [$bits($size(data))-1:0] index;` is a 32-bit vector; it was one bit (§20.6.2, §20.7)
- An output variable port declared in a non-ANSI module body with an initializer (`output logic tx = 1'b1;`, or `output tx; logic tx = 1'b1;`) starts at that value, and the parent signal connected to it sees it at time zero; it was `x` until the module wrote the port (§23.2.2.1, §23.2.2.4)
- Class value parameters, struct/NBA, `foreach`, clocking-block, DPI-C, and artifact diagnostics fixes: finished class value parameter folding/sign-extension for signed sized literals (`-3'sb101`, `8'shFB`), `$clog2`/cast/`extends` static sharing, `$cast` expression matching, 33–63-bit negative literals, and `typedef c#(int'(5))` parsing (#1798, #1799, #1800); fixed module associative-array packed-struct signedness/two-state masking (#1803), static-only class struct-array NBAs, pattern NBAs, and 2-D static struct-array members without constructed instances (#1806, #1808, #1811), class-queue `$` indexing in whole-struct NBAs (#1809), and compiled free-function 2-D/non-zero-based struct-array copies (#1810); fixed `foreach` local string-collection shadowing and signed loop keys (#1813), array-of-struct formals and method-local struct shadowing (#1814, #1815), selected struct array members (`nm.names[1][i]`, #1816), and nested-struct prefix guards (#1817); fixed clocking-block input bit, element, and part selects inside tasks and functions on sampled snapshots (#1850); verified continuous assignments from queue-returning functions (#1851); lowered DPI-C unpacked-array typedef formals and struct members in declaring scope, fixed `dpi_c_type` infinite recursion on typedef arrays, and disambiguated shadowed `$unit` DPI exports (#1852); and added `--keep-source-maps` for `--compile -o` to retain `source_texts`, `source_line_maps`, and `adopted_libs` in compiled artifacts (#1838) (§5.7.1, §6.18, §6.20.2, §7.2, §7.4, §8.25, §10.4.2, §12.7.3, §14.13, §35.5.5–§35.5.6).
- A queue, fixed, dynamic or associative array of a packed struct typedef whose members are sized by a class value parameter, as a class property or as a method local named through the class's own specialization (`box#(W)::item_t q[$]`), keeps each element at the object's width and reads its members with the object's layout; `q[0].data` read one bit before. A struct typedef member named through the class's own specialization (`box#(W)::item_t inner`) is the class's own type, not the default specialization's (§7.2.1, §7.4, §8.25, §8.25.1, #1840)
- A class struct typedef whose member is another typedef of the class is laid out with the object's parameter values: a member write no longer cuts the property to the unbound width, nested member reads and writes land in the right bits, and `$bits` of the type in a method is the specialization's (§6.18, §7.2.1, §8.25, §20.6.2, #1841)
- A method local that is a packed array of a class typedef sized by a class value parameter (`item_t [1:0] la;`, `vec_t [3:0] lv;`) has the specialization's element width; `$bits(la)` read 6 where 14 and element member reads 0 (§7.4.1, §8.25)
- `%p` of a class method call that returns a packed struct sized by the class's parameters prints the struct's members from any scope, not one number. This covers a call through a handle, `this`, a chained handle, a static call through a specialization or a typedef of one, and a derived specialization (§21.2.1.7, §8.25, #1842).
- `%p` of a queue, fixed, dynamic or associative array of such a struct, and of a member select of a struct local (`v.inner`), prints each member at its specialized width. The `data` member printed one bit wide (§21.2.1.7, §8.25, §7.2.1, #1842).
- An object built in a method of another parameterized class (`box #(W + 1) b; b = new;` in `holder #(2)`, or `box #(7)` built in `box #(5)`) takes the specialization of its own `new`. Its methods sized parameter-dependent locals by the other class's parameters, so `$bits` of a local read 4 where 5 is right (§8.25, #1842).
- A package-qualified typedef (`pk::item_t`) keeps its package's members after a method declares a block-local typedef of the same name. It printed the local typedef's members with `%p` (§26.3, §6.18, #1842).
- `%p` of a class property that is a queue, fixed, dynamic or associative array of such a struct, of one of its elements (`pa[1]`), and of a member select of a struct property (`po.inner`) prints each member at the owning object's width, in a method, from module scope (`b.pq`, `b.po.inner`), through a handle chain and from another class. An element printed `data:'h1` where `'h1f` is right, and `b.po.inner` printed one number (§21.2.1.7, §8.25, #1842).
- An element of a multi-dimensional static array of a parameterized class, named through a specialization from outside the class (`p#(3)::SQ[2][1]`), reads and writes that specialization's array, where it read 0 and a write was lost; members of packed-struct elements, part-selects and compound assignments included. `$size`, `$left`, `$right`, `$low`, `$high`, `$dimensions` and `$unpacked_dimensions` of such an array answer for its shape, where they gave 32. A typedef of the specialization (`typedef p#(3) p3_t;`, `p3_t::SQ`) names the same array (§8.23, §8.25, §20.7, #1847).
- Two virtual interface types with the same parameter values name one specialization of a class however the values are written: a sized, based or signed literal (`.N(32'd4)` is `.N(4)`), a default that reads a type parameter (`W = $bits(T) + A`), and a real parameter given as a real, an integer or an exponent form, with its dependent default (`S = R * 2.0`) evaluated as a real. A real interface parameter's default is kept as a real (§6.20.2, §6.22.1, §25.9, #1843).
- A type named through a class specialization as the type argument of an `extends` clause (`class d extends holder#(box#(PX)::item_t, 4)`) binds the base class's type parameter to that type, where it kept its default `int`; an argument naming the derived class's own parameter (`extends h1#(box#(Q)::item_t)`) follows each specialization. A property of a type parameter bound to such a type, declared or inherited, has that type's member layout (`h.val.data` read x) and initial value (§8.13, §8.25, §8.25.1, #1844).
- An element of a static class array (one, two or more dimensions) holds a value of its element type: a write is fitted to the element's width and signedness, a two-state element drops x/z bits and a real rounds, so `SB[1][0] + ML` over a `static byte SB[2][2]` holding -3 and a 12-bit `ML` gives 509, not 253, and `SB[1][1]++` from 127 wraps to -128. This covers writes from static and instance methods, through the class name and a handle, output arguments, an inherited array, and elements typed by a class parameter (§6.11.1, §8.9, §8.25, §10.7, §11.8.1, #1846)
- A nonblocking assignment to an element of a static class array (`c::SB[0][1] <= -11`, or `SB[1][1] <= v` in a task of the class) writes the whole value; it kept one bit (§8.9, §10.4.2, #1846)
- A multi-dimensional static array of a parameterized class has each specialization's element width (`static logic signed [W-1:0] S[2][2]` of `p #(4)` held 8-bit cells) (§7.4.5, §8.25, #1846)
- A slice or with-range of a collection property reached through a handle (`p.payload[0:1]`, `o.q with [0 +: n]`) streams the object's elements; it streamed a single 0 since class collections moved into per-object slots (§7.5, §7.10, §11.4.14.4)
- Unpacking a stream into a dynamic array or queue through a with-range (`r.payload with [0 +: r.len]`) grows it only to the elements the remaining stream can fill and warns once, where a garbage length could make it allocate gigabytes (§11.4.14.3, §11.4.14.4)
- A 4-state member of a struct formal (`output read_t req` with a `logic` member) keeps its x and z bits while another suspended task has a same-named formal whose member is 2-state (`write_t req` with a `bit` member); the store took the other formal's type and turned `xz` into `00` (§6.11.2, §13.5, #1819)
- An element of an unpacked-array localparam read in a generate scope (`L[0]`) is the element again, not a bit of the array's packed whole, when the top module is found without `-s` (§6.20.2, §27)
- String and typedef-of-string fixes: string concatenations assigned to a task's `ref string` formal write through to caller storage (#1825); variables, parameters, package variables, instance variables, collections, process locals, subroutine formals, and function returns declared through typedef chains resolving to `string` behave as text (#1826, #1828); character selects `sa[i][j]` on string arrays (compiled loops, continuous assignments, associative arrays, child instances, array formals, typedef'd arrays) read signed bytes at 8-bit width (#1827); character selects on `string` struct members inside class properties/collections/nested structs and on `string`s reached through call-rooted member chains read bytes without re-evaluating the call (#1830); `string` declarations inside top-module generate blocks enter the string registry (#1831); and `string` ports join the string registry and retain their own signal unless bound directly to a registered string variable (#1832) (§6.16, §6.16.3, §6.18, §7.2, §7.4, §7.8, §11.4.12.2, §13.4, §13.5.2, §23.3.3, §27.5).
- Unpacked-struct, signedness, pattern, and class-array fixes: 2-D+ unpacked array members of structs held in class queues, dynamic arrays, and associative arrays read and store with bounds checking and declared-type conversion (#1801); array members and nested struct members of class-held struct elements keep their declared width, signedness, and two-state coercion (#1802); unwritten members of static fixed struct arrays read their declared type defaults and initializers (#1804); array query functions (`$size`, `$left`, `$right`, `$high`, `$low`, `$increment`, `$dimensions`, `$unpacked_dimensions`, `$bits`) on unpacked-array members of class struct array elements and static struct properties report the member's declared dimensions (#1805); assignment patterns written directly to fixed-array members of class-held structs spread over the member's elements (#1818); stores into subroutine-local struct members and block-local struct array members convert to declared width and signedness (#1819, #1820); pure `output` unpacked-struct formals and typedef-dimensioned struct return variables seed members with typed defaults and signedness (#1821); whole-struct call returns and `output` copy-backs into block-local structs preserve signedness (#1822); and assignment-pattern struct items that are calls, `pop_front()`/`pop_back()`, conditionals, or class properties evaluate once and distribute each member leaf (#1823) (§6.8, §6.11.1, §6.11.3, §7.2, §7.4.2, §7.4.5, §10.7, §10.9.1, §10.9.2, §13.4.1, §13.5, §20.7).
- Continuous assignments whose LHS is an unpacked array and RHS is a function returning an unpacked array (`assign arr = f();`) expand element write dependencies and copy the returned collection (#1834); `$countdrivers` (§20.14) reports real driver counts using flattened net drivers and retained combinational writer counts, and `$scope`/`$showscopes`/`$showvars`/`$list` (§21.2) emit live scope and variable listings (#1839); and `inout`/`output` virtual-interface formals of parameterized class methods copy back their interface binding onto class property actuals (`db#(virtual ifc)::get(c.vif)`) (#1848) (§10.3.2, §13.4.1, §13.5.2, §20.14, §21.2, §25.9).
- Chapter 6 data types: enum signedness/4-state/wide values and class scoping, 2-state select coercion and `shortreal` f32 rounding, automatic default lifetimes, `string` NUL stripping and `*toa`/`atoreal` parity, named `event` aliasing/GC and logical-operator legality, forward and interface-based typedefs, parameterized data types, user-defined nettypes (`nettype`), and `interconnect` nets (§6.3, §6.6.7, §6.6.8, §6.7, §6.12, §6.16–§6.19, §6.21, §6.22.1, §6.25, #1638, PR #1648, xezim-core#305).
- Chapter 7 §7.12 array manipulation methods (locator/reduction/ordering/`map` semantics, legality checks, short-circuiting, copy elimination) and extended bytecode, two-state VM, JIT, and AOT coverage for dotted collection methods, `$` indexing, dynamic `$size`, local fixed arrays, and `PackedMem` arrays (§7.11, §7.12, #1665, #1666, PR #1724).
- Chapter 8 §8.3–§8.27 & §8.30 classes: inheritance/visibility/override/abstract/interface-class/extern-method/parameterized-class legality checks, mixed `default` constructors, slot-indexed `ClassObject`, VTables, `VmRegStack`, specialization caching, O(1) `$cast`, handle recycling, shadowed bare-member compiled admission, and `std::weak_reference#(T)` (#1711, #1712, #1713, #1714, PR #1776, xezim-core#324, xezim-core#339).
- Constant functions now evaluate multi-dimensional unpacked-array local/return elements with bit/part-select writes (`f[snk][src][b] = ...`), unpacked-array formal index chains, size casts (`w'(expr)`), and whole-array parameter seed overrides (§13.4.3, §6.20.2, core#336).
- UPF retention strategies now hold retained registers frozen while their power domain is off (`force r = r;` on power-down and `release r;` on power-up), ignoring writes during power-down and keeping the retained value on power-up (IEEE 1801 §5.4, core#337).
- Class value parameter specializations now preserve signed/unsigned based literals and negative overrides, fold constant `extends` arguments before named placement, and evaluate expression actuals (`$clog2`, casts, operators) in the calling scope (§6.20.2, §8.25, #1798, #1799, #1800).
- Class struct, signedness, and NBA sibling fixes: packed-struct member signedness is preserved on class collections and call returns (#1803); NBAs to array members of static, queue, and module struct array elements infer full leaf width (#1806); struct formals assigned to class struct properties preserve unpacked-array members (#1807); NBAs of assignment patterns and whole structs update class struct properties and module structs read from class collections leaf by leaf (#1808, #1809); whole-struct NBAs between array elements in clocked loops run on the interpreter (#1810); static fixed struct arrays seed array-member leaf cells at startup with declared width, signedness, and two-state coercion (#1811); and stores into unpacked-struct class property members preserve declared signedness (#1812) (§6.11.1, §7.2, §7.4.5, §8.9, §10.4.2, §10.9.2).
- `foreach` sibling fixes: `foreach (t.tag[i])` no longer collides with a same-named `string` class property when `t.tag` is an unpacked struct member array (#1815, regression of #1794), supports `foreach` over string struct members and elements of string collections (#1813, #1814, #1816), and avoids confusing a variable-typed prefix with a class-property suffix (#1817) (§12.7.3, §6.16, §7.2).
- Compiled class method locals and formals declared via a type parameter bound to `string` or `real` keep their bound type (#1824); character selects on `string` class properties and string-collection elements (`h.s[i]`, `this.s[i]`, `this.q[0][1]`) read bytes at 8-bit width across interpreter and compiled methods (#1829); and `repeat (expr)` with a non-blocking body evaluates `expr` once instead of re-evaluating on every iteration (#1833) (§6.12, §6.16, §6.16.3, §8.25, §12.7.2).
- A packed struct named through a class specialization (`box#(PX)::item_t`) lays its members out as that specialization's struct: member writes and reads through a class property, a property or variable of a typedef of the type, a module or instance variable, an element of a packed array of the struct, a nested struct, a method local, a formal and a return value land in the right bits, and `randomize()` draws the property at its full width (§6.18, §7.2.1, §7.4.1, §8.25, §18.4).
- Packed dimensions written on a declaration whose type is a vector named through a class specialization (`box#(PX)::vec_t [3:0] v;`) make it a packed array of that specialization's vector: a module variable, a typedef, a property and a local are as wide as four of its elements and select them element by element (§7.4.1, §8.25).
- `$bits` of a type named through a class specialization in a constant expression (`localparam int B = $bits(box#(PX)::item_t);`, a declaration's range) is that specialization's width, with a module, package, literal or named argument; it read 0 (§20.6.2, §8.25).
- A port of an instance declared with a type named through a class specialization (`input box#(Q)::item_t x`) reads its arguments in the instance and has that specialization's width and member layout, and a package variable of such a type (`pbox#(P)::item_t pv;`) reads its arguments in the package, imported or not (§8.25, §23.2.2.3, §26.3).
- A member of an element of a fixed-array class property whose element type is an anonymous packed struct (`struct packed {..} arr [2];`, or a struct named through a class specialization) is written and read in that element's bits; member writes were lost and member reads gave 0 (§7.2, §7.4).
- An unsized fill (`'0`, `'1`) assigned in a method to a static packed-struct property takes the property's width; it stored one bit, so `C::st` read the fill alone and member writes through the class scope or a handle were lost (§5.7.1, §7.2.1, §8.9).
- An input formal of a packed struct type, named or through a class specialization, holds the actual converted to the struct's width, so `$bits` of the formal is the type's width (`'0` gave 1, a narrower actual its own width) (§7.2.1, §13.5, §20.6.2).
- A variable of an instance whose type is named through a specialization of a class its own module declares (`box#(Q)::item_t m;`) is sized and laid out by that class with the instance's arguments, also when another module declares a class of the same name, and so is a non-ANSI port declared with such a type (`input box#(Q)::item_t x;`); they were 32 bits (§8.25, §23.2.2.3, §23.10).
- A `string` written back through an `output`, `inout` or `ref` formal into a string local of a compiled class method keeps its whole text; it was cut to the length of the value the local held before the call (`[e]` for `a_rather_long_name`), and a formal typed by a typedef of `string` was not written back at all (§6.16, §13.5.2).
- An element of a static fixed-size array of unpacked structs, named bare or through `this.` in a method, is pushed into a queue with its members (`r.push_back(sarr[1])` pushed zeros), and a queue member of such an element (`sarr[1].q.push_back(v)`) keeps what is pushed (§7.10.2.2, §8.9).
- An assignment pattern or a function result assigned to a nested unpacked-struct member of a class property or of an element of a class collection (`arr[0].inner = '{a: 5, b: 6}`, `q[1].inner = mk(7)`, `b.one.inner = '{1, 2}`) stores every member; the members read 0 (§7.2.2, §10.9.2, §13.4.1).
- `$bits` of a class type, a typedef of a class, a class specialization or a type parameter bound to one is the size of the data members of an object of that class (inherited members included, statics excluded; class-handle and dynamically sized members count as null or empty), and `$bits` of a class handle is the size of the data members of the object it references, 0 for null. A class-typed type parameter read 1 and a handle 32. The reference simulator answers 64 for every class operand; xezim follows the LRM, which sizes a class as its bit stream (§20.6.2, §6.24.3, §11.4.14.1).
- An element of a multidimensional packed array of an enum (`f_t [3:0][1:0] wall; wall[i][j]`) is read and written as the whole enum, not one bit of it, as for the same array of a vector typedef or a packed struct (§7.4.1, §7.4.5, §6.19).
- A forward typedef of the design (`typedef fwd_t;`) is filled from a typedef in a `-y` or `-v` library file, also from a file that holds only typedefs, and takes the meaning the typedef has in its own file: its file's compilation unit comes with it, and its names are read through the unit-scope imports before it there. The fill never happened, so the forward typedef stayed unresolved (§6.18, §3.12.1, §26.3).
- `$bits` of an associative array or a collection of collections (`int aa[int]`, `int qa[2][$]`), a design variable, a class property or a row of one, is the size of the elements it holds when it is called, 0 when empty; an associative array read one element. The reference simulator answers the element width for an associative array and 0 for a collection of collections; xezim follows the LRM (§20.6.2).
- A class handle in a streaming concatenation streams the data members of its object, base class members first, a handle member as its own object and a null handle as nothing, and a stream into a class handle unpacks into its members; the handle value itself was streamed (§11.4.14.1, §11.4.14.3).
- `$bits` of a bare property in a compiled method is the property's size; a design variable of the same name was read instead (§8.5, §20.6.2).
- An associative array in a streaming concatenation streams its entries in index order and a collection of collections its elements row by row, and a stream unpacked into one writes an associative array's present entries and resizes the first dynamic row to take the stream, leaving the later dynamic rows empty; both streamed as zeros and unpacking changed nothing. The reference simulator keeps the later rows' old elements; xezim follows the LRM (§11.4.14.1, §11.4.14.3, §11.4.14.4).
- A compiled class method reads a value parameter of its parameterized class, not a compilation-unit, package or module variable or module localparam of the same name; the statement naming it runs on the interpreter as the rest of the class scope does (§8.25, §23.9).
- In a compiled class method, a constant-index select chain on a member array (`G[1][0]`, `H[1][0][1]`, a part select of an element, an inherited member, a read-modify-write) reads and writes the member, not a same-named module, package or localparam array (§7.4.5, §8.25, §23.9).
- A multi-dimensional static array of a class (`static int S[2][2]`) is one shared store of elements of its declared type: element reads and writes in static and instance methods, through `Cls::S`, a handle and an inherited name, `foreach`, `$size` and a nested-pattern initializer now work; elaboration kept only the first dimension, so each element select was a bit select and writes from module scope were lost (§7.4.5, §8.9, §10.9.1).
- A select chain on a packed class property in a method (`PK[1][0]`, `P3[2][1][3]`) reads the property, not a same-named module variable (§7.4.1, §8.4, §23.9).
- A write through a select chain on a packed class property in a method (`PK[0][7] = 1`, `PK[1][3:0] = 9`, a read-modify-write, a nonblocking write) stores into the property; with a same-named module variable it stored into that variable (§7.4.1, §8.4, §23.9).
- A member of a packed-struct element of a multi-dimensional static class array (`SP[1][1].b`) reads and writes the element's bits; it read 0, and beside a same-named module array a member write landed in that array (§7.2.1, §7.4.5, §8.9, §23.9).
- A multi-dimensional static class array sized by a class value parameter (`static int SQ[N][2]`) has each specialization's shape; its elements read 0 (§7.4.5, §8.9, §8.25).
- Toggle coverage (`--code-coverage=toggle`) now reports per-bit simulated time at logic `1` (`"t1"`) and at `x`/`z` (`"tx"`) alongside `"sim_time"` for SAIF T0/T1 power estimation, and lists child instance input and inout ports in each instance scope and design unit (#1795, #1796).
- Constant functions returning unpacked-array typedefs or 2-D packed-array typedefs and `parameter`/`localparam` declarations whose unpacked dimensions come from a `typedef` now evaluate all elements instead of collapsing to 0 (§13.4.3, §6.20.2, core#336).
- `foreach (h.s[i])` over a scalar `string` class property reached through a handle, handle chain, element of a handle collection, inherited property, or class scope (`C::st`) iterates character indices `0 .. len-1` both synchronously and when the body suspends (§12.7.3, §6.16, #1794, reported by git-hevangel).
- Class properties declared through a `typedef` of `string` (module, package, class-local, chained, or collection typedef) or typed by a class type parameter bound to `string` are recognized as strings across `%s`, relational/equality operators, `%p`, character selects, `foreach`, and compiled methods (§6.16, §6.18, §8.25, §21.2.1.7, #1793, reported by git-hevangel).
- Character selects `ms[i]` on module-level `string` variables in compiled loops, `always_comb`, clocked blocks, and hierarchical references emit byte reads (`GetC`) at 8-bit width instead of single-bit selects (§6.16, §6.16.3, #1792, reported by git-hevangel).
- Nonblocking assignments of a whole struct to an element of a class property's fixed array or static fixed array of structs (`arr[3] <= q[0]`, `ssc[1] <= sd`) freeze LHS indices, evaluate source leaves at scheduling time, and update every member in the NBA region (§10.4.2, §7.2.2, #1791, reported by git-hevangel).
- `push_back`, `push_front`, and `insert` of an element of a static class fixed array of structs copy every member from the declaring class's static store key instead of pushing zeros (§7.10.2, §8.9, #1790, reported by git-hevangel).
- Whole-struct blocking assignments into an element of a class property's fixed array of structs copy unpacked-array members element by element and unpack call/value results across all leaves (§7.2.2, §7.6, #1789, reported by git-hevangel).
- Class header value parameters declared with a data type (`bit F = 0`, `bit [3:0] V`, `bit signed [3:0] S`, `byte B`, `int unsigned U`) convert their defaults and overrides to the declared width, two-state/four-state value set, and signing (§6.20.2, §8.25, #1788, reported by git-hevangel).
- Procedural timing control fixes: partially unknown multi-bit delays (`#(4'b010x)`) evaluate to zero delay (§9.4.1); synthetic packed-struct member and bit-select event aliases initialize from the base signal's initial value rather than `'x` (§9.4.2, §6.8); computed event expressions (`always @(x & 0)`) trigger only when the expression result changes (§9.4.2); `@(p.get_status())`, `@(stream.size())`, and `@($bits(stream))` wait for value changes (§9.4.2); `iff` guards apply to class property and class event waits (§9.4.2.3); `@*` excludes intra-assignment event identifiers (§9.4.2.2); negative or X/Z `repeat(n)` intra-assignment counts execute immediately without OOM and nonblocking intra-assignment event controls freeze LHS array indices (§9.4.5, §10.4.2, #1717, reported by Thomasb81).
- Un-skipped 6 already-passing Chapter 8 LRM known-gap assertions in `tests/lrm/ch08_classes.rs` (§8.8, §8.17, §8.25, §8.26.6, #1714) and `T|9.4.2e|sab_cnt=1` in `tests/lrm/ch09_processes.rs` (§9.4.2, #1717).
- Single-pass lockstep fork-write diffing and O(changed) sibling/baseline synchronization replace full-frame baseline rescans on fork-child wakeups (#1778).
- A backslash before a line end inside a quoted or triple-quoted string literal is ignored, together with the line end (LF or CRLF), instead of keeping a newline and printing an unknown-escape note (§5.9, #1741, contributed by ds54e).
- A later line of a string literal continued with a backslash, or of a triple-quoted string, stays string text: a macro use or directive in it is no longer expanded, and a continued string in a macro body drops the escaped line end as well. `` `__LINE__ `` on a line joined to the one before (a continued string or a macro's multi-line arguments) gives its own line number (§5.9, §22.5.1, §22.13, #1741, reported by ds54e).
- Plaintext source between `` `pragma protect begin `` and `` `pragma protect end `` is compiled instead of being skipped, and a bare `` `pragma protect end `` no longer closes a `begin_protected` envelope (§34.2, #1742, contributed by ds54e).
- `begin_protected` and `end_protected` are recognized after other comma-separated expressions of a `protect` pragma, such as `` `pragma protect encoding = (...), begin_protected `` or `` `pragma protect end_protected, reset `` (§22.11, §34.3, #1742, reported by ds54e).
- `T::type_id::create()` and other registry methods called through a class type parameter run in the specialization the parameter is bound to, also when it is bound to a typedef of a specialization, instead of returning null or skipping the method body (§8.23, §8.25, #1737, contributed by akashlevy).
- A static method called through a class type parameter bound to a typedef of a specialization (`SEQ_T::kind()` with `SEQ_T = byte_seq`) runs in that specialization instead of returning 0 (§8.25, #1737, reported by akashlevy).
- In a method, a class-qualified reference to an inherited instance property (`storage::depth`) reads the current object's property as declared in the named class, instead of reading 0 (§8.23, #1739, contributed by akashlevy).
- The same class-qualified property can be written (`=`, `+=`, `++`), selected (`storage::arr[1]`), have a member read (`storage::s.f`) or have a method called (`storage::obj.get()`); before, those wrote nothing or read 0 (§8.23, #1739, reported by akashlevy).
- A type named through a class specialization whose argument, class default or typedef dimension names a design constant (`box#(PX)::item_t` with `PX` a module localparam, a header parameter, a package or `$unit` constant) is as wide on a design-cache hit, from a `--compile -o` artifact and in a module-body declaration as on a fresh run; the constant read as 0 there (§6.20.2, §8.25, #1755, reported by git-hevangel).
- A class typedef declared as another typedef of the class (`typedef item_t alias_t;`, with or without packed dimensions) is as wide through a specialization as the typedef it names; `box#(6)::alias_t` was 5 bits where `box#(6)::item_t` is 10 (§6.18, §8.25, #1768, reported by git-hevangel).
- A type named through a specialization in a module instance reads its arguments in that instance (`box#(Q)::item_t` with the instance's `Q`), and a module constant named like a class parameter is the module's; every instance had the same wrong width (§6.20.2, §8.25, §23.10, #1769, reported by git-hevangel).
- A class property, a module variable and a typedef whose type is named through a specialization (`box#(PX)::item_t prop;`, `typedef box#(PX)::item_t t9;`) are as wide as that specialization's typedef, not the default specialization's (§6.18, §8.25, #1770, reported by git-hevangel).
- An element of a class property's fixed, queue, dynamic or associative array of unpacked structs (`arr[k]`, `this.q[2]`, `h.aa["k"]`, a nested struct member of one) keeps its members when it is pushed into a struct queue with `push_back`, `push_front` or `insert`, when a conditional selects it (`arr[k] = c ? q[2] : q[3]`), and when such a nested member is copied as a whole; these copies read zeros on the interpreter. A conditional pushed into a struct queue (`q.push_back(c ? a[1] : a[2])`) copies the selected structure at module scope too, and a whole-struct copy into a class fixed-array element copies the struct's array members (§7.2.2, §7.10.2, §11.4.11, #1772, reported by git-hevangel).
- A `string` member of an unpacked struct held in a class property (`h.p.name`, `this.p.name`, a bare `p.name` in a method; static, inherited, package-typed, nested or typed by a class type parameter) is text: `%s` prints its characters instead of the 128-character padded cell, a concatenation joins text, `<`/`>` compare text, `$swrite` and bare `$display` arguments print text, and `p.name[i]` reads a character (§6.16, §7.2, §21.2.1.7, #1766, reported by git-hevangel).
- A compiled class method copies a class property of unpacked struct type as a whole (`dst = src; total += dst.a;`), including a static, inherited, package- or class-typedef-typed or type-parameter-typed one, and the elements of fixed, queue, dynamic and associative arrays of structs; the copy was lowered to one heap slot and moved nothing, so the next statement read the old members (§7.2.2, §8.5, §10.4.1, #1763, reported by git-hevangel).
- A `string` local of a compiled class method keeps its whole text in a statement that runs on the interpreter when another subroutine declares a non-string local of the same name: `aa.first(id)`/`aa.next(id)` no longer cut each key to the previous key's length, which could make `next()` return the same entry forever (UVM 1.1 `uvm_report_server::summarize()`) (§6.16, §7.9.4, §7.9.5, #1757, reported by Dragon-Git).
- A module, interface or program adopted from a `-y`/`-v` library file keeps a package type whose name another package also declares: its ports and variables took a 32-bit fallback, or the name was reported as undeclared, while the same module as an ordinary source file was right. This covers imports in the module and imports at the top of the library file (§3.12.1, §23.3.2, §26.3, #1779, reported by kulun-xring, contributed by kevinku0101).
- An element of a packed array of enums or packed structs has the element's type in the assignment check: reading `board[i]` of a `flavor_t [3:0] board` into a `flavor_t` is no longer rejected, while writing a plain value or another enum's member into the element, a concatenation into an enum, and a missing member of a packed struct array element are now rejected (§6.19.3, §7.2, §7.4.4, §11.4.12, #1775, reported by Ganesh-TNL).
- A struct typedef of the compilation unit whose member is a compilation-unit enum keeps the member's enum type in the assignment check (§6.18, §6.19.3, #1775, reported by Ganesh-TNL).
- A plain value assigned to a whole packed array of enums no longer stops the run as a value outside the enum (§7.4.1, §6.19.3, #1775, reported by Ganesh-TNL).
- A member of a struct-typed class value parameter or class `localparam` reads its value (`C#()::Cfg.Member`, the bare `Cfg.Member` in a method, `this.`/`super.`, typedef and package spellings, nested structs, unions and parameter arrays); it read 0 or an unrelated object's property. An assignment-pattern specialization argument (`C#('{Member: 55})`) is evaluated under the parameter's type, and a based-literal argument keeps its base (§8.25, §7.2, §10.9.2, #1704, contributed by Ganesh-TNL).
- Packed struct and union typedefs of a class whose members name other typedefs of the class (or an ancestor via `extends`, including aliases, packed arrays, vector typedefs and anonymous nested structs) inline those member types at simulator startup so `$bits` and member offsets follow the executing specialization (§6.18, §7.2.1, §8.25, #1753, reported by git-hevangel).
- Value specialization arguments of a class-scoped type reference written inside a class method (`box#(W)::item_t`, `box#(V * 2)::item_t`) evaluate parameters and class constants of the executing class hierarchy in the method's scope instead of against the target class's defaults (§8.25, §8.25.1, §6.20.2, #1754, reported by git-hevangel).
- Member selects on queue, fixed-size array and dynamic-array locals whose element is a packed struct typedef of a parameterized or constant-bearing class specialize the declared type under the executing object's parameters (memoized per class/typedef/specialization/instance state) instead of sizing against the design-wide parameter table (§7.2.1, §7.4, §8.25, #1756, reported by git-hevangel).
- Parenthesized boolean expressions in `` `ifdef ``, `` `ifndef `` and `` `elsif `` (`!`, `&&`, `||`, `->`, `<->`, nested parentheses and trailing comments) evaluate and select the active branch without leaking tokens into preprocessed output (§22.6, #1758, reported by rpjayaraman).
- Elaboration rejects reads, writes and event controls targeting interface signals omitted from a module port's `modport` while preserving access to interface parameters, localparams, typedefs and enum literals (§25.5.4, #1759, reported by rpjayaraman).
- Non-ANSI module headers whose explicit port expressions alias two external ports onto one internal `inout` net (`module bridge(.plus(w), .minus(w)); inout [15:0] w;`) are accepted and bridge bidirectional drivers (§23.2.2.1, xezim-core#316, reported by akashlevy).
- A wildcard package import inside one module no longer shadows a compilation-unit enum literal in sibling modules that do not import that package (§26.3, §6.19, xezim-core#318, reported by akashlevy).
- Passing an unknown supply path to UPF `supply_on`, `supply_partial_on` or `supply_off` emits `$error` naming the function, path and known supply nets without printing a `Supply ... applied` line, so `--error-exit` fails the run (IEEE 1801 Annex G, xezim-core#326, reported by chuanseng-ng).
- SDF names with backslash escapes (`g\.u\[0\]\.b`) are unescaped under `(DIVIDER .)` as well as `(DIVIDER /)`, so IOPATH and INTERCONNECT entries annotate escaped gate-level instance names (IEEE 1497, xezim-core#330, reported by chuanseng-ng).
- `$stop` (and `vpi_control(vpiStop)`) ends a batch run with `Simulation stopped at time N ($stop called)` and exit status 1 instead of printing `$finish called` and exiting 0 (§20.2, #1735, reported by akashlevy).
- Two `always_comb` blocks that each start with default assignments and read each other's outputs settle without hitting the settle limit when their outputs end unchanged on a re-pass; genuine combinational oscillators still report non-convergence (§9.2.2.2, #1736, reported by akashlevy).
- Calling a function whose local packed struct shares a name with the top-level module restores `struct_members` on return, so hierarchical paths rooted at that module keep resolving after the call (§23.6, #1745, contributed by Silimate).
- Package-qualified and class-static fixed arrays resolve with their declared bounds in subroutines, and a collection equality whose operand has a function-call receiver (`get_holder().q == expected`) evaluates the receiver once (§7.6, §11.3.2, §11.4.5, #1747, contributed by Silimate).
- Selecting an element of a one-element packed array (`logic [0:0][63:0]`) in a function formal or local returns the whole element rather than a single bit, bounds-checks lane indices before bit-offset scaling, and preserves caller selects when evaluating actuals (§7.4.1, §11.5.1, #1749, contributed by Silimate).
- `uvm_hdl_check_path` recognizes declared 1-D, 2-D and N-D unpacked arrays while still rejecting missing paths and out-of-range words (§7.4, #1751, contributed by Silimate).
- Procedural `static` variable initializers that call a function or `new` are hoisted to run once before any `initial` or `always` procedure starts, leaving only `process::self()` inline (§6.21, #1760, contributed by rpjayaraman).
- `solve a before len` propagates variable ordering to auxiliary quotient/remainder/carry variables created for `%` and `/` constraints so `a` keeps its ordered marginal distribution (§18.5.9, #1762, contributed by rpjayaraman).
- `%p` and `%0p` of a packed struct local, formal or class property whose members are sized by a class value parameter or constant render the assignment-pattern members at the executing specialization's widths (§21.2.1.7, §8.25, §6.18, #1764, reported by git-hevangel).
- `vpi_put_value` and `vpi_put_value_array` refuse parameters and localparams with `vpiError` and leave their values alone, however the handle was obtained: the parameter itself, an element, sub-array or bit select, a member of a structure parameter, or a parameter of a package, interface, generate block or specify block (§37.28, §38.34, §38.35, #1730, contributed by ds54e).
- `vpi_put_value` with `vpiInertialDelay`, `vpiTransportDelay` or `vpiPureTransportDelay` schedules the put after the delay in `time_p` instead of writing at once. Each delay mode removes the pending puts §38.34 names. With `vpiReturnEvent` the call returns a `vpiSchedEvent` handle that `vpi_get(vpiScheduled)` queries and `vpiCancelEvent` cancels. Zero-delay puts mature in the current time step's Active region, and pending puts survive a checkpoint (§4.4.2.3, §4.4.2.9, §38.34, #1732, contributed by ds54e).
- Time literals and `$time`, `$stime` and `$realtime` in a package, compilation-unit or class subroutine use the declaring scope's time unit in every statement and expression position (`while`, `do`-`while` and `wait` conditions, `for` headers, `repeat` counts, `case` expressions and items, assignment patterns, replication and the rest), and so do the initializers of package and compilation-unit variables and parameters, of class properties and parameters, and argument defaults; a `while ($realtime < target)` in a package task called from a module with a finer unit no longer exits at once (§3.14.2.3, §5.8, §13.5.3, §20.3, #1689, reported by ds54e).
- `$typename($time)` and `$bits($time)` see `$time` itself in a package, class or compilation-unit subroutine and in a module's net declaration assignment, so `$typename` gives `time` instead of `logic` (§20.6.1, §20.6.2, #1689, reported by ds54e).
- `%t` of a scoped `$time` inside parentheses, arithmetic or `?:` in a package, class or compilation-unit subroutine is displayed from the declaring scope's unit, like a bare `$time` (§3.14.2.3, §20.4.3, #1689, reported by ds54e).
- A delay inside an immediate assertion's action block or a `randcase` arm is scaled from its scope's time unit, so `#5` there in a `1ns` module of a design with a `1ps` precision waits 5 ns, not 5 ps (§3.14.2.3, §16.3, §18.16).
- A row of a multidimensional associative array (`m[k]` of `int m[int][int]`) assigned whole now copies every entry, from it or into it: `a = m[k]`, a declaration initialiser, an actual, `return m[k];`, `q.push_back(m[k])`, `m[k] = a`, `m[j] = m[k]`, and the rows of a nested pattern `'{1: '{2: 3}}`, at module, class and subroutine scope and for every index type (§7.8.6, §7.9.9, §10.9.2, #1709, reported by philipaxer).
- A `string` member of an unpacked struct keeps its whole text wherever the struct lives: the member of an array, queue or dynamic-array element, of a class property, of a local or formal, a non-blocking write, a copy, a struct passed or returned by value, and a struct declared inside a procedural block (its member leaves live in the name-keyed signal copy, which the other stores do not reach); a text longer than 128 characters used to keep only its last 128 (§6.16, §7.2, #1653, reported by git-hevangel).
- A child module's continuous assignment that copies another unpacked array onto an output port of a resolved nettype array (`assign o = r;`) now drives each element of the parent's net, which resolves it with its other drivers; the copy was kept whole and every element resolved with no driver. A whole-array driver in the top module (`assign d = r;`, a slice `assign d = rr[1:2];`, or a pattern `assign d = '{…};`) now does the same: each element resolves its own driver, cloning the per-element fold the lazy path already performed (§6.6.7, §7.6, #1655, reported by ds54e).
- A `final` procedure of a generate block or module instance has the block's scope: its locals are the block's own (one per iteration and one per instance) and `%m` names the block; its block label is kept, so `%m` names it and `disable` of it leaves the block (§9.2.3, §9.6.2, §27.6, #1651, reported by Ganesh-TNL).
- A procedure's local read or written through its block label (`blk.k`) inside a generate block, from the procedure itself or from the block's other procedures, also in module instances, reaches the local; it read `x`. A rooted name into a generate block that holds only procedures (`tb.g[0].blk.k`) is no longer rejected (§9.3.4, §23.6, §27.6, #1651, reported by Ganesh-TNL).
- A static local of a process block stays static when the statement declaring it runs on the interpreter beside compiled locals: a loop body block's `int acc;` in an `always` block was created afresh at every iteration (§6.21, #1649, reported by Ganesh-TNL).
- An integral `0 ** negative` is now `'x`, and the power operator classifies its base and exponent at their full widths: a wide base whose low 64 bits are 0 or 1, a wide signed -1, an unsigned all-ones 64-bit base, and exponents wider than 64 bits follow Table 11-4. Odd exponents above 4096 keep their parity (§11.4.3, §11.8.1, #1725, contributed by ds54e).
- A power takes the signedness of its base alone, so `(-2) ** 2'd3` is -8 rather than 4294967288. A non-negative exponent counts all of its bits, so `2 ** (128'd1 << 64)` is 0 (§11.4.3, §11.8.1, #1725, reported by ds54e).
- A constant power in a continuous or combinational assignment folds by the power operator rules: `assign w = 0 ** -1;` is x and `(-1) ** -3` is -1. Before, the u32 fold gave 0 and 1 (§11.4.3, #1725, reported by ds54e).
- A parameter typed by a module typedef (`typedef logic signed [63:0] s64_t; localparam s64_t M = -1;`) keeps its type's width and sign where another parameter reads it. Such parameters read it as a 32-bit unsigned 4294967295 (§6.20.2, #1725, reported by ds54e).
- A member of a struct-typed parameter (`S.a` of a `logic signed [63:0]`, `longint` or `int` member) is a constant of the member's own signed type, in package, header, body and instance-bound parameters (§6.20.2, §7.2.1, #1725, reported by ds54e).
- A bit, part or indexed part select of a 2-state variable (`bit [15:0] v; v[7:0] = 1 / 0;`) stores x and z bits as 0, as a whole-variable write does (§6.11.2, §10.7, #1725, reported by ds54e).
- A variable declared in an `initial`, `always` or `final` block keeps its own width, signedness and type while a suspended task in another process has a local or formal of the same name; before, writes to it, the copy-back of an `output` or `inout` argument included, were fitted to the task variable's type (a `longint` received through an `output` read back as 1) (§6.21, §13.5.1, #1727, reported by shabbarvejlani)
- Same-named locals of two initial blocks of one `program`, or of two instances of a program, are separate variables, and a program block's local no longer takes the type of a same-named task local (§6.21, §24.3, #1727)
- A `ref`, `output` or `inout` queue formal bound to a row of a subroutine-local collection of collections (`a[1]` of `int a[2][$]`) keeps the callee's writes; the row, and the rest of the caller's local, were released when the callee returned (§13.5.2, #1721, reported by philipaxer).
- A `ref`, `output` or `inout` queue formal bound to a row of a dynamic array of queues that was never written, or to a missing entry of an associative array of queues, binds to that row and creates it, instead of a copy (§7.8.7, §13.5.2, #1721).
- A queue member of an unpacked struct (`s.q`) passed to a `ref`, `output` or `inout` queue formal binds to the member in a block-local or subroutine-local struct and in a struct class property (§7.2, §13.5.2, #1721).
- `arr[i] = new(args)` on an element of a dynamic array of a class declared first with `typedef class C;` constructs the element; it was taken for the row `new[n]` of an array of arrays, left the element `null`, and with a long name as the first argument allocated without bound. A forward-declared class is now the same type as a class declared once in every typedef lookup, including a forward declaration inside a class body for a nested class (§6.18, §7.5.1, §8.7, #1722, reported by git-hevangel).
- A VPI object model built on a design-cache hit has the definitions of the `-v`/`-y` library files elaboration adopted: `vpi_get(vpiType)` of an `enum` or `struct` variable declared in a library module answers `vpiEnumVar`/`vpiStructVar` as on a miss, not `vpiReg`, with its file and line; `--dump-merged-sv` on a hit appends the same library files as a miss (§37.17, #1723, reported by git-hevangel)
- The VPI object model reads a genvar as a signed integer, so a generate loop counting down to 0 (`g >= 0; g--`) has the scopes elaboration made instead of 10,000 (§27.4, #1723)
- A `shortreal` parameter or localparam holds the binary32 rounding of its value: a default, a named, positional or `defparam` override, a `-g` default, an element of an unpacked array parameter, a constant function's `localparam` and a class constant, and every constant computed from one (§6.12, §6.20.2, #1687).
- An instance resolves a bare type name in its own definition's scope: a typedef or type parameter of the module that instantiates it no longer replaces a `$unit` typedef of the same name in its parameters, signals and statements (§3.12.1, §6.18, §23.2, #1687).
- A DPI-C import with an unpacked-structure (or structure-array) formal passes the members of any actual: an element of a fixed, dynamic, queue or 2-D array, a member of an element, an assignment pattern, a typed pattern, a structure-returning call, a conditional, a class property. An `output` or `inout` formal copies back to the selected element. Before, only a plain variable or a dotted member passed its values; every other actual passed zeros and was not written back. Each copy evaluates the actual's selectors once (§35.5.6, §35.6.1, §35.6.2, H.7.8, #1688, reported by ds54e).
- A conditional with an unknown predicate takes structure operands that are typed patterns (`rec_t'{...}`), generate-block paths (`$root.top.gen[1].rec`) or members of structure-returning calls (`mk().inner`). These operands used to stop the run with `Cannot resolve conditional aggregate storage`. A queue select `q[$]` in such an operand names the last element; it read 0 (§7.10.1, §11.4.11, #1688, reported by ds54e).
- A conditional actual of an unpacked-structure function or method formal (`f(c ? a : b)`) passes the selected operand; every member read 0 (§11.4.11, §13.5, #1688, reported by ds54e).
- Copying a structure into a class property keeps the elements of a member array with a negative bound (`int n[-1:1]`); `n[-1]` was dropped (§7.4.2, #1688, reported by ds54e).
- An unparenthesized sequence repetition (`[*n]`, `[=n]`, `[->n]`, `[*]`) applies to the whole expression before it: `a == b [*2] |-> c` checks `(a == b) [*2]`. It no longer repeats `b` alone, which also left an unknown `$sva_rep_*` task in the comparison. `p ##1 q [*2]` still repeats `q`, and `x [+]` parses (§16.9.2, A.2.10, #1692).
- In a sequence or property, the conditional, implication and equivalence operators bind tighter than `##`, a repetition and the other sequence operators: `a ##1 x ? b : c` is `a ##1 (x ? b : c)` and `a -> b ##1 c` is `(a -> b) ##1 c` (§11.3.2, §16.9, A.2.10, #1692).
- A sequence operand can be `expr dist { ... }`, checked as `inside` the listed values; a repetition may follow it (§16.14.2, A.2.10, #1692).
- A covergroup transition item with an operator before its repetition, `1 => 1 + 1 [*3] => 3`, repeats the whole value (§19.5.2, #1692).
- A store to a member wider than 32 bits of an indexed packed-struct element (`arr[k].addr = 64'h1234_5678_9abc_def0` with a run-time `k`) keeps all its bits; compiled code kept only the low 32 (§7.2.1, §10.7, #1699)
- `%f`, `%e` and `%g` print a NaN's sign bit as C does: `0.0/0.0` is `-nan` on
  x86 (and `nan` on Arm, where that NaN has no sign), `-(0.0/0.0)` is `nan`;
  it was always `nan` (§21.2.1.1, #1701).
- `$sscanf` and `$fscanf` read `%t` (and `%T`) fields: the number is rounded to the `$timeformat` precision in its units and scaled to the calling scope's time unit, so `$sscanf("10.345", "%t", t)` under `` `timescale 1ns/100ps `` and `$timeformat(-3, 2, " ms", 10)` gives `10350000.0`; before, the scan stopped at `%t` and returned 0 (§21.3.4.3, §20.4.3, #1694, contributed by ds54e).
- `$q_exam` code 5 measures the longest wait of the jobs still queued at the time of the query; it used to repeat the value taken at the last `$q_remove` (§20.15.5, #1700, contributed by ds54e).
- `%0Nf`, `%0Ne` and `%0Ng` pad an infinity or a NaN with spaces as C does (`[     inf]`), not with zeros (`[00000inf]`) (§21.2.1.1, #1701, contributed by ds54e).
- `$ferror(fd, str)` reports the error of the most recent operation on `fd` (a failed `$fopen` through `fd` 0, a write to a read-only file, a read from a write-only file, a closed descriptor) with the C library's description, and returns 0 and clears `str` after a successful one; it always returned 0 with `"No error"`. A failed read no longer sets the end-of-file flag (§21.3.1, §21.3.7, §21.3.8, #1705, contributed by ds54e).
- `covergroup` `sample()` binds named arguments (`.c(6)`) and omitted positional arguments (`g.sample(, 5, )`) to the `with function sample` formals, filling omitted ones from their defaults; they were bound by position as 0 (§19.8.1, §13.5.3, §13.5.4, #1707, contributed by ds54e).
- Unpacked structures and unions follow §7.2–§7.3:
  - member defaults no longer override declaration initializers, and they reach nested, 3-D and array-member shapes;
  - 2-state members of mixed packed structures drop x/z in locals;
  - an unpacked union starts at its first member's default, and structures inside one share their common initial sequence;
  - tagged unions get `$clog2` tag widths and tag bits in packed unions, work in nonblocking, array-element and return contexts, read members at their own width and sign, and print with `%p`;
  - illegal structure and union declarations are rejected: packed dimensions on an unpacked structure, `void` or `rand` members, mismatched hard packed-union members, unpacked-union nets, and direct writes to tagged-union members (§7.2, §7.3, #1661, contributed by Thomasb81).
- Arrays follow §7.4–§7.7:
  - nonexistent elements of 2-state multi-dimensional arrays read 0, and X/Z-index writes to 3-D arrays are ignored;
  - `assign b = a` copies 2-D and larger unpacked arrays;
  - mixed fixed and dynamic shapes (`int m[2][][3]`) work in modules, submodules and classes;
  - `new[n](src)` evaluates its source once, takes descending, pattern, concatenation, function and slice sources, and reports a negative or X size instead of hanging;
  - a dynamic array of the wrong size assigned to a fixed array is a run-time error;
  - fixed-array formals keep their bounds and direction;
  - packed dimensions on non-packed typedefs, zero-size unpacked dimensions, variable or reversed slices, arithmetic on unpacked arrays and illegal `new[]` targets are rejected (§7.4, §7.5, §7.6, §7.7, #1662, contributed by Thomasb81).
- Associative arrays and queues follow §7.8–§7.10:
  - wildcard keys are unsigned and normalized;
  - 64-bit keys of `2**63` or more iterate in `foreach`, and signed wide keys sort numerically;
  - unpacked-structure keys work;
  - X/Z keys never match, and 2-state elements drop x/z;
  - a `default:` is evaluated once and replaced by a new literal;
  - empty pops return the element type's default;
  - bounded queues nested in associative arrays keep their bound;
  - a `ref` formal bound to a queue element follows that element across `push_front`, shifts and pops;
  - illegal index types and wildcard-array methods are rejected (§7.8, §7.9, §7.10, #1663, contributed by Thomasb81).
- The array query functions return `'x` for missing, zero or X dimensions and for scalar operands. They answer for associative arrays, `string`, slices, `type(...)` operands and mixed fixed and dynamic arrays, and reject calls that §20.7.1 forbids (§7.11, §20.7, #1664, contributed by Thomasb81).
- 2-D and N-D arrays kept in packed memory (from 100,000 cells, or from the `XEZIM_PACKED_MEM_MIN_CELLS` floor) read and write correctly in compiled blocks, hold a `force`, wake `@(m[i][j])`, and appear in VCD/FST dumps at their element width (§7.4.2, §9.4.2, §10.6.2, §21.7.2.1, #1662).
- After a queue element is bound to a `ref` formal, later pops of that queue no longer keep the removed values and their objects alive (§7.10.3, #1663).
- Warn when the `with` expression of a cross bin names something other than
  its crossed items, the covergroup's arguments and constants, such as the
  variable a coverpoint samples; no value tuple that depends on it is
  selected (§19.5, §19.6.1.2, #1690, contributed by chuanseng-ng).
- Fold `inside` over constant operands in constant expressions, so a cross
  bin's `with (cx inside {...})` selects its bin tuples and
  `if (W inside {...})` is a valid generate condition (§11.2.1, §11.4.13,
  §19.6.1.2, §27.5, #1690).
- Reject a member that the class of a handle does not declare, even where the
  code never runs (`if (0) c.nope();`). Built-in methods and classes whose base
  chain is not fully visible or is parameterized are not checked
  (§8.4, §8.6, #1697, contributed by chuanseng-ng).
- Warn when an instance of a module, interface or program leaves a port out
  of its connection list. `.p()`, an empty positional slot, `.*` and an
  omitted input with a default are not reported
  (§23.3.2, aionhw/xezim-core#313, contributed by chuanseng-ng).
- Under `` `default_nettype none ``, an ANSI port that gives no net or
  variable kind (`input clk`, `input logic rst_n`, `logic x`) gets a warning
  and becomes a `wire` instead of failing to parse. Non-ANSI ports without a
  net declaration and implicit nets are still errors
  (§6.10, §22.8, §23.2.2.3, #1658, contributed by Thomasb81).
- Repeat parser warnings on a run that reuses the design cache; they used to
  appear only on the run that filled it (§22.8, §23.2.2.3, #1658).
- The warning for a failed `randomize()` lists the unsatisfiable
  constraint blocks in source order; the order varied between builds
  (§18.6.3).
- Reclaim metadata and dense storage under deleted associative rows, and
  trace class associative keys using the instantiated key type
  (§7.8.5, §7.9.2, §8.7, #1667).

- Return typed defaults for invalid multidimensional array reads, report
  truncation from associative traversal, and preserve X/Z, full width, and
  nested row iterators in array reductions (§7.4.6, §7.9.8, §7.12.3).

- Release discarded queue and dynamic-array elements, expression-local array
  locator results, and private collection metadata when their lifetime ends
  (§6.21, §7.5.1, §7.10.2, §7.12.1, §8.7, #1667).

- Keep named process-block locals distinct across eagerly elaborated generate
  scopes, and preserve `foreach` indices across timing controls
  (§6.21, §12.7.3, §27.4, #1651).

- Copy dynamic rows passed to a fixed-array input and preserve suspension in
  `foreach` over a selected row (§7.4.5, §12.7.3, §13.5.1, #1646).

- Size operands of enum casts in constant functions to the enum's base width
  (§6.19.4, §6.24.1, #1636).
- Resolve undelayed whole-array drivers of user-defined nettypes per element
  when elaborating a child lazily (§6.6.7, §7.6, #1655).

- Share class-scoped and handle-based storage for members of static collection
  elements (§7.8, §7.10, §8.9, §8.23, #1685).
- Dispatch class methods on indexed handles instead of treating them as string
  methods (§6.16.6, §8.6, #1639).
- Resolve generated continuous-assignment delay expressions in their declaring
  scopes and schedule delayed member, part-select, and concatenation writes
  (§10.3.3, §23.9, §27.4–§27.5, #1656, #1657).
- Match SDF interconnect sources that select a bit of a packed vector port
  (§32.4.4, #1650).

- Preserve the minus sign on negative zero (`-0.0`) in `%g` / `%G` formatting
  and `string.realtoa()` (§6.16.15, §21.2.1.1, §21.3.3).
- Preserve the sign of zero in unary minus on `real`, `shortreal`, and
  `realtime` values (§6.12, §11.4.3).
- Round VPI-forced `shortreal` values to binary32 (§6.12, §38.34).
- Accept signed exponents in bare real delays on blocking and nonblocking
  assignments (§5.7.2, §9.4.5).
- Bounded unpacked structure-array input and output ports register typed
  member signals so `real`, `shortreal`, integral, and four-state member
  updates propagate across module boundaries (§7.2.2, §7.4.2, §7.6,
  §23.3.3.2, #NNNN).
- Preserve defining package and class qualifiers for nested typedefs in
  `$typename()` (§20.6.1).
- Reject `vpiStringVal` deposits and forces on `real`, `shortreal`, and
  `realtime` variables and real-typed nets with `vpiError` (§6.12, §38.34).
- Real coverpoint bin arrays (`bins b[]` and `bins b[N]`) partition ranges by
  `real_interval` and count hits across interval boundaries, and real cross
  `intersect` selectors match overlapping real bins (§19.5.1, §19.6.1, §19.7.1,
  §19.11.1, #NNNN).
- Accept an instance a bind adds as the scope argument of an
  assertion-control or dump task called from a process or subroutine of a
  sub-instance; it was reported as an undeclared identifier
  (§23.11, §20.12, §21.7.1.2, #721).
- Reject a variable driven through output ports by instances in generate
  blocks (loop iterations, or a generate branch beside a module-level
  instance) as having multiple continuous drivers, as two explicit
  instances already were (§6.5, §23.3.3, §27.4, aionhw/xezim-core#306).
- Reject a pass or fail action of a deferred assertion (`assert #0`,
  `assert final`, and the `assume` and `cover` forms) that is not a single
  subroutine call (§16.4, aionhw/xezim-core#309).
- Preserve full packed offsets in native slice reads and case-arm masking,
  and restore dynamic dependency masks with their controller state
  (§11.5.1, §12.5, Annex D.9).
- Validate drive and charge strength syntax and retain gate, pull, and UDP
  strengths through elaboration. Resolve wired nets and supply drivers using
  their declared strengths (§6.7, §6.6.3, §6.6.6, §28.12, Clause 29, #1638).
- Detect overlapping drivers on unresolved net bits and reject connections
  to bidirectional switches (§6.6.2, #1638).
- Diagnose more procedural net writes without mistaking a block-local variable
  for an outer net. Check variable declaration initializers against continuous
  drivers (§6.5, §10.4, #1638).

- Packed-struct input ports preserve their member layout when connected to
  packed vector elements (§7.2.1, §23.3.3, #1645).
- Nonblocking assignments between overlapping unpacked array slices sample
  the source elements before updating the destination (§7.4.6, §10.4.2, #1644).
- Diagnose constructor syntax used as a call argument (§8.7, #1643).
- `$itor` preserves the operand's width and signedness and rounds real
  arguments consistently during elaboration and simulation (§6.12, §20.5,
  #1641).
- Compiled `foreach` comparisons preserve the element width of collections
  accessed through other objects (§11.8.1, §12.7.3, #1640).

- Apply the active `default_nettype` to each definition, including implicit
  nets in instances, bound connections and primitive terminals. Diagnose
  invalid directives and expose the definition's default through VPI
  (§6.10, §22.8, §23.2.2, #1635).
- Accept implicit-logic `var` declarations with unpacked dimensions, initialize
  chandle members and two-state enum aliases correctly, and use exact rounding
  for constant integral casts. Static scalar local initializers execute once
  (§6.8, §6.12, §6.19, §6.21, §6.24, #1638).
- Bounded queues retain their capacity in class specializations, local
  declarations and struct members. Inserting into a full queue drops the
  highest-index element, and an input expression can read the queue before
  the insertion changes it (§7.10.5, §8.25, §13.5.1).
- Delayed blocking copies of unpacked structs preserve nested dynamic arrays,
  queues and associative arrays, including their keys and lengths, when
  copying whole values, fixed arrays, slices or queue elements (§7.2.1,
  §7.6, §9.4.5).
- Overlapping unpacked-struct array slices retain the original field values,
  and copies between a queue and a descending fixed array follow the latter's
  declared order (§7.4.6, §7.6, §7.10).
- Delayed struct-array assignments evaluate a computed row index once and
  sample queue lengths and element fields before suspending (§7.6, §9.4.5).
- Specialized static associative arrays use their concrete key type, and
  dimension queries report the fixed array's specialized bounds (§7.8, §8.25,
  §20.7).
- Type aliases in a derived class preserve the declaring specialization of
  their inherited packed target (§6.18, §8.25).
- Direct copies preserve unpacked-struct fields across fixed class arrays,
  multidimensional class rows and module arrays (§7.6, §8.4).
- Delayed blocking array assignments sample fields reached through a computed
  class handle and evaluate the receiver once (§7.6, §9.4.5).
- Fixed static array initializers can copy another array of the same
  specialization (§7.6, §8.25).
- Inherited packed typedef widths and field layouts use local parameters of
  the declaring specialization (§6.18, §8.25).
- A pending event at the maximum simulation timestamp still honors an earlier
  `--max-time` cap.
- Assignment patterns copy unpacked-struct array properties field by field,
  including into multidimensional class properties. Delayed blocking
  assignments sample those fields before the delay (§7.6, §9.4.5, §10.9.1,
  #1553, #1554).
- Runtime SDF annotation delays complex drivers of zero-delay specify paths
  and rejects pulses shorter than the annotated delay (§30.7, §32.9, #1630, #1631).
- Library modules retain their source timescales and contribute to the
  simulation precision (§3.14, §22.7, #1632).
- The public VPI header declares the coverage control operation codes and the
  DPI guide documents their support status (§40.5.3, #1619).
- A run that `--max-time` stops reports the cap as its end time, and `final`
  blocks see it, instead of the time of the last event that ran (#1633).
- Static tasks can call automatic functions and class methods repeatedly,
  with each call initializing its own locals (§6.21, §8.6, #1629).
- Nonblocking assignments copy unpacked structs through parenthesized
  source expressions (§10.4.2, #1627).
- `cg.option.<name>` reads and writes the options of a covergroup declared in
  a class, inside the class and through a handle (§19.7, §19.4, #1625).
- Input-port substitution distinguishes escaped names containing dots from
  hierarchical references with the same spelling (§5.6.1, §23.6, PR #727).
- Queue and array slices reached through object properties preserve their
  elements and evaluate the receiver once (§7.4.6, §7.10.1, #1540).
- An unconnected interface port reports the instance and port at elaboration
  (§25.3, #1541).
- Ambiguous wildcard imports name their candidate packages and the scope.
  Procedurally assigned untyped ANSI output ports explain their implicit net
  kind (§26.3, §23.2.2.3, #1542, #1543).
- Covergroup options set from constructor arguments preserve their values,
  including string names and comments (§19.7, #1617).
- Bound inputs connected through an indexed interface modport follow signal
  changes in the source interface (§23.11, §25.5, #1602).
- Recursive calls to a static function share its output formal storage
  (§13.4.2, PR #1621).
- Collection slices evaluate their bounds once when assigned or returned
  (§7.4.6, PR #1624).
- Compiled packed stores ignore out-of-range indices and clip part-selects to
  their own dimension (§7.4.6, §11.5.1, #1534).
- Packed declarations can use `$bits` of an earlier local. Parameter overrides
  can use `$bits` of concatenated untyped ANSI ports (§20.6.2, #1535, #1537).
- Packed struct members reached through indexed generate scopes can be read
  and written (§23.6, §27.4, #1536).
- Modules found through `-y` and `-v` can use typedefs, enum members, and
  constants declared at the top of their own file (§3.12.1, #1538).

- Event controls on an indexed class object's property follow changes to the
  selected object and its property value (§9.4.2, #1472).
- Nested assignment patterns preserve element values and row sizes in dynamic
  arrays and queues of queues (§10.9.1, #1531).

- Wide products use hard bounds when a conflicting soft constraint is
  discarded (§18.5.14).

- SDF back-annotation matches individual specify paths, selects rise/fall
  and transition values, and preserves separate interconnect delays. Scoped
  annotations resolve relative paths, slash dividers, and wildcard instances
  (§32, #1607–#1611, #1615).
- Module path delays survive design-cache builds and apply to outputs driven
  directly by sequential UDPs (§30.5, #1607, #1614).
- `$clog2` reads the full operand in port bounds and at run time (§20.8.1,
  #1606). UDP transitions accept binary wildcard endpoints (§29, #1612).
- Extracted clocks use their own root's precision in multi-root designs, and
  `timescale` expands text macros before reading its time unit and precision
  (§3.14, §22.7, #1613, #1616).

- Time-zero changes on collapsed nets and tied input ports reach their
  event and combinational readers (§10.3, §23.3.3, #1532).
- Runtime SystemVerilog declaration initializers execute before time zero
  (§6.8, #1533).

- Nested braces in unpacked array concatenations contribute one packed or
  string element. Outer array and queue operands still contribute their
  elements (§10.10.3, #1544).

- Timed `always @*` blocks wait on inferred inputs, and event-headed
  `always` blocks with unguarded events arm before time-zero procedural
  writes (#1539, #1545).

- Class-scoped task calls keep their receiver during waits, and writes to
  selected packed members update the owning class array element (#1570, #1569).
- Delayed continuous assignments drive each net in an unpacked array (#1584).
- A compilation-unit parameter keeps precedence over an unimported package
  enum member when elaborating bounds and generate conditions (#1591).
- Collection literals use their declared element type, and factory-created
  objects retain their class specialization inside module instances
  (#1581, #1582, #1583).

- A cross's `iff` no longer gates the implicit coverpoint of a crossed
  variable, and that coverpoint takes one hit per `sample()` however many
  crosses name it (§19.6, #1603).
- Real-valued `inside` constraints and weighted `dist` ranges retain
  fractional bounds during randomization (§18.5.3, #1485).
- `$typename` of a packed vector declared through a typedef lists the outer
  dimensions before the typedef's own dimensions (§20.6.1, #1312).
- Parenthesized unpacked array rows retain their shape, and their
  side-effecting selectors run once (§7.6, §11.3.2, §11.4.2, #1552, #1555).
- `%p` formats selected rows of class arrays and queues in declared order
  (§21.2.1.7, #1562).
- Nested two-state members of packed structs read X and Z as zero
  (§7.2.1, #1560).
- Continuous assignments read negative packed-array element labels with
  their declared sign (§7.4.5, #1568).
- An unpacked struct field can hold a virtual interface and use it to
  read or write the connected interface's array (§25.9, §7.6, #1311).
- Packed-member and unpacked-array member selects with unknown (`x`/`z`) or
  out-of-range indices discard writes (including frozen nonblocking assignment
  indices) and read `x` or `0` at the member's width and signedness (§7.2.1,
  §7.4.6, §10.4.2, §11.5.1, #1561).
- Bit-selects and constant or indexed part-selects on elements of packed-array
  members inside packed or unpacked structs read and update their selected
  element bits (§7.2.1, §7.4.1, §11.5.1, #1564).
- Bit-select and part-select reads and writes on packed members of
  class-property arrays, queues, dynamic arrays, and associative arrays resolve
  through the owning element (§7.2.1, §8.4, §11.5.1, #1569, #1574).
- Queue and array slices of unpacked structs, including class properties
  initialized from assignment patterns and function returns, copy elements
  member-wise and preserve overlapping source ranges (§7.2, §7.4.6, §7.10.1,
  #1540).
- Parameterized class static collections and fixed-size arrays isolate per
  specialization, materialize on pre-instantiation scoped reads and writes, and
  preserve parameter-dependent element widths. Fixed static arrays accept
  unpacked concatenation initializers (§8.9, §8.25, §10.10).
- Fixed-size array class property assignment patterns evaluate their items in
  the declared element type context (§10.9.1).
- Inherited and parameterized class-scoped packed typedefs and packed structs
  retain their declaring-scope widths and field offsets across properties,
  arrays, queues, method formals (`output`/`inout`/`ref`), and specialized scope
  declarations, including when the base parameters come from an expression in
  the extends clause (§6.18, §8.13, §8.25, §13.5.1).
- A class object's queue, dynamic, associative and fixed array properties, and the collections inside its struct properties, are stored with the object and released with it. A shallow copy (`b = new a`) owns its own nested rows, so a `delete` or write through the copy no longer reached the source's rows (`int v[][int][string]`, `st.d[0]`); `$bits` and streaming of an associative member of a struct property (`$bits(o.st.aa)`) use its entries; and a compiled method whose return type is a type parameter bound to `string` returns the whole string, not its last four bytes (§7.2, §7.8, §7.10, §8.12, §8.25, §11.4.14, §20.6.2, #1714, contributed by Thomasb81)
- An assignment-pattern index key over an unpacked array is rejected when it is duplicated (`'{0: 1, 0: 2, ...}` — "Same index is specified more than once") or is not a constant expression (`'{k: v, ...}` for a runtime variable `k` — "Array pattern key should be constant expression"). Both were silently accepted before; a parameter, localparam or typedef `row_t:` type key stays legal (§10.9.1, §10.9.2, #1874)
- A `begin`/`fork` block that declares the same variable twice (`int x = 1; int x = 2;`) is now rejected under the default strict checks ("x already declared in this block", §3.13); the second declaration was silently accepted in a block while it was already an error in a subroutine body (§3.13, §9.3.1, #1716)
- A named block label that collides with a sibling block of the same label, or with any name already visible in its enclosing scope (a module variable, an outer block, a subroutine…), is rejected with "'X' already exists; must not be redefined as a named block". A block-local variable shadowing an enclosing *variable* stays legal; only labelled-block collisions are errors (§3.13, §9.3.1, #1716)
- A task may not reference one of its `ref` formal arguments inside a `fork..join_any` or `fork..join_none` block, since the spawned process can outlive the call frame and leave the reference dangling; it is rejected ("ref formal … cannot be used within a fork-join_any or fork_join_none block", §9.3.2). A plain `fork..join` and any use outside a fork stay legal. A subroutine that declares a `ref` formal must be explicitly `automatic`; a static one is rejected, as the reference does (#1716)

**Performance**

- Skip allocation in the multidimensional associative lookup for ordinary
  single-index reads (§7.8.1, #1778).

- Pending delayed updates (path, wire, gate and continuous-assignment delays) keep a count per net and a bound on the earliest due time, so scheduling, cancelling and the check for a due update no longer scan every pending update of the design while none of the net's is pending or none is due. A 20,000-cell gate-level netlist with SDF IOPATH and INTERCONNECT delays and new inputs every cycle runs in 3.5x fewer instructions; `[PROF] delayed_queue_visits` counts the pending updates examined (§10.3.3, §28.16, §30.4, #1871)
- The AST continuous-assignment evaluator (`eval_ast_comb_entry`) no longer calls `Instant::now()` on every evaluation when profiling is off: the two per-eval timers are gated behind `profile_timing`, so a non-`XEZIM_PROFILE_TIMING` run stops paying the clock reads on the AST fallback path. The CA and always-block counters (`[PROF] settle_ca/…settle_ab`) still accumulate under profiling; only the timing capture is skipped otherwise (§10.3.3, #1871 Part 2.3)
- A strength-resolved net's folded `$__sres*` continuous-assignment RHS no longer allocates a fresh resolved-driver vector on every evaluation of its drivers: `eval_strength_drivers` now fills a reusable buffer that lives on the simulator, and the `%v` display path reads through the same buffer instead of deep-cloning the stored driver expressions every print, so a strength/`$__wres`-heavy netlist stops paying two heap allocations per strength-net settle (§10.3.3, §28.12, #1871 Part 2.3)
- Applying a wire/gate net delay no longer materializes a fresh `Expression` AST for every `PlainLink` continuous assignment: the driver-discovery loop reads a `PlainLink`'s net name directly instead of going through `lhs_expr()`'s Ident allocation plus an `lvalue_nets` traversal, so a delay-heavy netlist (where most CAs are plain `assign bus = driver;` links) skips an allocation and a tree walk per link (§10.3.3, #1871 Part 2.4)
- The §28.16 vector net-delay lowering no longer dispatches all W per-bit `net$netbit{i}` continuous-assign AST stages on every driver toggle: `build_comb_entries` recognizes the exact synthesized `net$netdrv >> i` stage pattern (strict guards cover the full width lsb-first with one consistent rise/fall/turn-off triplet) and fuses it into a single `CombItem::NetDelay` node that is dispatched once and schedules the changed netbit signals through the same whole-signal inertive `schedule_delayed_transition` path the stages used — per-bit transition delays and the sub-delay pulse filter are preserved by construction, and a design with W netbits now touches 1 comb entry instead of W+1 per toggle. A non-matching shape falls back to the unchanged per-bit path (§10.3.3, §28.16, #1871 Part 2.2)
- An initial block that enables a task holding the timed stimulus loop — the `run()` shape of a clocked testbench — now compiles to a process FSM by default instead of running on the AST interpreter, which paid per-write name resolution for every stimulus assignment: the admission counts a delay-only stimulus task the block calls (the task form of the free-running delay loop), a `for (int i = ...)` whose body suspends takes the register-backed loop path in FSM mode, and `void'($value$plusargs(...))` — a parenthesized system call — is recognized as a system-task fallback. The compiled-path baseline of the #1920 benchmark (a task-driven clocked probe) drops from 19.8 to 5.3 µs per iteration, with identical tallies (§9.2.2.1, §9.4.2, §12.7.1, #1920)
- A process-FSM wake no longer clones its whole register frame in and out of the register stack when a base window is parked there: `push_vec_frame` exchanges buffers with the FSM's register vec — the displaced window rides in that vec and returns at the pop — and the edge-block and fast-delay interpreter paths restore the window length they resized in place. On the same #1920 benchmark the clone traffic (two 941-register copies per wake plus chunk juggling) was most of the run (§9.4.2)
- A bare immediate `assert`/`assume`/`cover` — no action blocks — now lowers
  to bytecode instead of demoting its whole statement to the AST interpreter:
  the predicate compiles to a register and a dedicated opcode keeps the
  per-site pass/fail tally and, on failure, prints the default `$error`
  report inside the statement's named-block scope, exactly as the interpreter
  did; a package function whose body holds one now compiles and inlines into
  its callers. On the #1920 benchmark the asserting regions drop to the
  baseline's cost — assert/assume/cover 114.9 → 5.5 µs per iteration,
  comb+assert 201.3 → 10.5, fn+assert 25.0 → 14.0 — with identical tallies
  (§16.3, §16.5, §20.12, #1920)

- The procedural assignment path no longer runs the virtual-interface binding probes, or the pre-memo name probes of every bare name, in a design that cannot use them: `try_bind_virtual_iface` and `bind_vif_member` answer before their declared-type lookup and the frame / heap alias scans when the design declares no interface, and `resolve_hier_name` answers from its per-node memo ahead of the renamed-local and package-ambiguity probes when no dynamic-array frame is live and the leaf cannot be an ambiguous package name — a two-bits-per-name filter over that set, built once at construction, rejects the leaf without hashing it. Removes 2.2–2.5% of the instructions of a plain single-clock driver / DUT loop, measured over 200k iterations (§25.9, §26.3)
- A read of one member of an unpacked struct that is an element of an array or queue (`garr[1].m0`, `gq[2].m0`), a method-local variable (`l.m0`) or a class property (`p.m0`) no longer copies or lists the whole struct type on each execution: its cost no longer grows with the number of members (exponents 0.63, 0.63, 0.80 and 0.84 down to 0.10, 0.10, 0.00 and 0.00 between 16 and 1,024 members) (§7.2, §7.4, §11.4.11, #1845)
- The string-operand checks added to every assignment and `?:` operand read a struct member's declared type in place, and scan a method's locals only when a class property of the name exists: a member read of a 1,024-member struct no longer copies the struct type (exponents about 0.7 down to 0.1 or less) (§6.16, §7.2, #1845)
- Conditional assignments whose operands are members of an unpacked struct (`x = c ? g.m0 : g.m1;`, `x = c ? garr[1].m0 : garr[2].m0;`) borrow declared types through `flat_path_walk`, `flat_path_type_ref`, `flat_path_has_unpacked_dims`, `p_elem_type_ref`, `struct_copy_target_ref` and `get_expr_type_name` instead of cloning the whole enclosing struct type per execution (§11.4.11, §7.2, §7.4.5, #1765, reported by git-hevangel).
- `sync_table_to_hashmap` skips the 64 preallocated table backing cells of dynamic arrays and queues, so starting a VCD/FST dump no longer pins a design-scope queue's `SignalMap` element run at index 0 or degrades `pop_front` from O(1) to O(depth); the issue's 40-round depth-2500 VCD drain drops from 117 s to 1.67 s, matching the no-dump baseline (§7.10.2, §21.7, #1647, reported by Ganesh-TNL).
- A combinational cycle is now broken after every cycle that feeds it and before every entry it feeds, at an entry a change can enter it through, so a reader of the cycle's driver no longer runs once on the driver's previous value where an order without that run exists; the settled values and the order of acyclic logic are unchanged (§4.4, §4.7, #1728, reported by davekeeshan; test contributed by davekeeshan).
- A concurrent assertion site with nothing to do costs a comparison per time slot: the Preponed samples of the assertions are refreshed in place, once per sampled cell, a site whose scalar clocks have not moved is passed over without evaluating them, and a `disable iff` guard of signal reads keeps its result while none of its signals moves; 400 handshake checkers over 2,000 ps run in 63 % fewer instructions, and an idle site costs 161 instead of 712 instructions per picosecond (§16.5, §16.5.1, §16.12, #1654, reported by git-hevangel).
- `XEZIM_PROFILE_TIMING=1` prints the work of the assertion edge pass: `[PROF] sva_site_visits=… sva_event_evals=… sva_guard_evals=…` (#1654, reported by git-hevangel).
- An `always` block whose static block locals keep a value from one activation to the next compiles: each local lives in a register loaded from the variable after its declaration and written back where the block ends, instead of the whole block running on the AST interpreter, and a static local that a void function's `output` argument writes before any read is a plain temporary also after other declarations and calls. The issue's checker region runs in 77% fewer instructions (§6.21, §13.5.1, #1649, reported by Ganesh-TNL).
- The VPI object model no longer copies the parameter tables (every package parameter) into each instance and generate scope, and finds the elements of an instance array and the scopes of a generate construct it cannot evaluate through indexes instead of scanning every instance and signal name: with a package of 4,000 parameters the first model query at 6,400 instances costs 13.0 G instructions instead of 113.0 G, and with an instance array in each of 25,600 instances 9.6 G instead of 146.0 G (§37.17, #1723, reported by git-hevangel)
- A `for` loop whose variable starts at a run-time value (`for (int i = job_q[0].addr[2:0]; i < 8; i++)`) stays compiled when its body writes a part of a subroutine local, increments or decrements a variable, or stores to an element or a packed-struct member of a queue or dynamic array; the whole loop used to run in the interpreter. The issue's capture loop in the style of a memory model (queue of packed structs, byte merges through `tmp[(i*8)+:8]`) runs its hot region in about half the instructions (§7.5, §7.10, §11.4.2, §11.5.1, §12.7.1, #1699)
- Increment and decrement statements in module processes (`q[0].cnt--`, `k++` on a task local) compile as the blocking assignments they stand for instead of running in the interpreter (§11.4.2, #1699)
- A part-select store with a signed run-time base into a subroutine local (`tmp[(i*8)+:8] = v` with `int i`) compiles; it writes only the bits inside the local, as before (§11.5.1, #1699)
- Blocking stores to an element of a queue or dynamic array, or to a member of a packed-struct element (`q[i] = v`, `q[i].m = v`), compile; the store itself still follows the interpreter's rules for growth at `size()` and ignored writes (§7.5, §7.10, #1699)
- Associative arrays live in typed ordered tables, with logarithmic lookup and `first`/`next` and a constant-time `num()`; a string-keyed lookup loop takes 54% fewer instructions. Packed memory also holds 2-D, N-D and wide arrays, and `XEZIM_PACKED_MEM_MIN_CELLS` lowers its 100,000-cell floor (§7.4, §7.5, §7.8, §7.10, #1662, #1663, contributed by Thomasb81).
- Whole-array, slice and row continuous assignments lower to bulk copies (§7.6, §10.3, #1662, contributed by Thomasb81).
- The post-elaboration value checks keep one parameter table per distinct
  parameterization of a definition, not one copy per instance (#721).
- Long runs no longer grow memory with the number of objects, calls and
  forks they have executed: the class-object table drops the pages whose
  objects were all reclaimed (about 11 bytes per `new` before), key lookups
  of call-local and object-owned associative arrays are no longer memoized
  per name (about 127 bytes per call), and an emptied scheduler time slot
  releases the event buffer of a busy step (§7.8, §8.7, §9.3.2, #1667).
- Store sparse collection elements in ordered per-collection buckets. Prefix
  lookups visit matching rows directly, and checkpoint files retain their
  existing layout (§7.8, #1667).

- Trace class-owned collections only when their owners are reachable. Exclude
  declared scalar keys and values and scheduler identifiers from class roots
  (§7.8, §8.7, #1667).

- Reclaim class and automatic collection storage by owner, including
  metadata-only rows and solver records. Discard mailbox patterns with their
  messages or cancelled producers (§6.21, §8.7, §15.4, #1667).

- Trace dense collections without treating positional indices as class handles,
  and release dead objects' dense storage without formatting element keys
  (§8.7, #1667).

- Compile dotted collection method calls using the owning object's handle,
  including through another object's property or a method argument
  (§7.10, §8.10, #1666).
- Skip unchanged scalar assertion clocks and avoid evaluating read-only
  `disable iff` guards while there are no assertion attempts to cancel
  (§16.12, #1654).

- Dispatch lowered clocked blocks through the two-state arena after native
  dispatch, and update the live event-waiter index as signals enter or leave it.
- Class instantiation and startup skip redundant property-initializer sorting,
  duplicate parameter-map cloning, and unused static collection copies; packed
  property width lookups hit the cache without cloning parameter maps or values.

- Packed declaration selects look up instance parameters by name, avoiding
  repeated scans of the design-wide parameter table (§23.10, #1563).
- Unrolled constant packed-member stores compile for two-state and mixed
  containers using `DropXz` in the bytecode VM and native backends,
  eliminating interpreter fallbacks (§6.11.2, #1598).
- Declared packed-struct member resolution caches layouts once per declaration
  root using shared handles, and packed member updates splice bits in place
  instead of cloning full layout vectors or looping bit by bit.

- Edge fanouts use compact entries and event waiters allocate wide-value
  storage only when needed.

- Delay loops with a delayed nonblocking assignment compile their surrounding
  code and retain the assignment's scheduling semantics (§9.4.5, #1327).
- Bytecode queue pops call the collection runtime directly for known module
  queues (§7.10.2, #1210).
- A procedural write that changes no signal skips the active-force scan
  when all force dependencies are known (§10.6.2, #1335).
- Experimental `XEZIM_ARMED_EDGE_MASKS=1` lets a write to a shared bus
  skip arming clocked blocks that only read unaffected slices.
- Experimental switches for the two-state mux evaluator
  (`XEZIM_TS_MUX_STREAM`), the injected worklist bitmap
  (`XEZIM_SETTLE_POP_WORD`), and partial-range write masks
  (`XEZIM_TS_RANGE_DELTA`).
- Experimental `XEZIM_CTL_MUX=1` skips a compiled continuous mux body when
  its known selector picks data already present in its output slice.
- Experimental `XEZIM_ARMED_EDGE_BATCH=1` checks groups of armed blocks at
  dense clock fanouts and queues only the blocks that need to run.
- The interpreter skips reference resolution for numeric literals and
  unary and binary operators while resolving any referenced operands normally.
- The interpreter reaches logical short-circuit evaluation sooner, skips class
  collection lookups in class-free designs and reuses the name buffer for
  indexed nonblocking writes.
- Interpreted addition and subtraction use a shorter path for plain integer
  reads paired with known literals, preserving width, signedness and X/Z
  behavior. Identifier lookup uses a first-byte filter for special names.
- Interpreted comparisons reuse task-frame type lookups and skip width
  queries for plain reads compared with known integer literals.
- A compiled class method writes a member of an unpacked struct property (`p.a = e`) without leaving compiled code, about 40% fewer instructions on a loop of such writes (#1714, contributed by Thomasb81)

**Command line**

- `--tee` keeps the transcript of a run that terminates its own process
  group (`kill(0, SIGTERM)` from a VPI routine): the drain helper is forked
  with the terminal signals blocked and never unblocks them, where a group
  termination could kill it in the window between `fork()` and its signal
  ignores taking effect, leaving the log empty (§21.2, #1950).

- `--compile -o` without a DPI or VPI library or C file no longer keeps
  each net driver's own value in the image; `--vpi-net-drivers` asks for it.
  That staging is a signal and an assignment more per net driver (24% of the
  elaborated design on a 27,000-instance test) and matters only when a
  library loaded with the image deposits on driven nets with
  `vpi_put_value`. A compile that names a library or C file, and a direct
  run, stage as before (§38.34, #721, #1382).
- `--verilog-2005-initializers` schedules module variable declaration
  assignments in `.v` inputs as time-zero procedures (#1545).

* A `-v`/`-y` library file is preprocessed with the command-line defines
  (`+define+`, `-D`) only, as in the reference simulator, so library files no
  longer see source-file macros unless `--carry-src-macros` is given.
  `--carry-lib-macros` also keeps a library file's macros defined for the
  library files read after it, which was the default in 0.11.7. A library
  file that uses such a macro gets a note naming the switch (§22.5.1, §3.12.1,
  aionhw/xezim-core#279).

**Maintenance**

* The memory trace (`XEZIM_OOM_TRACE`) counts memory with xezim's own
  allocator wrapper: every record carries the live heap, its peak and the
  volume allocated, and the phase and definition summaries are exact and
  need no system call. `XEZIM_OOM_TRACE_SITES=1` samples which functions
  and call stacks of xezim hold the heap, written at the end of each
  expansion pass, at each new peak and at finish or failure. A failed run
  now gets its summaries, and a failed identifier check records what the
  name is known as elsewhere, as counts (docs/DEBUGGING.md, #721).
* The largest sources are split into modules by pure moves, so every file
  can be read on GitHub: core `elaborate.rs` (2.9 MB) into `src/elaborate/`,
  the parser's `parse/items.rs`, and the simulator's `bytecode.rs`,
  `simulator.rs`, `rand_csp.rs`, `expressions.rs`, `statements.rs`,
  `assignments.rs` and `processes.rs`. Public paths, behavior and the cache
  formats are unchanged (#961, raised by philipaxer).
* The memory trace (`XEZIM_OOM_TRACE`) adds records that can be shared whole
  from a redacted run: the job's memory limit and usage, the constructs that
  made bind directives elaborate the design twice, time and memory growth per
  phase and for the 40 heaviest definitions, `` `include `` file-access
  counts, and the step and message class of a failure. Lexing and parsing of
  text preprocessed earlier is labeled `parse source`, no longer `preprocess`
  (docs/DEBUGGING.md, #721).

### 0.11.7 — lower elaboration memory, faster event waits and queues, DPI C sources and memory files, array and real-number correctness (November 2026)

Large designs elaborate in much less memory: compilation-unit declarations,
prepared module bodies, declared types, constraint blocks and scope paths are
shared or released instead of copied per instance, and the parser holds
8-byte tokens (#721, core #190). A process parked on an event control over
signals is examined only when one of them is written, and queue operations at
the front no longer cost time in proportion to the queue's length. C and C++
DPI sources can be named among the design files, `$readmem*` and `$writemem*`
handle associative and multidimensional arrays, and `--wave-suppress`
excludes signals from the dumps. Most of the correctness work, on unpacked
arrays and assignment patterns, `real` and `shortreal` values, simulation time
above 2^53 ticks, port connections and IEEE 1800-2023 conformance, comes from
contributor reports and patches.

**Correctness**

* `.*` connects a port to an implicit net that a port connection of another
  instance in the same scope declares, whether that instance comes before or
  after it; a `.*` name that no connection declares is still an error, and
  under `` `default_nettype none `` no connection declares one (§23.3.2.4,
  §6.10, #1405, contributed by akashlevy).

* An element of an unpacked array answers `vpi_handle(vpiLeftRange, h)` and
  `vpiRightRange` with the range of its own packed type (`[31:0]` for
  `top.ids[0]` of `logic [31:0] ids [4]`), and the record `vpi_chk_error`
  fills has an empty `file` string instead of NULL, so cocotb no longer
  crashes when it writes a Python list to an unpacked-array port (§38.11,
  §38.3, #1406, contributed by akashlevy).

* A task that calls itself, or tasks that call each other, in one time step
  without waiting is reported as a zero-delay loop, with the process and its
  source, and ends the run with a failing status; it overflowed the native
  stack. The check stops the run at `XEZIM_STALL_LIMIT` nested calls (default
  100,000) or when the native stack is down to its reserve, and the report
  names the setting to raise for a deep finite recursion, `XEZIM_STACK_MB` or
  `XEZIM_STALL_LIMIT`, where `0` turns the nesting count off (§4.4, §9.2,
  #1408, contributed by akashlevy).

* `$readmemh` and `$readmemb` load, and `$writememh` and `$writememb` write,
  an associative array with an integral index type: each file address is a
  key, start and finish addresses apply in either direction, keys up to 128
  bits keep their values, keys already present and not loaded are kept, and a
  dump writes the existing elements in index order. A string-indexed array is
  still rejected (§21.4, §21.5, #1409, contributed by akashlevy).

* `$readmem*` and `$writemem*` load and write a multidimensional unpacked
  array, or the subarray a partial index leaves (`ram[1]`), in row-major
  order: the rightmost dimension varies fastest and each dimension runs from
  its low index to its high one. Start, finish and `@` addresses count
  elements in that order (§21.4.3, §21.5, #1410, contributed by akashlevy).

* A DPI import that no `--dpi-lib` library defines binds to a function the
  process already has loaded, such as `getenv` or `abs` of the C library;
  calling a name found nowhere is still a fatal error (§35.5.1, #1411,
  contributed by akashlevy).

* The input actual of a module- or package-scope task or function whose formal
  is sized by a parameter (`input logic [W-1:0] v`) is evaluated at the
  formal's width, and the operands of `&&`, `||`, `->` and `<->` stay
  self-determined under a context width: `(a << 1) || 1'b0` for `logic [7:0]
  a = 8'h80` is 0, not 1 (§13.5, §11.6.1, #1412, contributed by akashlevy).

* A parenless enumeration method (`p.name`, `p.last`) of a class property, a
  property reached through a handle or `this`, an array element or a structure
  member reads the receiver's declared enumeration; it read a member or signal
  of that name (§6.19.5, #1422, contributed by auty1395).

* A part-select bounded by `$clog2` in compiled code reads the bits it
  selects: `$clog2` of a literal, a parameter or an unrolled loop index folds
  in the compiler, and a bound that still does not fold is read as a label of
  the declared range, so `a[$clog2(N)-1:3]` on `input [11:2] a` no longer
  reads x in its upper bits (§20.8.1, §11.5.1, #1429, contributed by
  akashlevy).

* An `always @(*)` block wakes on the nonblocking update of a variable it
  reads, also one it writes: in `always @(*) begin dot <= b; prod <= a * dot;
  end`, `prod` follows the update of `dot`. A variable the block writes only
  by blocking assignments still does not wake it, and `always_comb` is
  unchanged (§9.4.2.2, §4.4, #1430, contributed by akashlevy).

* A deferred immediate assertion (`assert #0`, `assert final`) counts its
  outcome when its report matures, not when it is queued: a report a flush
  point discards is no attempt, the copies of a generate loop keep their own
  reports, and the assertion summary and `XEZIM_COV_DB` are written after the
  last time slot's reports mature and the `final` blocks run (§16.4.2, §16.4,
  #1431, contributed by akashlevy).

* Evaluate a continuous assignment delay that names a variable (`assign #(d)
  w = a;`, `wire #(di) w = a;`, `#(rise, fall)`, `buf #(di)`, a submodule
  `assign #(dv + PD)`) in the declaring scope each time the right-hand side
  changes, with transition selection and inertial filtering; it was folded to
  0 (§10.3.3, #1289, reported by ds54e).

* Parse a real cast as a coverpoint expression (`coverpoint real'(x)`) in
  SV-2023 mode, where it was read as the coverpoint type modifier (§6.24.1,
  §19.5, #1473, reported by ds54e).

* Keep a `shortreal` input port's own storage when it is connected to a bare
  `real` variable (and a `real` port's for a `shortreal` actual), so the
  connection rounds to binary32 (§6.12, §23.3.3.8, #1463, reported by ds54e).

* Round an exact `%t` display tie to the even value in decimal also above 2^53
  ticks, where it fell back to a real (§20.4.3, §21.2.1, #1329, reported by
  ds54e).

* Give an ANSI port of the top module the packed shape of its type: `o[1]` of
  `output logic [5:0][7:0] o` reads element 1, not bit 1, a member of a
  packed-structure port reads its bits, not x, and a part-select of such a
  port connected to an instance is sized in elements (§7.4.1, §7.2,
  §23.2.2.2).

* Link precompiled DPI objects with the C++ runtime when one is available, and
  include macros defined in the primary files when preprocessing library files
  for the design cache (§35, §22.5.1).

* Accept an escaped typedef name in a subroutine port declaration, count
  packed elements in a port connection through a variable-start indexed
  part-select (`w[1][pos +: 2]`), and accept constant part-selects in
  package-parameter generate indices (§5.6.1, §11.5.1, §27.5, core #262, #264,
  #273).

* Evaluate a delayed unpacked row selector once, bind class-property and
  queue-element reference arguments to live storage, and preserve signed
  packed lanes through collection formals and virtual interfaces (#1320,
  #1321, #1312).

* Size an equality, relational, logical, reduction or `inside` result as 1 bit
  in interpreted code, so it no longer widens the operator around it: `if
  ((~a) | (m == 5'd12))` over a 1-bit `a` reads `~a` as 0, not as `5'b11110`,
  in an `if` or `?:` condition, a loop condition, a `case` item, `wait`, an
  `iff` guard, an assertion and a `$display` argument (§11.6.1, #1369,
  contributed by akashlevy).

* Evaluate the operand of a size cast by a field of a struct parameter
  (`pt.DEPTH'(x)`, `(pt.DEPTH)'(x)`) at the field's value, in compiled and
  interpreted code and in an instance's body with that instance's value; it
  passed the operand through at its own width, or took the width of a
  same-named parameter (§6.24.1, #1370, contributed by akashlevy).

* Place a part-select through an index into a packed-array port of an
  instantiated module (`f[0][31:1]` on `output logic [0:0][31:1] f`) by the
  port's declared dimensions, as on a variable: offset and ascending elements
  and slices of a 3-D port's middle dimension wrote nothing or landed a bit
  low (§7.4.1, §11.5.1, #1371, contributed by akashlevy).

* Select whole elements of the next dimension in a part-select after an index
  into a multi-dimensional packed array in compiled code: `assign a[0][5:0] =
  b` on `logic [3:0][5:0][7:0] a` writes 48 bits, not 6, for constant, indexed
  and variable bases, reads, nonblocking writes and the right-hand side's
  context width. A run-time base that runs past the dimension writes only its
  elements inside it and reads x for the others, in compiled and interpreted
  code, and the interpreter selects whole elements in a slice of a packed
  struct member (`s.m[1][2:1]`) too (§7.4.3, §11.5.1, #1372, contributed by
  akashlevy).

* Wait on a packed struct member's own bits in an event control (`@(posedge
  a.clk)`, `@(a.valid)`), so a clock forwarded to a child's clock port through
  a struct member fires on its own edges and samples pre-edge data (§9.4.2,
  §7.2.1, #1373, contributed by akashlevy).

* Accept a cycle delay with no left operand whose operand opens with a
  clocking event, as in `b ##1 @(posedge clk2) ##1 ##1 @(posedge clk)
  $fell(b)`; this was a parse error (§16.13.1, A.2.10, aionhw/xezim-core#260,
  contributed by akashlevy).

* Accept a cycle delay operand that opens with a concatenation, an unbased,
  real or string literal, an escaped name or `first_match(...)`, and a
  clocking event inside a sequence written `@ identifier` (`a ##1 @e b`); each
  of these was a parse error (§16.13.1, §9.4.2, A.2.10,
  aionhw/xezim-core#260).

* Take `s_t [N-1:0]` as the type in a function or task body port declaration
  `input s_t [N-1:0] in;`, so the port is `in` and the body's next declaration
  is no longer reported as following a statement (§13.4, A.2.2.1,
  aionhw/xezim-core#262, contributed by akashlevy). Take a user-defined type
  before an escaped port name too, `input s_t \in ;`, in subroutine bodies and
  in a module's port declarations (§5.6.1, §23.2.2.1, aionhw/xezim-core#262,
  reported by akashlevy).

* Create no implicit net for an enum label of the instantiating module in a
  port actual (`.din(st == STREAM)`), also under `` `default_nettype none ``,
  and keep an imported or `$unit` label in a port actual as its own name, so
  it reads its value at any depth (§6.19, §6.10, §26.3, aionhw/xezim-core#263,
  contributed by akashlevy).

* Size a port connection through an index and a range of the next dimension by
  its elements, `.o(a[2][4:2])` on `logic [3:0][5:0][7:0] a` as 24 bits. This
  removes the bogus width warning, substitutes a matching input and pads no
  inout (§7.4.3, §23.3.3, aionhw/xezim-core#264, contributed by akashlevy).
  Elements of two- and three-dimensional unpacked arrays are sized the same
  way (§7.4.3, aionhw/xezim-core#264, reported by akashlevy).

* Simulate a module named `gated_clk_cell` from its body unless the body is a
  plain clock pass-through, so a real clock gate gates and its internals can
  be reached by hierarchical name. A cell whose clock net has a delay,
  strength or resolving net type is also simulated from its body (§23.3.2,
  §6.7.1, aionhw/xezim-core#265, contributed by akashlevy), and so is a
  pass-through whose clock port is a `bit`, a vector or signed (§6.11.2,
  §23.3.3, aionhw/xezim-core#265, reported by akashlevy).

* Connect an unpacked port to a slice with parameter bounds element by element
  inside an instance, `.p(arr[0:N-1])` and `.o(res[N:2*N-1])`; port element
  `t` read bit `t` of the first element, and an output slice drove nothing
  (§7.4.6, §23.3.3, aionhw/xezim-core#266, contributed by akashlevy).

* Keep the typedefs of a module below the top in a struct it passes to a child
  through a type parameter, so `a[i].id` on a packed array of the struct reads
  the member at its declared width and offset, also through a second type
  parameter, an interface, a generate block and a child typedef of the same
  name (§6.20.3, §23.10, aionhw/xezim-core#272, contributed by akashlevy).

* Take a member of an element of a package parameter named with its package
  (`p::Info[k].variant`) as a constant in a generate condition without an
  import (§27.5, §11.2.1, §26.3, aionhw/xezim-core#273, contributed by
  akashlevy).

* Declare a block-local variable of a type parameter with packed dimensions
  (`T [1:0] tmp;`) as a packed array of the bound type, including an `int`
  binding, a block typedef built on the parameter, a struct written in the
  declaration and a `for` loop variable; a block typedef of the parameter's
  name hides it (§6.20.3, §7.4.1, §6.18, §12.7.1, aionhw/xezim-core#274,
  contributed by akashlevy).

* Select a generate branch below the top by an element of an unpacked
  struct-array `localparam` of the module or of an imported package array
  parameter, reading a same-named array from the package each module imports
  (§27.5, §6.20.2, §26.3, aionhw/xezim-core#275, contributed by akashlevy).

* Resolve a parameterized class's typedef of a type parameter's member
  (`typedef T::hw_t hw_t;`) in the specialization that names it
  (`E#(cfg_t)::hw_t`, `E#(cfgw#(8))::hw_t`), and a typedef of a type parameter
  used as a class scope (`typedef C::hw_t h_t;`) (§8.25.1, §6.20.3, §6.18,
  aionhw/xezim-core#276, contributed by akashlevy).

* Start a 2-state packed struct with a packed array of 2-state structs or
  enums as a member at 0 (§7.2.1, §6.8, aionhw/xezim-core#277, contributed by
  akashlevy).

* Size a statement-local variable whose dimension calls a system function on
  an instance parameter (`[$clog2(P)-1:0]`, `[$signed(P)-1:0]`,
  `[int'(P)-1:0]`, `[$bits(P)-1:0]`) per instance, with `$signed` read at the
  operand's own width (§20.8.1, §20.6.2, §11.7, §6.20.2,
  aionhw/xezim-core#278, contributed by akashlevy).

* Keep a macro that a `-v`/`-y` library file defines for the library files
  read after it, and read a library file whose bytes are not UTF-8 instead of
  dropping it (§22.5.1, §3.12.1, aionhw/xezim-core#279, contributed by
  akashlevy).

* Write an unpacked, dynamic or multidimensional array with
  `$writememh`/`$writememb` one word per line with no `@` address, also over a
  range that does not start at the lowest address, and keep `@<address>
  <word>` for an associative array (§21.5.3, #1444, reported by akashlevy).

* Write the elements a dynamic array's size counts with
  `$writememh`/`$writememb`, not the 64 storage slots set aside for it; an
  empty one writes an empty file (§21.5, §7.5).

* Read a literal input actual as the result of assigning it to the formal: the
  formal's width and sign, a real rounded to an integral formal, a string or
  time literal in the connecting scope's unit, and X and Z dropped for a
  2-state formal; a Z bit on a `tri0` or `tri1` input is pulled (§23.3.3.8,
  §10.7, §6.11.2, §6.6.5, #1324, contributed by ds54e).

* Drop X and Z of any actual on a 2-state input or output formal: a net, a
  variable, a parameter, a package constant or an expression, and a
  gate-shaped continuous assignment to a `bit` scalar drops them too (§6.11.2,
  §23.3.3.2, #1324, reported by ds54e). Pull or hold the Z bits of any actual
  on a `tri0`, `tri1` or `trireg` input (§6.6.5, §6.6.4, #1324, reported by
  ds54e). Truncate a wider package constant and round a real net, variable or
  constant on an integral input (§10.7, §26.3, §6.12.1, #1324, reported by
  ds54e).

* Keep every tick of the simulation time above 2^53 in `$time` and `$stime`
  reads and in `%t` of an integral value (§20.3.1, §20.3.2, §20.4.3, #1329,
  contributed by ds54e).

* Keep every tick above 2^53 in integral delays, the severity `Time:` line and
  `%t` of `$realtime` (§9.4.1, §20.10, §20.3.3, #1329, reported by ds54e).
  Display `%t` of a time read in a package, class or compilation-unit
  subroutine from that scope's unit, and keep the low 32 bits of `$stime`
  there (§3.14.2.3, §20.3.2, #1329, reported by ds54e).

* Read `$time`, `$stime`, `$realtime` and time literals on the right of a
  continuous assignment in the declaring module's unit, not in the unit of the
  process that changed its operands (§3.14.2.3, §20.3, §5.8, #1329, reported
  by ds54e).

* Read a selected row of a fixed array (`src[1]`, `cube[i][0]`) as its
  elements, in declared order, in an unpacked array concatenation, in
  blocking, nonblocking, intra-assignment-delay and event-control assignments
  and in array arguments. An invalid row gives the element type's default in
  every element, and a blocking store to a descending fixed array starts at
  its left bound (§10.10, §7.4.5, §7.6, §9.4.5, #1322, contributed by ds54e).

* Spread a slice of a fixed array or of one of its rows (`src[1][0:1]`, `a[i
  +: 2]`, `w[3 -: 2]`) into an unpacked array concatenation in the order the
  range selects, instead of reading `[b +: w]` / `[b -: w]` as a constant
  range (§7.4.5, §10.10, #1322, reported by ds54e).

* Spread the array items of a concatenation returned from a function (`return
  {src[1], 9};`), initializing a class queue property (`int q[$] = {w, 5};`)
  or initializing a fixed array declaration (`int d[3] = {src[1],
  src[0][1]};`); a descending or offset target fills from its left bound
  (§13.4.1, §8.7, §6.8, §10.10, #1322, reported by ds54e).

* Drive each element of a one-dimensional fixed array from a continuous
  assignment of an unpacked array concatenation (`assign d = {w, s, 5};`,
  `assign d = {src[1], src[0][1]};`), which drove nothing (§10.3, §10.10,
  #1322, reported by ds54e).

* Fill a row (`m[1] = {…}`), a fixed-array member of a structure array element
  or object (`sa[1].up = {…}`, `h.fa = {…}`) or a descending array formal from
  its left bound with an unpacked array concatenation (§10.10, §7.6, §13.5,
  #1322, reported by ds54e). Initialize `new[n]({…})` from the concatenation's
  elements instead of broadcasting it as one value (§7.5.1), and spread a
  conditional of array operands, a cast to an unpacked array type and a
  structure member array used as items (§11.4.11, §6.24.1).

* Round a real cast to or stored into a 64-bit integral type in compiled code:
  `longint'(r)`, `xlen_t'(r)`, `wire [63:0] w = r;`, `assign w = r;`,
  `always_comb l = r;`, a 64-bit packed structure member, `time` and `longint`
  variables, function formals, returns and local initializers, and a real
  input port actual read the real's IEEE 754 bits; other widths and the
  interpreter already rounded (§6.12.1, §6.24.1, §10.7, §23.3.3.2, #1319,
  reported by ds54e).

* Match a `case` statement whose case expression or item is real numerically:
  `case (r) 1:` matches `r = 1.0` and `case (i) 2.0:` matches `i = 2`, in
  interpreted and compiled code; they were compared bit for bit and never
  matched (§12.5, §11.8.2).

* Store a value written into a variable by name in the variable's type: a real
  pattern item for a 64-bit integral element (`time arr[2] = '{9200s, 1.5}`,
  `'{t: 9200s, l: 3000000000.0}`) is rounded instead of wrapped at 32 bits,
  and an integral value written into a real cell converts to real (§6.12.1,
  §10.9).

* Store an unbased unsized literal into a real, shortreal or realtime target
  at its one bit: `r <= '1`, `r <= #1 '1`, `assign r = '1`,
  `rq.push_back('1)`, `ra[k] = '1`, a compiled `r = '1` and a `'1` input port
  actual store 1.0; they stored 2**64-1, -1 or NaN (§5.7.1, §6.12.1).

* Read a signed member (`int`, `byte`, `shortint`, `longint`) of an unpacked
  structure declared in an `initial` or `always` block as signed, also after a
  real is rounded into it; `s.i = -1.5` read 4294967294 (§6.11.3, §7.2).

* Start each element of a module-scope fixed array of unpacked structures with
  the members' declared defaults (`struct { real a = 1.5; } arr[2]` reads
  1.5); the elements read 0 (§7.2.2).

* Keep a `real` member of a module-scope unpacked untagged union as a real in
  interpreted code: `u.r = 1.5` reads 1.5 and the other members see its bits;
  it read back as a 64-bit integer (§7.3).

* Write a whole-array assignment to a fixed array member of an unpacked
  structure declared in an `initial` or `always` block to every element
  (`s.m = '{default: 2.5}`), and give a member declared with an array typedef
  (`typedef real A[2]; struct { A m; }`) its elements in procedural-block and
  subroutine locals; the elements kept their old values, read x or read 0
  (§7.2, §7.4, §10.9.1).

* Read the right-hand side of an intra-assignment delay or event control
  (`dst = #4 src[1];`, `q <= #4 src[1];`, `r = @(go) src[1];`) that is a whole
  multidimensional array, a subarray or slice of one, an array of unpacked
  structures or a row of a class property or task local element by element
  when the statement runs, and store those elements when it matures; it stored
  zeros. The same copies without a timing control, a subarray selected by two
  or more indices (`e = s3[1][0];`), a row into a queue or dynamic array
  (`qq = src[1];`) and a nonblocking row copy into a one-dimensional array (`q
  <= src[1];`), copy the elements too; they stored zeros or nothing (§9.4.5,
  §7.6, §10.4.2, #1320, reported by ds54e).

* Store an assignment pattern item that is an array of unpacked structures
  (`ts = '{sa, sa};`) member by member, and an item that is a slice (`'{wc,
  big[1:2]}`, `'{big[2+:2], wc}`) as the slice's elements, with or without an
  intra-assignment delay; the structure array stored zeros and the slice
  repeated its first element (§10.9.1, §7.6).

* Store a pattern item that is a whole unpacked structure (`tb = '{s1,
  sb[0]};`) member by member, also when the pattern reads its own target
  (`sa = '{sa[1], sa[0]};`, a class property `ks = '{ks[1], ks[0]};`), has an
  intra-assignment delay or is nonblocking; each member received the whole
  structure, which stored zeros (§10.9.2, §7.2, §10.4.1).

* Return the structure assigned by name to a function's return variable (`f =
  t;` with `t` a whole unpacked structure local, formal, static local or
  design variable), as `return t;` does; the call returned zeros (§13.4.1,
  §7.2).

* Call a replicated item of a blocking assignment pattern (`fb = '{2{f()}};`)
  once and store its value in every copy; it was called once per element
  (§11.4.12.1, §10.9.1).

* Evaluate the right-hand side of a `fork ... join_none` child that is an
  intra-assignment delay (`fork x = #2 w; join_none`) when the child starts,
  after the parent blocks, like every other child; it was evaluated when the
  parent forked (§9.3.2, §9.4.5).

* Accept a `real` item of an unpacked array concatenation (`rd = {rw, 5.25};`,
  `rq = {rq, 2.5};`); a real operand is an error only in a packed
  concatenation (§10.10, §11.4.12).

* Assign a structure pattern to a fixed-array member of a class struct
  property element by element: a nested pattern, a type key of the element
  type and `default:` now reach every element, which kept its old value
  (§10.9.1, §10.9.2).

* Initialize a multidimensional fixed-size class property from an assignment
  pattern over every dimension (`int a2[2][2] = '{default: '{0: 1, default:
  2}};`) instead of leaving zeros (§10.9.1, §8.7).

* Print a value parameter of a structure type with `%p` member by member
  (`localparam s_t P = '{3, 4};` prints `'{x:3, y:4}`) instead of as one
  number (§21.2.1.7, §6.20.2).

* Print the elements of a static string queue of a class with `%p` as quoted
  strings, not as numbers (§21.2.1.7, §8.9).

* Name the packed dimensions written on a typedef name in `$typename` (`lane_t
  [0:1] a` gives `reg signed[16:0][0:1]`) (§20.6.1, §7.4.1).

* Name the declared specialization of a class property in `$typename` (`drv_c
  #(W) p;` in a `holder_c #(16)` object gives `class drv_c #(16)`), not the
  holding object's class or the default specialization (§20.6.1, §8.25).

* Expand a macro chain inside a `` `" ... `" `` region to the end: with ``
  `define INST `TOP.u0 `` and `` `define STR(p) `"p`" ``, `` `STR(`INST.x) ``
  gave "`TOP.u0.x" instead of "top.u0.x", because the pass that expanded the
  first level wrote the delimiters as quotes and the next pass read the rest
  as a string literal. Escaped quotes, pastes and string literals inside the
  region and an `` `include `` name built this way are handled; a plain string
  literal still expands nothing (§22.5.1, #1338, reported by git-hevangel).

* Leave the white space after the formal list of a macro with arguments out of
  a string built by a `` `" ... `" `` region: `` `STR(`F(top)) `` with ``
  `define F(a) a.u0 `` is "top.u0", not " top.u0" (§22.5.1, #1338).

* Give each copy of a generate block and each module instance its own clocking
  block: a block of a generate loop samples its own copy's expression and the
  signals the copy declares, and `@(cb)` and `cb.v` in an instance name the
  instance's block, not a same-named block of the parent (which read x when it
  had no such clockvar); every copy registered one block under the bare name
  and the last copy answered all of them. Such a block is also reached from
  outside through the copy's index (`@(gen[2].cb)`, `gen[1].cb.a`,
  `u[0].cb.a`) (§14.3, §23.9, §27.4, §27.6).

* Size `[N]` in a scope that imports a package declaring a parameter N as a
  fixed dimension of size N, also when another package, which the scope does
  not import, declares a type named N; `logic [27:0] a [N]` was an associative
  array keyed by that type (`$high(a)` read 27) (§26.3, §7.4.2).

* Drive only the last value of two synchronous select drives of the same bits
  of a clocking output that mature in the same time step: `cb.e[0] <= 1;
  cb.e[0] <= 0;` no longer changes `e[0]` twice and wakes `@(e)` with the
  value unchanged (§14.16.2).

* Check `p.s` through an instance or a generate block that has a package's
  name as a hierarchical name: the design no longer fails with "'s' is not
  declared in package 'p'" (§23.6, §23.9, §26.3).

* Preserve unpacked array dimensions supplied by struct member typedefs in
  function returns, assignment patterns, whole-struct copies and user-defined
  nettype resolution (#1460).

* Run the resolution function of an undriven user-defined net at time zero
  with an empty driver array (§6.7.3, #1462).

* Report the resolved type and dimensions of value parameters in procedural
  `$typename` calls (#1461).

* Round `shortreal` storage and casts to IEEE binary32 precision (#1463).

* Store whole fixed-size rows assigned through class handles in queue,
  dynamic-array and fixed-array properties (#1467).

* Read unpacked queue rows from their element storage in class methods
  (§7.4.5, #1468).

* Evaluate each operand once when assigning an unpacked concatenation to a
  queue (§10.10, #1470).

* Select queue rows through their class handle when a module declares an array
  with the same property name (§8.4, #1469).

* Match explicit real coverpoint bins by numeric value and omit automatic bins
  for real points (§19.5, #1465).

* Wake an event control on a member of a selected packed-structure element
  (`@(sa[1].a)`) only when that member changes (§9.4.2, #1472).

* Assign function-returned arrays to unpacked slices and rows in declaration
  order (#1471).

* Preserve nested unpacked structure members and fixed-array elements in
  user-defined nettype driver patterns (§6.6.7, #1464).

* Preserve event-triggered display statements when resuming a checkpoint with
  the JIT enabled (#1466).

* Check type names in selected generate branches, retain instance-specific
  sensitivity widths, and preserve cross-top waveform selections (#1374,
  #1375, #1378).

* Read four-state digits in integer scan conversions, store unpacked
  concatenations in fixed queue rows, and resolve rooted queue-element members
  (#1377, #1379, #1380).

* Evaluate continuous-assignment time queries in their declaring instance,
  retain VPI deposits until a driver changes, and sample input-net defaults on
  clock edges (#1381, #1382, #1356).

* Evaluate integral operands at their declared width before a real comparison
  and apply the real default to an ambiguous conditional result (#1344,
  #1345).

* Bind whole interface-array ports by position, fold header array parameters
  in the declaring instance, honor inferred pull net types, and size fill
  literals through comparisons (#1402, #1404, #1400, #1399).

* Drive nested unpacked leaves at their declared widths, copy fixed rows in
  declaration order, resolve drivers per wire-array element and delay whole
  unpacked structures (#1403, #1398, #1395, #1393).

* Resolve named fork activations in their declaring scope, describe types in
  declared dimension order, and apply packed assignment-pattern defaults
  recursively (#1396, #1348, #1343).

* Use the declared clocking edge for bare clocking block waits and default
  clocking cycle delays (§14.10–11, #1332, contributed by auty1395).

* A trailing whitespace directive in `$fscanf` sets EOF when it reads to the
  end of the file (§21.3.4.3, #1376).

* Queue element writes append at the current size and warn when an invalid
  index is ignored (§7.10.1, #1353).

* Preserve every unknown and high-impedance digit in minimum-width binary,
  octal and hexadecimal output (§21.2.1.2–3, #1347).

* Resolve class method return widths in declaration scope when callers shadow
  a typedef (§6.18, §23.9, #1366).

* Concurrent assertions run their pass action on vacuous success by default.
  Assertion control tasks can disable it (§20.11, #1339).

* Resolve an unadorned parameterized class name in a typedef type argument to
  its default specialization (§8.25, #1357).

* Use all case items to determine signedness for `case`, `casez`, and `casex`
  comparisons (§12.5, #1355).

* Schedule delayed nonblocking updates even when the target already holds the
  captured value (§4.9.4, #1354).

* Compare strings by unsigned character values so `compare()` agrees with the
  relational operators (§6.16.6, #1361).

* Reject duplicate package definitions (§3.13, §26.2).

* Reject differing duplicate typedef definitions and warn on identical
  cross-file typedefs (§3.13, §6.18).

* Warn on redefined interfaces, programs and primitives (§3.13, §25.3).

* Store an assignment pattern item that is an unpacked array (a variable, a
  row or a function result) element by element into the sub-array it matches,
  positionally, by key or through `default:`, instead of zeros (#1233).

* Capture each item of an assignment pattern with an intra-assignment delay or
  event control in the type of the element or member it is matched to, as
  without the timing control, instead of at its own width (#1247).

* Preserve virtual-interface specialization identity, typedef net signing and
  packed members, and captured array values in deferred assignments (core
  #231, #1212, #1217).

* Resolve unqualified names inside class methods in active routine frames,
  `this` properties, and class statics before caller frames and module signals
  (§23.9, §8.11).

* Resolve class-member fixed, dynamic, queue, 2-D, and descending arrays in
  DPI open-array actuals and write-backs without cross-talk or bogus dynamic
  sizing (§35.5.6.1, Annex H.12).

* Treat backslashes literally in `$display`/`$sformatf`-family format strings
  so lexer-decoded escapes are not un-escaped twice (§5.9.1, §21.2.1.1,
  §21.3.3).

* Treat a `0` field width in `$fscanf` and `$sscanf` as unbounded and honor
  `%*` assignment suppression (§21.3.4.3).

* Track function-call operands in explicit event controls, preserve
  neighboring bits when delayed slice drivers mature, and omit imported
  parameter aliases from waveform scopes (#1205, #1213, #1215).

* Preserve top-level combinational time units, resolve memory task
  destinations by scope, and size and write dynamic-array rows (#1202, #1206,
  #1207).

* Diagnose undeclared type names and duplicate class definitions (#1186, core
  #229).

* Keep package arrays separate from same-named module arrays, preserve class
  ownership in packed-struct array accesses, and construct the declared class
  in anonymous struct-array fields (#1147, #1132).

* Preserve input-port indices around UDP instances, schedule fixed-array and
  record assignment-pattern leaves in the NBA region, and combine root and
  descendant waveform scopes with independent depth limits (#1201, #1199,
  #1195).

* Generated structure members retain independent storage, associative-array
  keys, strings, events and packed struct/enum dimensions (§7.2, §7.4.1,
  §23.6). Generated collection calls keep separate receiver-cache entries.
  Top-scope combinational work clears an invoking instance's scope.

* Assignment indexes with side effects are captured before aggregate probes; a
  part-select RHS no longer evaluates `array[index++]` twice (§11.4.1, #1182).
  Hierarchical reads preserve their target despite a same-named local,
  including packed-select observers (#1183). Associative-array input copies
  retain their packed element fields without aliasing the caller (§13.5.1).
  Enum body dimensions preserve typedef base widths (§6.19).

* Constant evaluation preserves parameter overrides across function calls,
  typed patterns and array sizing. Compiled artifacts and method caches are
  refreshed for changed elaboration and scope resolution.

* Nested randomization callbacks run once on final values and do not run after
  a failed enclosing solve. Back-reference constraints iterate associative
  state keys (§18.5, §18.6.2). Outer structure replication preserves every
  array member's pattern and element conversion (§10.9.2).

* The cocotb runner (`contrib/cocotb/xezim_runner.py`) loads with cocotb 2.1,
  which renamed `_as_sv_literal` and removed `cocotb_tools.config.lib_name`,
  and passes `defines` the way cocotb 2.1's own runners do, as written; with
  cocotb 2.0 a string define is still written as a string literal (#1180).

* A constraint of an element of a rand queue or array of handles that reads
  the randomized object's rand variables through a handle back to it
  (`item.addr` in a policy class of constraint layering, the policies held in
  `rand policy_base policy[$]`) is solved together with that object, at any
  depth of policy lists. Each element was solved alone against the value the
  variable held before the call, so `randomize()` failed with its budget
  exhausted, and with the item under a `foreach` over state it returned 1 with
  values that broke the constraint. Such an item is now left to the enclosing
  solve, which solves it jointly and checks it on the final values; the
  element's `post_randomize` runs once the call has succeeded. In the joint
  solve, an `inside` range read from a sub-object that is an array element
  (`[0 : ranges.size() - 1]`) is evaluated on that element instead of reading
  as 0 (§18.5.9, §18.6.2, #1184).

* A blocking assignment with an intra-assignment delay or event control stores
  an assignment pattern for an unpacked array, unpacked struct or queue
  target, and evaluates an expression at the target's width: `wa = #1 '{3,
  4};` stored nothing and `y = #1 a + b` lost its carry. A pattern for a
  packed target is evaluated once, so a function called in it runs once, and a
  conditional of unpacked patterns selects its operand when the statement runs
  (§9.4.5, §10.9, §11.6.1, §11.4.11, #1162, contributed by chuanseng-ng).

* The abort properties `accept_on`, `reject_on`, `sync_accept_on` and
  `sync_reject_on` parse and run; they failed to parse. An asynchronous
  condition is checked with sampled values in every time step, and the attempt
  it settles is reported at the next tick. Nested aborts take effect in
  lexical order, so an inner abort that ended the evaluation first decides it;
  an accepted attempt is a vacuous success; and at an attempt's first tick an
  abort follows Annex F, so `reject_on (rst) req |=> ack` does not fail the
  attempts that start during a reset with `req` low (§16.12.14, §16.14.8,
  F.5.3.1, #1155, core #223, contributed by chuanseng-ng).

* `p implies q`, `nexttime [n]`, `s_nexttime [n]`, the ranged `always`,
  `s_always`, `eventually` and `s_eventually`, and the property `case` parse
  and run; they failed to parse. `implies` starts both operands at the same
  tick and is vacuous when `p` fails, so it runs no pass action then. A ranged
  form the lowering cannot express, such as a ranged `always` of a sequence,
  is reported (§16.12.8, §16.12.10, §16.12.11, §16.12.13, §16.12.16, §16.14.8,
  core #220, contributed by chuanseng-ng).

* A task, function or method local, or a class property, whose element type is
  an unpacked-array typedef and which has unpacked dimensions of its own
  (`typedef int q_t[$]; q_t l[$];`, also `p::q_t pq[$];`) has the declarator's
  dimensions and then the typedef's; each row held one scalar (§7.4.5, §6.18,
  §26.3, #1140, core #216, contributed by chuanseng-ng).

* A covergroup bin's `with` filter reads the covergroup's class parameters and
  constructor arguments, and a filter that compares `item` only with constants
  keeps every value of a wide range: `bins others[32] = {[0:32'hffff_ffff]}
  with (...)` was sized from its first 2^20 values, and a filter naming a
  class parameter admitted every value (§19.5.1.1, #1135, contributed by
  auty1395).

* A rand variable in `(x & M) == C`, where `M` or `C` reads other rand
  variables, is drawn with the masked bits already equal to `C`'s once those
  variables are fixed, so randomize() finds the solution that exists; it
  failed or ran without end while it guessed the bits. Seeded results of
  constraint sets with such an equality change (§18.3, §18.6.1, #1133,
  contributed by auty1395).

* Default cells of `real` and `shortreal` unpacked arrays start as real 0.0,
  so arithmetic on an untouched cell is real: `1/(a[0]+2)` is 0.5, not 0
  (§6.8, §11.3.1, #1153, contributed by ds54e). So do the elements of class
  property arrays, of dynamic arrays sized by `new[]` and a read of a
  nonexistent associative-array entry (§6.8, §7.5.1, §7.8.6, #1153).

* A delayed continuous assignment to a net or variable whose type is an enum
  with a packed vector base (`enum logic [0:0]`, signed, wide, typedef and
  package enums) uses the vector delay rule: a change to x waits for the rise
  delay, as for `wire [0:0]`. A scalar base keeps the scalar rule (§10.3.3,
  §6.19, #1151, core #222, contributed by ds54e).

* A replicated structure pattern `'{2{x}}` sets every member in procedural,
  nonblocking and `always_comb` assignments, resolved nettype drivers, class
  properties, function arguments and constant structures, each item in its
  member's assignment context; a parameter, localparam or constant-expression
  count works like a literal one (§10.9.2, #1144, core #219, contributed by
  ds54e).

* A continuous assignment of a structure pattern keeps the element of an array
  member at a negative index, for index keys, `default:`, ordered and
  replicated items (§7.4.2, §10.9.1, #1141, core #218, contributed by ds54e).
  Compiled blocks (continuous assignments, `always_comb`, `always @*`,
  `always_ff`) read and write an unpacked array at a negative index, and a
  negative genvar value keeps its value after a design-cache or artifact load
  (§7.4.2, §27.4, #1141).

* An event control on an expression of non-signal class properties, `@(a ||
  b)` or `@(negedge (v[0] & a))`, waits for a change of the value or edge of
  the whole expression instead of waking every time step (§9.4.2, #1157,
  contributed by Thomasb81).

* `first`/`next` on an associative array keyed by a type parameter bound to
  `string` write the whole string key into the `ref` formal (§7.9.4, §8.25,
  #1157, contributed by Thomasb81).

* A compiled class method stores a dynamic or fixed array element with the
  element's declared signedness: `byte ba[]; ba[i] = -i;` reads back -1, not
  255 (§7.5, §10.7, #1157, contributed by Thomasb81).

* A block-local declared in an immediate assertion's pass or fail statement of
  a file-scope class method elaborates (§16.3, §9.3.1, #1157, core #225,
  contributed by Thomasb81), and a member access through it is checked for
  visibility like one in an `if` block (§8.18, #1157).

* A compiled method compares a string-collection element read through a class
  handle (`a.q[i] != p[i]`) as a string (§6.16, §7.10, #1157, contributed by
  Thomasb81).

* An assignment-pattern key is evaluated as the self-determined expression it
  is, with its literals' widths and signs: `'{(2'sb11 & 4): v, default: 0}`
  sets element 4 (it set element 0), in an unpacked pattern, a structure
  member's pattern, a parameter array and a packed target (§10.9.1, §5.7.1,
  §11.8.2, #1164, contributed by ds54e). A parameter operand of a key has its
  declared type too, so `'{(F + 4'd1): v}` over a 4-bit `F` of 15 sets element
  0, not 16 (§10.9.1, §11.6.1, §6.20.2, #1164).

* Constant expressions keep the types the typed constant evaluator lost:
  `$clog2`, `$bits`, the array queries and the bit counts are signed
  `integer`/`int` results; a condition with a known 1 bit takes the first arm;
  `$isunknown`, `$countones` and `$countbits` count every bit, x and z
  included; a typed parameter (also in a class or a generate block) and a
  package variable take their declared signedness and two-state value; an
  `inside` operand and a function call give an untyped parameter their own
  width; a real exponent makes `**` real; a constant wider than 64 bits
  converts to real with its high bits; a constant array query over a typed
  parameter answers from its declared shape, in a child module too; a constant
  function's `case` compares its items at their common width; and an override
  of a body `parameter unsigned` is unsigned (§20.6.2, §20.7, §20.8.1, §20.9,
  §11.4.11, §6.20.2, §6.11.2, §6.11.3, §11.4.13, §11.4.5, §6.12.2, §12.5,
  #1143).

* An unsigned operand makes an expression unsigned in compiled code whatever
  its kind: a package or module parameter, a function result, an interface
  variable, a hierarchical reference, an unpacked-structure or union member
  and a typedef cast now zero-extend the signed operand next to them, as a
  plain variable did (§11.8.1, #1158).

* A signed member of a packed structure is read signed in continuous
  assignments and `always` blocks, so it sign-extends into a wider target; and
  inside a concatenation an arithmetic or bitwise operator extends its
  narrower operand by its own sign before operating, alike with and without
  `XEZIM_JIT=1` (§7.2.1, §11.6.1, §11.8.2, #1159).

* An element of a packed array of a named signed type (`lane_t [0:8] q; q[1]`,
  also a structure member declared that way) is signed, in procedural and
  compiled code; a function returning a signed typedef returns a signed value;
  and a compiled streaming concatenation of a part-select of such an array
  (`{<< 11 {q[0:4]}}`) sizes each element at its element width, so the slices
  reverse (§7.4.1, §13.4.1, §11.4.14, #1107).

* A negative package constant in a package typedef's range keeps its value
  when the type is used as `pkg::T` without an import, also when another
  module declares a parameter of the same name, and a typed constant there has
  its declared type's value (§26.3, §6.18, §6.20.2, #1148).

* A dynamic-array `new[n]` (or `new[n](src)`) that sizes one row of an array
  of dynamic arrays, or a dynamic member of a struct, inside a class method
  (`d[i] = new[n]`, `this.d[i] = new[n]`, `s.q = new[n]`) no longer runs the
  constructor of the enclosing class again on the same object, with the size
  as its argument; a size expression that is a call runs once. A UVM component
  that sized rows in `build_phase` was renamed and the build failed (§7.5.1,
  §8.7, #1167, reported by git-hevangel).

* A `ref` formal reads and writes its actual while the subroutine runs, for
  every kind of actual: a property of an object (`t(h.p)`, `t(o.in.p)`, a bare
  property in a method), a member of a struct, an element of a queue, dynamic
  or associative array, a hierarchical or package name, and a `string`. The
  formal kept the value the actual had at the call, so a task parked on a
  delay or `wait` never saw a later write by another process, and its own
  writes reached the actual only when it returned. A method of an aliased
  handle formal (`mb.num()`), a built-in method of an aliased string
  (`s.len()`), a member of an aliased packed struct (`s.a`), and `@(x)` or
  `wait (x == v)` on a formal aliased to a property follow the actual too
  (§13.5.2, #1160, reported by Ganesh-TNL).

* A non-virtual method called through a null handle runs, bound to the
  declared class of the receiver with a null `this`, wherever the receiver
  comes from: a formal, a local, a property, an element of a collection of
  handles, a struct member, a hierarchical name, a function's return value. It
  returned a silent 0 (or aborted the run at the top level) without running. A
  virtual method through a null handle is still reported, and aborts the run
  at the top level (§8.4, §8.20, #1139, reported by Ganesh-TNL).

* A specialization of a parameterized class written in a module with the
  module's parameters (`C#(W)::f()`, `C#(W*2)::N`, `C#(.P(W))`) names that
  instance's specialization: every instance of the module ran the static
  methods of one specialization, chosen by instantiation order, and read its
  static members (§8.25, §23.10, #1129, #1130, reported by Ganesh-TNL).

* `mailbox`, `semaphore` and `process` are classes of package `std` in every
  scope: a module-scope typedef of one, an inline `mailbox` formal of a module
  or interface subroutine and `#(mailbox)` as a type parameter are accepted; a
  handle of one starts null; and `new()` constructs a mailbox or semaphore
  declared through a typedef (also of a typedef or a package's), reached
  through a chain of handles (`o.in.mb = new()`) or named through its class
  (`C::sm = new()`). `put()` then `num()` read 0 on such a handle (§6.18,
  §8.4, §15.3, §15.4, #1161, reported by Ganesh-TNL).

* `randomize()` draws a value that only a few solutions allow: the joint
  solver weighed a condition variable's values by the solutions each leaves,
  and also counted the narrowing of a variable that is a function of others
  (`tot == w * (n + 1)`), so with `solve ... before` a value that narrows `n`
  was never drawn (§18.5.10, #1166, reported by philipaxer).

* A continuous assignment that calls a function of `$time`, `$random` or
  static state takes a new value only when an operand changes: before, it was
  evaluated again on unrelated activity, so `assign y = f(x)` with `return
  $time + x;` followed the clock instead of keeping the time of the last
  change of `x`. A function's formal, local or loop variable named like a
  module parameter indexes an array as itself: `always_comb c = pick(sel)`
  with `return mem[idx];` and `parameter int idx` depended on `mem[idx]` of
  the parameter's value only, and read x (§10.3.2, §9.2.2.2.1, §13.4, #1126,
  reported by ds54e).

* The list of continuous-assignment reads that a procedural write defers holds
  each signal once. A long initial block at time 0 keeps the list from being
  consumed until its start batch ends, and every blocking write after the
  first deferral deferred the same entries again, so the list grew by their
  reads on every write, without bound: a UVM `run_test` that builds a large
  register model at time 0 kept growing its resident memory. The propagation
  order and timing are unchanged (§10.3, §4.4, #1149, reported by
  git-hevangel).

* An `always_comb`, `always @*`, `always_latch` or continuous assignment that
  reads an element of an unpacked array that is a member of an element of an
  array of instances or interfaces (`lane[0].payload[2]`, also through a child
  instance, a generate block or an interface) is evaluated again when the
  element changes, and an event control naming the element waits on it. The
  read was resolved to the instance array's own proxy signal, which no write
  changes, so the process kept its time-0 value (§9.2.2.2, §10.3.2, §23.6,
  #1108, reported by Ganesh-TNL).

* A continuous assignment or `always_comb` that passes a whole unpacked struct
  array to a function is evaluated again on a member write when the actual is
  bound by name (`f(.a(a))`), spelled through `$root` or the module's own name
  (`top.a`), or names a generate block of a child module. A name in a child
  module that starts with one of its own generate blocks (`h.a`, `h.x`) names
  the child's block: it read a same-named block of the top module (§10.3.2,
  §13.5.4, §23.9, §27.5, #1110, reported by ds54e).

* An assignment pattern returned directly from a function or method whose
  return type is an unpacked struct is distributed member by member, as the
  same pattern assigned to a struct variable is: `return '{ "one", "two" };`
  for a struct of two strings came back with the first member empty and both
  strings in the last (§10.9, §13.4.1, #1170, contributed by shabbarvejlani).
  The same holds for a return type named by a class type parameter, for a
  pattern returned as a queue or dynamic array of unpacked structs, for struct
  members that are queues or dynamic arrays, and for a pattern assigned to the
  function name inside a method; a string member selected directly from the
  call (`f().a`) is the string, not its padded transport slot (§8.25, §6.16).

* The enumeration methods `first`, `last`, `next`, `prev`, `num` and `name`
  take the enumeration from the receiver's declared type, whatever expression
  the receiver is: a variable declared through a typedef alias or an array
  typedef, an array element, a struct or union member at any depth, a property
  reached through class handles or `this`, a function result or a member of
  one, and the result of another enumeration method. `name()` of a value that
  is not a member, or that has x or z bits, is the empty string; it named a
  member of another enumeration that held the value. A variable declared in a
  `for` header has its type in its own initializer and no longer takes the
  type of a same-named variable of the caller, the members of an enumeration
  declared in a procedural block are constants of that block, and an
  associative array or queue of enumeration elements keeps its own `num()`
  (§6.19.5, §6.19, §7.9, #1132, reported by Ganesh-TNL).

* A `ref` formal that is an unpacked struct or an untagged unpacked union
  reads and writes its actual while the subroutine runs, member by member, for
  a property of an object and a module variable; it copied the actual at the
  call and wrote it back at the return. An untagged union formal has a member
  layout, so `u.iv` no longer reads 0 for any direction. A `ref` handle formal
  bound to an element of an array or queue (`t(x, s[3])` with `task t(ref int
  x, st_c st)`, where `st` inherits `ref`) reaches the object. A member of an
  element of an array of interface instances (`u_ifa[1].iv`) is aliased. An
  associative-array entry that does not exist is allocated, with the array's
  default, when it is the actual of a `ref` argument (§13.5.2, §7.8.7, §7.3,
  #1160).

* Two activations of a task parked at once, or two tasks with a formal of the
  same name, each keep the select layout of their own packed struct or packed
  array formal. The layout is kept by the formal's name, and the first return
  removed the one the other activation still needed, so `s.a` read 0 (§13.5.2,
  §13.3.1, #1160, reported by Ganesh-TNL).

* An unpacked array that is a member of an element of an array of instances
  (`lane[0].payload`) is an array in every use: a nonblocking write to an
  element stores the whole element (it stored one bit), a whole-array read,
  assignment and subroutine actual carry every element, `foreach` and `$size`
  see its dimension, and an element of a multidimensional member
  (`lane[0].nest[1][j]`) is read, written and, in an `always_comb`, depended
  on (§23.3.2, §7.4, §10.4.2, §12.7.3, #1108, reported by Ganesh-TNL).

* A `mailbox` or `semaphore` member of an unpacked struct is constructed by
  `new()`, with its bound or key count, wherever the struct is: a module,
  interface, program or generate scope, a block, task or function local, a
  class property (static, inherited, in an array, queue or associative array),
  a formal. A handle of a built-in class that is a struct member, an array
  element or a member of a local struct starts null, not x; so does a user
  class handle member of a local struct. A property whose declaration
  initializer is `new()` and whose type is a typedef of a built-in class is
  constructed (§7.2, §8.4, §15.3, §15.4, §6.18, #1161).

* An unpacked struct declared in a generate block is stored member by member.
  It was one vector, so a 4-state or handle member kept x through every write
  (§7.2, §27, #1161, reported by Ganesh-TNL).

* A non-virtual method called through a null handle runs also when it is named
  like a built-in array, string or enumeration method (`size`, `num`,
  `delete`), when the call is a static property initializer, and when the
  receiver is the iterator of an array method's `with` clause; these three
  returned 0 and ran nothing (§8.4, §8.20, #1139, reported by Ganesh-TNL).

* A static function of a class, or of a specialization named with a module
  parameter (`localparam int L = C#(PW)::id();`), called in a parameter
  initializer is folded as a constant function, per module instance. The
  parameter read 0 (§13.8, §13.4.3, §8.25, #1130, reported by Ganesh-TNL).

* An element of a packed array of a named signed type is signed when the array
  is a class property (`h.m_amb[1]`) or an input port of a child module, as it
  is for a module variable (§7.4.1, #1107, reported by Ganesh-TNL).

* A compilation-unit variable or net is one object for the whole compilation
  unit. Every module instance that named it had a private copy, so a write
  from one module, or through a unit function, task or class, was not seen by
  another module, `always @(unit_var)` in another module never woke, and a
  unit net driven from two modules was two nets. The hierarchy root now
  declares the unit's storage once (the top module; with several top modules
  the scope above them) and every module, interface, program, generate block,
  library module, unit subroutine and unit class names that storage. A
  module's own declaration of the name still shadows it, there and in the top
  module, and `$unit::name` names the unit's object from any scope, including
  from a unit subroutine or a unit class method called in a module that
  shadows the name. `$dumpvars` shows a unit variable once, in the top
  module's scope, and no longer in each instance. 8,000 instances reading four
  unit declarations elaborate 24,006 signals instead of 56,006 and peak at 124
  MiB instead of 171 MiB (§3.12.1, #721, reported by amal-khailtash).

* The compiled artifact of a design is the same on every run. A struct typedef
  with several members whose ranges read parameters made the names kept for
  the port-width diagnostic come out in a different order each time (§7.2,
  #721).

* A replication pattern (`'{2{7}}`) written to a one-dimensional unpacked
  array, a queue or a dynamic array by a nonblocking assignment or an
  intra-assignment delay stores every element, each item read once in the
  element type, instead of only the first (§10.9.1, §10.4.2, §9.4.5, #1263,
  contributed by chuanseng-ng).

* Synchronous drives of one clocking output that mature in the same time step
  apply in the order they were issued, select and whole drives alike, so a
  whole drive after a select drive wins (§14.16.2, #1267, contributed by
  auty1395). The order also holds, and the output changes once, for a `#0`
  output skew, for a select drive after a whole drive and for `##N` drives; a
  `#0` select drive issued between clocking events commits with the other
  drives instead of at once (§14.16.2, #1267).

* A select of a package parameter (`p::C[k]`) in a continuous assignment that
  writes another scope (a generate block's net, a child's port, a hierarchical
  target) reads the parameter in a module that imports nothing, instead of X
  (§26.3, §23.6, aionhw/xezim-core#246, contributed by auty1395).

* Under `--relax-cross-hier-item`, `binsof()` in a cross's bin selects can
  name a hierarchical cross item (`binsof(u.sig)`, `binsof(u.s.sig)`);
  `cp.bin` keeps its standard meaning when `cp` is a cross item (§19.6.1,
  aionhw/xezim-core#243, contributed by auty1395).

* Each member of an element of a multi-dimensional unpacked array of unpacked
  structures has a signal of its own, so a continuous assignment or
  `always_comb` reading `a[0][0].v` wakes when it changes, and such arrays are
  copied, compared and passed by value member by member, in modules, generate
  blocks, instances and interfaces (§7.4.2, §7.2, §10.3.2, §13.5.1, #1240,
  reported by ds54e).

* A clocking input bound to an expression (`input sum = a + 1;`, `input i =
  {op, ra, rb[3:1]};`) samples the expression over its operands' samples, at
  every input skew and at the expression's width, instead of X or a same-named
  variable (§14.5, §14.13, #1241, reported by ds54e).

* An element of an array of covergroups, `cg[i] = new(args)` (a class
  property, a local or a handle's member), is constructed as the covergroup.
  It was taken for a call of the enclosing class's constructor: a constructor
  recursed until the stack overflowed, a method re-ran the constructor and
  left the element null. Building an instance of a covergroup type declared
  outside a class no longer drops the object's other instances of that type,
  and the constructor's actuals bind by name (§19.3, §19.4, §8.7, §13.5.4,
  #1251, reported by git-hevangel).

* A local, formal or class property typed by a virtual-interface typedef
  reached through a class scope (`cfg_t::vif_t v = cfg.get_vif(i);`,
  `pkg::C::vif_t`, a base class's typedef) is a virtual interface: its
  initializer binds the instance and it starts null. It was evaluated as a
  plain value and a call through it ran nothing. A compiled class method no
  longer starts a virtual-interface local at x (§6.18, §8.23, §25.9, #1252,
  reported by git-hevangel).

* A class typedef written with named parameter assignments (`typedef drv_c
  #(.W(W)) drv_t;`) and read through the enclosing class's specialization
  keeps the parameter names, and an argument that is an expression of the
  enclosing parameters (`#(W, W/4)`) is folded; `type_id::create()` and static
  calls through the typedef used the default specialization (§8.25,
  §23.10.2.2, #1254, reported by git-hevangel).

* The input actual of an imported subroutine, of a task and of a covergroup
  constructor is evaluated at its formal's width, in the interpreter and in
  compiled class methods: `f(a | (b << 1))` over one-bit operands and `f(x +
  y)` over 8-bit operands into an `int` formal lost the shifted bit and the
  carry. A formal written with neither a type nor a direction (`input int a,
  b`) takes the previous formal's type; an import passed it to C as an svLogic
  (§13.5, §11.6.1, §11.8.1, §35.5.6, #1256, reported by git-hevangel).

* Class-property events compare by the event object they hold: `s.tick ==
  m.tick` and `s.tick == null` read x; after `s.tick = m.tick` they compare
  equal (§15.5.5, #1265, contributed by auty1395).

* A compiled class method, compiled module function or compiled process loop
  that waits in an interpreted call keeps `this`, its formals, locals, loop
  counters and held operands: the combinational logic a write in that call
  triggers (an `always_comb` the two-state plan declines, a continuous
  assignment a `release` re-drives) is evaluated on a register file of its
  own. Before, a loop bounded by a member ran zero times after the call,
  locals read stray values, and some designs looped forever (§4.5, §9.2.2.2,
  §13.4, §8.11, #1250, reported by git-hevangel).

* A static method called from a compiled method through a typedef of a class,
  a class-scoped typedef or a class type parameter (`typedef db#(T) cfg_t;
  cfg_t::get(x)`, `uvm_config_object::get`) writes its `output`, `inout` and
  `ref` actuals back; the caller's variable kept its old value (§6.18, §8.23,
  §8.25.1, §13.5.2, #1255, reported by git-hevangel).

* A whole-collection read or write of a class member that is a queue, dynamic,
  fixed-size or associative array of `string` works in a compiled method (`q =
  {q, other}`, `q = other`, `obj.q = {obj.q, "x"}`); the member kept its old
  value, so riscv-dv's generated program had no `main:` section (§6.16, §7.10,
  §10.10, #1269, reported by auty1395).

* A compiled method's call that passes an actual for an unpacked-array formal
  of a method, static method, task, free function or constructor binds the
  whole collection: `show({"nop"})` against `string s[$]` bound three one-byte
  strings and a returned queue arrived empty (§7.10, §10.10, §13.5.1, #1257,
  reported by auty1395; #1258, contributed by auty1395).

* A static associative array, queue or dynamic array reached through an object
  handle, `this`, `super` or an inherited static handle (`h.aa`,
  `sc.shared.seen.last(k)`) or as `Cls::aa` names the class's one store:
  element writes, traversal methods, by-value, `ref`, `inout` and `output`
  actuals, patterns and concatenations through a handle reached nothing, and a
  compiled method read `this.fa[i]` as 0 (§8.9, §8.15, §8.23, §7.8, §13.5.1,
  #1253, reported by git-hevangel).

* A conditioned timing check is enabled when its `==` or `!=` condition reads
  x or z and disabled when a `!==` condition does, and a multi-bit condition
  is taken through its LSB; these were inverted (§31.7, #1246, reported by
  Ganesh-TNL).

* The sizes of dynamic arrays are solved jointly with the `rand` sub-object
  fields they depend on, a negative or oversized exact `.size()` target is
  rejected at once, and a randomize budget that runs out names the failed
  `.size()` constraint (§18.4, §18.5.8.1, §18.5.9, #1259, contributed by
  shabbarvejlani).

* `rand_mode` and `constraint_mode` of a member named through a sub-object
  handle (`p.h.len.rand_mode(0)`) apply to that sub-object, so its
  `randomize()` and that of the enclosing object hold the member; the mode was
  recorded on the enclosing object and never applied (§18.8, §18.9, #1259).

* A compiled method that calls another compiled method directly passes an
  argument to a formal typed by a class typedef sized by a class parameter
  (`typedef logic [AW-1:0] addr_t;`) at the receiver's width; it was truncated
  to 1 bit from the 1,001st call on, so `m.exists(a)` missed keys it held
  (§8.25, §13.5.1, #1271, contributed by auty1395).

* A class typedef of a class-parameter typedef (`typedef addr_t addr2_t;`)
  sizes formals, locals and returns by the receiver's specialization instead
  of as 1 bit, and `obj.m = new`, `this.m = new` and `this.arr[i] = new`
  construct the specialization the member is declared with instead of the
  default one (§6.18, §8.8, §8.25, #1271, reported by auty1395).

* A compiled method's whole-value assignment to a static or instance
  collection member, or to a member that redeclares a base-class member,
  writes that member when a module variable has the same name; it wrote the
  module variable (§8.9, §23.9, #1287, contributed by auty1395).

* A fill literal (`'0`, `'1`, `'x`, `'z`) whose other operand is a `real`,
  `shortreal` or `realtime` is converted at its self-determined one bit:
  `one == '1` is 1 for `one = 1.0` and `2.0 + '1` is 3.0. It was widened to 64
  bits first, so `'1` read as 2^64 - 1 in comparisons, arithmetic, parameters
  and class methods (§5.7.1, §11.8.2, #1278, contributed by ds54e).

* `inside` compares a real operand or a real set member numerically: `r inside
  {u}` for `r = 4294967295.0` and `u = 32'hffffffff`, `1 inside {1.0}`, a
  negative integer and the items of an interpreted `case (r) inside` compared
  bit encodings (§11.4.13, §11.4.5, §12.5.4, #1281, contributed by ds54e). A
  `case inside` in compiled code matches its items as the `inside` operator
  does: a wildcard item such as `4'b10??` never matched in an `always_comb`
  (§12.5.4, #1281).

* A variable, literal or struct connected to an input port of a user-defined
  nettype drives the port's net, which the nettype's resolution function
  resolves; the port read the actual directly, a regression in 0.11.6 for a
  `real` variable (§23.3.3, §6.6.7, #1280, reported by ds54e).

* A stream operand with `with [ array_range ]` packs and unpacks only the
  selected elements and leaves the rest of the array unmodified. The range is
  evaluated when its array is streamed, so it can read a length unpacked
  earlier in the same statement; an unpack grows a dynamic array or queue to
  the range (§11.4.14.4, #1197, contributed by Thomasb81).

* An edge-sensitive block whose input changes in the final combinational
  settle of an edge cascade runs in the same time step: chained nettype relays
  and their integral counterparts lagged one update behind (§9.4.2, #1239,
  contributed by Thomasb81).

* Each continuous driver of a user-defined nettype net keeps its own delay in
  front of the resolution function, and the net's declaration initializer is
  one of its drivers, constant or not, at top level or in an instance
  (§10.3.3, §6.6.7, §10.3.1, #1204, contributed by Thomasb81).

* Four or more continuous assignments with one read set no longer loop for
  ever in the time-0 settle when they inline a function whose `if` or `case`
  compiles to a fused compare-and-branch or a jump table, and a continuous
  assignment in an instance that reads a cell of a memory too large to name
  its elements re-evaluates when the memory is written (§9.2.2.1, §10.3.2,
  #1284, reported by Ganesh-TNL).

* A blocking assignment of a pattern whose items read the target (`a = '{a[1],
  a[0]}`) reads every item before it writes the target, for arrays, queues,
  structs, class properties, associative arrays and function locals (§10.4.1,
  §10.9.1, §10.9.2, #1274, reported by chuanseng-ng; test contributed by
  chuanseng-ng).

* A compiled class method or subroutine of a package reads its own package's
  parameters, variables and imported names ahead of a same-named declaration
  of the calling module, and a package function reached only from another
  package's code runs in its own package (§26.3, #1285, contributed by
  auty1395).

* The formals, return types and locals of a package's subroutines and class
  methods are sized by the package's parameters, whoever calls them, and
  `logic a [N]` in an instance of a module that imports `N` from the only
  package declaring it is a fixed-size array (§26.3, §7.4.2,
  aionhw/xezim-core#253, aionhw/xezim-core#254, contributed by auty1395).

* A class nested in a parameterized class and named through a specialization
  (`alpha #(.W(4))::req`) keeps its own constructor, methods, statics and base
  class when another class nests a class of the same name; a class property
  typed by the class's own typedef is sized by the class's `localparam`s; and
  a named property or sequence that two packages declare runs the body of the
  package in scope, with `import pkg::prop;` importing it (§6.18, §8.23,
  §8.25, §16.8, §26.3, #1273, reported by Ganesh-TNL).

* An unsized signed decimal number of more than 32 bits has its full value and
  width, sign bit included, in parameters, constant expressions, `$bits` and
  run-time expressions alike, and the 32-bit wrap warning is gone:
  `2000000000000` read -199023255552 at run time and -1454759936 in a
  parameter; `3000000000` is now 33 bits (§5.7.1, #1120, reported by ds54e).

* A part-select with negative or ascending bounds of a multidimensional packed
  array is written to the selected elements, in blocking, nonblocking and
  continuous assignments, class properties and associative-array elements, and
  a nonblocking element-range write to a multidimensional packed array writes
  the whole range (`q[2:1] <= v` on `logic [3:0][7:0] q` wrote 2 bits)
  (§7.4.1, §11.5.1, #1193, reported by Ganesh-TNL).

* A `foreach` constraint over an array of fixed shape reached through a struct
  member, a sub-object or a row of a multidimensional array, or with omitted
  loop variables, is solved instead of dropped; a member of a packed struct or
  union member of an unpacked-struct class property is addressed as a slice of
  it; rand array and union members of an unpacked-struct property are drawn at
  their real shape; and constraints on a sub-object's selected members reach
  its solve (§7.2.1, §18.4, §18.5.8.1, §18.5.9, #1192, reported by
  Ganesh-TNL).

* The elements of a package array parameter are left out of the waveform scope
  of a module that does not declare them (§21.7.2.3, §26.3, #1213, reported by
  ds54e).

* A function or task reads its own plain formal or local when its caller has a
  virtual-interface formal of the same name, and a callee's read of a module
  or package variable of that name reads that variable: `v.put(x)` with
  `function void put(int v); data = v; endfunction`, called from a method
  whose virtual-interface formal is `v`, stored a handle token in `data`,
  through an interface function or task, a modport import, a module function
  or task, a class method, a fork and a recursive call (§13.5.1, §25.9, #1297,
  reported by git-hevangel).

* A real-valued initializer of a 64-bit integral variable converts to it:
  `time t = 9200s;`, `longint l = 3000000000.0;` and `bit [63:0] b =
  5000000000.0;` kept the double, so a shift read its IEEE 754 bits and `%0d`
  printed its low 32 bits; the same for a typed parameter of a package
  (§6.12.1, §5.8, #1299, reported by git-hevangel).

* A time literal converts to the unit and precision of its scope by exact
  powers of ten, in a value, a delay and a clocking skew: `9200s` under
  `1ns/1fs` was 9199999999999.998 ns, so `t == 9200s` was false for `t =
  9200000000000` and `#9200s` resumed 2048 fs early; `#9200s` in a 1 ps scope
  of a 1 fs design resumed 9.2 us late, and a bare delay under `1us/1fs` was
  scaled by 999999999.9999999 (§5.8, §3.14.1, #1299, reported by
  git-hevangel).

* A bit-, part- or indexed part-select of a task, function or method local,
  formal or return variable declared with an ascending range or a low bound
  other than 0 names the bits its range labels, as the same select of a module
  variable does: `reg [0:7] n; n[0] = 1'b1;` sets bit 7 and `reg [8:1] n;
  n[1] = 1'b1;` sets bit 0. Writes landed on the raw bit position of the
  value; so did reads of a class method's formal, reads in a function inlined
  into a compiled continuous assign or process, and selects of a compiled
  block's own such local, and a local beside a design variable of its name
  wrote that variable (§7.4.1, §11.5.1, §13.5, #1298, reported by
  git-hevangel).

* A function local hides a design variable of its name when an expression's
  width is found: with a module `reg [15:0] n`, a function's `reg [7:0] n`
  made `{n + 8'h01}` 16 bits wide (§11.6.1, #1295, reported by git-hevangel).

* A call in a compiled class method whose `output`, `inout` or `ref` actual is
  a class member (a member scalar, a queue or array element) runs its callee
  once. The call was emitted compiled and then run again by the interpreter
  fallback, so counters, queue pushes and random draws happened twice; this
  also held under `void'()`, for task enables and for static, `super.` and
  other-handle calls (§13.5.2, #1293, contributed by auty1395).

* A VPI deposit on a net whose package resolver reads its own return variable
  holds until a driver changes, and a module variable named like the resolver
  no longer restores the driver value. A deposit on a wire driven by a call
  through a scope (`assign w = p::f(d)`, `$unit::f(d)`) holds as well: the
  callee name is not an operand of the assignment (§13.4.1, §26.3, §38.34,
  #1300, contributed by ds54e).

* An assignment pattern with an intra-assignment delay or event control stores
  the elements of an item that is an unpacked array (`wb = #1 '{wc, r}`,
  `'{default: wc}`, rows of a multidimensional array, a class property
  target), read when the statement runs; it stored zeros (§9.4.5, §10.9.1,
  §10.10, #1291, contributed by chuanseng-ng).

* Type keys in array assignment patterns apply at every dimension, after index
  keys and before `default:`, for variables, continuous assignments,
  resolved-nettype drivers, parameters, packed targets and slices, class
  properties and array formals; a key naming a typedef, a package or class
  type or a type parameter is a type key. `assign n = '{a:'{integer:x,
  default:99}}` on a nettype structure member gave 99. A type key of an outer
  level takes precedence over a `default:` row pattern, as the standard's
  recursive descent gives (§10.9.1, §10.9.2, #1290, contributed by Thomasb81).

* Wake an event control whose expression calls a function with a whole
  unpacked structure, a fixed array of structures or one of its elements when
  a member write changes the result, with the edge and `iff` terms judged once
  per waiter (§9.4.2, §9.4.2.3, #1317, contributed by ds54e).

* Match every string with an empty UVM regex on a BSD libc host, as on glibc,
  so `uvm_config_db::set(null, "", ...)` under UVM 1.1d and 1.2 is found on
  macOS (#1306, contributed by auty1395).

* Resolve aliased nets of a user-defined nettype as one net with all their
  drivers, through `alias` lists, chained `alias` statements, `inout` ports,
  nettype arrays and generate blocks, and count the single driver of an
  unresolved nettype over the aliased names (§10.11, §6.6.7, #1302,
  contributed by Thomasb81).

* Match `real` and `realtime` type keys of an assignment pattern as one type
  (§6.12, §10.9.1, #1290, contributed by ds54e).

* Resolve assignment pattern type keys that name a typedef of a parameterized
  class scope, of a generate block or of a package imported at that point of
  the module, and keep a member name of the structure from also acting as a
  type key (§10.9.1, §10.9.2, §8.25.1, §26.3, #1290, contributed by
  Thomasb81).

* Return a whole unpacked-struct element of an array argument, a local array
  or a design array from a function (`return d[0];`, `f = d[i];`), with the
  index evaluated once, instead of zeros; a nettype resolver that returns one
  of its drivers now resolves (§13.4.1, §13.5.1, §11.4.1, #1310, reported by
  ds54e).

* A typedef'd `real` member of an unpacked struct (`typedef real t_real;
  struct { t_real m[2]; }`) keeps real values: the member cells of a function
  local, a nettype resolver's result and a class struct property were created
  as integers and rounded every write (§6.18, §7.2, #1304, contributed by
  ds54e).

* A typedef that names `real`, `shortreal` or `realtime` declares real objects
  everywhere a type is classified: block, function and task variables, class
  properties (also of an alias the class declares, or of a type parameter
  bound to `real`), function return variables, task and method formals, typed
  parameters and localparams, and casts to the alias (`r_t'(i) / 2` is a real
  division). Before, `typedef real r_t; r_t v; v = 3.14;` stored 3. A
  class-method formal declared `real` now also converts an integral actual
  (§6.18, §6.12.1, §8.25, #1313, reported by Dragon-Git; #1304, reported by
  ds54e).

* A constant element select of a packed array of packed structures or unions
  reads the element its index labels: the left bound of the range is the most
  significant element, so `S[0]` of `localparam s_t [0:2] S` is the first one
  (it read the last). Ranges that do not start at 0 (`s_t [1:3]`, `[3:1]`), a
  second packed dimension (`M[0][1]`), dimensions carried by a typedef and the
  package form `p::ENC[fmt].field` in a package function are right too
  (§7.4.1, xezim-core #248, reported by auty1395).

* The delays of a UDP instance count the time unit of the module that holds
  the instance: `udp #(4) u(q, a);` under `` `timescale 1ns/1ps `` waits 4 ns
  instead of 4 ps. Real and time-literal values, `#(rise, fall)` pairs, and
  expressions over package, class and instance parameters are scaled as a
  whole (§3.14.2, §28.16, §29.8, #1308, reported by ds54e).

* An element of a packed array of a named signed type is signed in every
  declaration context, so a widening cast, assignment or arithmetic use of
  `lanes[1]` sign-extends: non-ANSI ports (`input lane_t [0:1] p;`), ports
  whose packed dimensions come from a typedef, subroutine and class-method
  formals and locals, block variables, and packed-array members reached
  through nested structures, packed arrays of structures, class properties and
  instance names. Before, -1887 read as 129185 (§7.4.1, §11.8.1, #1312,
  reported by Ganesh-TNL).

* An `always_comb` procedure or a continuous assignment whose evaluation is
  observable beyond its outputs now waits for the time-0 processes: it is left
  out of the settle that runs before they start and is evaluated once when
  every `initial` and `always` procedure has started. This covers a body or
  right-hand side that calls an output, control, file or random system task or
  function, contains an immediate assertion, calls a class method or a DPI
  import that is not `pure`, reads a property through a class handle, steps a
  variable it never plainly assigns (`n++`), or calls a function or task that
  does any of these or writes a variable outside its own frame. Before, such
  an entry was also evaluated on the declaration-time state: an assertion
  failed on the type defaults, a method ran on a null handle, `always_comb c =
  h.v;` ended the run with a null dereference, and counters counted an
  evaluation too many. Entries that only compute their outputs still settle
  before the processes start (§9.2.2.2, §4.9.1, §10.3, #1314, reported by
  Ganesh-TNL).

* A variable that a called function writes is no longer part of its caller's
  sensitivity. A continuous assignment or `always_comb` whose function counts
  its calls in a module variable it also reads re-ran on its own write until
  the settle limit (§9.2.2.2.1, §10.3, #1314, reported by Ganesh-TNL).

* A formal argument of a named sequence or property takes its default actual
  argument when an instance leaves it out: `p()`, `p(a)`, `p` without an
  argument list. The defaults were dropped by the parser, so the formal stayed
  unbound in the expanded body. Arguments bound by name (`p(.y(b))`) and empty
  positional arguments (`p(, b)`), which were not bound either, are bound too;
  a default may name an earlier formal; a default of a declaration in an
  instantiated module or interface names that instance's variables; and the
  default of an untyped formal is cast to its self-determined type before it
  is substituted (§16.8, §16.12, #1309, reported by ds54e).

* A whole unpacked variable of an interface (an array, a structure, a queue, a
  dynamic or associative array, an unpacked member of a structure) is copied,
  read and compared through a virtual interface as it is through a
  hierarchical name. With the handle in a class property, a static property, a
  package variable, an array element, a subroutine formal or a function local,
  or used from a class method, `vif.arr = w;` and `w = vif.arr;` did nothing,
  `vif.arr == w` was 0 or x, and the array passed as a subroutine actual
  arrived empty; element, slice and packed accesses were not affected (§25.9,
  §7.6, §11.4.5, #1311, reported by rharikrishna25).

* A class-handle member of an unpacked-struct class property is a handle like
  any other: `r.h = new();` constructs the member's class, and the object's
  properties are read and written through the member in a method and from
  outside the class (`o.r.h.k`), also through a nested struct, an array of
  handles and an array of structs. The constructor did not run and a write
  through the member was dropped (§7.2, §8.4, §8.7, #1192, reported by
  Ganesh-TNL).

* The object behind a `rand` class-handle member of a rand unpacked struct is
  randomized with the object that holds the struct, under its own constraints
  and the holder's constraints that read only its members (`r.h.k == 5`);
  `randomize()` returned 0 for such a constraint (§18.4, §18.5.9, #1192,
  reported by Ganesh-TNL).

* A type written inside a class method is sized in the class scope:
  `$bits(logic [W-1:0])` and a method-local `typedef logic [W-1:0] lt;` see
  the class's own and inherited body constants and the parameters of the
  active specialization, instead of coming out one bit wide (§8.5, §6.20.4,
  #1273, reported by Ganesh-TNL).

* `$bits` of a typedef named through a class specialization follows that
  specialization's parameters through a nested class and through a typedef of
  the specialization or of the nested class (`box #(6)::pay::wide_t`,
  `p6_t::wide_t`, `b9_t::pay::wide_t`), with named arguments bound by name
  (§8.23, §8.25.1, §20.6.2, #1273, reported by Ganesh-TNL).

**Performance**

* Store a named property or sequence body that is identical in every instance
  once (`--compile` peak RSS 340 MB → 123 MB on 4,096 instances with 16
  formal-only named properties each) (§16.6, §16.8, #721, contributed by
  amal-khailtash).

* Compile local assignment expressions in function loop steps and signed
  bit-index writes to function locals. Stepped processes can also call real
  math functions with inlined arguments (#1336, #1337, #1326).

* Size a packed declaration inside an instance against its instance's
  parameters without copying the design-wide parameter table at each move
  between instances: the overlaid table is kept per outermost scope and only
  the scopes two instances do not share are taken off and put on (§23.10,
  #1445, #1452, contributed by akashlevy).

* Walk a dotted name's declared struct type without copying the typedef and
  its member list (§7.2, §23.6, #1446, contributed by akashlevy).

* Find a net's continuous drivers for a `release`, and for a `force` or
  `release` of part of a net, through an index of the comb entries that write
  each signal instead of scanning every entry (§10.6.2, #1447, contributed by
  akashlevy).

* Keep a subroutine call's own storage keys out of the interface-alias name
  cache, which grew by an entry per call and collection element on a design
  with interface ports (§13.5, §25.9, #1449, contributed by akashlevy).

* Hold each token as its kind and its offsets into the preprocessed source, 8
  bytes instead of 48 plus an owned spelling, in chunks of 4,096 tokens that
  the parser releases as it finishes each item: a 6.8 MB source of 262,144
  declarations parses in 272 MiB of peak memory instead of 386 MiB
  (aionhw/xezim-core#190, contributed by Thomasb81).

* Share the definition's body among the instance copies of a module function
  or task and rewrite it into its instance only where it is used: 128
  instances of a module whose 16 functions read module state compile in 31 MiB
  instead of 133 MiB, as functions that read only their formals do
  (aionhw/xezim-core#193, contributed by Thomasb81).

* Find all targets of a chain of nested binds in one elaboration that adds
  only the newly bound scopes on each step, then elaborate the design once
  more, instead of elaborating the whole design once per level: four levels of
  binds into 128 instances compile in 0.19 s of CPU time instead of 0.52 s and
  in 73 MiB instead of 85 MiB (§23.11, aionhw/xezim-core#194, contributed by
  Thomasb81).

* Share declared element widths across fixed class arrays, retaining indexed
  writes and checkpoint restore (#1053). The public Rust field
  `Simulator::widths` now has type `SignalWidths`. It supports key lookups,
  indexing, inserts, removals and logical iteration; iterated names are
  `Cow<str>`. Code requiring a concrete `HashMap<String, u32>` or its entry
  API needs adaptation.

* Compile supported whole unpacked-structure constructor assignments. On a
  2,000-iteration reproducer, the median instruction count across three
  Callgrind runs fell from 760,750,106 to 216,426,263. The scalar control used
  65,620,020 and 65,804,112 instructions respectively (#1394).

* Store contiguous fixed class-array elements in dense runs while retaining
  their declared widths and typed values (#1053).

* Compile process loops that write packed memory words through fixed banks or
  indexed instances, including reads through the same instance paths (#1456).

* Inline literal default inputs on positional function calls and compile
  process locals overwritten by a function output before their first read
  (#1453).

* Module bodies containing only declarations and continuous assignments reuse
  their prepared syntax across value-parameter overrides, avoiding repeated
  cloning and content comparison. Each instance still resolves its own widths,
  initializers and connections; generate and procedural bodies keep
  parameter-sensitive preparation (§6.20, §23.10, #721). A synthetic case with
  1,024 parameter values and 4,096-term initializers compiles in a three-run
  median of 3.08 seconds instead of 7.56 seconds, with identical artifacts.
  Peak RSS is 64.1 MiB versus 62.6 MiB; this change reduces compilation work
  rather than demonstrating a peak-memory reduction.

* Sampling a covergroup whose bins have a `with` filter that compares `item`
  with constants works from the ranges between the filter's cut points instead
  of testing each value of a bin's range. A class covergroup with three
  filtered coverpoints and a cross, sampled 100,000 times, runs in 9.35 G
  instructions instead of 79.4 G with the same coverage (§19.5.1.1, #1135,
  contributed by auty1395).

* A continuous assignment that calls a function is evaluated when an operand
  changes. The called function's own name, its loop variables and the locals
  of its nested blocks counted as unresolved reads, so the assignment was
  evaluated at every settle: two such assignments beside a free-running clock
  took 60,002 evaluations and 40.45 G instructions for 10,000 cycles, now 3
  evaluations and 84.7 M instructions (§10.3.2, §13.4, #1126, reported by
  ds54e).

* Compilation-unit variables and nets are no longer copied into every module,
  interface and program definition and every instance. A synthetic design with
  4,000 module definitions, 200 unit declarations and four instances peaks at
  107 MiB instead of 1,500 MiB, and 4,096 instances beside 64 unused unit nets
  at 161 MiB instead of 1,734 MiB. A hierarchical name such as `inst.v` does
  not find a unit variable in an instance, whether or not the instance's
  module names it, as the LRM and the reference simulator agree (§3.12.1,
  §6.7, §23.6, #721, reported by amal-khailtash).

* Instances whose parameter values prepare the same module body (a generate
  loop index passed to a child that only uses it in expressions) share that
  body instead of each keeping its own copy, and net classification tables
  reuse the signal name text. 8,192 such instances with 32 net initializers
  each peak at 290 MiB instead of 1,252 MiB, with 32 continuous assignments at
  261 MiB instead of 1,751 MiB; instances with equal parameters drop from 322
  to 273 MiB (§23.10, §27, §6.7, #721, reported by amal-khailtash).

* A process parked on an event control is examined when a signal named in its
  event expression is written, not at every scheduling pass. Waiters on whole
  signals (level and edge terms, `or`-lists, `iff` guards, named events,
  ports, hierarchical and virtual-interface names) and on plain expressions of
  signals (`@(v[3])`, a port connected to a select) are followed this way;
  clocking events, array cells picked by a variable index, memory cells and
  terms with a function call are examined at every pass as before. The order
  in which one event wakes its waiters is unchanged. 8,192 cells with `always
  @(za or zb)` around a task that suspends on `#0`, idle beside a free-running
  clock, took 656.8 million parked-waiter examinations for 20,000 cycles and
  now take 1.39 million; with the two changes below the run drops from 448.7 G
  to 18.8 G instructions. 1,024 cells armed through `.za(wl[i])` take 6.87 G
  instead of 33.9 G for 5,000 cycles. `XEZIM_WAITER_INDEX=0` restores the
  examination of every waiter (§9.4.2, #1194, reported by Ganesh-TNL).

* Setting up a design no longer searches every instance scope for each
  continuous assignment or port connection that names an unpacked array
  element whose array shares its name with a signal of the instances: the
  search places implicit nets, and is skipped when it has none to place. 8,192
  instances with a port connected to `zq[i]` are set up in under 0.1 seconds
  instead of 8.8 (§6.10, §23.3.3, #1194, reported by Ganesh-TNL).

* Asking whether a process is parked on `#0` no longer scans the queue of
  processes parked there, which made a burst of wake-ups quadratic: 8,192
  processes woken by one event and each suspending on `#0` cost 33 million
  comparisons per event (§4.4.2.3, #1194, reported by Ganesh-TNL).

* `pop_front`, `push_front`, `insert` and `delete(i)` on a queue no longer
  take time proportional to the queue's length: the elements of a queue or
  dynamic array are kept as one run and move as a block, instead of one at a
  time through a by-name read and write. A loop of 30,000 `pop_front` calls on
  a queue that grows to 30,000 elements runs in 0.31 s instead of 396 s (2.3 G
  instead of 3,127 G instructions), with the same cost for every 5,000-pop
  interval instead of 9.5 s rising to 129 s; module, package, class-property,
  static, task-local, `ref`-argument and instance-array queues all gain.
  Queues of unpacked structs, of fixed arrays and of queues keep the
  element-by-element move. `XEZIM_PROFILE_TIMING=1` prints `[PROF]
  queue_elem_moves=`, the number of elements still moved one at a time
  (§7.10.2, #1211, reported by Ganesh-TNL).

* An interpreted store to one element, part-select or bit of a wide packed
  vector edits the stored vector in place instead of reading the whole vector
  out, copying it, comparing it and storing it back: module variables, class
  properties and task or function locals. A loop gathering queued beats into a
  1-Mibit packed buffer (`frame_buf[i] = beat_q.pop_front();`) costs 188 µs
  per 32-element execution instead of 1,908 µs, and the reported test case
  runs in about 18 s instead of 86 s (107.8 G instead of 322.7 G
  instructions). The loop itself is still interpreted, and a read of one
  element of a wide vector still copies it. `[PROF] select_store_copies=`
  counts the stores that copied a whole vector (§7.4.1, §11.5.1, #1210,
  reported by Ganesh-TNL).

* The second-pass lint folds a child module's constants against one table of
  package and class constants shared by all instances, instead of copying
  every `pkg::N` into a table per instance. A design with 16,000 package
  constants and 4,000 instances compiles in 3.0 s and 139 MB instead of 74.9 s
  and 8.97 GB (§26.3, #721, reported by amal-khailtash).

* A constant function call reads the module parameter table in place while it
  sizes its formals, locals and return value; each call used to copy the whole
  table, so N instances that each call one function cost N x N. With 6,000
  such instances the inlining phase takes 0.42 s instead of 48.6 s (§13.4.3,
  #721, reported by amal-khailtash).

* The expression connected to an input port is held once per instance for the
  instance's deferred bodies and its time-0 port record, not copied into each.
  The 64-instance, 128-port concatenation fixture of the report peaks at 1,113
  MB instead of 1,629 MB; the connection assignment keeps its own copy
  (§23.3.3, #721, reported by amal-khailtash).

* The signals of one declaration share one copy of its declared type across
  the instances of the module, instead of a copy of the type tree per signal.
  Ranges written with parameters still resolve per instance, and a type that
  names a typedef of the instance stays per instance. 4,096 signals of a
  128-member packed struct peak at 114 MB instead of 548 MB; 131,072 4,096-bit
  signals at 243 MB instead of 329 MB (§6.8, #721, reported by
  amal-khailtash).

* A compilation-unit DPI import is copied only into the definitions that name
  it, directly or through a compilation-unit subroutine they call, and a
  compilation-unit constant read by its bare name only into the definitions
  that read it; a constant reached through a hierarchical name, a type, a
  class or a bind directive is still visible in every definition. With 200
  unused imports and 2,000 definitions the compile peaks at 117 MiB instead of
  1,259 MiB; with 200 constants each read by ten of the definitions, at 129
  MiB instead of 1,742 MiB and 1.0 s instead of 6.9 s. Instances no longer
  list compilation-unit constants their module does not read (§3.12.1, §23.9,
  §35.5.4, #721, reported by amal-khailtash).

* On a synthetic five-level design of 26,200 instances and 377,915 signals
  these changes together bring the peak RSS of `--compile` from 1,746 to 1,208
  MiB, the memory held after instance expansion from 833 to 703 MiB and the
  compile from 136.06 G to 53.51 G instructions, with the same artifact and
  simulation output (#721).

* An automatic function that reads an element of a packed-array member of a
  packed-struct formal (`c.gain_shift[ci]`), or that calls a helper reading
  its module's `localparam`, is compiled into the calling block instead of
  running every call on the interpreter. The reported wide `always_ff` design
  runs in 8.27 G instead of 400.8 G instructions, its hot section in 1.9 s
  instead of 90 s (§7.4.1, §6.20, §13.4, #1245, reported by Ganesh-TNL).

* The `&&&` conditions and the timestamp and timecheck conditions of timing
  checks are compiled when first evaluated instead of interpreted at every
  event. The reported gated-clock capture pipeline runs 400 frames in 3.82 G
  instead of 66.2 G instructions, against 1.58 G with `+nospecify` (§31.7,
  #1246, reported by Ganesh-TNL).

* Calling a class method whose formal, return or local is sized by a class
  parameter, or that evaluates `$bits` of such a type, no longer copies the
  design's whole parameter table on every call. A call cost time linear in the
  design's parameter count, about 0.14 ms per call with 8,000 unrelated
  parameters; the reported case now runs in the same 277 M instructions with
  8,000 parameters as with none (§8.25, #1276, contributed by auty1395).

* A static function whose local is written bit by bit through constant selects
  before anything reads it (`n[0] = a[31]; ... n[31] = a[0]; f = n;`, the body
  of a CRC or bit-reversal function) is inlined into compiled code, so the
  continuous assigns that call it compile. The local was judged to carry its
  value between calls, which made the function impure and left every such
  continuous assign on the AST interpreter (a 32-bit bit reversal evaluated
  100,000 times: 10.5 instead of 4.4 billion instructions). A select in a
  branch or a loop, a non-constant index or range, or a read before every bit
  is written still keeps the value between calls (§6.21, §13.4.2, #1296,
  reported by git-hevangel).

* An operator chain of selects (`d[3] ^ d[9] ^ ... ^ d[251]`, the shape of a
  CRC or parity function) costs work in proportion to its length on the
  interpreter: a select is sized from the select, not by evaluating it, so
  each level of the chain no longer evaluates every select under it again, nor
  scans it again for a shift. A function of 8 chains of 260 selects over a
  256-bit local: 12.4 billion instructions before, 0.09 billion now (§11.5.1,
  §11.6.1, #1295, reported by git-hevangel).

* A select of a task or function local, formal or return variable reads and
  writes the frame's value directly instead of first trying the design's name
  tables: 2,000 calls writing a 64-bit local bit by bit take 23% fewer
  instructions, 34% fewer in a class method (§11.5.1, #1298).

* A copy of a procedural statement shares the statement list of each
  `begin`/`end` and `fork`/`join` block with the statement it was copied from,
  and a root process whose body the final rewrite leaves unchanged keeps the
  list it was parsed into; a block is copied only when a rewrite changes it
  (§9.3, §9.2, #721, reported by amal-khailtash).

* The optional parts of a declaration or statement that most designs leave out
  (a nonblocking assignment's intra-assignment delay, a declarator's
  initializer, net and continuous-assignment delays, a case item's pattern and
  guard, an assertion's inferred clock, clocking skews) and the rare module
  items (`for` generate, DPI import and export) are held out of line, so a
  statement or module item without them is smaller (§10.4.2, §6.7.1, §10.3.3,
  §12.6, #721, reported by amal-khailtash).

* The parser hands over statement, declaration, port, argument and dimension
  lists in buffers of their exact length, and the pages freed by parsing and
  by the top module's elaboration are returned before the next phase allocates
  (#721, reported by amal-khailtash).

* The declaration-before-use check shares one table of module names between
  the procedural scopes of a module instead of copying it for every function,
  block and condition (§6.5, §6.21, #721, reported by amal-khailtash).

* A leaf module with no instances, binds or generate constructs is inlined
  without a second prepared copy of its items, and the check of inlined bodies
  builds the table of names outside classes only when a class method needs it
  (§23.3, §13.4, #721, reported by amal-khailtash).

* A signal wider than 64 bits holds a previous-value copy for edge detection
  only once it has been sampled; until then its all-x initial value is implied
  (§9.4.2, #721, reported by amal-khailtash).

* The declared types of a struct variable's members are read from an ordered
  index of member names when a subroutine saves and restores a local, the
  edge-block compilers share one index of qualified function names, and a
  design without continuous assignments skips the buffer collapse pass (§7.2,
  §13.4.2, §10.11, #721, reported by amal-khailtash).

* Elaboration releases the prepared body of a parameter environment that no
  second instance repeats. A body another instance asks for is kept for the
  whole pass as before; of the bodies only one instance used, each definition
  keeps its 16 most recent, and an environment that comes back after its body
  was released is prepared once more and then kept. 512 instances of a module
  generated under a distinct parameter value each peak at 136 MiB instead of
  1,147 MiB; a design whose instances share their environments is unchanged
  (#721, suggested by amal-khailtash).

* The typed value parameters of one declaration share one copy of its declared
  type across the instances of the module, instead of a copy of the type tree
  per parameter per instance. Ranges written with parameters still resolve per
  instance, and a type that names a typedef of the instance stays per
  instance. 512 instances with 32 parameters of a 64-member packed struct peak
  at 514 MiB instead of 1,393 MiB (§6.20.2, #721, suggested by
  amal-khailtash).

* The index that finds the parameters of an interface instance bound to an
  interface port holds the path of each instance once, with the names of its
  parameters beside it, instead of the full key of every parameter. 2,048
  interface instances with 96 untyped parameters each peak at 631 MiB instead
  of 704 MiB; an instance with a single parameter costs what it did (§25.10,
  #721, suggested by amal-khailtash).

* A class declared in a module holds its constraint blocks once for every
  instance of the module, and a class specialization shares them with the
  class it specializes; each elaborated copy of the class used to hold a deep
  copy of every block. The blocks are shared where the class is copied, with
  no comparison afterwards, so the compile gets faster as well: 1,024
  instances of a module whose class has 128 constraint expressions peak at 44
  MiB instead of 1,672 MiB and compile in 0.70 s instead of 2.68 s. A
  `randomize()` call solves a working copy of its own, as before, and an
  out-of-block constraint body is installed in the class it names (§8.3,
  §18.5, #721, suggested by amal-khailtash).

* The continuous assignments of an instance record one shared scope string for
  code coverage instead of a copy of the instance path each, and the
  assignments deferred during instance expansion are moved into a table
  reserved once for all of them. 1,024 instances with 512 assignments each and
  512-character instance names peak at 1,616 MiB instead of 2,066 MiB (§10.3,
  #721, suggested by amal-khailtash).

* The scope tree that upward hierarchical names are resolved against holds
  each instance path and each definition name once, and a parent lists its
  children by their paths instead of by a copy of the instance name and of the
  definition name. 66,560 instances with 256-character names peak at 206 MiB
  instead of 309 MiB (§23.8, #721, suggested by amal-khailtash).

* Join alias groups and the ports that reach them with an index union-find, in
  one pass instead of one pass per level of ports (§10.11, #1302, contributed
  by Thomasb81).

* Classify each key of an array pattern once and build nested element names in
  place: a loop of keyed patterns on the interpreted store takes 5.5 % fewer
  instructions (#1290, contributed by Thomasb81).

* A `for` loop that stores `q.pop_front()` or `q.pop_back()` into a variable
  or array element is compiled; it used to run whole in the AST interpreter.
  The reporter's stream collector runs in 83.4 G instead of 108.7 G
  instructions (§7.10.2, §12.7.1, #1210, reported by Ganesh-TNL).

**Command line**

* A run that SIGINT or SIGTERM stopped exits with 130 or 143 (128 + the signal
  number) after the same clean shutdown, instead of 0, so a harness that
  judges a run by its exit status no longer takes it for a pass (#1407,
  contributed by akashlevy).

* Preserve live packed memories up to 16,777,216 bits by default, including
  declarations inside parameterized instances. Set `XEZIM_MAX_PACKED_WIDTH` to
  change the limit, up to 134,217,728 bits. Elaboration reports live
  declarations that exceed the configured limit (#1475).

* Compile C and C++ DPI sources (`.c`, `.cc`, `.cpp`, `.cxx`, `.c++`, `.C`)
  named on the command line or in a `-f`/`-F` list with `$CC`/`$CXX` and
  xezim's DPI headers, link them with any listed `.o`/`.a` into one cached
  shared library and load it like `--dpi-lib`, instead of parsing them as
  SystemVerilog. A listed `.so`/`.dylib`/`.dll` is loaded as it is,
  `-CFLAGS`/`-LDFLAGS` add compiler and linker arguments, and `--compile -o`
  warns that the artifact does not include the C files (§35, #1443,
  contributed by akashlevy).

* `$dumpvars` and `$fsdbDumpvars` accept indexed scope arguments: a
  generate-block instance (`tb.u.g_lane[2].u_lane`), the generate block
  itself, an instance-array element and an unpacked-array element, with the
  same selection as `--fst-scope`. An argument that names no object is
  reported, and a call whose arguments all fail dumps nothing instead of the
  whole design (§21.7.1.2, #1103, contributed by Ganesh-TNL). Every
  `$dumpvars` call made at the time the dump starts adds its objects, each
  with its own level count (§21.7.1.2, #1103).

* `--wave-suppress <entry>` excludes signals from the VCD, FST and XTrace
  dumps: a bare name is a module definition and removes every instance of it
  at any depth, a dotted name is one hierarchical path (an instance, an
  instance array or generate loop, or a variable with its array elements; the
  top-module name is optional), and a bare name that is not a module is a path
  below the top module. `--wave-suppress-module <name>` forces the module
  reading and `--wave-suppress-file <file>` (`-wave_suppress_file` in an args
  file) reads the list from a file. Excluded signals are dropped while the
  dump collects its signals, so a dump without a design's memories is faster
  and smaller than the whole-design dump; each entry reports what it removed,
  an include scope naming something inside an excluded scope dumps what it
  names, and a compiled artifact takes the options when it runs (#1104,
  contributed by Ganesh-TNL).

**Compatibility**

* Add VPI assertion objects, callbacks, coverage queries and controls (#1191).

* Support cocotb 2.0.x and 2.1.0 runner APIs (#1189).

**Maintenance**

* Move two-state bytecode lowering and its existing compiler tests into
  dedicated modules, preserving the compiler's public paths (#961).

**Documentation**

* Explain balanced `dist` schedules, seed-dependent ordering, and why equal
  histograms do not imply ignored seeds (#978).

**Validation**

* xezim `3656b110` with the release commits, built against xezim-core
  `ebd7886` (the core release commit), passes 8,159 default tests with five
  ignored tests (one deliberate difference from the reference simulator,
  four open gaps), plus the two JIT smoke tests, 55 further
  native-backend tests and the DPI tests on the nested-scheduler fallback.
  Core and parser pass 766 and 296 tests. Everything was built with
  Rust 1.100, the minimum supported version. The release commits change only
  version numbers, documentation and these notes.
* Artifacts written by 0.11.6 or earlier are refused with the "recompile
  with current xezim" message; recompile saved designs.
* Behavior that changes for existing designs: a run that SIGINT or SIGTERM
  stopped exits 130 or 143 instead of 0; a concurrent assertion runs its pass
  action on a vacuous success unless `$assertvacuousoff` is in effect; a
  second package of the same name, a typedef redefined with different text
  and an undeclared type name are errors (§3.13). For Rust users of the
  library, `Simulator::widths` is a `SignalWidths` instead of a `HashMap`.

### 0.11.6 — lower elaboration memory, constant expressions and runtime correctness (November 2026)

**Performance**

* Child net initializers share their declaration target expressions across
  instances, qualifying each target when needed instead of retaining a
  separate qualified expression per instance (§10.3.1, #721). Three alternating
  runs of the 32,768-instance synthetic fixture reduce median peak RSS from
  1,431 to 1,105 MiB (22.8%) and compile time from 8.40 to 7.89 seconds.
  The original full-design OOM remains unverified.

**Command line**

* `XEZIM_OOM_TRACE=memory.jsonl` streams phase, source, instance, table-count
  and resident-memory records during compilation and simulation. Periodic
  samples preserve the active work when a process is killed (#721).

* Informational flags run without a simulation worker. If its requested
  stack does not fit the address-space limit, startup retries smaller stacks
  without changing `XEZIM_STACK_MB`. Output remains available if its writer
  thread cannot start (#1111).
* `--max-time` accepts `fs` and rounds integer femtosecond values exactly to
  whole nanoseconds, including values beyond floating-point precision (#1113).
* Runtime plusargs read from `-f` and `-F` files reach the native DPI/VPI
  argument list in parsed order, including duplicates, when running a compiled
  artifact. The native view previously omitted file values (#1131).

**Correctness**

* Clocking inputs with an explicit positive skew retain history for each
  unpacked-array element, so indexed reads use the skewed sample (§14.4,
  #1137, PR #1138).

* Constant arithmetic uses the enclosing operand width before truncation,
  including conditional arms, real-math arguments, declaration initializers
  and packed-pattern elements (§11.8.2, #1096, #1109, #1125).
* Constant functions preserve real locals and declared formal/return types;
  integral expressions finish before conversion to a real destination
  (§6.12.2, §13.4.1, #1125).
* Qualified compilation-unit parameters survive module shadowing, and their
  dependent initializers and ranges retain compilation-unit scope
  (§3.12.1, #1109).

* Hierarchical references reach static task/function locals before their first
  call and preserve instance-specific storage (§6.21, §23.6).
* Preprocessor warnings preserve the run's exit status when stderr closes
  (§20.10, #1037).
* Typed constructor arguments use the caller's parameters; defaults and
  initializers use the constructed class's parameters (§8.8, §13.5).

* Typed constructor calls build the named class, including type parameters
  and specializations (§8.8, #1051).

* `randomize()` propagates aligned packed-concatenation equalities field by
  field and establishes unconditional hard bounds before translating bounded
  wide arithmetic. Satisfiable relations could exhaust the search budget or
  be rejected depending on constraint order (§18.5, §11.4.12, #1003).

* An index naming a class property selects the virtual interface it names:
  `dst[j] = src[j]` with `j` a property, `@(posedge vifs[idx].clk)`,
  `vifs[n-1]`, `vifs[cfg.idx]` and a static index copied a null handle or
  armed the wait on nothing, so the wait returned at once and its loop spun at
  one time step (§25.9, §9.4.2, #988, reported by Ganesh-TNL).

* `@(vif)`, `@(vifs[0])` and `@(cfg.vif)` on a virtual-interface variable wait
  for it to refer to another instance; they never resumed, or returned at once
  (§9.4.2, §25.9, #988, reported by Ganesh-TNL).

* An edge on a select of a class property (`@(posedge bus[1])`), on a property
  of a handle-array element (`@(posedge subs[1].clk)`), and an `or` list
  mixing a signal with a class property (`@(posedge clk or posedge h.rst)`)
  wait for their edges; they spun at one time step, or at the head of a
  `forever` loop missed the property's edge (§9.4.2, #993, reported by
  Ganesh-TNL).

* `randomize()` solves relations that read a signed variable unsigned
  (`row_bytes == line_width * 8` with an `int row_bytes`, `byte` or `shortint`
  sizes, `x < 32'h8000_0010` on an `int x`), products of two variables (`start
  + cnt * pitch - 1 <= top`), a wrapped side bounded by an open one
  (`(start_addr - 8'h70) <= top - row_bytes`), and `if`/`->` branches that
  fail only once enforced; these satisfiable classes returned 0 (§11.8.2,
  §11.4.3, §18.5, #994, reported by Ganesh-TNL).

* A signed member of a packed struct class property reads signed, a struct
  member's signedness decides a relation's (`m.s + 4'sd1 < l.s + b.u`
  sign-extended its left side), and `randomize()` solves `p.s inside
  {[-4:-1]}` (§7.2.1, §11.8.2, §18.5, #994, reported by Ganesh-TNL).

* A packed struct member that is a packed array of a typedef element (`t3_t
  [3:0][7:0] f0`), or whose dimensions live in its typedef, selects an element
  at every index on variables, ports, locals and formals, and an x/z index
  into it in compiled code reads x at the element width (§7.2, §7.4.1,
  §11.5.1, #984, reported by Ganesh-TNL).

* A non-ANSI port of a packed struct type records its members' packed shapes,
  so `arg.vec[1]` selects a byte on the port and in a callee whose formal has
  the port's name (§23.2.2.1, §7.4.1, #984, reported by Ganesh-TNL).

* An element select of a packed-array member of a call result (`set_td(a, i,
  j, k).f0[1][1][1]`) selects by the member's dimensions instead of a bit
  (§13.4.1, §7.4.1, #984, reported by Ganesh-TNL).

* `$size`, `$left`, `$right`, `$high`, `$low`, `$increment` and `$dimensions`
  of a select that leaves several packed dimensions (`$size(a3[1])`) describe
  the dimensions left (§20.7, §7.4.5, #984, reported by Ganesh-TNL).

* A path from a nested generate block through an enclosing one names the
  enclosing block's declaration when both declare the name (`g.x`, `g.f()`,
  `g.t`, `disable g.t`): the call recursed until the stack overflowed and the
  read gave the nested block's value. An interface or module instance of a
  generate block can be a value or path head in the block (a virtual interface
  handed to a class, `u.a[i].f = ...`), where it was undeclared, and `-> ev`
  in a method of a class declared in the block fires the class's own event
  (§23.6, §23.9, §25.9, §15.5.1, core #184 / #989, contributed by philipaxer).

* A generate loop's genvar reads its iteration's value in properties,
  sequences, covergroup bins, gate terminals, formal defaults, typedefs and
  the other items of the loop body; a formal, local, class member or property
  formal of the same name hides it (§27.4, §13.5, §8.3, §16.8, core #185 /
  #990, contributed by philipaxer).

* `disable lab.sub` of another process's block, from inside a nested `begin
  ... end`, stops that block and lets the nested block go on; it ended the
  disabling block too. `disable l[1].lab.sub` stops that iteration's block,
  not the first `sub` found (§9.6.2, #952).

* An unpacked array of unpacked structs declared in a generate block stores
  its elements member-wise (`g.q[2].f` read x), and `%p` prints an element or
  nested member of a generate block's variable (`q[2]`, `o.in`, `l[1].t[1]`)
  from its declared type (§7.2, §21.2.1.7, §27, #952).

* An assignment pattern written to a row of a multi-dimensional unpacked array
  assigns each element of the row, in a blocking store and in a continuous
  assignment: `c[0] = '{V, V}` on `logic [39:0] c [2][2]` and `assign c[0] =
  '{a, b};` left the row x. Rows of struct elements are spread too (§10.9.1,
  §10.10, §7.6, §10.3, #999, contributed by chuanseng-ng).

* A nonblocking store, a continuous assignment or a delayed nonblocking store
  to a packed struct element of an unpacked array writes the whole struct:
  `b[0][1] <= v` on `le_t [1:0] b [2]` kept one bit, and a row of two structs
  kept two (§7.4.1, §7.4.5, §10.4.2, §10.3, #997, contributed by
  chuanseng-ng).

* A packed element selected inside an unpacked array's element reads right in
  compiled code: `d[1][0]` on `logic [1:0][7:0] d [2]` is the low byte of
  `d[1]`, for queues, dynamic arrays, run-time indices and arrays of packed
  structs. It read `0X` or one bit. A three-dimensional array element at
  run-time indices read `000X`, and an x or z literal index read element 0
  instead of x (§7.4.1, §7.4.5, §11.5.1, #985, contributed by chuanseng-ng).

* `always_comb` and `always @*` follow a whole read of an unpacked struct that
  is a continuous copy of another (`assign q = p; always_comb c = q;`), of an
  element of an unpacked struct array (`c = pa[0]`) and of the whole array;
  they missed every change after time zero (§9.2.2.2, §9.4.2.2, §7.2, #991,
  contributed by ds54e).

* A store to an element of a multi-dimensional packed member of a struct array
  element (`sa[1].f0[3][7] = v`) was dropped, a nonblocking one kept one bit,
  and the same select in compiled code took one bit (§7.4.1, §7.2, §10.4.2,
  #984).

* An assignment pattern on a whole multi-dimensional unpacked array whose
  element is a multi-dimensional packed type assigns every element: `n =
  '{default: 80'h0}` on `logic [1:0][39:0] n [2][2]`, the same declaration
  initializer, and positional, keyed, nested and nonblocking patterns left
  every element x (§10.9.1, §7.4, §6.8, #1013, contributed by chuanseng-ng).

* Header parameters and ports hide wildcard-imported names throughout the
  module body; package functions and classes retain their own parameter values
  (§26.3, #995, reported by ds54e).
* Finite zero-delay phases stay in their timestamp through deferred events,
  mailboxes, semaphores and edge relays. Stall checks include local data and
  suspended loop control, while explicit limits retain their strict behavior
  (§4.4, #996, reported by Ganesh-TNL, contributed by Thomasb81).
* Collection call results and concatenations bind element by element to fixed
  array and queue formals, with per-call storage, reference aliases and staged
  output writeback. Handle members, package arrays and class-scoped associative
  queue elements preserve their collection contents (§10.10, §13.5,
  #1001, #1004, #1006, #1008, #1018, #1028, reported by Ganesh-TNL and
  auty1395, contributed by auty1395).
* Unpacked struct concatenations retain nested members, strings, real values
  and collection fields, including when the destination also appears in the
  concatenation (§10.10, #1035, reported by auty1395).
* Chained packed typedef indices retain their declared dimensions in compiled
  locals and members of selected unpacked-array elements (§7.4.1, #1002,
  reported by Ganesh-TNL).
* Whole multidimensional unpacked-array patterns spread across packed-array
  elements. Loaded artifacts retain parameter-keyed patterns and lexical struct
  widths, and prepared continuous assignments retain falling and turn-off delays
  (§10.9.1, §20.6.2, §10.3.3, #1013, #1014, #1015, #1016, reported by
  chuanseng-ng and ds54e, contributed by chuanseng-ng).
* Randomization preserves class typedef and specialization handles, solves
  sub-object back references jointly, and draws rand members of dynamic unpacked
  struct arrays. Concatenated `$countones` operands and inline caller-scope
  `foreach` constraints participate in the solve (§18.4, §18.5.9, §18.7,
  §20.9, #1010, #1020, #1022, #1024, #1030, #1034, reported and contributed
  by auty1395).
* Covergroups sample implicit cross operands in their owning instance's scope
  (§19.6, #1026, reported and contributed by auty1395).
* Clocking output edge skews drive on the declared edge. Aliases keep their
  clockvar identity and distinct pending drives survive checkpoint restart
  (§14.3, §14.16.2, #1032, core #186, reported and contributed by auty1395).

* Sparse integral constraints propagate through packed concatenations, squares,
  constant division and remainders, split packed fields and wide arithmetic.
  Wide array reductions and arrays beyond 8,192 elements join the solve, and
  indexed record fields retain their own dependencies (§18.5, §11.4.3,
  #1003, reported by Ganesh-TNL).


* Nested generate labels resolve within the declaring block and instance,
  including child functions and indexed generate arrays after cache or artifact
  reloads (§23.6, §23.8, §27.6, core #187 / #188, reported and contributed by
  chuanseng-ng).
* An inlined function hides its caller's loop constants while executing its
  body, then restores the caller's bindings before copying output arguments
  back to local variables or indexed destinations. Nested returns resume the
  innermost caller before output writeback (§13.4, §13.5.3, #1041 / #1042,
  reported and contributed by chuanseng-ng).
* Explicit static locals of automatic tasks and void functions retain shared
  state across clocked calls, nested blocks and conditional updates. Automatic
  and write-first locals keep their ordinary behavior (§6.21, #1049).
* `$dumpflush` waits until the threaded VCD writer has flushed preceding
  records, so another reader can see them during simulation (§21.7.1.6,
  #1047 / #1048, core #189, reported and contributed by ds54e).
* Closing stdout or stderr early preserves the run's exit status and waveform,
  including library and core diagnostics for runtime failures (§20.10, #1037 /
  #1038, reported and contributed by chuanseng-ng).
* Method formals written without a type keyword (`input [W-1:0] v`) keep
  their declared width, including class specializations, defaults and narrow
  expression actuals. Compiled results retain their specialized width, and
  packed-formal `foreach` loops use the bound width
  (§13.5.1, §11.8.2, §12.7.3, #1044, reported by Ganesh-TNL).
* Assignment patterns write unpacked-array slices in declared order, including
  dynamic arrays and class properties. Each item takes the element type, and
  all source values are read before the selected elements are overwritten
  (§7.4.5, §10.9.1, #1045, reported by Ganesh-TNL).

* Nets inside module instances resolve their drivers as top-level nets do: a
  drive strength on a continuous assignment or a net declaration assignment is
  kept, `%v` reports it, and several bit or part-select drivers of the same
  bits are all resolved (§6.5, §6.7, §10.3.4, §28.12, #1062 / #1063, reported
  by philipaxer, contributed by Thomasb81).

* An unsized `'0`, `'1`, `'x` or `'z` fills every bit of a net resolved by
  strength, as a weak or pull driver and as the released value of a strong
  one, on nets wider than 64 bits too (§5.7.1, §28.12, #1061, reported by
  philipaxer, contributed by Thomasb81).

* A tri0, tri1 or supply port merges with the net connected to it: the net
  outside pulls as the port does, with or without a driver, also on a bit or
  part select, across an instance array and when the net has the port's name.
  A tri0 or tri1 net driven only through selects pulls the bits they release
  (§6.6.5, §23.3.3.7, #1060, reported by philipaxer, contributed by
  Thomasb81).

* An `interconnect` array takes the types of the ports bound to its elements,
  so a `real` nettype element carries its value, and an interconnect bound to
  a struct nettype port, whole or as an array element, keeps the struct's
  members (§6.6.7, §6.6.8, §23.3.3.7.1, #1039 / #1040, reported by ds54e,
  contributed by Thomasb81).

* A `disable`, `break` or `continue` run in a `forever` body before the body's
  delay ends the iteration there. `disable` of a process's own top-level
  block, an `always` body or a named `forever` body stops that block, and `%m`
  in such a body names it (§9.6.2, §12.8, #1068, reported and contributed by
  chuanseng-ng).

* Each driver of a net applies its own rise, fall and turn-off delays before
  the net resolves them. A primitive's fall delay used to delay the whole net,
  so `buf #(1,5) g(w,a); assign #(1,1) w=a;` read 1 where the drivers
  disagreed (§28.16, §28.12, #1065, contributed by ds54e).

* Delayed tristate and MOS primitives that share a net are resolved with the
  net's other drivers; the net read as the last such primitive alone,
  undelayed. A primitive with a zero rise delay (`buf #(0,5)`) falls after its
  fall delay (§28.6, §28.7, §28.16, #1065).

* A UDP output that shares its net with a continuous assignment or another UDP
  is one driver of the resolved net; the last writer used to win (§29.3,
  §28.12).

* A whole-variable nonblocking assignment after a partial one to the same
  variable in the same time step wins: `bus.vld <= 1'b0; bus <= PKT;` in a
  task, initial block or class method left `vld` at 0. This covered struct
  members, bit-, part- and indexed part-selects, concatenations, and
  interface, package, generate, submodule and virtual-interface targets. A
  queued partial update also keeps a blocking write to the variable's other
  bits (§4.6, §10.4.2, #1050, reported and contributed by Ganesh-TNL).

* A nonblocking assignment to a class property is sized by its declared type.
  Through a handle or the class name, a property wider than 32 bits kept only
  its low 32 bits, a `real` one (also through a type parameter) took an
  integer, a `super.` one was dropped, and one sharing a module signal's name
  wrote that signal (§10.4.2, §8.5, §6.12, #1050, reported and contributed by
  Ganesh-TNL).

* A reference through an interface modport (`ci.drv.bus_a`) names the
  instance's own variable; writes went to a copy that reads did not see
  (§25.5, #1050, reported and contributed by Ganesh-TNL).

* A member of a packed-struct static class property (`C::sp.vld`, `h.sp.addr`,
  `sp.hdr.tag` inside the class) reads the static's value; it read 0 (§8.9,
  §7.2.1, #1050, reported and contributed by Ganesh-TNL).

* `wait fork` no longer waits for a grandchild whose parent finished before
  it, including in DPI-exported tasks; `disable fork` and `kill()` still
  terminate it (§9.6.1, §9.6.3, §9.7, #1072, reported and contributed by
  chuanseng-ng).

* A packed array or packed struct compared with a bare assignment pattern (`a
  == '{2,2,2,2}`, `ps != '{lo:1, default:2}`) takes the pattern in the
  operand's type and compares the two packed values bit for bit, from every
  declaration form: a variable, a packed member or element of an unpacked
  aggregate, a class property (also through implicit `this`), a function
  result or formal, a plain vector, a parenthesized operand, a continuous
  assignment and a concurrent assertion. The pattern was concatenated at its
  items' 32-bit widths, so the comparison always reported unequal (§10.8,
  §10.9, §11.4.5, §11.4.6, #1043, reported by Ganesh-TNL, contributed by
  Thomasb81).

* `===` and `!==` on unpacked arrays, queues, dynamic and associative arrays
  and unpacked structs compare the elements' 4-state bits; they answered
  "exactly equal" for any two same-shaped arrays (and "not equal" for
  associative arrays). `==?`/`!=?` compare unpacked arrays and structs
  element-wise, and `==`/`!=` compare module-level associative arrays by
  content (§11.4.5, §11.4.6, §7.8, #1043, reported by Ganesh-TNL, contributed
  by Thomasb81).

* `==` and `!=` on unpacked arrays and structs are x when x or z elements
  leave the relation open, and a differing element decides wherever it sits;
  both answered 0, and an element differing after an x one was ignored
  (§11.4.5, #1043, reported by Ganesh-TNL).

* An element select of a packed-array member of a packed struct reached
  through a class property (`h.frame.lanes[0]`, `frame.lanes[0]` in a method,
  `arr[i].lanes[0]` of an array property) reads and writes the element;
  indexed and constant part-selects (`lanes[0 +: 2]`, `lanes[1:2]`) address
  lanes, not bits; `super.frame.lanes[0] = v`, `foreach (frame.lanes[k])` and
  an ascending inner member (`g.pairs[0].pair[0]`) select the declared
  element. The select read one bit and a write through a typedef-typed member
  hit the wrong bits (§7.2.1, §7.4.1, §11.5.1, §12.7.3, #1046, reported by
  Ganesh-TNL, contributed by Thomasb81).

* An explicit import of a package nettype (`import p::N; N w;`, in a module
  body, a module header or at compilation-unit scope) declares nets of that
  nettype; elaboration stopped with "Symbol 'N' not found in package 'p'". The
  resolver named after `with` is the package's function, even where the
  importing module declares a function of the same name, a typedef or nettype
  of the same name in another package no longer takes the imported nettype's
  place, and a nettype that two wildcard-imported packages declare is an error
  where it is used (§26.3, §6.6.7, #1083, contributed by ds54e).

* A delayed continuous assignment to a vector net takes the rise delay when
  its value changes to x or to a partly-z value, as for any change other than
  one to 0 (fall) or to z (turn-off): `assign #(4,2) w = x;` changed `w` after
  the smallest delay, the gate rule §10.3.3 keeps for a scalar target. This
  covers net declaration assignments, `[0:0]` vectors, packed-struct nets and
  a select another driver overlaps (§10.3.3, §28.16, #1076, contributed by
  ds54e). A whole vector variable follows the same rules, and an assignment to
  a part-select or bit-select that no other driver overlaps, and a primitive
  whose output is a bit-select (`and #(4,2) g(w[2], a, b);`), apply their fall
  and turn-off delays; they took the rise delay for every change. Disjoint
  select drivers of one net that change in the same step keep their own
  delays: `assign #2 d[3:0] = a; assign #5 d[7:4] = b;` changed both halves
  after 2 (§10.3.3, §28.16, #1076).

* A warm `--cache-dir` run starts continuously driven nets at x before their
  drivers' first update, as an uncached run does; with the prepared tables
  from the cache they started at z, so `assign #2 w = a;` read z at t1 and a
  zero-delay loop read z for the whole run (§6.7.1, #1079, contributed by
  ds54e).

* A continuous assignment of a structure pattern gives an unpacked array
  member every element its nested pattern sets by `default:`, by index key (a
  parameter name too), by type key or by replication (`assign v = '{tag: x, a:
  '{default: x}};`), and a structure-level `default:` or type key reaches the
  members and elements of nested arrays and structures, through a child
  module's output port and on nets of a user nettype with or without a
  resolver. The array member read 0, or x on a nettype net, and a replication
  set only its first element (§10.9.1, §10.9.2, #1081, reported by ds54e).

* A `defparam` cannot set a parameter that cannot be overridden, wherever the
  child is defined: a body `parameter` of a module that has a parameter port
  list, a `localparam`, a type parameter, or a parameter of one of the child's
  generate blocks. With the child in another file, the value was applied or
  dropped without a message (§23.10.1, §6.20.1, §6.20.3, core #199,
  contributed by chuanseng-ng).

* A `defparam` written in a generate block reaches that block's instances. It
  was dropped, so `u.A` kept its default (§23.10.1, §27).

* A bind directive with several instances (`bind t c #(3) a(), b();`) binds
  each of them, also in the colon form and into an instance path. A bound
  array of instances builds its elements, and a bind directive the parser
  cannot read is an error (§23.11, §23.3.2, core #200, contributed by
  chuanseng-ng).

* A module can name an instance that a compilation-unit `bind` adds to it
  (`a.y`), from its own processes and from below through an upward name.
  Another top cannot (§23.11, §23.8, core #201, contributed by chuanseng-ng).

* A variable declared through a type parameter has the members of the type the
  parameter is bound to. This covers class-method locals and formals of every
  kind, collections, class typedefs of `T`, structs with `T` members, static
  properties, static methods called through a handle, and module, interface
  and program subroutine locals. Member reads returned 0 while the whole value
  was right. A store into an element of a packed-struct or packed-union array
  local is fitted to the element's width: `a[0] = '0;` kept one bit, so later
  member writes read x (§6.20.3, §8.25, §7.2, §10.7, #1082, reported by
  Ganesh-TNL).

* A later ANSI port that omits its direction, port kind and data type takes
  all three from the port before it; a port that gives any of them takes only
  the direction. In `input logic [7:0] d, input clk, rst_n` the port `rst_n`
  is one bit. A list opened by a port kind or packed dimensions now parses as
  ANSI (§23.2.2.3, #1078, reported by ds54e).

* The equality operators compare parenthesized unpacked arrays and structs
  element by element (member by member): `(a) === (b)` was 1 for two different
  arrays and `(a) == (b)` x, so a UVM `compare()`, whose comparer macros write
  `(LVALUE) !== (RVALUE)`, reported differing `uvm_field_array_*` and
  `uvm_field_sarray_*` fields equal. A call returning a fixed-size, dynamic
  array or queue compares its returned elements too (`f() == g` was x)
  (§11.3.2, §11.4.5, §13.4.1, #1085, reported by philipaxer).

* An unpacked array of unpacked structs copies member by member between
  differently shaped arrays: fixed-size to dynamic or queue and back,
  variables and class properties (`da = fx` in a method, `g = h.fx`), and out
  of a function, also a local queue or dynamic array of structs. The copy had
  the right length and default members, or was empty. A member written from a
  variable into an element of a subroutine's local dynamic array of structs
  (`d[i].a = s[i].a`) was taken for the whole struct and lost (§7.6, §7.2,
  §13.4.1, #1057, reported by Ganesh-TNL).

* `sort()` and `rsort()` with `with (item.<member>)` order a queue of packed
  structs by the member: the members were unbound, every key read 0 and the
  queue kept its order. `sort`, `rsort`, `min`, `max` and `unique` compare
  elements and keys at their full width and as their type does: a value wider
  than 64 bits was cut to its low word, a signed `int` sorted as unsigned
  (`'{0, 5, 7, -10, -3}`) and a `real` by its bit pattern. A signed packed
  member read in a `with` clause is signed, and a pattern pushed into a queue
  of packed structs (`q.push_back('{k, v})`) takes the element type (§7.12.1,
  §7.12.2, §7.12.3, §10.9, #1059, reported by Ganesh-TNL).

* A call returning an unpacked array, used as a whole operand of `inside`,
  `case ... inside`, `%p`, `$size` or an unpacked array concatenation, reads
  the elements it returns and runs once: `v inside {f()}` compared `v` with 0,
  `%p` printed 0 and a constraint `x inside {f()}` drew 0. A bare call in a
  class method (bound to the class first), `this.f()`, `pkg::f()`, `C::f()`
  and a method known by its `extern` or `pure virtual` prototype are
  recognized as returning an array, also for `size()`. An associative array
  variable in an `inside` set contributes its elements (§11.4.13, §21.2.1.7,
  §13.4.1, §18.5.11, #1036, reported by git-hevangel).

* `$urandom(seed)` reads its seed and never writes the generated value back
  into it, whatever the argument's storage or context (a `for` loop over a
  seeded index ran once). The seed now initializes the calling thread's
  generator: the calls without a seed that follow repeat for the same seed,
  and other threads are untouched. A seeded call returns the same value as
  before (§18.13.1, §18.14.2, #1058, reported by Ganesh-TNL).

* A property a subclass redeclares hides the base property only in code
  written in the subclass. Base-class methods (`f.add()`, `f.n++`), base-type
  handles at any link of a chain (`b.f.tag`, `b.f.n = 50`, `b.f.add()`) and
  `super.f` keep the base's property, also when one of the two is static. A
  sequencer that declared its own `m_req_fifo` took the requests, and the
  driver waited in `get_next_item` forever (§8.14, §8.15, #1064, reported by
  philipaxer).

* A member write to a packed-struct static class property (`Cls::sp.m = v`)
  updates the shared cell, and an element select of its packed-array member
  (`Cls::sp.lanes[0]`, `sp.lanes[1]` in a method) slices it. The write went to
  a stray copy that only module-scope reads saw (§8.9, §7.2.1, §7.4.1, #1046,
  reported by Ganesh-TNL).

* `$root.top.u.s.m` reads like `top.u.s.m`, and `top.u.s.lanes[i]` selects the
  element; both read x or a single bit. In a module instance, including every
  top of a multi-top design, `s.pairs[1].pair[0]` and an unpacked struct's
  `us.lanes[0]` select whole elements in declared order (§23.6, §7.2.1,
  §7.4.1, #1046, reported by Ganesh-TNL).

* A member of an element of an ascending packed array of packed structs inside
  a struct (`b.slots[0].dir` on `hdr_t [0:2] slots`) reads the right element
  in continuous assignments, `always_comb` and functions, through ports and in
  instances; `slots[0]` read x and `slots[2]` read element 0 (§7.4.1, §7.2.1,
  #1088, reported by Ganesh-TNL).

* `push_back`, `push_front` and `insert` on a queue of queues or of dynamic
  arrays store a concatenation (`{1, 2}`, `{tmp, 3}`) or an assignment pattern
  (`'{3, 4, 5}`, `'{3{7}}`) as the new row; the row was empty, or had one
  element for a class property or task local (§7.10.2.2, §10.10, #1086,
  contributed by chuanseng-ng).

* Real math functions in constant expressions, including logarithms,
  trigonometric functions and nested real/bit conversions, produce their
  real results at elaboration. `$rtoi` can use those results in dimensions,
  and parameter substitutions in subroutine signatures preserve the declared
  width and signedness. Recompile saved designs made with an earlier build
  (§11.2.1, §20.5, §20.8.2, #1089, reported by ds54e).

* Continuous assignments passing an unpacked struct array to a function
  reevaluate when an element's member changes, including nested members and
  instance-scoped arrays; the result previously retained its old value
  (§10.3.2, §7.2, #1090, reported by ds54e).

* A scope randomize call without the `std::` prefix outside a class,
  `randomize(x)` or `randomize(x) with { x == 9; }`, solves its variables as
  `std::randomize` does; it returned 0 and left them unchanged (§18.12,
  #1105).

* A `release` of a forced net run from an `always` block returns the net to
  a driver that reads no signal (`wire w = 4'h5;`, `assign w = 4'h6;`); the
  net kept the forced value, so such nets stayed `'x` after a UPF power-up
  (§10.6.2, #1121).
  Re-evaluating the driver also preserves the releasing procedure's `%m`.
* Restoring a checkpoint preserves the complete continuation of a process
  that forked before the save; omitted continuation-cache entries could
  misnumber shared statement lists (Annex D.9, §9.3.2, #1115).
* Deleting an associative-array element of unpacked struct type removes its
  member cells even after an assignment-pattern store. Residual members made
  `num()` and `exists()` report deleted entries (§7.9.2, #1124).
* UPF root-scope element paths resolve without a leading dot, so root power
  domains corrupt and release their connected child outputs (core #206).

**Performance**

* Deferred instance type contexts share exact-equal type, width and array-query
  maps, including the thread-local snapshots used during materialization.
  A synthetic 2,048-instance design with 64 type parameters peaks at 269 MiB
  instead of 449 MiB; different widths and bounds remain independent
  (§6.20.3, §20.7, #721).

* Unused compilation-unit properties and sequences remain on one root for
  validation instead of being copied into every unrelated module definition.
  A synthetic case with 1,024 unused modules and four 512-term properties
  peaks at 35 MiB instead of 1,141 MiB (§3.12.1, §16.8, §16.12, #721).

* Edge-dispatch plans execute serially by default
  (`XEZIM_PARALLEL_SERIALIZE=1`). Set it to `0` to allow worker threads
  when the parallel dispatcher qualifies.

* Callable locals with literal or name-free dimensions stay shared during
  elaboration, avoiding copies for unrelated parameters (§6.20.2, #721).

* Preparing parameterized modules preserves shared function/task bodies when
  local declarations need no dimension or type folding. The public core #192
  reproducer's peak requested heap falls from 150.3 MB to 9.7 MB; genuinely
  instance-specific rewritten bodies still retain their own storage (§13.3,
  §13.4, #721).

* The class collector also runs when the name-keyed store has grown by 100,000
  values, so objects with large array members are reclaimed before 20,000 of
  them exist: 16,384 objects with a 256-byte array peak at 156 MB instead of
  1.5 GB (§8.7, #1054, contributed by Thomasb81).

* The command line simulates on the large-stack worker it already runs on
  instead of reserving a second stack; a run under a 4 GiB address-space limit
  no longer fails at the default stack size (#1055, contributed by Thomasb81).

* An instance's initial block is materialized when its process starts, not at
  setup: 512 instances of a 512-statement block take 47 MB instead of 349 MB
  after scheduling, and 4 ms instead of 254 ms (§9.2.1, #1056, contributed by
  Thomasb81).

* The reference census of dotted names is released when the last compilation
  session ends (xezim-core #191, contributed by Thomasb81).

* A constant-function call during elaboration (a generate condition, a
  dimension or a parameter that calls a package function) shares the design's
  typedef tables instead of copying them on every call, and copies of an
  elaboration share its typedef table until one of them is written. 64
  generate conditions calling a package function beside 256 packed-struct
  typedefs take 0.89 G instructions instead of 4.67 G, 256 calls beside 1,024
  typedefs 3.6 G instead of 63.8 G, and 2,048 typedefs peak at 373 MB instead
  of 484 MB (§13.4.3, #721, reported by amal-khailtash).

* Finished fork children release origin and scope metadata after their last
  reader, while retained process handles, diagnostics, callbacks and
  checkpoint restoration retain the state they need (§9.3.2, §9.7, #1118).
* Repeated module and interface task calls share immutable continuation bodies
  for forks and nested blocks with timing controls. Each invocation retains
  its own arguments and locals; checkpoint designs keep the serialization
  path. The startup checkpoint scan visits shared source once and skips
  runtime value tables (§9.3, §13.3, #1127).

* Checkpoints omit the derived class-property owner index and rebuild it
  from restored shared class definitions. Serializing this cache copied each
  declaring class once per property and greatly inflated restored memory
  (Annex D.9, §8.3, #1116).

**Build**

* Building from source requires Rust 1.100 or newer. The simulator, core and
  parser share this minimum supported Rust version, checked directly in CI
  for default and optional native-backend builds.

* Native C/C++ dependencies, DPI libraries and build shims default to Clang
  and LLVM archive tools. Linux x86_64 Rust builds link through Clang and
  Rust's bundled LLD. Local core overrides now live in the ignored
  `.cargo/local-core.toml`, preserving the tracked compiler configuration.

### 0.11.5 — generate-block scopes, checkpoints, class and randomization correctness (November 2026)

**Command line**

* `--relax-library-packages` (`XEZIM_RELAX_LIBRARY_PACKAGES=1`) compiles the
  packages a `-v` library file declares, as if the file were also a source
  file; by default a library file supplies only modules, interfaces,
  programs and primitives (#937, requested by Ganesh-TNL). A package a
  source file declares wins.
* Checkpoints: `--save-at <time>[,<file>]` saves the state at the end of a
  time slot and `--restore <file>` continues from it, and `$save`,
  `$incsave` and `$restart` do the same from the design (IEEE 1800 Annex D,
  #738). A restored run prints what the uninterrupted run prints after the
  saved slot; open files are reopened at their positions, plusargs come from
  the restoring command line, and a checkpoint of another design or xezim
  build is refused. The interpreter, `XEZIM_JIT` and `XEZIM_AOT` may differ
  between the two runs. Not yet restored: a process forked to call a task
  while it is still inside the task, which is refused with an error.
  `XEZIM_CKPT_AUDIT` lists the fields a run changes after setup.
* On the command line, `-svseed <n>`, `-seed <n>`, `-svseed=<n>` and
  `-seed=<n>` seed the run, as they did in args files; they were read as a
  glued `-s<top>`. `-sv_seed=<n>` is accepted in both places. A run given a
  seed prints `[xezim] seed: <n>` on stdout, so the output and the `-l` log
  name it, and `+seed=random` prints the seed it drew there too instead of
  on stderr. `-top <module>` is `-s <module>`, on the command line and in
  args files.

**Correctness**

* A generate block is a scope of its own. Each definition gets a scope tree
  and a binder that resolves every simple name, and the generate rename
  follows that binding:
  - an unlabelled block keeps its data under `genblk<n>` (§27.5, §27.6);
  - a bare upward subroutine call resolves through the instance tree
    (§23.8.1);
  - a `disable` names its block by path (§9.6.2);
  - a block's typedefs are the block's (§6.18);
  - an undeclared bare name inside an instance is an error, as it is at the
    top level (§6.10, §23.9).

  (#952, contributed by philipaxer)
* A generate block's tasks, functions and processes take their time scope and
  clocking blocks from their instance (§3.14.2.1, §14.3, contributed by
  philipaxer).
* A task or void function with no written lifetime is static on the compiled
  tier too, so a local or output formal that carries a value keeps it between
  calls from a clocked process (§6.21, §13.3.1, #970, contributed by
  philipaxer). A subroutine whose variables are all written before they are
  read stays inlined.
* An implicit net created inside a sub-module counts as declared for a later
  initializer in that module (§6.10, #982, #983, contributed by davekeeshan).
  An implicit net of one module no longer declares the same name in an
  unrelated one. An implicit net used in a generate block belongs to that
  block: each loop iteration has its own, and `g[0].n` reaches it.
* Array queries and `$bits` over a generate-block variable are answered from
  its declared shape, also from outside the block (`$size(g[0].arr)`)
  (§20.6.2, §20.7, xezim-core#178, xezim-core#179, contributed by
  chuanseng-ng).
* A comparison between two elements of a class-member array in a compiled
  method (`base[i] < base[j] + len[j]`) evaluates at the elements' declared
  width; it used only their lowest bit (§11.6.1, #977, #980, contributed by
  shabbarvejlani).
* A `foreach` modulo equality on array elements (`(base[i] % sz[i]) == 0`)
  is solved by drawing the element from its congruence class, within the
  element's `<`, `<=`, `>` and `>=` bounds. `randomize()` used to report no
  solution (§18.5.8.1, #976, #979, contributed by shabbarvejlani).
* A bit, part or element select written to a class property lands. This
  covers properties declared through a typedef or an enum, and `int`,
  `byte`, `shortint` and packed struct or union properties; the write was
  dropped (§7.4.1, §6.11, #972, #973, contributed by davekeeshan).
* A select past an associative array's dimensions selects into the element
  (`a[k][3]`, `p[k][1]`, `p[k][3:2]`), and elements of multi-dimensional,
  offset and ascending packed types are stored whole (§7.8, §7.4.1, §11.5.1,
  #956, #958, #957, #959, contributed by chuanseng-ng).
* A static method called through a handle runs on the handle's declared class
  and specialization (§8.23, §8.25, #953, #954, contributed by davekeeshan).
  This holds through a null handle and in compiled code, where it returned 0,
  and through a base-typed handle to a derived object, where it ran the
  derived class's method.
* `@(posedge x)`, `@(negedge x)` and `@(edge x)` on a class property or a
  procedural local wait for the transition; they returned at once (§9.4.2,
  #950, #951, contributed by davekeeshan). The edges follow Table 9-2 on the
  LSB, and `or` lists and `iff` guards over class properties wait for their
  own transitions.
* VPI handles to an unlabelled generate block's variables read the block's
  own value (§27.6, §37).
* A typedef that depends on the genvar of a generate-for block inside an
  instance has each iteration's width (§6.18, §27.4).
* `$unit::x` in a generate block that declares `x` reads the compilation
  unit's `x` (§3.12.1).
* Regression suites for base-class properties shadowed by a derived class's
  parameter or static (§8.14, #944, #960, contributed by Thomasb81).
* A class property that a derived class redeclares as a `localparam`,
  `parameter`, `static` property or typedef resolves in the scope of the
  reference (§8.14, §8.23, #944, reported by Ganesh-TNL). This covers
  `this.x`, bare `x`, compound, select and nonblocking writes in base
  methods, base-typed handles (package-qualified ones included), collection
  elements, static handles and member chains, base-class constraint blocks
  and inline `randomize() with` blocks. Writes went to the derived class's
  static or constant.
* A `foreach` over a packed array of packed structs, or over another
  multi-dimensional packed class property, covers every element: in a
  constraint `foreach (c[i]) c[i].valid == 1'b1` is solved and checked, and
  a procedural loop runs once per element instead of once (§7.4.1,
  §18.5.8.1, #928, reported by Ganesh-TNL).
* Live frames of different processes that declare a local of the same name
  each keep their own type, and switching between them no longer rescans the
  module's struct and packed-layout tables; the reporter's matrix drops from
  78 s to under a second. A fork child's block local named like a variable
  of its parent keeps its own value (§6.21, §9.3.2, #943, reported by
  Ganesh-TNL).
* An ascending packed array of a multi-bit typedef (`u8_t [0:7]`) declared as
  a non-ANSI port keeps its element order; it was mirrored across the port.
  A module-local typedef no longer sizes such a port at 32 bits per element,
  packed struct-array ports get their shape, and a module-local
  unpacked-array typedef keeps its dimensions in a submodule (§7.4.1,
  §23.2.2.1, #942, reported by Ganesh-TNL). A function local or formal with
  an ascending outer packed dimension no longer comes back element-reversed
  from a continuous assignment or `always_comb`.
* A compiled read of a module-scope queue or dynamic-array element at index
  64 or above read x, so a `for` loop `t += q[i]` over 65 elements summed to
  0, and a read past `size()` returned a stale element (§7.5, §7.10). Such
  reads now use the live collection.
* `s += x` on a 2-state local inside a `foreach` of a compiled function kept
  `s` at x (§6.11.1). `d[i] = new[n](d[i])` keeps the row's elements
  (§7.5.1), and `$size` and the other array queries of a class member's
  dynamic array of fixed rows, and `$bits` of a module-scope row, count the
  row (§20.6.2, §20.7).
* In a design with more than one top-level module, a `$unit` nettype's
  resolution function runs; the net read one driver alone. Two drivers of a
  nettype without a resolution function, through ports or from a child and
  its parent, are an error, as §6.6.7 requires.
* A read of a queue or dynamic-array element at or past `size()` gives the
  element type's default (x, 0, null or "") instead of the element a
  `delete`, `pop_front` or `pop_back` left behind (§7.10.1, §7.8.6, #949 and
  #948, contributed by davekeeshan). This includes a row of a fixed array of
  queues, `fq[1][3]`, and a queue of class handles, which reads null.
* A package array whose first dimension is sized by a parameter,
  `logic [31:0] d [N][2]`, keeps all its dimensions (§7.4.2, §26.2, core #169
  and #168, contributed by chuanseng-ng); `p::d[3][1]` read 0.
* A user-defined nettype without a resolution function takes an
  assignment-pattern driver through an output or inout port (§6.6.7, core
  #170, #945 and #946, contributed by ds54e); the parent net read 0 in every
  member. A continuous assignment that selects into such a net,
  `assign p.V = v;`, is now an error (§10.3).
* A name declared nowhere in the design is an error in a class parameter
  override, nested ones included (`R #(A #(bad))`), in a class
  value-parameter default and in a class property or package variable
  initializer (§6.20.2, §8.25, #947 and #888, contributed by Ganesh-TNL).
  Literals and system calls in a nested override, such as `8'hFF`,
  `$clog2(16)` and `10ns`, are not taken for names.
* A whole-struct write through a port reaches an instance-array element
  actual and a nested struct member actual member by member (§23.3.3.5,
  §7.2, core #166 and #917, contributed by ds54e); the parent read every
  member as 0.
* A nonblocking assignment to a row of a multi-dimensional unpacked array,
  `q[1] <= x`, updates every element of the row (§10.4.2, §7.6, #906,
  contributed by auty1395).
* A class specialized by a parameterized virtual interface, `res#(virtual
  mon_if)`, is the same type under each spelling, and `$cast` to it succeeds
  (§8.25, §25.9, #908, contributed by auty1395).
* A class-typedef formal of a 2-state type is 2-state, and a function-name
  return variable has the declared width before the method compiles
  (§6.11.2, §13.4.1, §8.25, #910, contributed by auty1395).
* `C::q` and `D::q` of a static queue copy the queue in a whole-array
  assignment, also through a subclass (§8.23, §8.9, §7.6, #912, contributed
  by auty1395).
* Assigning a struct class property copies its nested struct and queue
  members (§7.2.2, #914, contributed by auty1395).
* `unique {a, b}` over rand dynamic arrays, fixed-size arrays and scalars
  makes every element distinct; `randomize()` failed, or allowed duplicates
  with a scalar in the list (§18.5.5, #918, contributed by auty1395).
* A continuous assign that calls a function reading a member of a
  packed-struct formal is compiled instead of interpreted (§7.2, §13.4,
  #923, contributed by auty1395).
* A class queue of unpacked structs keeps its declaration initializer,
  element by element (§7.10, §10.9, #926, contributed by auty1395).
* Shift, `/`, `%` and `**` on a property sized by a class parameter give
  the right result once the method runs compiled (§11.4.10, §11.4.3, #929,
  contributed by auty1395).
* A bare identifier used as the key of an array assignment pattern,
  `'{ CMD_VOUT : v }`, is an index (§10.9.1, #931, contributed by
  davekeeshan); the item was dropped. A type name as the key is still not
  supported.
* A time or real bound of an `inside` range keeps the integers it covers,
  `x inside {[0:2000ns]}` (§11.4.13, #933, contributed by davekeeshan);
  `randomize()` failed every trial.
* A fork child's write of the value a shared automatic held at the fork
  reaches the parent, whether the child or a sibling changed it before;
  and a child that only received a sibling's write no longer sends it back
  over the parent's own later write (§6.21, §9.3.2, #935, contributed by
  davekeeshan).
* The dead-clock watchdog fires only when the awaited signal has no live
  driver, so a control signal held during a slow power-up is not reported
  (#938, contributed by davekeeshan).
* `$cast` takes a scoped and a bare spelling of one class or
  specialization for the same type, a bare `new()` inside a parameterized
  class keeps the active specialization, a program `initial` process that
  calls a class task across a delay keeps its context, and a compiled
  method keeps a real type-parameter return real (§8.16, §8.25, §24.3,
  #940, contributed by Thomasb81).
* An instantiated module's `import` of a package the design does not
  declare is an error at that import (§26.3, #937, reported by Ganesh-TNL).
  The import was skipped, so a name used from the package was reported as
  undeclared, or nothing was reported. A package declared in a `-v`/`-y`
  library file is still not compiled, since a library file supplies only
  modules, interfaces, programs and primitives; the error now notes where the
  library file declared it. An error inside a module adopted from a library
  file names a line of that file instead of a line of a primary file, and
  `import std::*;` no longer fails with "Package 'std' not found".
* A function or task declared in a generate block belongs to that block
  (§23.9, §27.6, #897, reported by philipaxer). A bare call from the block's
  processes, continuous assigns, other subroutines or nested blocks, and a
  `disable` of its task, bind to the innermost enclosing block that declares
  the name, then to the module; a formal shadows same-named block data; a
  block's task no longer collides with a same-named module task. Two blocks
  that each declared `look()` both ran the one inserted last, and a
  generate-for in an instance left its calls on the module's table.
* A `[N]` array declared in a generate block and sized by a module-level or
  package parameter is a fixed array (§7.4.2, core #162). It was registered
  as associative as well, so `foreach` ran zero times and reads gave x.
* `.*` connects no null port or unnamed port expression of a non-ANSI child,
  and the missing-connection check no longer reports their placeholders
  (§23.3.2.4, core #163).
* An upward hierarchical name is resolved at elaboration to the nearest
  enclosing scope it names (§23.8, #890, reported by Ganesh-TNL): the module
  name of an enclosing instance (`node1.req1` in a module bound into an
  instance of `node1`), a child instance of an enclosing scope, or an
  enclosing scope's generate label, in continuous assigns, procedural blocks,
  function bodies, event controls, generate blocks and on the left-hand side
  of a store. Such a name used to fall back to a same-named signal of the
  top module. A class collection reached through a handle named by an
  instance path (`u_n.obj.arr[k]`) reads and stores the object's collection
  instead of x (§23.6).
* A real stored into an integral target rounds to the nearest integer, ties
  away from zero, at the target's declared width on every store path
  (§6.12.2, #889, reported by Ganesh-TNL): associative-array elements of any
  key type and nesting, class instance and static properties, including
  inherited ones and those reached through handle chains or copied from task
  and constructor formals, struct members of collection elements and package
  structs, and `ref` formals. `%d`, `%h`, `%o`, `%b` and `%c` of a real
  argument print the value converted to a 32-bit integer; they printed the
  real's digits or its IEEE-754 bits.
* A subroutine local's packed geometry no longer leaks into another
  subroutine's same-named local (§23.9, #916, reported by Ganesh-TNL). After
  a function declaring `u8_t [0:7] v` had run, a compiled function with a
  plain `logic [63:0] v` wrote single bytes through the stale geometry when a
  statement fell back to the interpreter. A fresh local's registration is
  removed when its call ends, and compiled code's fallbacks shadow stale
  bare-name geometry.
* A class property whose type is a packed struct with packed dimensions
  written before the declarator, `rand cand_t [0:2] a;`, a
  `typedef cand_t [0:2] carr_t` or an inline `struct packed {…} [0:2] a`, is
  a packed array of structs (§7.4.1, §6.20.2, §18.5, #928, reported by
  Ganesh-TNL): `a[i]`, `a[i].f`, `this.a[i].f`, nested and 2-D selects read
  and write the element's bits, and constraints on `a[i]` and `a[i].f`
  (equality, `inside`, `dist`, implication, `soft`, cross-element,
  part-selects) are solved at the property's full width. The dimensions were
  lost with the typedef name, so `a[i]` read 0 and such constraints were
  dropped. Still open: a field named through a `foreach` loop variable,
  `foreach (c[i]) c[i].valid == 1'b1`, and an unpacked array of struct
  arrays, `cand_t [0:1] g[2]`.
* The array reductions `and()`, `or()`, `xor()` and `product()` keep every
  bit of elements wider than 64 bits in the evaluator and the solver, element
  chains such as `a[0] + a[1]`, `a[0] - a[1]` and `a[0] + b[0]` accept
  targets above 2^64 - 1, and `unique {a}` over wide elements no longer
  disables the rest of the constraint set (§7.12.3, §18.5.8, #928, reported
  by Ganesh-TNL). Only `sum()` had the wide path.
* A collection of virtual interfaces keeps its element handles when passed
  as a subroutine or constructor argument (dynamic, queue, fixed, 2-D,
  typedef'd, `ref` or `output`, or an interface instance array as the
  actual), declared as a task local, returned from a function, or held in a
  2-D class property (§13.5.1, §23.9, §25.9, §25.10, #925, reported by
  Ganesh-TNL): `f[i] != null`, `f[i].sig`, `@(posedge f[i].clk)` and
  `wait (f[i].sig)` resolve through it; the elements read null or x. Still
  open: `f[i][j] != null` and `.sig` reads of a fixed-size 2-D formal, and a
  module-scope 2-D array variable of virtual interfaces.
* A module's own package imports are searched before the compilation unit's
  wildcard import when a contested name sizes an unpacked array `a[N]`
  (§26.3, §7.4.2, #895, reported by philipaxer). The value was right and the
  dimension used the unit's candidate.
* A parameter with a declared type is folded at that type's width wherever
  it sizes a declaration, not only in its value (§10.8, §11.6.1, #894,
  reported by philipaxer): `localparam int A = (8'd128 + 8'd128) >> 8` gives
  `logic [A:0]` two bits; it gave one. An untyped parameter keeps the
  self-determined width.
* The constant checks of the elaboration lint, a zero-width indexed
  part-select (§11.5.1), a zero-size unpacked dimension (§7.4.2) and
  duplicate enum values (§6.19), run on every instance of a child module,
  and `int m [N]` with a zero `N` is rejected at the top too (#893, reported
  by philipaxer). A child with any of them elaborated silently.
* An equality that reaches its random variable through `^`, `~^`, `~`, `+`
  or `-`, such as `(data ^ 32'hf0) == 32'h3`, is solved exactly, in class
  constraints and in `std::randomize() with` (§18.5.12, §11.8.2).
  `std::randomize` returned 0 even for `(data ^ 'hf) == 0` on a 32-bit
  variable. A class constraint solved it only when the constant happened to
  keep the expression linear on the solver's probe points, as `'hf` does and
  `'hf0` does not. The solution still has to fit the variable once extended
  to the comparison's width, so an 8-bit `p` gives
  `(p ^ 32'h100) == 32'h5` no solution.
* An input port whose actual holds its declaration initializer takes that
  value as an edge at time 0 (§23.3.3, §9.4.2). With `logic clk = 0`, a
  child's `always @(negedge clk)` runs at time 0, and with `logic rst_n = 0`,
  an `always_ff @(posedge clk or negedge rst_n)` resets at time 0. These
  blocks used to wait for the first later change. The edge starts from x for
  a 4-state port and from 0 for a 2-state one. The declaring module's own
  blocks on the variable still see no event (§6.8), and neither do the
  instance's initial procedures or `iff` terms. The same update reaches a
  parent's block on the port's hierarchical name (`@(negedge v.clk)`, §23.6)
  and the readers of a whole-net identity assignment from such a variable
  (`wire w = v`, `assign w = v`, §10.3.3), whose net took the variable's
  initializer silently. When a process also writes the variable at time 0,
  the port's edge comes first and a block both wake runs once; a `#0` or
  nonblocking write wakes it again.
* A constraint that joins one-bit terms with `&` or `|`, such as
  `s == S_DATA & data == 32'h1234`, is solved like `&&` and `||` (§11.4.5,
  §18.5, #899). `randomize()` returned 0 and left the members unchanged,
  because the 32-bit term was only ever sampled. A `rand bit`, a bit select
  such as `data[0]` and a relation the solver inverts, such as
  `(data ^ 'hf) == 0`, count as one-bit terms too; an operand wider than one
  bit keeps its bitwise meaning (PR #900, contributed by davekeeshan).
* A continuous assignment to a path that enters a scope through an index,
  such as `assign tb.g[0].u.a = s;`, drives its target (§23.6, §10.3.2,
  #901). Written with the top module's name, or with a delay, it drove
  nothing and printed nothing. A bit or part select on the target,
  `assign g[0].u.a[3:1] = 3'b011;`, drives those bits, and the generate
  block no longer becomes a 1-bit implicit net with a warning (PR #902,
  contributed by davekeeshan).
* An event control on a path that enters a scope through an index, such as
  `@(posedge g[0].u.clk)`, `@(posedge g[0].u.c[0])` or `@(g[0].u.c[2:1])`,
  wakes on every change (§9.4.2, #903). The process woke once at time 0 and
  never again, so a flop clocked through such a path stood still (PR #904,
  contributed by davekeeshan).
* The lint reads a child module's names in the child's own scope (§23.9,
  #891). A variable of one module is no longer taken for a same-named queue
  of another, and a child's part-select widths, enum values, array sizes and
  queue bounds are no longer folded with the top module's parameters, which
  rejected legal children. A child's check still runs when its expression
  reads only literals and package constants. A parenthesized integral value
  assigned to a queue, `q = (x + 1)`, is rejected like `q = x + 1` (§7.6)
  (PR #892, contributed by philipaxer).
* A reference in a generate block binds only to declarations visible from it
  (§23.9, §27.5). An outer `W` beside a nested block's own `localparam int W`
  was taken for the nested one, giving a 1-bit parameter type, a value of x
  or 0, or an undeclared `g.W`; parameter types, unpacked dimensions,
  initializers, declarations, assigns and statements now read the outer `W`
  (core #162, PR core #165, contributed by chuanseng-ng).
* A function or task declared in a generate-for block can be called by its
  bare name from inside the block: from an `initial` or `always`, a
  continuous assign, another subroutine of the block, the function's own
  result variable or a nested block (§27.4, §23.9). Each iteration's copy is
  named `g[i].f`, but the call was left bare, so elaboration stopped with
  "Undeclared identifier 'f'". `g[i].f()` from outside the loop already
  worked.
* Module parameters in class and virtual-interface specialization arguments
  fold in their calling scope even when an unrelated class declares a
  parameter with the same name (§8.25, #874). A virtual-interface key such
  as `data_if#(DATA_WIDTH)` now matches `data_if#(32)` when the module's
  `DATA_WIDTH` is 32, allowing an inherited agent's `uvm_config_db::get`
  to retrieve the interface. Compound expressions resolve using the active
  module or class parameter bindings.
* A trailing comma in a `#(...)` parameter value list is an error in strict
  mode (Annex A.4.1.1, #874). An empty list, `#()`, and named default
  assignments such as `.WIDTH()` are accepted.

* `size()` applies to the queue a locator method returns: `q.find_index
  with (item > 2).size()` read 0 (§7.12.1, §7.10.2, #779). A locator on a
  row of a nested associative array, `m["a"].find_index with (item > 1)`,
  searches that row by its own index type, where it returned `'{0}`
  (§7.12.1, §7.8.1, #780). A string-keyed array whose keys all read as
  integers is ordered as strings: `first()` gave the number 9 instead of
  `"10"` (§7.8.2, §7.9.4, #781). `%p` of a locator call prints an enum
  index or element by its label, `'{BLUE}` where it printed `'{2}`
  (§21.2.1.6, #782). Every queue method and the `with` reductions apply to
  a locator result too (`q.find with (item > 2).sum()`, `q.unique.size`), a
  row of a class member's nested array is searched the same way, and an
  enum index named through a typedef alias or held by a function-local
  array prints its labels. Reported by philipaxer, with PRs #783, #784,
  #785 and #805.
* A string key may hold `[`, `]` or `\` everywhere: such a key is escaped in
  the element's name, where `%p`, `num()`, nested rows and the walks split
  it at the bracket and read another key. `next()` and `prev()` from a key
  that is not in the array move to the nearest key, where they returned 0
  (§7.8.1, §7.8.5, #775, PR core #134 and #776). The locator methods search
  an associative array by key: a string-, signed- or wide-keyed array gave
  an empty queue, and the `_index` forms and `item.index` take the array's
  index type (§7.12.1, §7.12.4, #777, PR #778). Reported and fixed by
  philipaxer. An index type wider than 64 bits names one element per
  value, so `w[5]` and `w[100'h5]` are the same element and a `next()`
  walk over such keys ends (§7.8.4).
* A fixed-size array declared in an `initial`, `always` or `final` block,
  a nested block, a fork child or a static task keeps the element writes a
  `for (int i ...)` loop makes: a loop the process compiled stored each
  element through the signal table, where a block-local array has no cells,
  and every write was dropped, so the array read 0 or x after the loop
  (§6.21, §12.7.1, reported by Ganesh-TNL).
* A constructor call is checked against the class's own `new` like any
  other call: too many actuals, or a formal left without an actual and
  without a default, is an error, for `new`, `new(...)` and `C::new(...)`,
  in assignments and declarations. A class that declares no constructor has
  the implicit `new()`, which takes no arguments. Such calls ran with the
  missing formals left at their defaults and the extra actuals dropped
  (§8.7, §13.5, #812, reported by dhanunay).
* Concurrent processes whose automatic locals share a name but not a type
  keep each local's own type. The declaration that ran last registered its
  enum typedef, struct members, packed layout and class under the bare
  name, so a class task suspended across another's declaration read
  `c.num()` from the other enum, printed the other struct's members with
  `%p` and selected `w.f[3]` with the other packed layout (§6.21, §13.3.1,
  reported by Ganesh-TNL).
* An `event` declared in a labeled block of two processes is two events,
  stored under the blocks' names: a wait on one resumed in the same time
  step instead of at its trigger, so `@(e)` woke at time 0, even with
  nothing triggering it (§6.21, §15.5, reported by Ganesh-TNL).
* Two class handles declared under one name in nested blocks of a process
  each read their own members: the block rename gave every reference the
  declaration's source position, and `p.b.size()` read `p.a`'s length
  (§6.21, §23.6, reported by Ganesh-TNL).
* A `dist` on a dynamic array's or a queue's `size()` is drawn on every
  `randomize()`; an object randomized again kept the length it had (§18.4,
  §18.5.4, reported by Ganesh-TNL).
* `and()`, `or()`, `xor()` and `product()` equalities in a constraint are
  solved and checked, where `randomize()` returned 1 with them violated. A
  reduction or locator `with (item.field)` over packed-struct elements
  reads the field, which read 0 for every element, and the result has the
  field's width, so `sum() with (item.code)` over 4-bit codes wraps. An
  associative array is never resized by randomization, so an unmet
  `aa.size()`, `num()` or `exists()` constraint fails the call instead of
  passing with the array empty (§7.12.1, §7.12.3, §18.4, §18.5.8.2,
  reported by Ganesh-TNL).
* `dist` weights hold for an element of a fixed array and for a field of a
  dynamic array's struct element (`p[i].mask dist …`), which were drawn at
  the uniform baseline, and for an item whose branch adds constraints: a
  failed trial no longer uses up its dealt item, the retries deal it again,
  and the joint solver that follows keeps it where it can. That solver
  repaired the failed trial toward the other item, so a 1-in-10 wrap mode
  came out 1 in 30 to 1 in 50. A fresh object's first draw is no longer
  always the heaviest item, which a testbench creating an object per call
  saw as a 1-in-10 item never drawn. A field equality on an element
  (`p[i].valid == 1`) is solved too, where it made the element be drawn
  again whole (§18.5.4, §18.5.7, reported by Ganesh-TNL).
* A run with programs ends when every thread that started in a program's
  initial procedures has ended, by an implicit `$finish`, and a program's
  remaining threads end with its initial procedures. The run went on to its
  time limit, so `final` procedures reported that time and a module's later
  output still printed (§24.3, §24.7).
* Each operand of `&&`, `||`, `->` and `<->` is self-determined in
  compiled continuous assignments, `always_comb` and `always_ff`: both were
  sized to the wider one, counting a call as wide as its widest argument, so
  `~f(x) || 1'b0` with a 1-bit `f(x)` of 1 read true (§11.6.1, #810,
  reported by chuanseng-ng).
* A value change made by `vpi_put_value` inside a VPI routine is reported
  once that routine returns, in the same time slot, not by calling the
  value-change routine from within it. cocotb 1.x aborted with "We are
  calling up again" when a test drove a clock from Python and awaited its
  edge (§38.36.1, #811, reported by chuanseng-ng).
* `$cast` to an interface-class handle succeeds when the object's class, or
  a base class, implements that interface class or one extending it; it
  returned 0 because only the `extends` chain was searched (§8.26, §8.16,
  #806, reported by dhanunay).
* A time literal and `$time` in a package or `$unit` task, function or
  class use that scope's time unit, as its delays do; they used the calling
  module's, so `time t = 1ns; #(t);` in a 1 ns package waited 1 µs from a
  1 ps module (§3.14.2.3, §5.8, #807, PR core #139 and #808). Reported and
  fixed by philipaxer.
* The array queries of a type parameter (`$left(T)`, `$right`, `$high`,
  `$low`, `$size`, `$increment`, `$dimensions`, `$unpacked_dimensions`)
  answer from the type it is bound to, in constants and at run time; they
  read the type's width alone as `[w-1:0]` in a constant and 0 in a
  statement (§20.7, PR core #138, contributed by chenbhil).
* An array pattern fills a packed array element by element where the array
  is a member of a packed struct and where its elements are packed structs:
  a nested `'{default: 4'hA}` member pattern, a direct `cfg.dom = '{...}`
  with positional, `default:` or `index: value` items, and `'{default:
  '{...}}` on a packed or unpacked array of structs kept only the low
  element, wrote nothing, or laid the items out at their own widths.
  `index: value` items name their element on any packed array, where they
  were concatenated in the order written. A struct-level `default:` fills
  each innermost element of a multi-dimensional packed-array member, which
  is no simple bit vector type, so `bit [16:0][3:0] m` takes 4'hA seventeen
  times from `'{default: 8'hAA}`, in module, class-property, array-element
  and unpacked-struct storage (§6.11.1, §10.9.1, §10.9.2, #771, reported by
  Ganesh-TNL).
* Class-member events, `$bits`, assignment widths and compiled methods
  (#786-#791, PRs #795-#800, contributed by AaronKel). An assigned
  class-member event names the source's event object, so a trigger through
  either name wakes `@` and sets `.triggered` on both, and a process
  already blocked on the old event stays on it (§15.5.5). `$bits` of an
  empty string is 0 and of a class-member queue its current size
  (§20.6.2). `return e` and a store into an associative element evaluate
  `e` in the return or element width, a `real` element excepted (§13.4.1,
  §11.6.1). A store `s.f = v` through a class handle is no longer dropped
  after a method with an enum local `s` has run, or while a caller has one
  (§23.9). A class method gives its interpreted result once compiled, for
  redeclared string members, string-collection compares, member operand
  widths and signs, unpacked formals, bare-member stores, `ref` and `inout`
  copy-backs, shadowed handles, specialized element widths and `&&`, `||`
  and `?:` whose unselected operand calls a function or `$cast`
  (§11.4.7, §11.4.11, §13.5.2).
* A header default that reads a type parameter, `parameter int H =
  $bits(T)`, folds with this instance's `T`, also for a genvar-sized
  override `.T(logic [g*2-1:0])` and a struct type parameter; it read the
  previous instance's type, 0 for the first (§6.20.3, §20.6.2, §27.4, PR
  core #135 and #803, contributed by chenbhil).
* In a parameterized class, a formal, return or local typed `bit [W-1:0]`,
  or by a class typedef of it (`typedef bit [W-1:0] vec_t;`), is as wide
  as the object's specialization makes it, with the type's signedness, also
  once the method is compiled hot. A formal kept the actual's 32 bits (and
  `$bits` read 32), an actual was not evaluated at the formal's width, a
  typedef formal read 1 bit, a typedef return was not truncated, and a
  typedef local was 32 bits wide. Each element of a `randc` array now
  cycles through its values, where it was drawn as `rand` (§8.25, §13.5,
  §18.4.2, #768, reported by Ganesh-TNL).
* `randomize()` fails when every weight of a `dist` is 0: an item of
  weight 0 is not in the set, so `v dist { 5 := 0 }`, `v dist { [0:15] :/
  0 }` or weights read from variables that are all 0 admit no value, yet
  the call returned 1 with the first item, also from `std::randomize`
  (§18.5.4, #770, reported by Ganesh-TNL).
* `obj.arr[i].rand_mode(0)` on an element of an unpacked rand array keeps
  that element's value through `randomize()`, and the other constraints see
  it; the call stopped the run with a false null-handle error. The query
  form reads the element's mode, and `arr.rand_mode(1)` enables every
  element again (§18.8, #769, reported by Ganesh-TNL).
* An array's size can be ordered in a `solve … before` list: `solve sel
  before arr.size();` failed to parse, and now draws `sel` first and the
  size in its turn, so the sizes guarded by `sel` hold and `sel` keeps its
  `dist` weights (§18.5.10).
* A constant function sizes a cast by a value parameter of its instance,
  `W'(x)`, so a child's localparam computed with one folds at elaboration
  for each instance's `W` (§6.24.1, §13.4.3, #763, PR core #130 and #764);
  an element select of a packed localparam declared in a child module's
  body keeps the element's width and remaining dimensions instead of
  reading one bit (§7.4.1, §7.4.5, #766, PR core #131 and #767). Reported
  and fixed by ds54e.
* Each row of a nested collection is the collection its declaration names
  at that depth, keyed by that level's own index type, at every scope. A
  queue held in an associative array (`int m[int][$]`) kept its element after
  `pop_front()` or `pop_back()`, and `delete(i)` stopped the run with a false
  null-handle error; a whole-row assignment `m[k] = q` stored one `x`; `%p`
  and `foreach` over a queue or dynamic outer level (`int d[][string][$]`)
  printed each row as a scalar; and a receiver select with a side effect
  (`m[f()].push_back(x)`) ran four times. A write outside a fixed parent's
  bounds or past a queue or dynamic row's size is now ignored, and a copied
  object or a by-value formal keeps every row (§7.4.5, §7.4.6, §7.8,
  §7.10.1, §12.7.3, §21.2.1.7, #765, PR core #132, #133 and #772–#774).
  Reported and fixed by philipaxer.

* A queue method on an element of a class's collection of queues of
  handles, `m[k].push_back(o)` in a compiled method, applies to that queue;
  it reported a null handle (§7.4.4, §7.10.2.7, #820, PR #821). Reported and
  fixed by philipaxer.
* A clockvar bound to an expression in an interface, `output q = q_drv;`,
  drives and samples that instance's signal, not a same-named net `q`; it
  drove nothing (§14.3, §14.5, #822, PR core #143 and #826). Reported and
  fixed by philipaxer.
* A size cast's width sizes the expression around it: `(9'(c) + s) >
  8'hff` with 8-bit `c` and `s` sums at 9 bits, where it wrapped to 0, and
  a parenthesized or computed size, `(W)'(x)`, `(W+1)'(x)` or
  `$clog2(N)'(x)`, keeps its value, where it was dropped (§6.24.1, §11.6.1,
  #827, PR core #144 and #828). In compiled code a function call in
  such an expression is as wide as its return type, and a size cast keeps
  its operand's signedness, so `(W)'(sa)` of a signed -1 sign-extends.
  Reported and fixed by davekeeshan.
* A nonblocking write of one field of an unpacked-struct array element
  inside an instance, `storage[0].value <= v`, completes; its expansion
  recursed and the time slot never ended (§10.4.2, #831, PR #832). The same
  write to an element of a queue or dynamic array wakes the processes that
  read it. Reported and fixed by davekeeshan.
* A parameter override list must fit the definition it instantiates,
  wherever either is written: excess ordered values, a parameter set twice
  and a name that is not an overridable parameter are errors (§23.10.2,
  #818, PR core #146), and so is a list mixing ordered and named entries
  (A.4.1.1, core #150, PR core #151). A parameter in a `generate` region of
  a module without a parameter port list takes an ordered slot, and its
  override applies; it kept its default (§23.10.2.1, §27.3). Reported and
  fixed by chuanseng-ng.
* A compiled delay expression reads its value: `always #1 a = a + 1;` under
  `` `timescale 1ns/100ps `` ran away with stall warnings, and `always
  #(1*2)` ran at the wrong period (§9.4.1, §22.7, PR #835, contributed by
  ds54e).
* An element of an inlined function's dynamic-array formal keeps its
  declared type: a `real` element divided as an integer, so `d[k] / x` read
  0, and a signed `int` element read as unsigned (§11.3.1, §13.5, PR #836,
  contributed by ds54e).
* A compiled process copies a whole unpacked struct member by member, where
  `always_comb l = t;` left `l` at its default, and an `always_comb` that
  reads a whole struct re-fires when a member changes, inside instances too
  (§7.2, §9.2.2.2.1, PR #838, contributed by ds54e). An inlined function's
  struct local is not taken for a module struct of the same name.
* A child module that writes a whole unpacked struct to its output port,
  `assign o = '{x, 7};`, drives the parent, which read the members' defaults
  (§7.2, §23.3.3, PR core #152 and #839, contributed by ds54e).
* A header parameter used as a port actual inside its module, `leaf u
  (.a(VREF));`, creates no implicit 1-bit net and no warning (§6.20, §6.10,
  PR core #154 and #840, contributed by ds54e).
* With `solve pkt.psel before pkt.paddr` over fields of a packed-struct rand
  member, `psel` is drawn over its range; it came up 2 on every draw
  (§18.5.10, #815, PR #829, contributed by Ganesh-TNL).
* The members of a function's unpacked-struct result start at their declared
  defaults: `function s_t f(); f.c = 1; endfunction` returned 0 or x in a
  member declared `int a = 3` (§13.4.1, §7.2.2).
* A UDP table row may write its symbols next to each other, `01:0;` or
  `(01)00:?:0;`, as A.5.3 defines them; such a table was rejected and the
  primitive became an empty module with an undriven output (§29.3.4, #841,
  reported by git-hevangel).
* An out-of-block method of a `$unit` class that writes a member by its bare
  name elaborates when the top module declares a variable of that name; the
  use-before-declaration check took the module's variable for the member
  (§8.24, §23.9, #843, reported by git-hevangel).
* A class property is the object's storage, whatever module variable shares
  its name: a nonblocking write in a method, `s.f <= v`, and an element write
  through a handle, `h.v[1] = x`, wrote the module's `s` or `v` (§8.4,
  §10.4.2).
* A clockvar bound to a part-select, `input a = bus[3:0];` or `output o =
  o_drv[3:0];`, samples that slice at the clocking event and a drive of it
  writes the slice and leaves the other bits alone; such a clockvar read x
  and drove nothing (§14.5, #823, reported by philipaxer).
* The output skew of a renamed clockvar, `output #2 q = q_drv;`, applies to a
  drive issued between clocking events: the drive took effect at the next
  clocking event instead of two time units after it (§14.4, §14.16, #824,
  reported by philipaxer).
* In a module that is not the top, a member of an element of a packed array
  of packed structs whose dimension is that module's parameter, `par[i].a`
  with `s_t [N-1:0] par`, reads and writes the member's bits of element `i`;
  the declaration was sized against the top's parameters, where `N` was
  missing or another module's, so a 1-bit first member landed on bit `i` of
  the whole array (§7.2.1, §7.4.5, §23.10, #816, reported by hernloh).
* A `localparam` or `parameter` of a packed array of packed structs type in
  an instantiated module takes its assignment pattern element by element,
  so `s_t [1:0] P = '{'{a: 8'h33, b: 8'h44}, '{a: 8'h11, b: 8'h22}}` is
  32'h3344_1122 and `$bits(P)` is 32; the pattern was packed as one struct
  (§6.20.2, §10.9.1, §10.9.2, #817, reported by hernloh). A header
  parameter overridden with such a pattern packs the same way.
* An `always_comb` that writes one element of a packed vector and reads
  another stays sensitive to the vector: `ds[1] = ds[0] + 1`, `w[7:4] =
  w[3:0] + 1` and `st[1] = st[i] + 1` never woke when the element they read
  was driven from outside, because every read of a name the block also
  writes was dropped (§9.2.2.2.1, #844, PR #845, contributed by auty1395).
  The rule follows the LRM text: the vector is kept unless the block writes
  it whole or at a non-constant index, or writes every element it reads;
  the block's own write does not re-queue it.
* Inside a class, `sub.rand_mode(0)` on a `rand` class-handle property
  changes the handle's own mode, as `this.sub.rand_mode(0)` does; it switched
  off every random variable inside the object instead, so the object's
  constraints were still checked and `randomize()` failed (§18.8, #846, PR
  #847, contributed by auty1395). A derived class randomizes the elements
  of an inherited array or queue of rand handles, and an element switched
  off with `rand_mode(0)` keeps its object (§18.8, §8.13).
* A class with a rand associative array is solved jointly, its elements
  indexed by the stored keys, so `main + sub.sum() == total` beside one no
  longer fails by repeated guessing (§18.4, §18.5, #848, PR #849, contributed
  by auty1395). The `foreach` key of such an array is bound at its declared
  index type, so an `int` key `-3` stays negative, and a string-keyed array
  is left to the trials without taking the rest of the class with it
  (§7.8.2).
* An `inside` or `dist` item written with a unary operator keeps its place
  in the set: `en inside {!cur}`, `n inside {~k}` and `en dist {cur :/ 2,
  ~cur :/ 1}` dropped the item, so the first had no solution and the last
  always drew `cur` (§18.5.4, §11.4.13, #850, PR #851, contributed by
  auty1395).
* `$countones` of a whole variable wider than 64 bits is a constraint the
  solver reads as the sum of its bits, so `std::randomize(m) with
  { $countones(m) inside {[1:2]}; }` on a 78-bit `m` succeeds (§18.5,
  §20.9, #852, PR #853, contributed by auty1395).
* A `ref` dynamic-array formal bound to one row of a fixed array of
  collections (`item_c rows[2][]`, passed as `rows[1]`) shares that row with
  the caller, so sizing and filling it in the callee is visible after the
  call (§13.5.2, #854, PR #855, contributed by auty1395).
* A subroutine's scalar formal or local hides a same-named collection of a
  caller or of a subclass: `str.len()` on a `string str` formal read the
  caller's `str[$]` queue size (§23.9, #856, PR #857, contributed by
  auty1395). It hides a same-named module-level collection too, as does a
  class property: a `$unit` function's `str.len()` read the module's
  `str[$]` size, and `return str` returned the queue (§23.9, §8.10).
* A class first named through `typedef class C;` resolves to the class, not
  to the placeholder the forward declaration leaves, so `q[i].label == ""`
  on a string member compares text and returns 1 or 0 instead of x (§8.27,
  §6.16, #858, PR #859, contributed by auty1395).
* A rand sub-object that no constraint of the class reads stays out of the
  class's joint solve, so a sub-object holding a rand dynamic array no
  longer sends the class's `sum()` constraint to the trial loop and makes
  `randomize()` fail (§18.5.9, §18.3, #860, PR #861, contributed by
  auty1395). A class constraint that reads a rand sub-object's member or
  array method, `soft sub.v == 7` or `sub.r.sum() == 60`, joins the
  sub-object's own solve as an in-line item that outranks its class
  constraints, where the first panicked and the second failed by chance
  (§18.5.14.1).
* A rand enum member of an unpacked struct declared in a package draws its
  named constants only; the member's type was looked up under its bare name
  and missed (§18.3, #862, PR #863, contributed by auty1395). An enum member
  of a rand *packed* struct is not restricted, as §18.4 says.
* The parameter override checks of #818 are pinned from the binary: exit
  status, the rendered line, `--compile` and `--no-strict`, children in
  other files, generate blocks, interfaces and binds (§23.10.2, A.4.1.1,
  PR #866, contributed by chuanseng-ng).
* An assignment pattern takes the type of its assignment-like context, and
  a typed pattern `T'{...}` takes `T`, everywhere: a function's `return
  '{...}`, a subroutine argument, a class property initializer, a cast
  operand, a conditional operand, a port actual and `==` against a pattern
  were laid out as a concatenation of the items at their own widths, so
  `s_t'{1, 0}` was 64 bits and `f() !== 2'b10` (§10.8, §10.9, #813, PR
  #814 and core #140, contributed by philipaxer). One plan builder lays a
  pattern over a packed type as bit slices for the interpreter and the
  bytecode compiler alike; `default:` assigns a value whose type matches the
  element whole (§6.22.1), a typed pattern of an unpacked type places its
  items as an untyped one does, and `$bits(T'{...})` is `$bits(T)`. A
  pattern assigned to a child's output port of a package struct type with a
  typedef-array member, and a `default:` naming a parameter of the child or
  a package parameter imported bare, took the port's flattened layout and
  missed the parameter's declared type, so the value was split by member
  (§23.3.3, §26.3). A plan is built on every interpreted execution: a loop
  of interpreted pattern assignments runs about 40% more instructions than
  before (compiled blocks and methods are unaffected); caching the plan per
  pattern is the open follow-up.
* A slice of an unpacked array, `a[l:r]`, `a[b +: w]` or `a[b -: w]`, is
  read and written as an unpacked array whose elements pair left to right
  with the other side (§7.4.6, §7.6, #867, reported by git-hevangel): as the
  source or target of a blocking or nonblocking assignment, slice to slice
  in opposite directions or overlapping, as a row or part of a row of a
  two-dimensional array, as an `input` or `output` argument, in `$size`
  (its element count, not its width in bits), in a continuous assignment
  (a variable base is followed) and on a port. The target kept its value,
  took the wrong elements, took them in reverse order or read x, depending
  on the place. A row of a two-dimensional array (`m[1]`) passed as an
  argument reads its elements too, and an `always_comb` that reads a whole
  unpacked array, `s = b`, wakes when an element changes; it never re-ran
  after time zero (§9.2.2.2.1).
* A sequential UDP that declares its output `output reg q;` in the body of a
  non-ANSI header keeps state: it was taken for a combinational UDP and its
  output stayed x (§29.3.2, A.5.2, #868, reported by git-hevangel). An
  initial value in the declaration, `output reg q = 1'b1`, gives the start
  state in either header form, as A.5.2 allows.
* The array-size check counts an indexed part-select of an unpacked array,
  `a[b +: w]`, as `w` elements: it took the base and the width for the
  bounds of a range, so `a[0 +: 6] = b` was rejected ("the arrays have 7
  and 6 elements"), some real mismatches were accepted and others reported
  with wrong sizes (§7.4.5, §7.6, §11.5.1, #869, reported by git-hevangel).
* A method of a nested class defined out of block inside the enclosing
  class body, `task inner::run(...)` written in `outer`, is linked to the
  nested class, in a package, through a constructor, as a virtual method and
  with type parameters; the call ran the empty prototype (§8.24, §8.23, #842,
  reported by git-hevangel). A nested class whose name collides across
  packages keeps its qualified spellings.
* Follow-ups to the recent randomization and argument fixes: a constraint on
  a selected part of a counted vector counts its bits with the rest
  (§20.9, #852), a fixed class-row actual and a side-effecting receiver are
  evaluated once (§13.5.2, #854), a rand sub-object's collections join the
  parent's solve and its `foreach` indexes the elements, not their bits
  (§18.5.9, #860), and a package struct member keeps its own enum domain
  when packages share a typedef name (§18.3, §26.3, #862). Packed and
  unpacked element reads of an `always_comb` share one dependency collector
  (§9.2.2.2.1, #844).

* Module data must be declared before it is read as well as before it is
  written (§6.5, #819). The check includes call arguments, event controls,
  assertions, declaration dimensions and module-local class bodies, in child
  definitions as well as the top, while respecting local scopes and
  hierarchical references. For sources that
  require the earlier behavior, `--relax-use-before-decl` (or
  `XEZIM_RELAX_USE_BEFORE_DECL=1`) accepts these references with a warning.

**Performance**

* Constrained randomization of large and chunked arrays with `foreach`
  constraints is much faster: 2.2× and 125× fewer instructions on the two
  benchmarks of #876 (§18.5.8.1, #955, contributed by Thomasb81). The
  rewritten shapes can pick different solutions than before for the same
  seed. Seeded runs remain reproducible.
* Binding a scope with many local names is linear in the number of names
  (§23.9).
* A package function call no longer copies the parameter table (#920,
  contributed by auty1395); 33 s to 2.6 s on the reported design.
* More code runs compiled (#940, contributed by Thomasb81): `repeat`,
  `forever`, `while` and `do-while` loops in processes, `disable` of an
  enclosing named block, process status reads, static class properties
  and methods through handle chains, and methods with type-parameter
  formals, locals and returns. `randomize()` reuses the translated
  constraint graph of a class while every value its constraints read is
  unchanged, solves element-independent members of a rand dynamic array
  element by element, and reuses the geometry of a constant `foreach`
  `dist`. Method dispatch and child-process cleanup allocate less.
* Instances whose parameters differ only in the instances above them share
  one prepared body. The body cache was keyed on every parameter in the
  scope, the ancestors' included, so a deep hierarchy formatted a long key
  and kept a body copy and that key for nearly every instance until
  elaboration ended (§23.10, #721, reported by amal-khailtash).
  `XEZIM_COMPILE_PHASES` reports the cache as `[elab-stats]` lines.
* More class methods compile (#792, PR #804, contributed by AaronKel): a
  statement the compiler cannot lower runs in the interpreter while the rest
  of the body stays compiled (`XEZIM_METHOD_STMT_FALLBACK=0` turns this
  off), compiled-to-compiled calls dispatch directly, `ref` and `inout`
  scalars included, and a method with a loop compiles on its first call.
  The #792 testcase at 100,000 calls takes 8.8 s instead of 14.3 s.
* A parked `wait(cond)` is re-checked only when something it reads may
  have changed, and class-member event waiters are indexed by event and by
  process (#793, PR #802, contributed by AaronKel): 2,000 parked watchers
  take 0.8 s instead of 75.4 s. `XEZIM_GROWTH_TRACE=<ticks>` prints the
  heap, signal and waiter table sizes over a long run.
* The class-heap collector traces from the previous survivors and the
  objects allocated since, so it runs every 20,000 allocations again
  (§8.29, #794, PR #801, contributed by AaronKel): 400,000 churned objects
  peak at 261 MB instead of 1,292 MB in the same time.
* A string without X or Z bits converts to text by whole bytes (PR core
  #137, contributed by AaronKel).
* An element of a nested collection is read and written through its
  declared shape, found with one lookup: 600,000 writes to `int d[][]` take
  16.0 G instructions instead of 18.2 G, and as many reads 8.2 G instead of
  14.2 G (§7.4.5, #772).
* An instance is elaborated against only the package parameters its
  definition can name, not a copy of the whole package, `$unit` and top
  parameter table (§23.10, §26.3, #740): with 4,000 package parameters no
  module names, compiling 1,000 instances took 375.6 G instructions before
  and 5.7 G after, and 250 instances 96.6 G and 4.0 G. The elaborated design
  is unchanged for every design under tests/ and examples/. Reported by
  git-hevangel.
* A frame local whose type metadata a deeper frame's same-named local
  displaced gets it back when that frame returns, and only then: the live
  frames were rescanned after every frame pop below the displacement, so a
  deep call chain running a loop of calls stalled for hours at one timestamp
  (§6.21, §13.3.1, #833, reported by Ganesh-TNL). `[PROF]
  local_meta_reapplies` counts the scans.
* An edge block that reads or writes one element of an unpacked array by a
  constant index is re-armed by writes to that element only. Every element
  of the array armed it, so N blocks each writing one element of a shared
  array (a generate loop of flops) marked N blocks per element write, N²
  per clock: 2,000 such blocks spent 23.1 s of a 24.8 s run in the NBA
  region, now 0.25 s (§9.2.2.4, §9.4.2). A RAM model's dynamic index keeps
  the whole-array arming.
* With no top named, a design whose only uninstantiated module stands
  beside a package, a `$unit` class or another non-instantiable declaration
  keeps the compilation-unit subroutine bodies in that module alone. The
  package or class counted as a second root, so every definition got every
  body again: 200 definitions and a 2,000-arm `$unit` function compiled in
  2,013 MB, now 56 MB, the same as with `-s top` (§23.3.1, §3.12.1, #834,
  reported by git-hevangel). Two or more uninstantiated modules still take
  the eager copy.
* A member of a struct resolution function's result, the `n.V =
  res('{...}).V` assign a struct nettype emits for each member, compiles:
  the function is inlined over one scalar per member (§6.6.7, §7.2, PR #837
  and core #153, contributed by ds54e). Each settle ran the resolver in the
  interpreter once per member, over 99% of a charge-pump regulator model's
  run. A struct with member defaults, or a call whose unused part has a side
  effect, keeps the call.
* An instance's parameter scope takes only what its own definition, the
  definitions it names and the scopes above it spell. The words of every
  package item and file-scope class, covergroup and typedef were added to
  every scope and to every prepared body's cache key, so a design whose
  packages spell most of their parameters gave every instance nearly the
  whole table again: 1,000 instances with 4,000 package parameters, 99 %
  spelled, compiled in 76.0 G instructions, now 2.0 G (§23.10, §26.3, #870,
  reported by git-hevangel). Package items are evaluated where they are
  declared, so they read the same values.
* The names a class constraint may read are looked up in the elaborated
  design as the constraint names them. Every class of every inlined
  instance copied every signal and parameter name of the design inlined so
  far into a set, also a class without constraints, so elaboration grew
  with the square of the instances: 2,000 instances of a module declaring a
  constrained class compiled in 53.7 G instructions, now 1.4 G (1.2 G
  without the class) (§18.3, #871, reported by git-hevangel). The names
  accepted are unchanged.
* The second-pass lint builds the last segments of the parameter keys and
  the map of global classes once per run. It split every parameter key for
  every width identifier and rebuilt the class map for every module:
  8,000 modules naming their own parameters in part-select widths took
  110.9 G instructions to compile, now 9.9 G, and 8,000 package classes
  41.3 G, now 1.7 G (§11.5.1, §8.18, #872, reported by git-hevangel). The
  verdicts are unchanged.
* A prepared body's cache key holds only the parameters of its scope that
  differ from the table, plus a shared bit mask of the ones absent from it,
  and repeated width bindings of unchanged typedefs are no longer journaled,
  so a large design keeps one copy of the common scope words instead of one
  per definition (§23.10, #721). With several uninstantiated modules and no
  top named, the first in source order carries the compilation-unit
  subroutine bodies instead of every definition getting a copy (§3.12.1,
  #834).
* A read of a declared module memory through a static hierarchical path
  inside an automatic task binds the memory directly instead of evaluating
  the instance prefix as a run-time receiver on every access; local, class,
  struct and typedef names that shadow it keep their meaning.
* The source line of a span is found by binary search over the line starts
  of its preprocessed file, taken once. Each lookup counted the newlines
  before the span, and setup locates every timing check of every cell
  instance in the cell library's file, so a gate-level netlist took time in
  the product of its timing checks and the library's size: 20,000 sky130
  cells against a 19 MB cell library took 55.7 s, now 8.5 s (#898, reported
  by Blebowski).

**Validation**

* xezim `603c9bf3`, pinned to xezim-core `212dde0`, passes 6,610 default
  tests with one existing ignored test, plus the two JIT smoke tests and the
  DPI tests on the nested-scheduler fallback. Core and parser pass 514 and
  233 tests. Both repositories pass their minimum supported Rust version
  checks. The release commits change only version numbers and the core pin.
* Artifacts written by 0.11.4 or earlier are refused with the "recompile
  with current xezim" message; recompile saved designs.
* Some `foreach` constraint shapes over large or chunked arrays can pick
  different solutions than 0.11.4 for the same seed (#955). Runs with one
  seed remain reproducible.

### 0.11.4 — class-object reclamation, linear elaboration, class and randomization correctness (October 2026)

**Correctness**

* Package type identity survives artifact reloads; nested specializations
  retain lexical value parameters and inherited type defaults. Collection,
  struct and mailbox patterns preserve member values and object lifetimes;
  foreign-function vector arguments and string results use the appropriate
  conversions and formatting (PRs #744–#762).

* Constants of a module's first instance see the struct typedefs the module
  declares in its body: a constant function's struct formal, local and
  result, a struct localparam's members, and a pattern actual of a struct
  formal read 0 or were packed by position there (§6.18, §7.2.1, #680,
  reported by git-hevangel); a subroutine local or associative key sized
  by a class parameter (`bit [N-1:0] x;` in `C #(N)`) takes the
  specialization's width (§8.25, #681, reported by Ganesh-TNL); a `randc`
  variable of up to 32 bits cycles, and a wider one warns that it is
  randomized as `rand` (§18.4.2, #699, reported by Ganesh-TNL); a second
  elaboration in the same thread no longer reads the previous one's
  constant-evaluation tables (#739, reported by git-hevangel).
* Class objects no handle reaches are reclaimed with their storage at a
  time advance, on by default (`XEZIM_CLASS_GC=0` turns it off), with
  collections spaced so their total cost stays linear in the objects
  allocated (§8.7, #722, PR #724, contributed by AaronKel).
* A class specialization argument written as an expression of package
  parameters (`.D(cfg_pkg::N + cfg_pkg::K)`) names the same type as the value
  it folds to, so a static or virtual-interface table set through one
  spelling is seen through the others (§8.25, #741, PR #742, contributed by
  auty1395).

* Randomization, arguments, compiled methods, fork state, interfaces and
  process memory (#698-#719, PR #720, contributed by AaronKel):
  associative-array values in `inside` constraints, fallback repairs of
  conditional and collection constraints, enum domains of rand dynamic
  collections, `$` subscripts through queue element member writes, formal
  widths for default and constant-bound arguments (`bit [64-1:0]`),
  selected array actuals and class-handle output formals (null at entry),
  caller collections and automatic variables shared by fork children,
  lexical enums and full object fields in compiled methods, `randomize`
  with inline constraints and no parentheses, `@(s.a or s.b)` on class
  properties, a user method named like a queue builtin in a `wait`,
  class field widths in a concatenation assignment, definition-qualified
  interface accesses in methods, and the execution caches and captured
  state of finished or killed processes released (memory no longer grows
  per process or per suspended `repeat` iteration). A whole-object
  `constraint_mode(0)` also turns off static blocks.
* Out-of-block methods and package scopes (xezim-core #115-#122, PR #123,
  contributed by AaronKel): an empty macro actual counts as one when the
  macro has formals, `ref` actuals are checked against the callee's own
  package signature, spaced implicit event controls survive attribute
  stripping, extern methods link through every package-class alias (now
  in place, not by copying the class per body), and macro line joining
  stays linear with backticks in strings ignored.
* Associative-array `first`/`next`/`last`/`prev`/`num` reuse the sorted
  key list until a key is added or removed, instead of rebuilding it per
  call (#723, PR #725, contributed by AaronKel).
* A relative instance reference inside nested generate scopes (#726), a
  directive-less package delay under `-timescale` (#728), a whole-array
  continuous assign with a hierarchical side (#730), a bind actual the
  target does not declare, an implicit net of the target (#732), and an
  associative array keyed by a class typedef over a class parameter
  (#734) (xezim-core #124-#128 and PRs #727-#735, contributed by auty1395).

* A bit-select of a subroutine formal or local declared with a range that
  does not start at zero (`input logic [12:1] a; a[i]`) reads the bit its
  label names: a compiled hot function read bit `i` of the storage, and a
  normalized select read a same-named design variable (an `initial`
  block's static `a`) instead of the formal (§11.5.1, §7.4.1, #650,
  reported by hevangel).
* Parser gaps (reported by amal-khailtash): a cross bin given as a list of
  value tuples, `'{'{1,2}, '{3,4}}` (§19.6.1.4, #651); `$changed(x, @clk)`
  (§16.9.3, #652); property and sequence declarations at compilation-unit
  scope (§3.12.1, #653); a class's out-of-block constraint inside its
  package (§18.5.1, #654); an unnamed formal in a DPI import or `extern`
  prototype (A.2.7, #655); a macro whose formal list spans lines with
  `` `ifdef `` in its body (§22.5.1, #656); `input a[4];` as a non-ANSI port
  (§7.4.2, #657); an empty `;` package item before `endpackage` (A.1.11,
  #658).
* A packed-struct assignment pattern written into a class property (`obj.p`,
  `this.p`, `super.p`, a bare `p` in a method, a property a derived class
  redeclares) or into a whole element of an instance's fixed array lays its
  members out at their declared offsets; the upper members were scrambled
  (§10.9.2, #587). Rand elements wider than 64 bits are drawn at full width,
  so the upper bits (a wide struct's leading `vld`) vary, and `sum()`
  targets and shares over wide elements keep every bit (§18.4, §7.12.3,
  #588). (PR #631, contributed by Ganesh-TNL)
* Class events, virtual interfaces, clocking blocks and class statics
  (#632-#648, PR #649 and xezim-core #107, contributed by AaronKel): a bare
  `@vif.cb` or `@h.ev` waits on the member (§9.4.2); a class event waits
  inside a `forever` loop, `ev.triggered` reads `this`'s event, and
  event-array elements and local events have their own identity (§15.5);
  a vif compares by binding through `this`, an indexed receiver, or the
  instance's own definition name, and binds when inherited through a
  base class's type parameter or given as a module-scope specialization's
  type argument (§25.9, §8.25, §23.8); a continuous assign may name its
  own instance by its definition name (§23.8); unpacked-array clockvars
  are sampled per element and a selected clockvar can be driven (§14.3,
  §14.16); a class static's initializer runs once; a string local no
  longer retypes a same-named formal.
* A macro usage built by a paste right before its argument list keeps its
  arguments (`` `uvm_pack_``TYPE``(ARG, p) ``), which the paste change of this
  release had broken for every `` `uvm_field_array_* `` macro (§22.5.1,
  xezim-core #102 and #103, contributed by urbanij).
* A struct formal's packed geometry comes from the active call's
  declaration, so two suspended tasks with a same-named formal of different
  struct types no longer read each other's layout (§13.5, PR #630). A
  packed array of a typedef'd type declared in a task (`e8_t [1:0] a;`)
  keeps its layout, on both paths.
* `##N (x)` and `##pkg::N (x)` read `N` as the cycle-delay count, not a
  call (§16.7, #609); a package's nets are nets: supply nets read their
  value and a `wand` resolves its drivers (§26.2, §6.6, #610); a coverpoint
  bin's `with (expr)` filter keeps only the values it admits (§19.5.1.1,
  #611); `restrict property` is read and set aside (§16.14.4, #614); `1step`
  is a delay value, one global time step in every delay form (§3.14.3,
  #615). Reported by git-hevangel.
* A macro usage ends at a `` `` `` paste (`` `JOIN(unit_`TAG, _n) `` is
  `unit_alpha_n`) unless the pasted name is itself a macro (§22.5.1, #616);
  the text after `` `undef NAME `` on its line is kept (§22.5.2, #619); a
  nested class's method may be defined out of block, `function int
  outer::inner::m()` (§8.24, #617); a property or sequence local may have
  unpacked dimensions (§16.10, #618). Reported by git-hevangel.
* A virtual interface binds to, and compares equal with, an interface
  instance nested in another (`o.leaf`, `o.arr[1]`) and a modport view of
  one (`o.leaf.mp`), assigned, passed, returned or stored in a static
  (§25.9, #612); a member nonblocking assignment updates the object its
  root names when it runs, whether the root is a class property, a module
  or block variable or a formal (§10.4.2, #613); a `$unit` wildcard import
  counts from where it appears, and the first reference binds a name both
  of two packages declare (§26.3, #620); `--relax-implicit-static` leaves
  an out-of-block method's locals automatic (§8.6, #621). Reported by
  git-hevangel.

* A compiled assignment pattern on a packed struct with a nested struct
  member packs its direct members only (§10.9.2); a named sibling such as
  `trans_id` read 0 (#589, PR #590, contributed by davekeeshan). `default:`
  fills each member of a nested struct member, on both paths.
* `always_comb` stays sensitive to a struct it reads whole beside a member
  write (#591), and to a module variable a nested callee reads when the
  caller has a formal of that name (#592) (§9.2.2.2.1); a compiled
  `super.m(...)` sizes its arguments by the parent's formals (§13.5.1,
  #593); a `foreach` constraint over an empty dynamic dimension adds no
  constraint (§18.5.8.1, #599). All four reported, with patches, by
  akashlevy.
* `d = new[n](src)`, a whole assignment and a by-value argument copy the
  rows of a dynamic array of collections (§7.5.1, #595); `other.h = new()`
  builds the class `other`'s specialization binds (§8.25, #596); `%p`
  prints a dynamic array's fixed rows from their left bound, a class member
  shadows a same-named module array in its methods, and `push_back` fills a
  descending row from its left bound (#597). Reported by akashlevy.
* A package may declare nets (§26.2, #602); a configuration declaration is
  set aside with a warning (§33.4, #603); `until_with` and `s_until_with`
  parse and check (§16.12.12, #604); a covergroup bin's `iff` guard parses
  and gates the bin (§19.5, #605); a macro's formal list may span lines
  (§22.5.1, #606); a `` `resetall `` after a module closed on its own line
  is legal (§22.3, #600). Reported by amal-khailtash.
* A labelled assertion keeps its label in the coverage results under
  `--code-coverage` (§9.3.1, #586, reported by hernloh).

* `$random` and the `$dist_*` functions run the standard's Annex N
  generators (§20.15), so a seed gives the sequence iverilog
  gives (`$random` with no seed starts 303379748). xezim used a generator
  of its own.
* `$monitor` of an automatic variable (a `for` or `foreach` loop variable,
  one declared `automatic`, a local of an automatic task or a method) and
  an ordered assignment pattern of the wrong size for an unpacked
  dimension (`'{1,2,3}` for a `[1:4]` row) are errors, as in
  iverilog (§6.21, §10.9.1). Both ran, and the monitor printed x.
* `foreach (a[i][j])` inside `foreach (a[i])` iterates the selected
  sub-array, and every loop variable runs in its dimension's declared
  direction (§12.7.3); `j` walked the first dimension again, and `[3:1]`
  ran 1 to 3.
* A fixed multi-dimensional class member can be assigned whole, by pattern
  and by row (`c.m = a`, `c.m[1] = '{..}`); every such write was dropped
  (§7.6).
* A write into an absent row of an associative array of collections
  (`aq[6][0] = 9`) creates the row, `%p` prints the rows as nested lists,
  `foreach (aq[k][j])` walks the row, and a string-valued row takes
  `m[k]["x"] = "hi"` (§7.8, §7.10). This holds at every depth
  (`byte a[string][int][string]` printed `'{"p":0}`) and for class
  members.
* Reading an output clockvar (`mif.cb.addr`) gives the driven value, as in
  Verilator, instead of x (§14.3).
* A variable index of a package array of packed structs selects an element
  (§7.4.1, §26.3): `ENC[fmt].exp_bits` in a package function was a one-bit
  select, so fpnew's `bias` read 2^32-1 and `1.0 + 2.0` came back as +Inf
  (#584, reported and fixed by davekeeshan, core #101 and #585). Also a
  fused `assign v[i]` on `logic [0:N]`, and `p::ENC[f].man_bits` read from
  a class method, which read 0.
* A bit, part or indexed part-select write to an absent associative
  element creates it from the element type's default (§7.8.6, §11.5.1);
  the write was dropped (#582, reported by Ganesh-TNL). An associative
  array returned from a class method (instance, virtual, static, or
  through the method's name) keeps its entries; it came back empty (#583,
  reported by Ganesh-TNL). `f()[k]` and `o.method().size()` on a returned
  collection read 0, and `%p` of a class member associative array of
  vectors printed decimal.
* White space, newlines included, may separate the size of a based literal
  from its base and the base from its value (§5.7.1, §5.3). A space before
  the apostrophe dropped the size with no message, so `2 'd1` was 32 bits
  wide, `3 'd 9` read 9 and a concatenation holding one was 32 bits too
  wide; a newline there was a parse error (#580, reported by git-hevangel).
* A macro defined with arguments may have its actual-argument list on a
  later line than its name, after blank lines or comments (§22.5.1). Each
  such call was rejected as "requires parentheses" (#578, reported by
  git-hevangel).
* A UDP instance may omit its name after a bare delay (`my_mux #0 (z, a,
  b, s);`, also from a macro), after a drive strength, and in a list
  (§29.3, #579, reported by git-hevangel). Its delay may also be a
  parameter (`#D`, which became an undelayed instance named `D`), a
  `min:typ:max` value, or a `(rise, fall)` pair, whose fall value was
  ignored (§28.16).
* `$bits` in a constant expression has the width of a cast's target
  (core #99, contributed by chenbhil), of a compound operand (an operator,
  conditional, call, or a concatenation holding a cast or a signal) and of
  an element or slice of a declared variable (`$bits(pk[2])` of
  `logic [3:0][1:0] pk` is 2). Each was 0 or one bit, so a declaration
  sized by it was one bit wide (§20.6.2).
* `h.p`, with `p` redeclared in a derived class, resolves by the static
  type of `h` while another process is suspended in a subroutine whose
  formal of another class type is also named `h` (§8.14). A UVM driver's
  `item.accept_time` landed in `uvm_transaction`'s private copy while the
  sequence waited in `finish_item` (#577, contributed by chenbhil).
* A class member typed by a class type parameter randomizes in the type
  the object binds (§8.25, §18.4). A `rand T beats[]` (dynamic, fixed,
  queue or associative) bound to a wider type than `T`'s default solved its
  elements at the default width, so a constraint on a field of the element
  (`beats[0].en == 1`, also under `foreach`, `dist`, `soft` or an
  implication) failed randomize(); a `rand T h` bound to a class was drawn
  as a number instead of randomizing the object, which left the handle
  dangling; `o.h = new()` and `o.arr[0] = new()` from outside the class
  built an object of class `T`; and a packed 2-D property through the
  parameter dropped element writes (#576).
* A class member with a dynamic or queue outer dimension over unpacked rows
  (`bit [7:0] raw[][2]`, `int q3[][2][3]`, `T cells[$][2]`, `int d[][]`)
  works (§7.4.5, §7.5, §18.4). It was a dynamic array of scalars:
  `o.raw[0][1] = 9` wrote nothing, `d[1] = new[3]` left one scalar row, a
  two-variable `foreach` saw no elements, the copy constructor dropped the
  rows, and a constraint on a row element (`cells[0][0].en == 1`,
  `d[i].size() == i + 1`, `foreach (q3[i, j, k])`) failed randomize(). Each
  object now shapes the member like a module-scope declaration of the same
  form, and the joint solver solves the outer size, then each row's size,
  then the elements (#576). `%p` of such a member, and of a module-scope
  variable of the same shapes, lists each row as a nested list; it printed
  `'{0, 0}`.
* `std::randomize` of a variable with a dynamic or queue outer dimension
  over unpacked rows (`bit [7:0] raw[][2]`, `int d[][]`), at module scope
  or as a task local, solves (§18.12, §7.4.5). The scope solve split
  `raw[][2]` into rows over its 64-slot buffer, so `raw.size() == 2` read 64
  and failed, and took `int d[][]` for a dynamic array of scalars. The
  outer size, then each dynamic row's size (`d[i].size()`), are solved
  before the elements.
* An unsized `'1` or `'0` in a constraint fills the width of the other
  operand (§5.7.1, §18.3). The joint solver and the constraint check took
  `'1` as the 1-bit value 1, so `y == '1` on an 8-bit `y` gave `8'h01` and
  `y != '1` admitted `8'hff`, in class constraints and `std::randomize`.
* A cast to a typedef in a constant expression takes the typedef's width
  and signing (§6.24.1): `localparam int A = q_t'(45)` with a 4-bit `q_t`
  is 13, and the same holds for a declared width, a generate `if` or
  `case`, a header parameter default and a parameter override. It works
  for package and `$unit` typedefs, a child's own typedefs, and the type
  parameters of a module, the root included. A `$unit` constant function
  casts to the `$unit` typedef even when the calling instance declares one
  of the same name (core #98 and #575, contributed by chenbhil).
* The coverage results file (`XEZIM_COV_DB`) names a labelled `assert`,
  `assume` or `cover` site: `"name": "c_hit"` for `c_hit: cover property
  (...)` (§16.5, §16.14), so a tool matching cover points to a verification
  plan has a stable key. An unlabelled site has no `name` key (#573,
  contributed by hernloh). The name is also given for a module-level
  deferred assertion (§16.4), an unclocked `assert property`, and a labelled
  procedural statement (§9.3.1) that the parser hosts in a named block; the
  unclocked property's entry now carries its file, line and kind too, where
  it was keyed by a synthetic name and always tagged `cover`.
* IEEE 1800-2023 §8.17 constructor argument forwarding parses and runs:
  `extends Base(default)` hands a subclass constructor's arguments (implicit
  or explicit) to the base constructor, `function new(default);` declares
  the constructor with the base's argument list and forwards it, and
  `super.new(default)` forwards the formals. Each form was a parse error
  (core #74, #75).
* A multi-dimensional unpacked array is a randomize target (§18.4, §18.12):
  `std::randomize(t, a)` on a 2-D or 3-D local (static or automatic) and a
  `rand int m[2][2]` class member with inline constraints each solve, with
  `foreach (a[i]) foreach (a[i][j])` walking the declared bounds and
  `a[i][j]` naming the element. Such an array was turned away by the scope
  solve and barred the class solve, a nested `foreach` body passed the
  inline check unexamined, a fixed multi-dimensional local kept only its
  first dimension, and a 1-D `std::randomize` run after one gave up because
  the two locals shared a shape entry (#519).
* Inside a class method, `a[i] = v` on a bare array name the class declares
  writes the object's member. A same-named module-level array's element
  was found in the signal table first and took the write, so a method's
  `foreach` fill left the member at 0 while the read side already named the
  member (§8.3). A class solve's element repair likewise no longer writes a
  bare module-level copy of a class property's element.
* The `--compile` path rewrites an intra-assignment delay spliced in by
  `include or a macro the way the simulate path does, so a compiled artifact
  of such a design keeps the timing control (§9.4.5, #567).
* A run that ends on a run-time error exits 1, as one that ends on `$fatal`
  does (§20.10): a read or a task call through a null handle in a process
  body, or a wait on a mailbox that was never constructed (§8.4); a `forever`
  with no timing control, or a zero-delay loop, that can never let time
  advance; a nonblocking-assignment cascade that does not converge; a
  `foreach` that makes no progress; an SDF file `$sdf_annotate` cannot read or
  parse; and a failed internal consistency check. Each printed its error and
  stopped the run, but the exit status was 0, so a script or harness that
  checks it took the run for a pass.
  (#529, contributed by akashlevy)
* A task or function call through a null class handle is reported (§8.4):
  the run aborts at the top level, as the reference simulator does; inside
  class code the call is reported once and skipped. It ran nothing and
  printed nothing, so a test whose handle was never constructed left no
  trace. (#532)
* A time-zero port handshake between two instances completes: the
  continuous-assign and port-connection updates a compile-time start
  writes are held until every start of the time-0 batch has run, as the
  reference simulator's active-region FIFO orders them, so an
  `always @(port iff ...)` in another instance is armed before the X→0
  settle fires (§4.4.2, §9.7.4). An output port an `initial` of the child
  writes is no longer aliased to the parent net. The hold is released when
  time leaves zero whichever loop popped the batch. (#550 and #551,
  contributed by Ganesh-TNL)
* A call actual takes the context width of the callee's declared scalar
  formal (§13.5.1, §11.6.1): `wide9(a + b)` against `logic [8:0] v`
  evaluates the sum at 9 bits in the interpreter and, on the compiled tier,
  for bare, `super.` and free-function calls. A class static operand of a
  comparison (`E::ta + E::tb`) is sized from its declaration (§11.8.2).
  (#553, #555, #557 and #559, contributed by Ganesh-TNL)
* A bare call inside a class method takes its return type from the
  enclosing class chain before any same-named module function or `extern`
  method of another class, so `index >= size()` compares signed (§8.20,
  §23.9). (#541, reported by urbanij)
* Class specializations are keyed by argument type, however the argument
  is spelled: an import-bare, package-qualified or typedef'd class name
  denotes one specialization (§8.25, §6.18). A static method called through
  a null handle declared as a specialization runs in that specialization;
  a self-referential member typedef follows it inside the class's own
  declaration only. The string-valued probe behind a comparison reads the
  current class's property, not a same-named string elsewhere, and is
  shadowed by the current method's locals alone (§8.22, §6.21). (#542, #544
  and #546, contributed by Ganesh-TNL)
* `$size`, `foreach` and a whole-array copy of a class array constant
  through a typedef of a specialization use that specialization's
  arguments (§8.25), and a method local or formal of the same name shadows
  the class constant (§23.9). (#534 and #535, reported by akashlevy)
* A class constant inherited through `extends Base#(...)` takes the derived
  specialization's arguments, through a chain of parameterized bases
  (§8.25, §6.20). (xezim-core #76, reported by opensource-elearning)
* An assertion `or` succeeds as soon as one operand holds while the other
  is pending with its nonvacuity established (§16.12.8, §16.14.8); such an
  attempt reported nothing and stayed live for the rest of the run.
  (#533, contributed by akashlevy)
* Reading an inactive member of a tagged union is an error (§11.9, §7.3.2);
  it read X silently. A whole-union copy carries the source's active tag,
  so the copy's active member reads without a spurious error. (#470,
  contributed by opensource-elearning)
* A name two packages declare resolves in a compiled block through the
  module's own imports (§26.3): CVA6's ALU compared `operation == ADD`
  against another package's `ADD` and never fired its arm.
* A part-select whose bounds are members of a struct-typed parameter
  (`q[Cfg.LW/Cfg.AW-1:1]`) is a constant select and picks the element, not
  a flat bit (§6.20.2, §11.5.1). A function formal is not in the enclosing
  block's sensitivity.
* An `always_comb` is not sensitive to the packed-struct members it writes
  itself, at member granularity (§9.2.2.2.1); CVA6's decoder, which writes
  `instruction_o.op` and reads it back in the same block, re-ran forever.
* A typedef declared inside a module is a different type in every instance
  (§6.18, §23.10): an inlined declaration kept the bare name and resolved to
  the first instance's type, so a member write into a wide struct array
  element landed at the wrong bit.
* `$display`, `$write` and `$sformatf` print an unescaped `%` and an
  unknown conversion specifier literally (§21.2.1); they dropped the `%`
  and the character after it, and an unknown specifier no longer evaluates
  the next argument. (#548, contributed by rpjayaraman)
* An omitted `foreach` variable before a queue, dynamic or associative
  dimension is rejected (§12.7.3); the loop walked the element's packed bits.
  (#536, reported by chenbhil)
* A dotted name is a member select from the first segment that names a data
  object, so `resp.exception.valid` beside a `begin : exception` block is
  accepted (§23.6, §7.2). (#527, reported by davekeeshan)
* `%p` prints the `'{...}` form of a packed struct in every context
  (§21.2.1.7): a class property through a handle, `this` or bare, a static
  or specialized-class property, an interface or virtual-interface member,
  an element of a queue, array or associative array of structs, a queue
  slice, a function result and a task formal or local each printed one flat
  decimal. Inside an aggregate the members now print as the majority of
  three commercial simulators prints them: 2/4-state vector types (`bit`,
  `logic`, `reg`, packed arrays of them) as `'h` hex with uppercase X/Z,
  `byte`, the integer atoms and vectors declared `signed` as signed decimal,
  an enum as its label (also from a package), a packed array member flat; a
  packed union prints its first member only and an unpacked union every
  member over the shared storage, a `real` member reinterpreted; `%0p`
  prints as `%p`; an associative array closes with a tight `}`. A
  standalone scalar stays plain decimal. Tests that pinned the earlier
  single-simulator forms (decimal members, a space before `}`, a compact
  `%0p`) were updated. (#566, reported by Ganesh-TNL)
* An unpacked-array formal of a class method named like a class array
  constant shadows it for `$size`, `foreach` and element reads (§13.5,
  §23.9); the bare name was lifted to the object's member storage. (#534)
* A comparison operand reached by walking down from a class handle in
  module scope — a packed-struct member (`e.st.sa`) or an element of an
  array property (`e.arr[0]`) — and a comparison whose left operand is a
  subroutine formal or local take the context width (§11.6.1, §11.8.2).
  (#564 and #565, reported by Ganesh-TNL)
* An intra-assignment delay written in an `include`d file, or in a macro
  defined in one, is a timing control like one in the compiled file
  (§9.4.5, §22.4): the pre-parse rewrite now also runs over the
  preprocessed text. (#567, reported by git-hevangel)
* A blocking write to the whole of a variable in a nested interface
  instance, by hierarchical name or virtual interface, lands in the signal
  table also after a `$monitor` or `$readmemh` has filled the name-keyed
  copy (§10.4.1, §23.6). (#568, reported by git-hevangel)
* A nonblocking assignment to a member or element of a class object named
  through a task formal or local updates the object named when the
  statement executed (§10.4.2, §4.9.4), not whichever object the name
  resolves to in the NBA region. (#569, reported by git-hevangel)
* A virtual interface assigned `outer.leaf`, an interface instance nested
  in another, is bound to `leaf` (§25.9, §23.6); it was read as a modport
  view of `outer`. (#570, reported by git-hevangel)
* `-override_timescale` scales a bare `#delay` in a package or
  compilation-unit task or class method once (§3.14.2); the delay-only pass
  scaled it a second time after the forced-timescale pass. (#571, reported
  by git-hevangel)
* An input port also passed to a sub-instance declared with a non-ANSI
  header keeps its declared width and packed-struct layout (§23.2.2.1,
  §23.3.3): the body-driven scan now reads a non-ANSI child's directions
  from its body declarations. (#572, reported by git-hevangel)
* A positional assignment pattern or an unpacked-array concatenation
  written as the actual of an unpacked-array port supplies the port's
  elements (§10.9.1, §10.10), including `pkg::t'{...}` struct literals.
  (xezim-core #96 follow-up)
* Port connections keep the formal's own width and labels when the actual
  is a part-select, a constant range, a whole net with a different declared
  range, or a fill literal (`'0`, `'1`): `input [11:2] p` reads `p[5:2]` by
  its labels and `$bits` of a port tied to `'0` is the formal's width
  (§7.4.1, §23.3.3, §5.7.1). (#540, #563 and xezim-core #94, contributed by
  davekeeshan and chenbhil)
* An unpacked array declared in an instance keeps its declared index order
  through a port (§7.6), and a variable of a typedef'd packed array
  declared in an instance keeps its element dimensions (§7.4.1).
  (xezim-core #88 and #92, contributed by davekeeshan)
* A typed assignment pattern may name its type through a package scope,
  `pkg::t'{...}` (§10.9.2); only a scoped name is taken as the type.
  (xezim-core #96 and #77, contributed by davekeeshan)
* A port actual whose first segment is the definition name of an enclosing
  instance resolves upward to that instance (§23.8), as a statement already
  did; a module bound into `dut` can write `dut.clk`. (#561, reported by
  Ganesh-TNL)
* Casts to typedefs, enums and an instance's own types fold inside constant
  functions (§13.4.3, §6.24.1); array parameters take replication, keyed
  and `default:` patterns, including a struct literal as the default of a
  nested array (§10.9.1, §6.20.2). (xezim-core #90 and #91, contributed by
  chenbhil)

**Build**

* xezim-core moves to zstd 0.14 (core #100): zstd 0.13 and zstd-safe 7
  carry RustSec advisories (RUSTSEC-2026-0391, -0395 to -0406) that fail
  `cargo deny` and OSV-Scanner on every build. None was reachable; the
  compressed format is unchanged.
* The compiled-artifact, prepared-comb and method-cache formats are encoded
  with bincode 2 (serde, standard configuration) instead of the unmaintained
  bincode 1.x (RUSTSEC-2025-0141). Artifacts written by earlier versions are
  refused with the usual "recompile with current xezim" message; the caches
  are rebuilt (#531, core #87).
* The same design writes the same artifact bytes on every run: the module
  timescale table was filled from a randomly ordered map, so one design
  wrote two to four distinct artifacts in six runs, and three serialized
  name sets were randomly ordered too.

**Performance**

* Elaboration cost is linear in the number of instances for `bind`
  directives in a replicated module (§23.11, #679), interface-port formals
  (§25.10, #736) and constant-function calls (§13.4.3, #737); each copied or
  scanned the design-wide parameter table per instance (4,000 instances
  with a bind: 49.3 G instructions before, 1.6 G after). Reported by
  git-hevangel.

**Command line**

* Opt-in switches, each off by default and warning where it applies, for
  sources written against tools that accept what the standard does not
  (feature requests from git-hevangel): `--relax-duplicate-decls` ignores a
  second declaration of a name in a subroutine or block (§3.13, #622),
  `--relax-enum-no-base` reads `enum [N:0]` as `enum bit [N:0]` (§6.19,
  #623), `--relax-static-const` reads `static const` as `const static`
  (§6.20.6, #624), `--relax-event-this` reads `@this.ev` as `@(this.ev)`
  (§9.4.2, #625), `--relax-casex-inside` reads `casex (e) inside` as
  `case (e) inside` (§12.5.4, #626), `--relax-macro-space` reads
  `` ` NAME `` as `` `NAME `` (§22.5.1, #627), `--relax-nul-bytes` reads a
  NUL byte as white space (§5.3, #628) and `--relax-cross-hier-item`
  crosses a hierarchical reference through an implicit coverpoint (§19.6,
  #629). Each has an `XEZIM_RELAX_*` environment variable and is part of
  the design cache key.
* `--keywords <version>` chooses the keyword set outside every
  `` `begin_keywords `` region, any §22.14 version, also with `-noconfig`,
  and `--no-config-keywords` reads `instance`, `cell`, `use`, ... as names
  (#608, reported by git-hevangel).

* A bare top name inside a `-f` argument file names a top, as on the
  command line (#601, reported by amal-khailtash).
* A compiled artifact named beside source files, or under `--compile`, is
  refused with an error; it was read as source text and panicked (#738,
  reported by git-hevangel).
* `--fst-repack` repacks a dump path that is a symbolic link into its
  target, and removes its temporary file when the rename fails (#598,
  reported by akashlevy).

* `--fst-repack[=N]` gzip-wraps the finished FST dump on a clean close, as
  GTKWave's repack-on-close does (deflate level N, 1..9, default 6): about
  1.5x smaller on top of the per-block LZ4, at the cost of one pass over
  the file at close and an inflate on open. A run that dies earlier leaves
  the unwrapped, crash-safe dump as before.

**Validation**

* xezim `fec70d6e`, pinned to xezim-core `8ebdf4a`, passes 5,838 default
  tests with one existing ignored test, plus the two JIT smoke tests. Core
  and parser pass 176 and 186 tests. Both repositories pass their minimum
  supported Rust version checks.
* Artifacts written by 0.11.3 or earlier are refused with the "recompile
  with current xezim" message (the format is now bincode 2); recompile saved
  designs.

### 0.11.3 — hierarchy, interfaces, assertions and collection correctness (October 2026)

**Correctness**

* A hierarchical name that does not resolve is an elaboration error (§23.8),
  wherever it is written: a read or a write, a continuous assignment, an
  event control, an assertion, a system task argument, or a task or function
  that is never called. The message gives the file and line, the name, the
  scope that does not declare it and the scope the search started from. Such
  a name was accepted silently: a testbench that wrote to a guessed internal
  name (`dut.mem_data[3] = ...`) ran as if the write had happened, and a read
  returned x. A name inside a generate block a constant rules out is not
  elaborated, so it is not checked. `--no-strict` turns the check off, for
  designs that relied on the old behaviour.
* An assertion attempt at time 0 reads default sampled values (§16.5.1): a
  variable's declaration initializer, else its type's default. It read the
  values the time-0 continuous assignments and `always_comb` blocks had
  already driven, so under a clock that rises at time 0 (an HDL clock, or
  cocotb's Python `Clock`) such an attempt passed. `$past` at the next tick
  reads the same samples (§16.9.3).
* The optional SoA signal store preserves X/Z when a four-state signal starts
  with a known value, and converts both X and Z to zero for explicitly declared
  two-state signals, including vectors wider than 64 bits (§6.11.2).
* Native case equality sign-extends signed operands of different widths,
  including comparisons against constants, matching four-state execution
  (§11.4.5).
* Toggle coverage no longer lists the names of the top module's instance
  arrays, instances in generate blocks and generate blocks as 1-bit signals.
  They are scopes, not signals, so their bins could never be covered and the
  top instance's toggle score read low (§23.6). (#441)
* A value a VPI client writes at time 0 is the toggle-coverage baseline.
  Values written from the end-of-slot callbacks (`cbReadWriteSynch`,
  `cbAtEndOfSimTime`) reach toggle coverage and the waveform dumps in their
  own time slot, not the next one. A value written from
  `cbStartOfSimulation` is evaluated in the time-0 slot even when nothing
  else runs there, so the logic it drives no longer reads x until the next
  slot. cocotb writes its first values from both, so in a design with
  nothing of its own at time 0 every signal those values reached lost its
  first toggle. A toggle is counted once per time slot from the slot's net
  change (§38.36.2, §38.36.3). (#442)

* Class task handles and local variables remain alive across same-slot
  clocking waits, including guarded waits and cancellation (§14.13).
  (#335, reported by urbanij)
* Parameterized class constructor statics initialize once per referenced
  specialization before initial blocks, with the declared target type and
  constructor arguments preserved (§6.8, §8.25). (#338, reported by Dragon-Git)
* FST value records retain their declared widths when runtime storage uses a
  different width. Unsupported variable-length strings are omitted with a
  warning naming them, preserving the rest of the waveform (§6.16, §10.8).
  (#339, reported by Lramseyer)

* Integer `inside` constraints evaluate size-cast bounds in the joint
  comparison context and sample uniformly over distinct legal values,
  including overlapping ranges and repeated items. Explicit `dist` weights
  retain their meaning (§11.4.13, §18.5). (#336, reported by urbanij)
* Indexed writes create associative entries below dynamic outer dimensions
  in class properties, method locals and struct members, preserving declared
  key types and independent rows through allocation, copying and resizing
  (§7.5, §7.8). Recompile saved designs to refresh their class metadata.
  (#337, reported by Dragon-Git)

* Named blocking `case` branches retain their `%m` scope and `disable`
  targets across suspension (§9.3, §9.6.2).

* Variables declared in a `for` header retain their signed type across
  suspension and restore the enclosing variable when the loop exits (§12.7.1).
  (#341, reported by urbanij)
* Bit and part writes through locals, formals and instance properties use
  their own storage even when a module variable has the same name (§23.9).
  (#344, reported by akashlevy)
* Static `always` block locals retain their values when another task has
  suspended, and concurrent or nested declarations retain independent
  storage, widths, signing and string kinds (§6.21, §13.3).
  (#345, #348 and #350, reported by akashlevy)
* Compiled typedef locals, formals and results retain their declared width,
  signing and two-state defaults, including scoped aliases and alias chains (§6.18).
  (#362, reported by akashlevy)
* `always` waits on clocking events resume after sampling and NBA updates.
  Callback-driven clocks deliver those events in the same slot and preserve
  the slot-entry samples of `#1step` inputs (§14.4, §14.13, §38.36).
  (#356 and #357, reported by akashlevy)

* Streaming concatenations read every element of class-member queues and
  arrays, including slices and reversed byte streams (§11.4.14).
  (#340, reported by urbanij)
* Arrays of module instances split ANSI-port and expression connections,
  preserve declared direction in every dimension, and drive output
  concatenations through their writable parts. Unpacked connections match
  the instances left to left (§23.3.3.5).
  (#342 and #343, reported by akashlevy)
* Nested packed selections retain declared dimension ranges and struct
  member offsets in locals, formals, results and unpacked-array elements.
  Selected writes to static class properties update their shared storage
  (§7.4.1, §8.9, §11.5.1).
  (#346 and #352–#354, reported by akashlevy)
* Explicit static subroutine initializers run once before initial processes.
  Static subroutine arrays, queues and associative arrays retain one store
  across calls and recursion (§6.21, §13.3, §13.4).
  (#349 and #355, reported by akashlevy)

* Unpacked port connections match elements in declaration order, including
  descending and negative ranges, slices and multidimensional arrays (§7.6).
  (#358, reported by akashlevy)
* Unary minus preserves operand signing and width, packed string literals use
  integral ordering in numeric comparisons, and casts through typedef chains
  retain signing and convert X/Z to zero for two-state targets (§5.9, §6.18,
  §6.24.1, §11.8.1). (#359–#361 and #377, reported by akashlevy)
* Sampled-value functions retain explicit clocks, independent history depths,
  gated samples and slot-entry values of aggregate fields. Assertion action
  blocks evaluate their gates after NBA updates (§16.9.3).
  (#363, #364, #366 and #370, reported by akashlevy)
* Fixed-array declaration patterns initialize every element, and whole-array
  nonblocking assignments snapshot their right-hand sides before scheduling
  updates, including negative ranges and multiple dimensions (§10.4.2, §10.9.1).
  (#365 and #381, reported by akashlevy)
* Long assertion delays and repetitions retain their complete bounds.
  Followed-by properties parse with right association and evaluate alternative
  sequence matches without treating an unmatched antecedent as vacuous success
  (§16.9.2, §16.12.9). (#367 and #375, reported by akashlevy)
* `$finish` stops procedural, compiled and callback-driven execution immediately.
  Final procedures run before end-of-simulation callbacks (§9.2.3, §20.2).
  (#371–#373, reported by akashlevy)
* Generated assertions substitute their genvar values, and unnamed generate
  loops expose canonical scope names in VPI, waveforms and coverage (§27.4, §27.6).
  (#374 and #380, reported by akashlevy)
* Compiled class methods retain each specialization's local types, widths,
  signing and value sets, including inherited bindings. Qualified built-in
  types remain distinct from typedef names (§8.25).
  (#378, reported by akashlevy)
* Added regressions for signed inlined input formals and timed loop scope
  cleanup (§12.7.1, §13.5.1). (#376 and #379, reported by akashlevy)

* Instance arrays resolve parameter-named sizes before expansion, including
  imported, scoped and overridden parameters and multiple dimensions. Interface
  elements retain their clock and reset connections (§7.4.2, §23.3.3.5).
  (#342 and #343, reported by akashlevy)

* Nonblocking selections of static subroutine locals preserve NBA-region
  ordering, capture indices when scheduled, and retain their declaration-owned
  storage after return or suspension. Partial and delayed writes preserve
  unrelated bits and source order (§6.21, §10.4.2, §23.9).
  (#368, contributed by akashlevy)
* Nested packed local selections retain enum base ranges, ascending labels,
  partial out-of-range behavior and live static storage. Two-state struct
  members convert X/Z independently of four-state neighbors
  (§6.19, §6.21, §7.4.1, §11.5.1).
  (#369, contributed by akashlevy)

* Initializers accepted with `--relax-implicit-static` run once before initial
  processes and retain their values across calls and activations. Design caches
  distinguish this lifetime mode from the default policy (§6.21).
  (#351, reported by akashlevy)
* Static class calls retain lexical scope and specialization through module
  type parameters, typedef chains, nested classes and instance handles.
  Suspended static tasks retain their bindings, and class event OR waits wake
  once on the selected event (§8.23, §8.25, §9.4.2, §13.4.1, §15.5).
  Recompile saved designs to refresh scoped class metadata.
  (#382, reported by Ganesh-TNL)
* Randomization callbacks reject tasks, non-void returns and argument lists
  before execution, preserving legal inherited and overridden callbacks
  (§18.11). (#383, reported by rpjayaraman)
* Unsigned expression context reaches a shift's left operand before extension
  and evaluation in compiled and interpreted execution. Self-determined
  boundaries and function side effects are preserved (§11.8.2, §11.4.10).
  (#384, reported by akashlevy)

* Concurrent assertions and covers observe clock edges at time zero and
  four-state clock transitions, using Preponed samples (§16.5, §9.4.2).
  (#385, reported by akashlevy)
* Assertion action blocks preserve generated scope and keep their local
  declarations separate from module variables (§16.14.1, §23.9, §27.4).
  (#386, reported by akashlevy)
* Returning an unpacked function-name variable no longer recurses. Dynamic
  arrays, queues and fixed arrays retain their elements across return,
  including descending fixed ranges (§13.4.1, §7.6).
  (#387, reported by Dragon-Git)


* Queue elements created from struct-returning expressions retain their
  string and other members when passed to functions or copied. Arguments
  run once even when a struct's leaf layout is unavailable
  (§7.10.2.2, §13.4.1, §13.5.1).
  (#390, #392, contributed by Ganesh-TNL)
* Variables declared in `for` headers retain their declared signedness
  across synchronous and suspended loops, including typedefs and unsigned
  initializers (§6.11.1, §11.8.1, §12.7.1).
  (#394, contributed by akashlevy)

* Full-word concatenations preserve value and X/Z bits without overflowing
  a native shift in debug execution, including nested and wide-block
  forms (§11.4.12).

* Negated weak sequences fail when the clock stops with an attempt still
  pending. Nested negation preserves sequence strength, and `disable iff`
  cancels attempts even without another clock edge (§16.12.2–3).
  (#393, reported by akashlevy)
* Followed-by properties settle at the first successful consequent tick,
  including vacuous successes, so later matches cannot add pass actions,
  cover hits or end-of-simulation failures (§16.12.9, §16.14.8).
  (#395, reported by akashlevy)

* Tiered string casts convert bytes without padding concatenations, including
  casts through typedefs. NUL removal and byte values agree with interpreted
  calls, and persistent methods recompile for the new conversion
  (§6.16, §6.18, §6.24.3, §11.4.12).
  (#391, reported by urbanij; #396, contributed by Ganesh-TNL)

* Interpreted nonblocking and event-controlled assignments evaluate their
  right-hand sides at the target width, preserving carries and unary results
  (§11.6.1). (#399, reported by akashlevy; #407, contributed by akashlevy)
* Concurrent assertion operands and local match assignments retain their
  expression context width (§11.6.1, §16.10).
  (#402, reported by akashlevy; #408, contributed by akashlevy)
* VPI-driven clocks evaluate assertions in the edge's time slot, with fixed
  slot-entry samples and Post-NBA callbacks before assertion evaluation
  (§16.5.1, §4.4.2). (#404, reported by akashlevy; #409, contributed by akashlevy)
* The cocotb runner honors build arguments, timescales and parameter overrides,
  including later tests and positional arguments.
  (#406, reported by akashlevy; #410, contributed by akashlevy)
* VPI writes through unpacked-array net ports reach every alias. Variable
  connections retain their propagation timing (§23.3.3.3, §23.3.3.7).
  (#405, reported by akashlevy; #411, contributed by akashlevy)
* Sampled-value functions use declaration defaults from before time zero,
  including deferred initializers and procedural assertions (§16.5.1, §16.9.3).
  (#403, reported by akashlevy; #412, contributed by akashlevy)
* Select writes to static subroutine locals update their shared storage and
  preserve packed member writes (§6.21, §11.5.1).
  (#413, reported by akashlevy; #414, contributed by akashlevy)
* Concurrent assertions sample unpacked-array elements, including large
  memories, variable indices and forced values. Out-of-range slice sampling
  clips safely at extreme indices (§16.5.1, §11.5.1).
  (#415, reported by akashlevy; #416, contributed by akashlevy)
* Named and inline assertions sample generate-block, instance-array and
  top-rooted references and recognize hierarchical clocks (§16.5.1).
  (#417, reported by akashlevy; #418, contributed by akashlevy)

* Package-scoped virtual interfaces accept direct declarations and typedefs,
  preserve qualified copies and equality, and retain independent bindings
  when names are imported or shadowed (§25.9, §26.2, §26.3).
* Virtual interfaces in string-keyed associative arrays preserve their keys
  through member access and handle copies, including inherited properties
  and method-local keys (§7.8, §25.10).
* Returned virtual interfaces support member reads, writes, task calls and
  selected nonblocking targets. Receiver calls run once, and nonblocking
  targets retain their assignment syntax (§10.4.2, §25.9).
* Parameterized static collections retain virtual-interface element identity
  through typedefs, named type arguments, reordering and static methods
  (§8.25, §25.10).
* Copying or returning a null virtual interface clears its previous binding.
  Explicit virtual-interface locals default to null (§25.9, Table 6-7).
* Instance-targeted binds resolve indexed and nested generate scopes,
  including constant index expressions and explicit target lists, while
  leaving sibling instances unbound (§23.11, §27). VPI retains the host's
  source definition and bound port metadata (§37).
* Generated module instances use signed genvars, preserving negative indices
  and terminating descending loops correctly (§27.4).

* Virtual-interface collection copies preserve element identity. Queue edits,
  associative deletion and dynamic-array allocation use the current values,
  and absent elements read as null (§7.5–§7.10, §25.10).
  (#427, reported by Ganesh-TNL)
* Task `ref`, `output` and `inout` virtual-interface arguments propagate
  rebinding and null values, preserve input isolation and retain their scope
  across suspension (§13.5, §25.9).
* Bind targets resolve against the effective hierarchy and declaration scope,
  including relative and `$root` paths, instance arrays, interface hosts,
  active generate branches, type parameters and `defparam` overrides. Repeated
  binds retain upward module references and VPI port metadata (§23.11, §37).
  Bare target names prefer the nearest visible instance over a same-named type.
  Recompile saved designs to refresh their hierarchy metadata.

* Interface static initializers evaluate runtime system functions in each
  elaborated instance's scope before user processes, including nested,
  generated, arrayed and bound interfaces. Already deferred initializers
  retain their once-only side effects (§6.21, §25.3).
  (#435, reported by AaronKel; #436, contributed by AaronKel)

* Compilation-unit nets retain pull values, drive strengths, resolution and
  continuous declaration assignments, including when a module shadows a unit
  name. Explicit unit writes remain distinct from later module declarations.
  Parser source locations, interface-property parameters, directive recovery
  and constraint braces and implications are also corrected.
  (core #55–#63, contributed by AaronKel, Thomasb81 and lwflwf1)
* User constant functions select generate branches and initialize packed
  struct fields with their full argument and result widths.
  (#460 and core #64, contributed by chenbhil)
* Static virtual-interface comparisons and method receivers share storage
  through class typedef aliases. Collection identity coverage is retained.
  (#450 and #456, contributed by Ganesh-TNL)
* Assertion action scopes, pending property disjunctions and sampled operands
  follow their declaring instance, end-of-simulation outcome and Preponed
  values. (#457; #419, #420 and #421, contributed by Thomasb81)
* Hierarchy diagnostics and time-zero assertion and toggle coverage fixes
  include scope and foreign-write regression coverage.
  (#439, #440, #443 and #444, contributed by akashlevy)
* Continuous assignment sensitivity includes unnamed generate-block reads.
  (#434, contributed by Thomasb81)

* Source locations preserve original columns after empty and multiple macro
  expansions, and identify each invocation independently (§22.5). Added
  virtual-interface recovery and postfix-span regressions.
  (#397 and #398, reported by lwflwf1)

* Undefined statement macro calls recover as one placeholder, preserving the
  undefined-macro diagnostic and the following statement (§22.5.1).
  (#451, reported by lwflwf1)
* Assertion, property and sequence clocking events accept `or` and comma
  lists, including nested groups and per-term edge and `iff` conditions.
  Each qualifying event advances the assertion and its sampled history
  (§16.5, §9.4.2). Recompile saved designs.
  (#453, reported by lwflwf1)

* The cocotb runner reloads parameters when another runner rebuilds the same
  directory. Test overrides persist while the recorded build is unchanged,
  including empty overrides. (#426, reported by akashlevy)

* Interface-array slices retain their selected instances' parameters, signal
  widths and connections when passed to array ports or forwarded through
  another module. (#463)
* Fixed arrays of associative arrays apply each row's declared key width and
  signedness to lookups, iteration and traversal, including class properties
  and automatic task storage. (#464, reported by chenbhil)
* Continuous assignments and `always_comb` writes preserve the complete width
  of nested packed elements and sub-arrays, including packed struct elements
  wider than 32 bits (§7.4.1). (#461, contributed by chenbhil)

* Nested implications and property `if` preserve vacuous successes through
  their consequents, so `$assertvacuousoff` suppresses their pass actions.
  Nonvacuous successes remain recorded across delayed and multiple matches
  (§16.14.8, §20.12). (#445, reported by akashlevy)

* Static virtual interfaces retain their specialization through qualified,
  typedef and object-member reads, inheritance, copies, null assignments and
  output writeback. Nested local bindings restore the enclosing interface
  after function, task and loop scopes end (§6.21, §8.26, §25.9).
  (#431, #433; #465 and #466 contributed by Ganesh-TNL)

* Virtual-interface formals preserve the bindings of call and conditional
  arguments without repeating getter calls or leaking their bindings into
  scalar results. Output formals start null and copy that default back when
  left unassigned (§13.5.2, §25.9).

* Hierarchical references through interface ports resolve to the connected
  interface instance, including modports, nested connections and generated
  instances. Reads, writes, waits, events and subroutine calls share that
  instance's storage (§23.8, §25.3). Recompile saved designs to refresh their
  interface-port connections.

* Unpacked parameter arrays preserve declared bounds, element types and
  nested selections across package imports and hierarchical reads. Instance
  body overrides and array-dependent constants use the selected values
  (§6.20.2, §26.3). (#425, reported by Ganesh-TNL;
  #467 and companion core changes contributed by Ganesh-TNL)

* Assertions and sampled-value functions continue to tick when their clock
  is reached through an interface port from a nested scope (§16.9.3, §23.8).

* `foreach` walks fixed outer dimensions and each inner collection in
  declaration order, including descending bounds, inherited properties and
  hierarchical module arrays (§12.7.3). (#492, contributed by chenbhil)
* Assertion actions read Preponed samples even when the property does not
  read the operand. Omitted virtual-interface arguments bind their defaults
  once in the declaration scope and preserve input/output identity (§16.9.3,
  §13.5.3). (#468 and #469, reported by akashlevy;
  #493 contributed by Thomasb81)
* Assertion `until`, `s_until` and `iff` evaluate property operands and pending
  obligations, with strong end-of-simulation failure and Boolean X/Z truth
  handling (§16.12.8, §16.12.12). Pure constraints in concrete classes and
  parameter initializers that read specify parameters receive scoped
  diagnostics (§18.5.2, §6.20.5). Recompile saved designs to refresh their
  declaration metadata. (#493 and core #81, contributed by Thomasb81)
* Compilation-unit constant functions are available to program and interface
  constants, including parameter headers (§13.4.3).
  (#488, reported by Dragon-Git)
* Body type parameters retain widths, aliases, signing and class
  specializations. Module instances bind their own type overrides (§6.20.3,
  §8.3). (#498, reported by Dragon-Git)

* Class instance and static property assignments take the declared signing
  even when the right-hand side already has the destination width. Hidden
  base properties use their own declarations and type bindings (§10.7, §8.14).
  (#499, reported by akashlevy)
* Procedural bitwise `&`, `|`, `^` and `~^` results are signed when both
  operands are signed, preserving arithmetic and comparison behavior
  (§11.8.1). (#500, reported by akashlevy)
* Arithmetic right shifts replicate X and Z sign bits in narrow values and
  retain the left operand's signing for unknown amounts and overshifts
  (§11.4.10).

* Class parameter and localparam arrays preserve specialization bindings,
  element types, declared index order and assignment-pattern keys across
  class, object and method access. Recompile saved designs to refresh their
  array declaration metadata
  (§6.20.2, §8.25, §10.9.1).
  (#423, #503 and xezim-core#82, reported and contributed by Ganesh-TNL)
* Deferred static initializers run once in each elaborated instance,
  including bound instances, generated scopes and instance arrays (§6.21).
  (#494 and #504, reported and contributed by Ganesh-TNL)
* Class fields initialize once in declaration order after the base constructor,
  using their declared assignment types and lexical scope. Dynamic-array and
  class-typed field constructors retain their sizes and type bindings (§8.7).
  (#496 and #505, reported and contributed by Ganesh-TNL)
* Hierarchical class-member access follows nested object handles and updates
  selected bits in instance or shared static storage. Same-named observer
  variables cannot redirect hierarchical struct accesses (§8.4, §11.5.1, §23.7).
  (#497 and #506, reported and contributed by Ganesh-TNL)

* Unsigned expression types reach context-determined operands before nested
  division, modulus and widening are evaluated (§11.8.1/§11.8.2). Compiled
  expressions also recognize unbased fill literals as unsigned. Signed array
  elements and increment/decrement results retain their declared types
  (#501, reported by akashlevy).

* Packed selects in parameterized child instances use each instance's
  elaborated dimensions, including typedef element widths and hierarchical
  reads (§7.4.1/§23.10; #507, contributed by chenbhil).

* An exponent keeps its own signedness and width when a surrounding
  expression is unsigned (§11.6.1). Continuous and procedural results agree
  (#502, contributed by akashlevy).
* Enum casts retain their declaring type through package and class names,
  including same-named classes in different packages (§6.19.3). Assigning a
  cast of a different enum is diagnosed (#511, contributed by Thomasb81).
* Assertion `or`, `and`, `iff` and `until` preserve recursive nonvacuity
  (§16.14.8). Completed `until` ticks are folded so long attempts retain only
  pending evaluations (#512, contributed by Thomasb81).
* `$sampled` in assertion actions reads unpacked-array cells and variable
  indices from the same sampled edge (§16.5.1), including indices changed by
  an NBA (#514, contributed by Thomasb81).
* Whole references to class and package array constants retain specialized
  bounds, query direction and declared element order when copied (§7.6,
  §20.7), including automatic destinations (#516, contributed by Ganesh-TNL).
* Static initializers that depend on deferred values run in declaration
  order, with function calls executed once (§6.21). Package ownership and
  dependencies in casts, slices and replications are preserved (#517,
  contributed by Ganesh-TNL).
* Failed `std::randomize` calls restore scalar values, array elements and
  dynamic collection sizes, including early unsatisfiable size constraints
  (§18.12). Static subroutine locals participate in joint constraints
  (#518 and #520, contributed by Ganesh-TNL).
* Array queries in procedural packed ranges use the current instance or
  shadowing local array (§20.7), including generated scopes and static tasks.
  Width lookup visits only queried arrays (#524, contributed by davekeeshan).
* Forwarded packed-struct parameters retain their field layout before later
  header localparams are evaluated (§6.20, §23.10), including type bindings
  and `defparam` overrides (#525 and xezim-core #85, contributed by davekeeshan).
* Constant nested member selects of packed structs in unpacked parameter
  arrays retain their values and `$bits` widths (§7.2.2), including qualified
  package arrays and compilation-unit typedefs (xezim-core #83, contributed
  by davekeeshan). Saved compiled designs affected by this constant-folding
  bug, the struct-parameter override bug or the static-initializer bug above
  require recompilation.
* Class methods declared inside modules call tasks in the object's declaring
  instance (§23.8), including blocking calls through sibling and descendant
  instances. Package events keep their own identity through scoped and imported
  names, aliases and same-named declarations (§15.5, §26.3), including triggers
  from package tasks (#526, contributed by aionhw). Saved compiled designs
  affected by package event name collisions require recompilation.
* Package typedef aliases and imports retain collection dimensions and
  packed element widths (§6.18, §26.3), including queues inside associative
  arrays of structs and same-named scalar aliases. This completes the
  xezim-core #83 namespace follow-up and preserves the #323 case reported
  by Ganesh-TNL.

**Performance**

* Dense `case` statements with four to seven labels use jump tables, and
  comparison and constant-operand fusion recognizes temporaries reused by
  later case arms while preserving values still read on another control-flow
  path. Jump-table targets are relocated when NBA-only edge blocks merge,
  preserving that optimization for dense cases (§12.5).
* Constant equality comparisons feeding a branch execute as one bytecode
  instruction when their result is otherwise unused, preserving X/Z semantics
  and native execution support (§11.4.5, §12.4).
* Repeated named-event triggers reuse resolved signal targets and dense
  trigger timestamps, reducing name allocation and lookup work while retaining
  event aliasing and scheduling behavior (§15.5).
* Constant equality branches also execute as one instruction in the two-state
  paths, preserving comparison results, branch targets and X/Z fallback.
* Event-reference checks borrow ordinary names and alias targets, reducing
  temporary string allocation during procedural assignments.

* Class-heavy simulations share suspended process frames, reuse object
  initialization templates, and avoid unnecessary interpreter lookups.
  An explicit `XEZIM_METHOD_TIER` also attempts compilation on a later call
  after enough interpreted loop iterations, including `foreach`; default
  admission continues to use call counts. (#326, contributed by Thomasb81)

* The integrated correctness fixes use 1.18% more host instructions on AXI4
  and 0.004% more on C906 CoreMark than the previous main revision
  (`5cd31ee5`). Outputs match, and C906 guest cycles are unchanged. These
  measurements cover two interleaved AXI4 pairs and one C906 pair with one
  CoreMark iteration; they do not establish a general performance trend.

**Command line**

* `--tee <file>` copies stdout/stderr and DPI/VPI output to a transcript while
  retaining console output. `-vcd` and `-vcd dumpon` enable source-driven VCD
  dumping like `--wave`. (#347, reported by akashlevy)

**Maintenance**

* Core CI runs the parser crate's unit, integration and documentation tests,
  and verifies its minimum supported Rust version explicitly.
  (#455, reported by lwflwf1)

* Expanded regression coverage for default-valued array arguments and nested
  associative collections, including repeated calls and queue element isolation.
  (#332 and #333, contributed by Thomasb81)
* Rust warning cleanup preserves optional native execution and successful
  two-state dynamic operations. (#334, contributed by Thomasb81)

* Shortened simulation windows and optimized dependency test builds reduce
  regression runtime. Coverage analysis stops on failed or unprofiled tests.
  (#458, contributed by Thomasb81)

**Validation**

* The release passes 5,412 default debug tests in CI, with one existing
  ignored test, plus two JIT smoke tests. Core and parser CI pass 98 and
  142 tests respectively.
  The 32 DPI tests pass on Linux's nested-scheduler fallback and on macOS
  with both fibers and the fallback. Both repositories pass their minimum
  supported Rust version checks.
* Local release checks pass 4,830 related simulator tests, 98 core tests and
  142 parser tests. Production-build checks pass 211 saved-design and cache
  checks across 24 fixtures, six AVIP workloads, and C906 hello with output
  identical to the saved reference. The C906 CoreMark comparison also
  preserves the full program output and 295,294 guest cycles.
* Fresh 0.11.3 measurements cover C906 CoreMark, C910 memcpy with 200
  iterations and five AXI4 runs. C910 completes the 1,024-byte copy in 216
  guest CPU cycles. The README reports the measured elapsed times and
  distinguishes the historical reference timings from the new xezim runs.

### 0.11.2 — class, collection and DPI parity fixes, `-uvm`, crash-safe FST dumps (October 2026)

**Correctness**

* A type name declared in more than one package (`pkg_one::blk_t` and
  `pkg_two::blk_t`, or a package and `$unit` or a module) resolves by the
  §26.3 rules instead of to the package elaborated last: `$bits`, struct
  layouts, enum members, `rand` members and same-named classes each come
  from their own package, so `randomize()` succeeds. (#300, reported by
  Ganesh-TNL)
* Unpacked-array, struct and dynamic-array properties of a class start at x
  for 4-state element types when the object is constructed (§6.8 Table
  6-7); they used to start at 0. A test pins the time-0 value of every
  kind of declaration.
* In a method of a class with an `int s` property, `s = v` writes the
  property even when another class has a struct property `s` and the module
  has a struct variable `s`; the write used to land in the module struct.
* A method called more than 1000 times reads `h.val` through a handle of
  class `node` from `node`'s `val` when the object is a subclass that
  redeclares `val`; it used to read the subclass's copy once compiled.
* A character write `s[i] = c` changes one character of a string reached
  as a task formal (`ref`, `inout`, `input`, `output`), a class property
  (`this.s[i]`, `c.s[i]`, `c.b.s[i]`, `C::s[i]`), a struct member, an element
  of a string array, queue or associative array (`sa[k][i]`, `s2[a][b][i]`),
  or a module string written from an `always` block. A write to a whole
  element of a string collection (`c.b.q[1] = "x"`, `s2[1][2] = "x"`) still
  replaces that element, and a task's string formal no longer makes a
  same-named packed variable elsewhere read as a string. (from PR #292 by
  Thomas Burg)
* A variable declared in a `begin…end` block of a task, function or method
  goes out of scope when the block ends: an enclosing variable, class
  property or module variable of the same name is visible again with its own
  value. This holds for blocks that wait (`#1`, `fork…join`), for blocking
  `repeat`/`for`/`while`/`foreach` bodies, for `static` block variables, and
  for array and queue block variables. A method- or block-local unpacked
  struct named like an `int` property is the local, and `s = f()` writes an
  `int` property named like a module struct. A `static` variable of a package
  or module task is one variable for every calling class. A fork child's
  write to its parent's automatic wakes the parent's `wait` before the
  time step's nonblocking assignments update, and a UVM register's second backdoor `write` no longer
  dereferences a null `map_info`. (from PR #293 by Thomas Burg)
* Unpacked-array locals of an automatic task, including multi-dimensional
  ones, are per invocation, so concurrent calls no longer share them. Tasks
  and functions in a `module automatic`, `interface automatic`, `program
  automatic` or `package automatic` are automatic unless declared `static`.
  An `output`, `inout` or `ref` array formal writes back when its actual is
  a class property (`fill(prop)`, `this.prop`, `c.prop`, `o.i.prop`, a
  `[2][2]` property), and when the callee declares a local with the actual's
  name; an integer-keyed array stays integer-keyed. Hierarchical and
  package-qualified actuals (`u.A`, `i.IA`, `pk::PA`) keep writing back. An
  `output` array formal starts at its type's default instead of a copy of
  the actual, and `foreach` over a local `int a[int]` binds negative keys.
  (from PR #288 by Thomas Burg)
* An `@(posedge clk iff g)` wait in a class task evaluates its guard in the
  waiting process: the guard reads that object's fields and the task's
  locals (`@(posedge vif.clk iff vif.gnt[master_id] === 1)`), so several
  objects parked on one clock no longer see each other's state. Inside
  `req.randomize() with {...}`, a receiver-qualified element constraint
  (`req.data[0] == d`) and a receiver-qualified size (`req.data.size() == 3`)
  apply to the randomized object; the size used to be ignored. A size that
  conflicts with the class constraints makes `randomize()` return 0. In
  `pre_randomize`, `post_randomize` and when the class has a property named
  like the receiver, `req` keeps its ordinary meaning. (from PR #287 by
  Thomas Burg)
* `randomize()` with a soft constraint and an array sized by the constraints
  no longer fails when a constraint reads a member path through `this`
  (`this.lo`, `this.lim.lo`) that names state rather than a random variable.
  (#256, from PR #257 by Taichi Ishitani)
* A member read through a class handle (`item.item.len`) no longer picks up
  an unrelated struct variable of the same name in another scope or another
  process, and a class handle sent through a mailbox from a parameterized
  class reaches the receiver while another specialization's struct receiver
  is waiting. A `ref` or `const ref` class-handle formal keeps following the
  caller's variable after the caller reassigns it. (#258, #260, from PR #259
  by Taichi Ishitani)
* A base class specialized with named parameter assignments inside an
  `extends` argument (`extends wrap #(.BASE(base #(.REQ(REQ))))`) binds its
  parameters by name; it used to bind them by position, which could end in a
  null dereference.
* A parameter declared with a type or range takes its value as an assignment
  to that type, for its default, a `#(...)` override and a `defparam`: the
  value is evaluated in the declared width, wrapped to it and given the
  declared signedness. `parameter [3:0] P = -1` is 15, `signed [3:0]` turns 15
  into -1, and `#(.P(4'hF + 4'h1))` on `[7:0]` is 16. Real values round
  (`parameter int P = 2.6` is 3), 2-state types drop x and z, and
  unpacked-array elements and pattern overrides wrap per element. A value
  parameter typed by a type parameter keeps that type's full width, and a
  range that uses another parameter of the same instance uses the instance's
  own value. (#237, from xezim-core PR #52 and PR #264 by Ganesh T S)
* A function or task with an early `return` inside a loop that cannot be
  unrolled no longer crashes the bytecode compiler ("index out of bounds")
  or leaves a caller's `break`/`continue` unpatched, which hung the
  simulation; a `for` loop whose header falls back to the interpreter no
  longer does either. (#268, from PR #267 by AaronKel)
* A static call on a class specialization that nests another one or uses
  named parameter assignments (`uvm_config_db#(cfg#(AW,DW))::get`,
  `db#(cfg#(.AW(AW),.DW(DW)))`, `db#(.T(...))`) resolves the enclosing
  class's parameters at every level, so the getter reaches the specialization
  the setter wrote. (#269, from PR #270 by AaronKel)
* `foreach` over an associative array keyed by class handles binds the loop
  variable to the key's class, so property writes through it land; an
  associative array returned through a class method's `output` formal is
  copied back; and processes parked on NBA-region completion (as in
  `uvm_wait_for_nba_region`) resume only after the time slot's queued
  processes, their `#0` continuations and their nonblocking assignments have
  run (IEEE 1800 §4.5). (#277, from PR #275 by Thomas Burg)
* `Alias::type_id::create(...)` through a chain of class typedefs, including
  package-qualified aliases and a parameterized specialization in the middle
  of the chain, reaches the class's factory registry, so factory overrides
  apply and the object is not null. (#274, from PR #276 by AaronKel)
* An unrolled `for` loop over a signed variable runs the right number of
  times when its bounds are negative (`for (int i = 1; i > -1; i--)`); it
  used to run zero times. (#278)
* A class member read or compared through a handle, through `this` or by its
  bare name in a method (`t.irq != x`) is no longer mistaken for an interface
  instance of the same name. (#271, reported by AaronKel)
* A covergroup in a parameterized class builds its bins from that
  specialization's parameters (`bins b[] = {[0:N-1]}`), so
  `get_inst_coverage()` counts samples correctly. (#273, reported by AaronKel)
* `pop_front()`/`pop_back()` on a queue of unpacked structs returns every
  member, whether it goes to a local, a class property, a return value, an
  argument or a declaration initializer, and the initializer form pops only
  once. A scalar `bit` argument of a class method has the formal's one-bit
  width. (#272, reported by AaronKel)
* `randomize()` with a soft constraint and an array sized by the
  constraints no longer returns 0 when the joint solver gives up: once its
  runs are used up, an assignment that satisfies every constraint is
  accepted. (#256, reported by Taichi Ishitani)
* The constraint solver handles more shapes: packed-struct fields set from
  other random variables, bit and part selects of random array elements,
  elements or bits at positions chosen by random variables, equalities whose
  sides wrap at their width, `$countones`, and `foreach` over a state vector.
  (#255, reported by rharikrishna25)
* Assertion control (§20.11, §20.12) is implemented: `$asserton`,
  `$assertoff`, `$assertkill`, `$assertpasson`/`$assertpassoff`,
  `$assertfailon`/`$assertfailoff`, `$assertnonvacuouson`/`$assertvacuousoff`
  and `$assertcontrol` (Lock/Unlock, assertion-type and directive-type masks,
  `levels` and a list of scopes or assertion names). They apply to
  concurrent, immediate and deferred assertions and to covers; they used to
  print "assertion control is not modeled" and be ignored, so assertions kept
  firing after `$assertoff`.
* `size()` on queues and dynamic arrays, `num()`/`size()` on associative
  arrays, `len()` on strings, `num()` on enums and mailboxes, and the array
  query functions (`$size`, `$bits`, `$unpacked_dimensions`, ...) return a
  signed `int`, so `q.size() - 2` on an empty queue is -2 and a loop such as
  `for (i = 0; i < q.size() - 1; i++)` no longer runs about 4 billion times.
  `$size` of an associative array is its number of entries, and `$bits` of a
  queue is its current size in bits. (#280)
* A `wait (...)` inside a DPI-exported task called from C blocks until its
  condition holds even when a timed event (a clock) is pending; it used to
  hang until the run ended. This covers event `.triggered`, nets and the
  task's own automatic variables, other processes' `wait`s keep resuming
  meanwhile, and a wait that can never be satisfied ends the run with the
  task still waiting. (#279, reported by Dragon-Git)
* `randomize()` solves classes with rand variables wider than 64 bits: a wide
  member that no constraint reads no longer blocks the rest of the class, and
  shifts by a constant, masks, part and bit selects, struct fields,
  `==`/`!=`, `inside` and comparisons on wide scalars, wide array elements
  and wide packed structs are solved over 64-bit segments. Arithmetic on a
  wide variable is still left to the trial loop. (#261, reported by Taichi
  Ishitani)
* `randomize()` solves `$countones` constraints whose other side is not
  linear, such as `$countones(strb[i]) == 2**size` in AXI write transactions,
  with counts following the uniform distribution over solutions (§18.5.10).
* `randomize()` no longer reports success with a violated `foreach`
  constraint over a state vector, queue, dynamic array or packed array, or
  one nested in another `foreach` (§18.6.1).
* Copying an unpacked struct with a wide multi-dimensional packed member is
  done 64 bits at a time instead of bit by bit.
* `$bits` and the array query functions (`$size`, `$dimensions`,
  `$unpacked_dimensions`, `$left`, `$right`, `$low`, `$high`, `$increment`)
  of a fixed-size unpacked-array variable fold to its declared shape wherever
  a constant is needed: localparams, parameter values, packed widths and
  generate conditions. `localparam P = $bits(fx)` on `int fx[4]` was 0 and
  is now 128.
* A `generate if`/`case` condition or a generate `for` bound may use these
  queries; `if ($size(fx) - 5 < 0)` used to be rejected as not constant. A
  generate `for` genvar that starts from a parameter, a negative number or an
  expression no longer starts at 0.
* An integral operand of a real operator is converted from its own value and
  width: with `int unsigned u = 1`, `(u - 2) * 1.0` and `r = u - 2` give
  4294967295.0, not 18446744073709551616.0 (§11.8.2).
* A `let` may be declared in a function, task, class method, `begin`/`fork`
  block, generate block, checker, program or clocking block (§11.13).
  Instances follow the standard's substitution rules, including defaults,
  typed formals and the width of the surrounding expression, and
  `import pkg::name` and `pkg::name` reach package lets. (#283, reported by
  Dragon-Git)
* Subroutine prototypes (`extern`, `pure virtual`, interface class, DPI)
  accept a typedef return type with packed dimensions, such as
  `extern function M [1:0] f();`. DPI imports may return a typedef of an
  integer, real or other small C type. (#284, reported by Dragon-Git)
* `--dpi-lib` works on non-x86 hosts: the DPI export trampoline is built with
  `$CC` (default `cc`) and no x86-only flags, and a trampoline build failure
  is named in the library-load error. (#282, reported by Dragon-Git)
* A variable whose type is a typedef of a virtual interface
  (`typedef virtual bus_if vif_t; vif_t v;`) starts as `null` at module,
  `$unit`, subroutine and block scope and in arrays, and `$typename` names
  virtual interfaces as declared (`virtual bus_if.mp`,
  `virtual pbus_if #(16)`) instead of `logic`. (#285, reported by Dragon-Git)
* `$readmemh`, `$readmemb`, `$writememh` and `$writememb` reach another
  instance's memory through a hierarchical name from tasks, functions and
  class methods, and through instance-array elements (`ra[1].mem`). A target
  that names no memory is reported as an error, and a file that cannot be
  opened as a warning, instead of being skipped silently. (#281, reported by
  jjts)
* A class that extends a parameterized class resolves the base's type
  parameters, including defaulted ones such as `RSP = REQ`, in its own
  methods: `RSP::type_id::create()` in a `uvm_driver #(item)` subclass no
  longer returns null (§8.25).
* A class property typed by a type parameter, such as a sequence's `req`, is
  no longer mistaken for a same-named struct variable elsewhere, so each
  `req = ...::type_id::create()` takes effect.
* `$size`, `$left`, `$dimensions` and the other array queries report
  per-dimension bounds for multi-dimensional packed class properties and for
  members of struct formals (§20.7).
* A dynamic-array class property initialized with `new[n]` is sized when the
  object is constructed (§8.7).
* `find*`, `min`, `max` and `unique` locator methods work on associative
  arrays with integral keys, in key order (§7.12).
* With these, the axi4 AVIP's write, read and write-read tests run to
  completion.
* Writing one character of a string that lives in a function or task frame
  (`s[i] = "x"` on a local, a static local, a `ref`/`inout`/`output`
  function formal or an automatic local in a forked child) replaces that
  byte instead of setting a bit. (from PR #289 by Thomas Burg)
* A class function that runs as bytecode (after 1000 calls) writes back every
  `output` argument, not only the last, and at the declared width of a packed
  typedef (`output M [1:0] o`). Its `static` variables keep counting across
  that switch, and a non-virtual method it calls through a base-class handle
  runs the base class's method (§8.20). A module or package function with a
  `static` variable is no longer inlined into module code, which restarted
  the variable on every call. A user class method named `put` called inside a
  function now runs. A task that reaches a wait only through a call cycle
  (`a` calls `b`, `b` calls `a`, and `a` waits) suspends its caller again.
  (from PR #265 by Thomas Burg, with follow-ups)
* `randomize() with { ... }` and `std::randomize() with { ... }` inside a
  module instance constrain the instance's own variables. A fixed array was
  left unconstrained, a dynamic array's `size()` read as 0, and a variable of
  the same name in the top module was randomized instead (§18.7). Array-method
  `with (...)` clauses and `matches` inside instances work too. (#303, #304,
  #305, reported by Ganesh-TNL)
* `std::randomize()` no longer runs out of its budget when an array `sum()`
  must land in a window around a random centre built with a cast, written as
  `inside {[lo:hi]}` or as a `>=`/`<=` pair. (#302, reported by Ganesh-TNL)
* Package functions, tasks, parameters, variables and `let`s declared in more
  than one package resolve by the §26.3 and §26.6 rules, through imports,
  re-exports and package bodies; same-named package covergroups no longer
  collide, a package `let` is visible through a wildcard import, and static
  members of same-named classes in different packages start at their own
  initializers.
* `randomize()` solves `dist` and `inside` over members wider than 64 bits.
* Unpacked arrays of class handles and class-handle struct members start
  null, 4-state static class properties without an initializer start x, the
  default of a missing associative-array key covers packed structs, and
  `$cast` to an enum fails for a source with x or z bits.
* Nets driven through overlapping bit and part selects resolve every driver
  bit by bit, so edges on those bits are counted from the resolved value
  (§6.6.1). `bufif` gates drive x for z data and L/H for an unknown enable,
  and drive strengths resolve by level: supply over strong over pull over
  weak (§28.7, §28.12).
* 2-state array elements and 2-state casts store x and z as 0, and arrays
  declared inside procedural blocks hold their declared element type.
* Conflicting variable drivers are compile errors, checked per written bit
  (§6.5, §9.2.2.2, §9.2.2.4): two continuous assigns, a continuous assign plus
  a procedural write, and an `always_comb`, `always_latch` or `always_ff`
  variable written by another process. `--relax-driver-conflicts` (or
  `XEZIM_RELAX_DRIVER_CONFLICTS=1`) reports them as warnings instead.
  Designs that write an `always_ff` variable from an `initial` block now need
  that switch.
* A vector with a `force` on one bit keeps an edge alias per bit, so the
  forced bit's edges are not shared with the other bits of a replicate.
* DPI-C: a C function writing or returning `sv_x` or `sv_z` through a
  `logic` output, inout or result reaches SV as x or z, and an import whose
  prototype uses an enum type binds and passes the enum's base type
  (§35.5.5, §35.5.6.1). (#306, reported by rharikrishna25)
* DPI-C: `integer` and `time` formals are passed as `svLogicVecVal*` (C code
  reading them crashed), unpacked struct formals are passed as C structs,
  arrays of scalar `bit` and `logic` hold one `svBit`/`svLogic` per element,
  array formals of enum, packed-struct, `integer` and `time` types bind, an
  assignment-pattern actual passes every element, named and default
  arguments on import calls bind, and `svGetScope` in a context import
  declared in a package, interface or generate block names the declaring
  scope (§35.5.3, §35.5.6, §13.5.4, Annex H).
* A typedef, enum or nested class declared in one class no longer replaces a
  same-named declaration in another class, a package or `$unit` (§8.3,
  §6.18). (#307, reported by Ganesh-TNL)
* `$bits` of a class typedef sized by a class parameter follows the object's
  parameter values. `pkg::C#(..)::static` reads that specialization's value,
  and `pkg::P` in a module instance's continuous assignment reads the
  package's parameter (§8.25, §26.3).
* `randomize()` solves constraints through sub-objects of sub-objects, on wide
  fields of `rand` unpacked struct members, on `x == f(y, z)` over wide
  values, and on `std::randomize` locals wider than 64 bits. A wide `dist`
  honours its weights (§18.4, §18.5.4, §18.12).
* `==` and `!=` on values wider than 64 bits compare every bit (§11.4.5).
* Package-scope initializers of unpacked structs and associative arrays,
  including associative arrays of structs, run once before any initial
  block, as module-scope ones do (§6.8, §7.9.11). (#309, reported by
  Ganesh-TNL)
* A struct member that is a queue, dynamic array or associative array behaves
  as a collection wherever the struct lives: a variable, a nested struct, an
  element of any array (`aa[k].q.push_back(v)`, `foreach (aa[k].q[i])`), or a
  class property. Assignment patterns replace such members, and copies, `==`,
  `%p`, subroutine formals and struct return values carry them by value
  (§7.2.1, §7.10). (#310, #311, reported by Ganesh-TNL)
* An assignment pattern written to an unpacked-struct class property assigns
  its members (§10.9.2).
* A class typedef of a type parameter (`typedef T payload_t;`) follows each
  specialization in members, locals, return types, `$bits`, casts,
  `randomize()`, derived classes and `C#(args)::name`, including packed and
  unpacked array typedefs (§8.25, §6.18). `T'(v)` casts to the bound type,
  `T [1:0]` sizes by it, and `$bits(obj.arr)` sizes the whole array member.
  `obj.m = new` for a `self_t` or `G#(T)` member, packed structs with
  type-parameter members and nested classes using the enclosing class's
  parameters follow the object's specialization too (§8.23).
* Values stored into queues and dynamic arrays (`push_back`, `push_front`,
  `insert`, indexed writes, `q = {q, v}`) are converted to the element type in
  every scope, and concatenation onto class queue members works (§7.10.2,
  §10.10).
* Compiled class methods: element selects and stores on multi-dimensional
  packed members give the right bits, collection returns and typedef-alias
  reads of static collections resolve per specialization, `Class::m()` inside
  a class or subclass calls `m` on the implicit `this` (§8.23) while the same
  call from outside a class is an error (§8.10), and typedef'd local queues
  behave as queues (from PR #308 by Thomas Burg).
* Missing collection elements read their element type's default: class and
  module queues read past the end, missing associative-array keys (including
  multidimensional class members) and members of missing struct elements
  (§7.8.6, §7.10.1). Class associative-array properties accept assignment
  patterns with keys and `default:` (§7.9.11).
* Static unpacked-struct class properties are one shared store (§8.9);
  functions returning unpacked structs start each member at its default
  (§13.4.1); packed structs mixing 2-state and 4-state members start all x
  and keep their 2-state members at 0 or 1 (§7.2.1). `%p` prints struct
  members holding fixed arrays as nested lists and null handles as `null`
  (§21.2.1.7).
* Initial blocks of instantiated programs run in the reactive region (§24.3).
* `force` of one bit of a vector driven by a part-select assign holds
  (§10.6.2). Pulls and gates on one bit of a strength-driven vector resolve by
  strength, `%v` prints the resolved strength, including ranges and L/H, and an
  undriven trireg reads z (§28.12, §21.2.1.5). An output-port connection beside
  another continuous driver of the same variable is a driver conflict (§6.5).
* DPI-C: output array formals (fixed, open, multi-dimensional, dynamic,
  and task formals) reach C as a zeroed buffer, and elements C leaves
  unwritten come back as 0 (§35.5.6.1). (test from PR #319 by Thomas Burg)
* Compiled class methods read `s[i]` of a string local as a byte, so a
  comparison such as `s[0] != "["` is right in hot methods; this also fixes
  the UVM 1.2 `print_topology()` table, which came out empty when its
  printer methods were compiled (§6.16).
* Dimensions, packed widths, port widths, parameter defaults, generate
  bounds and size casts written with a class-scoped constant (`cls::N`,
  `pkg::cls::N`, `cls#(4)::N`, or one inherited from a base class) get
  their declared size; such arrays used to elaborate with no elements, so
  `foreach` and `randomize()` did nothing. Method-local arrays sized by a
  parameter size correctly too (§8.23, §8.25.1). (#316, reported by urbanij)
* `@(cb iff cond)` judges `cond` after the clocking block samples, so it
  sees this edge's clockvars rather than the previous edge's, and a
  clocking wait reached in the same slot as its edge honours its `iff`
  (§14.13). (#317, reported by urbanij)
* A module subroutine called by its full hierarchical path from a class
  method (`tb.sub.u_h.get_path()`, also through `$root.`, generate blocks and
  instance arrays) runs in that instance, and `%m` in it names the callee; it
  used to return 0 or an empty string (§23.6, §23.8). (#320, reported by
  Ganesh-TNL)
* A parameterized class specialized with a virtual interface type
  (`cfg_db#(virtual my_if#(T))`) shares its statics with every other spelling
  of that type: through the enclosing class's parameters, a typedef, the
  `interface` keyword, named or defaulted interface parameters, or an
  `extends` clause (§25.9, §8.25). (#320, reported by Ganesh-TNL)
* Methods of a class declared inside a module resolve bare function, task and
  variable names in the instance they run for, not a same-named top-level
  declaration or the first instance's copy (§23.8). (found while fixing #320)
* `randomize()` and `std::randomize()` solve `inside`, `dist` and relations
  whose operand can wrap at its width (`c + 4000 inside {[4003:4004]}`,
  `2 * c inside {…}`, 8 to 64 bits, signed and unsigned); they used to fail
  with "no solution found". Range bounds wrap at the operand width, so
  `[-2147483648:x]` starts at INT_MIN instead of being empty (§11.4.13,
  §11.8.2).
* Static queues and other collections of structs in parameterized classes read
  back through `C#(args)::q[i].member` from outside the class (§8.25). (#321,
  reported by Ganesh-TNL)
* An element of a fixed array of queues, dynamic or associative arrays,
  declared directly or as a struct member, is a collection for assignment,
  locator results, methods, `foreach (a[i, j])` and `inside` (§7.4.5). (#322,
  reported by Ganesh-TNL)
* Struct members and package variables declared with a queue, dynamic-array or
  associative-array typedef behave like the directly declared forms, and
  `q_t x = {a, b}` initializers hold every element of `a` and `b` (§6.18,
  §7.2.1, §10.10). (#323, reported by Ganesh-TNL)
* `find with (item.field …)` on queues of packed structs, `delete(key)` on
  associative arrays of structs, and string keys on associative members of
  struct class properties work (§7.12, §7.9.2, §7.8.1).
* A class declared inside a module reads and writes the variables,
  parameters, collections, tasks, events and interface instances of the
  instance that created the object, not the top module's or the first
  instance's (§8, §23.9).
* Block-local arrays, queues, dynamic and associative arrays no longer
  overwrite a module item of the same name, locals of a module's processes are
  no longer shared between its instances, and a `for` loop over a block local
  that shadows a module variable terminates (§6.21, §9.3.4).
* Comparing an unpacked array, queue or struct with an assignment pattern
  (`a == '{9, 5, 5, 5}`, `!=`, `===`, `!==`) compares element by element,
  with `default:`, `index:` keys and nested patterns (§11.4.5, §10.9).
* A local string-queue element compared with a string in a compiled class
  method (`q[0] == name`) no longer always reads as unequal (§6.16, §7.10).
* A string character `s[i]` and `getc()` are signed bytes (`"\xff"[0]` is
  -1), and `compare()` returns signed character differences (§6.16.3,
  §6.16.6).
* Strings keep bytes above 0x7F intact in `s[i]`, `substr`, `putc`,
  character writes, `foreach`, `$fgets`, `toupper`/`tolower`, and in
  non-ASCII source text such as `"é"` (§6.16, §5.9).

* A function's value takes its declared return type (§13.4.1): a real
  returned from an integral function rounds (`int f(); return 7.6;` is 8), an
  integral value returned from a `real` function is real, and a 2-state
  return maps X/Z to 0, in every context and on every execution path,
  including class methods, type-parameter returns and functions compiled into
  `always` blocks. (#324, reported by Dragon-git)
* DPI: a real passed to an integral C type converts by value, rounding half
  away from zero, so an exported `longint` function returning `t / 1ns` hands
  C `100`, not the bits of 100.0 (§35.5.6, §6.12.2). (#324, reported by
  Dragon-git)
* `$typename` of a real-valued expression, such as the time literal `1ns`, is
  `real`, and a real in [2^63, 2^64) converts to `longint unsigned` without
  saturating (§20.6.1, §6.12.2).
* A parenthesis-free reference to a no-argument static function, static
  property or parameter through a class type parameter or a typedef bound to a
  parameterized-class specialization (`Tregistry::type_name`) runs under that
  specialization, as do `pkg::C#(..)::f` and bare static calls inside the class
  chain (§13.5.1, §8.25). UVM 2017-0.9 factory registration works again.
  (#325, reported by Dragon-git)
* `C#(args)::P`, `C#(args)::LP`, string parameters given in an `extends`
  clause, and parameters read by static methods of a class extending a
  specialization take the specialization's values instead of the defaults
  (§8.25). (#325, reported by Dragon-git)
* Class-scope typedefs reached through a type parameter or a typedef of a
  specialization (`R::elem_t`, `h_t::vec_t`) have that specialization's width
  and signedness (§8.25.1). (#325, reported by Dragon-git)
* A specialization written with an expression or a differently spelled value
  (`P#(2+2)`, `P#('h4)`, `P#(4'd4)` for an `int` parameter, `P#(LP)`) is the
  same specialization as `P#(4)` and shares its statics (§8.25).
* Two typedefs of the same unpacked array type, including a class-local
  `typedef T tq_t[$]` with `T = int`, are one type argument of a parameterized
  class (§6.22.1).
* A virtual interface held in a static class property, or in `static T` of
  `G#(virtual bus_if)`, keeps its binding: reads and `return` of it reach the
  interface (§25.9).
* `cls#(4)::N`, `cls#(.W(5))::N` and constants of a typedef of a
  specialization read that specialization's value at run time, and
  `outer::inner::N` reads a nested class's constant (§8.25, §8.23).
* `$bits` of a multi-dimensional class property, and of an unpacked struct with
  a member sized by a module parameter, counts every element (§20.6.2).
* A class declared in a module that is instantiated more than once has its
  statics per instance, and its methods write the instance's struct members and
  variables (§23.9).
* Struct class properties with queue, dynamic or associative members copy those
  members when pushed or assigned into collections, are not confused with a
  same-named module variable inside methods, and print their dynamic and string
  members with `%p` (§7.10.2, §8.4, §21.2.1.7).
* Static structs of a parameterized class can be written and read from module
  code through `C#(args)::` or a typedef of the specialization, and print with
  `%p` from a static method (§8.25).
* `%m` keeps the names of nested named blocks and named forks after the process
  waits inside them, and in fork children (§21.2.1.7).
* `@(cb.sig)` on a clocking block declared in an interface or module instance
  fires on the block's samples, including the first (§14.13).
* Program-block processes resume in the Reactive region, after the time slot's
  nonblocking updates and clocking events (§24.3).
* `assign arr = '{...}` drives each element of an unpacked array, including
  descending, `default:`, replicated, keyed and nested 2-D patterns, and a
  whole-array continuous copy between opposite directions pairs elements left
  to right (§10.9).
* Class-property arrays with a descending range (`int ds[3:1]`) keep their
  direction in assignment patterns, `%p`, `foreach` and
  `$left`/`$right`/`$increment`, and `$left(m[0])` describes the selected row
  (§7.4.2, §20.7).
* A scalar `bit` DPI formal passes only its one bit to C, and an `output` or
  `inout` one keeps only bit 0 of what C writes (§35.5.6.1). (#330, contributed
  by Thomasb81)
* A real converted to an integral type wraps to the target width instead of
  saturating, and fills targets wider than 64 bits: `longint l = 2.0**64` is 0
  (§6.12.2). (#324, #330)
* A static task that calls another static task of its class by bare name
  blocks like any task call: a `mailbox.get()`, `#`, `@`, `wait`, semaphore
  `get` or `fork…join` in the callee used to return at once. `@ev` and
  `@(C::ev)` on a static class `event` wait for the next `-> ev`, and
  `ev.triggered` reads it (§8.10, §13.3, §15.4, §15.5). (#313, reported by
  Ganesh-TNL)
* `foreach` and the collection methods work on arrays declared through
  typedefs in every scope the #312 survey covers: chained and cross-package
  typedef aliases, typedef plus declarator dimensions, typedef'd arrays in
  generate blocks and as struct members, `foreach (m[i, j])` over an
  associative array of associative arrays, typedef'd associative formals
  (`input`, `output`, `ref`) with struct elements, functions returning a
  queue, dynamic or associative array (also `f().size()`), package arrays
  used inside module tasks (`P::d = new[n]`, `P::q.max()`), and
  multi-dimensional package arrays. Two packages declaring a variable of the
  same name keep separate storage, a class property is no longer shadowed by
  an unrelated package variable of the same name, and struct members that
  are queues or associative arrays work in submodules and in a second top
  module (§6.18, §7.4.5, §7.8, §12.7.3, §13.4, §13.5, §26.3). (#312,
  reported by Ganesh-TNL)
* `$typename` names the type of integral expressions (`i+1` is `int`, `1+i` is
  `bit signed[31:0]`, `i/2` is `integer`), casts and function results, prints
  unpacked dimensions (`int$[0:1]`, `int$[]`, `int$[string]`) and struct and
  enum typedefs with their scope, and spells declared 4-state vectors as
  `reg[7:0]` (§20.6.1).
* Locals declared through a typedef of a string collection
  (`typedef string q_t[$]`) compare their elements as strings in compiled
  methods (§6.16).
* Assigning an element of a virtual-interface queue, dynamic array, fixed
  array or static array (`p = o.vq[0]`, `p = S::pa[1]`) binds the variable to
  that element's interface, and `G#(virtual pif)::one.data` reads through the
  specialization's static virtual interface (§25.10, §8.9).
* `%p` prints an unwritten member of a static struct array at its type's
  default (0 for 2-state types and for `T` bound to `int`), including
  `C#(int)::fa` and `N::fa[1]` (§6.8, §21.2.1.7).
* Variables declared in `initial` and `always` blocks and in static tasks and
  functions keep their values between activations and calls, per instance and
  per generate copy. They are initialized once before time 0, and `blk.v`
  can be read inside an instance (§6.21).
* `inside` and `case` operands are sized to the widest operand, in procedural
  code and in constraints (§11.4.13, §12.5).
* Constraints on variables wider than 64 bits solve sums and differences with
  constants, and signed wide variables take part in `std::randomize` (§18.5).
* A failed `std::randomize` leaves its variables unchanged (§18.6.1).
* An omitted argument binds its formal's default as an aggregate: a fixed
  array, dynamic array, queue or associative array default no longer turns
  into one packed value. `output` and `inout` formals may have a default
  (1800-2023 §13.5.3), and the formal is copied back to it. An earlier call
  with an array argument no longer changes how a later call behaves.
  (#327, reported by Dragon-Git)
* An associative array of associative arrays under a fixed, dynamic or queue
  dimension (`int v[2][string][string]`) works in modules, classes, automatic
  locals and struct members, including `exists`, `size`, `num` and `foreach`,
  and automatic locals that are fixed arrays of queues or associative arrays
  work (§7.4.5, §7.8.1). (#328, reported by Dragon-Git)
* A whole associative array assigned to or from a class property, or pushed,
  inserted, concatenated or popped as a queue element, keeps its entries
  (§7.9.9, §7.10). (#331, reported by Dragon-Git)
* `$rtoi` of a real outside the 64-bit range returns 0, and a real assigned to
  a wide integral variable or an integral parameter wraps to the target width
  (§20.5, §6.12.2).
* `vpi_user.h` declares the `s_vpi_vecval` words `PLI_UINT32`, as the
  standard's header does (§38.15).
* Imported DPI tasks run on their own stack on x86_64 and aarch64, for Linux
  (glibc and musl) and macOS, so a `wait` in an exported task behaves the
  same everywhere. `XEZIM_DPI_FIBERS=0` selects the nested-scheduler
  fallback, which no longer loses concurrent callers or ignores a `$finish`.
  (#290, reported by Dragon-Git)
* Exported subroutines accept every formal type DPI can carry (§35.5.6,
  Annex H): `chandle` as `void*`, a `string` result or output, packed vectors
  wider than 64 bits through `svLogicVecVal*`/`svBitVecVal*`, the exact
  scalar C types, and unpacked structs and arrays by pointer. A formal DPI
  cannot carry is reported as an error at each call instead of silently
  returning 0, and a wide or aggregate result is rejected (§35.5.5). (#291,
  reported by Dragon-Git)
* `randomize()` solves rand sub-objects held in fixed, dynamic and queue
  arrays of handles, rand sub-object members wider than 64 bits (packed
  structs, nested fields, packed-array elements) and `solve ... before` on
  sub-object members together with the enclosing object (§18.5.9). Reading a
  nested packed-struct field or packed-array element through a class handle
  no longer returns 0. (#255, reported by rharikrishna25)
* `randomize()` solves `sum()` constraints over elements of 16 bits or more,
  where the sum wraps at the element width as §7.12.3 requires. A reduction
  with a `with` clause has the clause expression's width and signedness, and
  `size() inside {…}` picks a size in the set. (#295, reported by Ganesh-TNL)
* Packed-struct arrays local to a task or function keep their field layout,
  so `a[i].f` reads and writes work and `foreach` field constraints solve.
  (#296, reported by Ganesh-TNL)
* `std::randomize()` solves dynamic arrays and queues local to automatic
  tasks jointly with the other variables, and `bit` array elements are
  solved unsigned. (#297, reported by Ganesh-TNL)
* `randomize()` and `std::randomize()` solve the size of a dynamic array
  before its elements when a constraint ties the size to other variables
  (`beats.size() == cmd.count + 1`, `a.size() + b.size() == t`) (§18.5.8.1);
  they used to draw a size and retry until the time budget ran out.
  Packed-struct elements whose type is a class type parameter are solved,
  `(a >> k) == (b >> k)` and alignment masks on struct fields no longer stall
  the solver, and a variable that caps another through a guarded `dist` is
  drawn by the solutions it leaves. (#298, reported by Ganesh-TNL)
* `std::randomize()` over several dynamic arrays with `foreach` constraints
  succeeds, also when a size comes from another target (`p.size() == n`),
  which used to allocate an array as large as a random `n` and hang. (#299,
  reported by Ganesh-TNL)
* `randomize()` solves `foreach` constraints over multi-dimensional packed
  members wider than 64 bits of several rand sub-objects
  (`foreach (sel[i]) b.W == a.W;` with `bit [8:0][7:0] W`), and element and
  part selects of such members read the right bits (§7.4.1, §11.5.1). A
  `randomize()` that fails now prints a warning naming the class and its
  constraint blocks (first 3 failures per class; `XEZIM_RAND_WARN=0`
  silences it). (#301, reported by Ganesh-TNL)
* `a.size() == n + m` compares at 32 bits, since `size()` and `num()` return
  an `int`; narrower operands used to wrap. A field write to an element of a
  class array of packed structs (`beats[i].last = 1`) is no longer dropped.

**Performance**

* Measured against 0.11.1 on the README workloads (cold cache, plain release
  build): C906 CoreMark ×1 runs 8.5% fewer host instructions (376.8 G against
  412.0 G, 79 s); the C910 memcpy ×200 runs about the same (472.7 G against
  474.0 G instructions, 107 s whole run, about 11 s of it compiling); the
  AXI4 AVIP runs about 7% more cycles (median of five runs, 6.7 s), the cost
  of this release's correctness fixes.
* More class methods and package functions run as bytecode: those that read
  a member off an element of a class-handle collection (`m[k].val`,
  `q[i].name`), package functions that call a static method of a class
  (`Srv::get()`), and bodies that store a returned queue or dynamic array in
  a local (`q = f(..)`). Element member reads run 62% fewer instructions
  and a package function calling a singleton getter 15% fewer. (from PR
  #294 by Thomas Burg, with follow-ups)
* Wait-free class tasks and package and module functions run as bytecode once
  they cross the same call threshold as class functions (`XEZIM_METHOD_TIER`,
  default 1000 calls), and compiled code calls compiled package functions
  directly. A class-heavy benchmark (400,000 calls of a wait-free task that
  makes a virtual call and two package-function calls) runs 16% fewer
  instructions; the axi4 AVIP runs 0.4% more. (from PR #265 by Thomas Burg)
* Edges on bits of a vector driven by one replicate assign
  (`assign clk_v[7:0] = {8{gclk}}`) share one internal edge alias instead of
  one per bit, so the flops they clock wake once per edge. The c906
  memcpy benchmark runs 7.8% fewer instructions (4.1% fewer cycles); edge
  timing is unchanged.
* With the `jit` feature and `XEZIM_TS_JIT=1`, a native two-state stream
  that reads an x re-runs on the two-state executor's x path instead of the
  four-state interpreter (20x fewer such re-runs on c906).

**Usability**

* `[PHASE]` times from a precompiled model file use the wall clock, like a
  run from source, so the two report comparable phase totals.
* `XEZIM_INIT_REG=random` now varies with the run's seed (`+seed=<n>`,
  `-sv_seed <n>`), so a reset bug that depends on the power-up value can be
  found by changing the seed; the same seed reproduces the same values, and
  no seed (or seed 1) gives the pattern earlier releases used.

* `-fst_scope_file <file>` reads FST dump scopes from a file (one or more per
  line, `#`/`//` comments), and `-xezim_env <file>` sets `XEZIM_*` variables
  from a file (`NAME=value`, `export`, `setenv`, `unsetenv` lines) before xezim
  reads any of them, so a run's settings can live next to its file list
  whatever shell starts it.

* `-uvm` (or `--uvm`) adds the UVM library that `XEZIM_UVM_DIR` names, for
  compile and simulation alike: its `src` directory joins the include path and
  its `uvm_pkg.sv` the file list, so a UVM testbench needs only its own files.
  `XEZIM_UVM_DIR` may name the `src` directory, a release root, or a checkout
  of several releases, where `XEZIM_UVM_VERSION` picks one (default: the
  newest). Without `-uvm` nothing is added.

* `-override_timescale <unit>/<precision>` (also `--override-timescale`)
  gives every design element, package and compilation unit one timescale,
  replacing every `` `timescale `` directive, `timeunit`/`timeprecision`
  declaration and `--module-timescale`: with `1ns/1ns` a bare `#10` is 10 ns
  everywhere, with `1ps/1ps` 10 ps. Literals with a unit (`#3ns`) keep their
  absolute value. It works on the command line and in `-f`/`-F` files.

**Waveforms**

* An FST scope can carry a depth, `LEVEL:SCOPE`, both in `--fst-scope` and in
  a `-fst_scope_file`: `1:top.u_cpu` dumps only that scope's own signals,
  `2:top.u_cpu` one level of children too, and no prefix (or `0:`) every
  level, as `$dumpvars` does (§21.7.1.4).

* Ctrl-C and SIGTERM also stop a long loop inside one time slot, and close
  the waveform dumps normally. When the run cannot stop (a DPI call that does
  not return), the FST dump is closed at the current time before the process
  ends. FST dumps reach the disk at least every 2 seconds
  (`XEZIM_FST_FLUSH_SECS`), so a run killed with `kill -9` or by running out
  of memory leaves a readable file up to its last write.

* An FST dump killed while a value-change block was being written (`kill -9`,
  an out-of-memory kill, a second Ctrl-C) is readable again. The block went
  to the file in 8 KB pieces with its length patched last, so a kill in that
  window left a block that made every reader reject the whole file (about 1
  kill in 15 under load). Each block now reaches the file whole or not at
  all, and the first block is written as soon as the run starts, so the file
  always opens and holds everything up to the last block written.

### 0.11.1 — complete VPI, faster memory models, IEEE 1800 conformance fixes (October 2026)

**Correctness**

* A loop variable declared in `for (int i = ...)` or `foreach (arr[k])` no
  longer binds to a same-named variable in a child instance: the loop runs on
  its own storage. It used to read the child's x and run zero iterations, or
  step the child's counter. A bare name also no longer follows an earlier
  hierarchical reference such as `u.x = 1` down into that child. (#195, from
  PR #196 by Ganesh T S)
* A member access through a struct no longer lands on an unrelated class
  object whose handle number happens to equal the struct's value: the path is
  chosen from the declared type. This covers struct variables, collections of
  structs, hierarchical references, `ref` formals and part-selects, a
  module-level struct holding a class handle, and class handles declared
  through a typedef (including a parameterized one). (#193, from PR #194 by
  Ganesh T S)
* Members of a struct-typed class property resolve at any depth: indexed and
  part-selected members, nested structs, and queue, dynamic and associative
  array members, in methods and at module scope. (#197, from PR #198 by
  Ganesh T S)
* A class that extends a parameterized class without giving all its
  parameters (`class d extends base;`) gets their declared defaults, in
  functions and tasks alike. A type parameter used to read as a 1-bit
  `logic`, so a UVM base test built this way created null objects and drove
  nothing. (PR #199 by eenky)
* `+incdir+` directories in a `-F` args file resolve against the file's own
  directory first, so `+incdir+.` means that directory. (PR #200 by Francesco
  Urbani)
* `--dpi-lib` libraries are loaded into the global symbol scope, as the DPI
  guide says, so one library can call another, in either command-line order.
  A call into a second library used to end the run with `symbol lookup
  error`. (#202)
* A `--dpi-lib` library that cannot be loaded stops the run before it starts
  (exit 1), and calling a DPI import that no loaded library defines is a
  `Fatal`. Both used to continue, with the import returning 0, and exit 0.
  (#201)
* `$display` output from a testbench that prints rarely appears as it is
  printed, not only at exit. (xezim-core #49)
* A task enabled without parentheses through a hierarchical path or a
  package scope (`u.t;`, `a.b.t;`, `pkg::t;`) is called. It used to be
  dropped inside a task, so an `always` calling that task spun at time 0
  and the run hung, and directly in an `always` it was rejected as having no
  timing control. A three-level enable inside a task (`a.b.t();`) also kept
  advancing time after `$finish`.
* An exported task called from C returns only when it has finished:
  `fork ... join`, `join_any`, `wait fork`, `wait(...)` and `@(...)` inside it
  now wait, with the rest of the simulation running meanwhile. `fork ... join`
  used to drop the rest of the task and return, and the others returned at
  once. (#204)
* `wait(ev)` on a named event waits for a new trigger every time. After the
  event's first trigger it used to fall straight through.
* VPI: `vpi_mcd_open`, `vpi_mcd_close`, `vpi_mcd_flush`, `vpi_mcd_name`,
  `vpi_mcd_vprintf`, `vpi_flush`, `vpi_compare_objects` and `vpi_get64` are
  available, and `vpi_mcd_printf` writes to files opened with `vpi_mcd_open`
  or `$fopen` instead of only stdout. The DPI guide lists the VPI calls that
  are still missing. (#205)
* `vpi_get(vpiTimeUnit, ...)` and `vpi_get(vpiTimePrecision, ...)` return a
  module's own timescale for a module handle (the two names are now defined in
  `vpi_user.h`), and `svGetTime`, `svGetTimeUnit` and `svGetTimePrecision`
  give the same answers from DPI code. (#206)
* Gate primitives, `#(rise, fall)` gates, UDP instances with parameter
  delays and `wire #d w = expr;` inside sub-module instances keep their
  delays, resolved per instance in the child's timeunit; a sub-module `buf`
  turns z into x as at top level.
* `always @(m[i])` fires in designs that also declare an array of more than
  100,000 elements; every array allocated after the large one used to lose
  element sensitivity.
* Ports with no data type, and ANSI `input logic` / `inout logic` ports, are
  nets (§23.2.2.3); a hierarchical `assign dut.u.clk = ...` onto a net-typed
  port chain drives it. A continuous assign that only reads an unpacked-array
  element no longer creates a phantom 1-bit net named after the array.
* The one-time notes for ignored system tasks (such as `$dumpfile` without
  `--wave`) are written to stderr as one piece, so `$display` output going to
  the same file can no longer land inside one and hide a UVM message from log
  parsers.
* Continuous assigns to a bit or part of an unpacked-array element
  (`assign r[i][j] = ...`, `.out(r[i][j])`) drive the array inside
  instantiated modules. They used to be dropped silently there, which left
  the c906 interrupt controller's gated clocks dead. Writes to a bit of a
  2-D or deeper array element (`m[i][j][k] = ...`) are no longer dropped
  either, at the top level or in procedural code.
* A net delay (`wire #2 w;`, `#(rise, fall, off)`, `#(P)`) delays every
  driver of the net: separate assigns, ports, gates and UDPs. It acts after
  the drivers' own delays and after resolution, bit by bit on a vector. A
  declaration assignment's delay stays that assignment's own. A port bound to
  a net takes the external net's delay. Each of several drivers on one net
  keeps its own delay, and driven `tri0`/`tri1` nets start at x.
* An undriven output port with no data type (`output o`, `output [3:0] o`,
  non-ANSI `output o;`) floats at z. It used to start at x.
* `@(mem[5])`, `@(mem[i])` and `@(posedge mem[i][0])` on a large memory wake,
  in `always` blocks and in procedural waits alike, and continuous assigns and
  `always_comb` blocks reading an element follow writes to it. The event was
  dropped. An event on a select (`v[3]`, `v[5:4]`, `m[i]`) is an event on the
  selected value: edges are judged on the selected bit, and a changed index
  re-selects the element. `posedge v[P-1]` with a parameter index watches the
  right bit.
* A class parameter default is evaluated in the class's own scope, so
  `int D = W*2` and `type U = T` follow the parameters before them in every
  specialization, including typedefs, extends clauses, parameterized
  subclasses and static calls. Specializations that differ only in defaulted
  parameters share statics. Named class parameter assignment (`C #(.W(5))`)
  binds by name, `$typename` lists every parameter, and a class variable
  declared in an instantiated module keeps its specialization.
* A virtual interface reached through any receiver works: class-handle chains
  (`cfg.vif`, `a.cfg.vif`, `this.cfg.vif`), local and formal handles,
  module-scope chains, inherited, parameterized, static and typedef'd
  properties, and vif arrays and queues. This holds for reads, writes,
  nonblocking writes, `@(...)`, `wait(...)`, clocking blocks, interface task
  and function calls, and binding. They used to read 0 or x, drop writes and
  never wake. `@(vif.cb)` in a class method resumes after the clocking block
  samples. (From PR #207 by eenky)
* A call in receiver position (`get_obj().x`, `q.pop_front().addr`) runs
  once. It used to run up to 12 times, and `q.pop_front().addr` drained the
  queue.
* Unpacked-struct members with two or more unpacked dimensions
  (`bit [7:0] m [2][2]`) survive whole-struct copies (module, block-local,
  nested, array, queue and associative-array elements, class properties),
  struct formals of every direction, function returns, assignment patterns and
  `%p`. Only the first dimension used to be seen, so the member read as x
  or 0. A nonblocking whole-struct assignment `b <= a` updates every member;
  it used to get even scalar members wrong. Struct input ports and struct
  continuous assigns carry array members, patterns and `%p` follow a
  descending dimension's declared order, 2-state array members default to 0,
  `num()` on an associative array of structs counts keys, and
  `$size`/`$bits` work on a member sub-array such as `s.mm[1]`.
* A UVM DPI library built from `include/uvm_dpi_xezim.cc` loads. The UVM
  sources it compiles call the SV export `m__uvm_report_dpi`, and built as
  C++ that call was mangled, so `--dpi-lib` stopped with `undefined symbol`.
  The driver now gives everything C linkage, as the reference `uvm_dpi.cc`
  does, and also builds as C. (#208)
* An input port whose connection computes something (`.p(a & b)`) is a net
  of its own (§23.3.3), so `@(p)` no longer wakes when an operand changes
  while `a & b` stays the same. A child reached through a select
  (`.wl(wl[1])`) whose own port has the same name latches again.
* Inlined task bodies no longer see the caller's local variables, an output
  argument is copied back into the caller's own variable, `disable` of a task
  inside `foreach` ends the task, and integer values written to `real` locals
  and formals convert.
* `/` and `%` size both operands to the wider one (§11.6.1); a narrow dividend
  used to narrow a ternary divisor and read x.
* A two-state variable no longer stores x or z when a value with x or z bits
  is written to it from compiled code.
* A member write through a class property whose type is a type parameter
  (`class p #(type CFG = cfg_c); CFG a; ... a.x = 1;`) reaches the object.
  It used to be dropped without a diagnostic, along with compound,
  nonblocking and nested writes through such a property. (PR #209 by eenky)
* A module path or SDF delay that rounds to zero ticks is no delay: the
  change it carries happens in the same Active region as its cause. A clock
  passed through a zero-delay library cell (`(posedge A => (Y:1'b1)) = (0.01,
  100.0)` at 1ps precision) clocked its flops after that time step's
  nonblocking assignments had committed, so they sampled the new values.
* A class whose base class is a type parameter
  (`class wrap_c #(type BASE = base_c) extends BASE`) gets that base in every
  specialization, including one that passes its parameter on
  (`extends wrap_c #(B)`). It used to get no base at all: `super.new()` did not
  run the base constructor, inherited properties read x, inherited methods and
  `super.` calls returned nothing, and `$cast` upcasts failed. UVM's
  `uvm_port_base` and `uvm_reg_sequence` extend a type parameter, so a `$cast`
  from a TLM port to its interface base failed and register sequences never ran
  their `body`. (#210)
* A static property read or written through an object handle (`h.count`)
  reaches the static of the handle's declared class and specialization, also
  through a null handle. It used to read x unless the static had been used
  through the class name first, and writes through a specialized handle were
  lost.
* `$cast` to a variable declared with a class specialization
  (`pbase #(8, byte) x;`) checks the parameters wherever the variable is
  declared: module scope, class property, local, formal or typedef. Outside
  procedural locals it used to accept an object of any specialization.
* An interface class that extends a type parameter is an error in every mode,
  as IEEE 1800 requires, including as a second base (`extends ic_a, B`).
* Class properties take the width of the object's specialization:
  `bit [W-1:0] pv = '1` in `pbase #(8)` is `8'hff`, not the default width's
  fill, and the same holds for member arrays, queues, statics and class-local
  typedefs. A type parameter bound by an ancestor's `extends comp_base #(byte)`
  gives inherited properties, locals and function returns that type's width
  and signedness. A ranged type argument (`#(bit [5:0])`) in a typedef keeps
  its range.
* Variables declared inside functions, tasks, class methods, `begin`/`fork`
  blocks, loops and `always` blocks keep their full declared type (IEEE 1800
  §6.8). A 2-state local no longer holds x or z, an initializer is converted to
  the declared type (`byte unsigned v = 200` used to read -56, `int unsigned
  v = -1` compared as negative), and struct literals, strings, virtual
  interfaces and tagged unions initialize correctly. Packed multi-dimensional
  array locals keep their dimensions.
* 2-state members of an unpacked struct (`int`, `byte`, ...) start at 0
  wherever the struct lives; they used to read x until first written. Member
  defaults (`int a = 3;`) apply to block-local and class-property structs too.
* Bit-stream casts to and from unpacked arrays, dynamic arrays and queues
  (`barr_t'(32'h01020304)`, `int'(barr)`) unpack and pack the elements in
  declared order (§6.24.3); they used to give zeros.
* A base-class handle to a derived object reads and writes the base's copy
  of a property the derived class redeclares (§8.14). Writing through the
  base handle used to change the derived copy.
* A class fixed array sized by a value parameter (`int items[N]`) has each
  specialization's own size, and a static method called through a handle to a
  specialized class sees that specialization's parameters (§8.25).
* Elements of class `byte`, `shortint` and signed-vector queues and dynamic
  arrays keep their sign (`-1` used to read as `255`).
* Writes through a chain of handles of any depth (`n.next.next = new(3)`,
  `a.b.c.x = 5`) are no longer lost (§8.15).
* A class property no longer resolves to a same-named member of an unrelated
  struct variable elsewhere in the design, which used to leave handles null
  and their members x. `%s` of a string read through two handles prints the
  text without padding.
* `q.min() == q.max()` on a class queue property no longer crashes.
* Same-named variables in different packages, or in a package and a module
  that imports it, are separate variables (§26.3). They used to share storage.
* Queue, dynamic-array and associative-array arguments follow §13.5: an
  `input` is a copy (it used to alias the caller's variable), an `output`
  starts empty and is copied back on return, and a `ref` aliases the actual,
  so concurrently forked tasks see each other's writes.
* `@(posedge x)` and other event controls on a `ref` argument wait for the
  actual to change; they used to return at once.
* A queue slice passed directly as an argument (`f(q[1:$])`) passes exactly
  the slice; it used to pass one element, and a recursive function over
  slices overflowed the stack. `q[a:b]` with `a > b` is empty.
* Clocking blocks (§14): `#1step`, `#0` and `#N` input skews sample the
  Preponed, Observed and time-minus-N values (inputs used to return the value
  after the clock edge), output skews including `#1step` are honored, `inout`
  clockvars can be driven, and an `@(cb)` reached right after the raw clock
  edge sees that edge's samples. `#1step` used to be read as `#1`, which also
  dropped the rest of a `default` clocking item.
* `disable` of a named block or task from a process forked inside it ends the
  whole block, kills the processes forked in it and resumes the block's owner
  after it (§9.6.2). The sibling branches used to keep running.
* `force` and `release` on bit- and part-selects of nets hold against the
  net's drivers and hand back only the released bits (§10.6.2). Forces also
  hold on gate-driven nets.
* A level-sensitive `always` block in an instance runs at time 0 when an
  input port's actual has a declaration-initialized value; its outputs used to
  stay x.

**Performance**

* Combinational logic re-evaluates only when a bit it actually reads
  changes (`assign lo = bus[3:0]` stays idle while `bus[7:4]` moves;
  `XEZIM_BIT_SENS=0` restores whole-signal sensitivity), and the two-state
  executors and the settle loop do less bookkeeping.
* Class method calls cache a per-method call plan and save the formals'
  type metadata only when it is rewritten; instantiation reuses a per-class
  template.
* Startup is much cheaper: the design is preprocessed once per run instead
  of two or three times, elaboration and the bytecode compiler allocate far
  less, and a warm `--cache` run loads the stored design about twice as
  fast. `XEZIM_EXIT_AFTER_COMPILE=1` stops right after compile, for measuring
  startup.
* Together, host instructions fall 7% on a C906 CoreMark run and on the
  AXI4 AVIP and 11% on a C910 memcpy run, with identical output; a UVM
  testbench reaches time 0 with about a third of the previous work.
* Designs built from many small instances, such as a cell-level memory:
  input ports that nothing can observe by name are left out
  (`XEZIM_KEEP_PORTS=1` keeps them; waveform dumps, VPI, DPI and hierarchical
  references keep them automatically), AND/OR gates whose other input holds
  the controlling value skip clock-driven evaluation (`XEZIM_CTL_MASK=0` turns
  it off), and `acc = acc | x[k]` reduction loops compile straight-line. A
  64k-cell DRAM model simulates with 1.0 G instead of 11.7 G host
  instructions; a C906 CoreMark run uses 4% fewer.
* Behavioural memory models: a task call from compiled code no longer copies
  the task, and a statement that still needs the interpreter runs inside its
  compiled block instead of sending the whole block to the interpreter. A
  DDR4-style behavioural model runs 4 to 6 times faster.
* Large flat designs start faster: elaboration skips passes that cannot apply,
  and dependency ordering joins nets with very many writers and readers
  (`XEZIM_TOPO_JOIN=0` turns that off). The 64k-cell DRAM model elaborates and
  compiles in about 3.5 s instead of 8.2 s.

**Memory**

* Large memories live in a packed arena by default (integral elements up to
  64 bits in arrays of more than 100,000 cells; `XEZIM_PACKED_MEM=0` turns it
  off), and arrays of 257 or more elements no longer store a name per
  element (`XEZIM_VIRTUAL_NAME_MIN_CELLS` sets the cut-off). `force`/`release`,
  `$readmemh`/`$writememh`, DPI array arguments and `uvm_hdl_force` work on
  arena memories. A C906 CoreMark run peaks at 0.6 GB instead of 2.6 GB.
  `XEZIM_RSS_TRACE=1` prints resident and peak memory at every phase.
* Instantiated `always` blocks stay in their shared form until they compile
  (`XEZIM_LAZY_ALWAYS=0` turns it off), compiled blocks drop their statement
  trees when nothing needs them, and freed memory is returned after
  compilation. The 64k-cell DRAM model peaks at 0.58 GB instead of 1.6 GB, and
  a 256k-cell one at 2.1 GB instead of 7 GB.

**VPI**

* Every routine of IEEE 1800-2017 clause 38 is implemented: user data per
  call instance, `vpi_get_systf_info` with `vpiUserSystf` handles,
  `vpi_handle_by_multi_index`, `vpi_handle_multi(vpiInterModPath)`,
  `vpi_get_value_array`/`vpi_put_value_array`, `vpi_get_delays`/
  `vpi_put_delays` (nets, module paths, timing checks, intermodule paths) and
  `vpi_get_data`/`vpi_put_data` (always 0: xezim has no `$save`/`$restart`).
  `vpiStrengthVal`, the short/long integer, shortreal and raw value formats
  and `vpiTimeVal` puts work; `vpiObjTypeVal` follows §38.15.
* `vpi_register_cb` accepts every §38.36 reason. Simulation-time callbacks
  run in their region order within each time step; `cbValueChange` reports
  every change, including continuous assignments (cocotb edge triggers on
  such nets no longer hang); force, release, assign, deassign, disable,
  statement, error, timing-violation, signal and unresolved-systf callbacks
  are new; `vpi_get_cb_info` and `vpi_remove_cb` work for all of them.
  `cbReadOnlySynch` fires once at the end of a time step.
* A VPI application can walk the whole design (IEEE 1800-2017 chapter 37):
  instances of every kind, packages, generate scopes, named blocks, tasks and
  functions, processes, continuous assignments, gate/switch/UDP primitives,
  specify paths and timing checks, modports, `bind` instances and ports, each
  with `vpiFile`/`vpiLineNo`; `vpiType` is the declared type through
  typedefs, with ranges and typespecs. Ports iterate in port-list order and
  SystemVerilog unpacked arrays report `vpiRegArray`.

**Assertions**

* A failing assertion with no `else` clause (immediate, deferred or
  concurrent, `assume` included) reports `** Error: Assertion error.` with its
  time and scope, as §16.3 requires. It used to print nothing.
* Property and sequence local variables (§16.10) are supported: declarations
  with initializers, match-item assignments `(seq, v = e)` and `local input`
  formals, with a separate copy per attempt. Subroutine calls in match items
  (§16.11) run at each match.
* A concurrent assertion inside an `always` procedure takes its clock from the
  procedure's event control and starts only when the procedure reaches it, so
  an enclosing `if`, `case` or loop gates it (§16.14.6).
* `default disable iff` (§16.15) applies to the assertions of its scope; an
  explicit `disable iff` still wins.
* An `always_comb` or `always @*` whose only reads are inside an assertion
  re-runs when those values change; it used to run once at time 0.
* `a ##1 b == c` delays the comparison, as the operator precedence requires.
  Each copy of an assertion in a generate loop runs (only the first used to),
  and `%m` in its action names the generate block. A named property without a
  clock uses the default clocking.

**DPI**

* Imported DPI tasks that wait through exported tasks suspend and resume
  independently (§35.5.2, Linux with glibc), so concurrent callers no longer
  return in last-in first-out order. Each active call reserves its own stack,
  256 MiB by default; `XEZIM_DPI_STACK_MB` changes the size.
* The §35.9 disable protocol is implemented: `svIsDisabledState()` reports a
  call whose process was disabled, a disabled exported task returns 1, and
  protocol violations are fatal. The C side of imported and exported tasks
  returns `int`.
* `export "DPI-C"` declared in an instantiated module works. Each instance's
  copy is called according to the current DPI scope (`svSetScope`, or the
  calling context import).
* Packed struct and union arguments pass as `svBitVecVal` or
  `svLogicVecVal` in every direction; they used to arrive and return as 0. Multi-dimensional
  open arrays are supported, and output and inout arguments of exported
  functions and tasks are written back to C.

**Tests**

* A new `lrm` test group checks 409 subclauses of IEEE 1800-2023, chapters 3
  to 38 and Annexes D and E, against values taken from the reference
  simulator (169 tests). The test suite has no ignored tests.

**Removed**

* The experimental multikernel / PDES code: the `--multikernel-scope`,
  `--pdes-c910-stub` and `--pdes-c910-ticks` options, the
  `XEZIM_DISPATCHER=pdes`/`perlp` modes and the `XEZIM_PDES_*` /
  `XEZIM_PERLP_*` variables. The library function `simulate_multi` no longer
  takes a `multikernel_scope` argument. Partition-based parallel dispatch
  (`--load-partition`, `XEZIM_PARTITION_*`) is unchanged.

### 0.11.0 — code coverage, reference-parity fixes, faster UVM (September 2026)

**Correctness**

* UVM: a blocking task called on a function result
  (`pool.get("x").wait_trigger()`) suspends the caller;
  `iface_array[i].handle = new` constructs the object; `$typename` of class
  handles, `this` and class typedefs prints `class [pkg::]name #(params)`;
  `std::randomize(obj.member) with {...}` works; queue and dynamic-array
  locals of class methods are per call; 2-state class properties and
  struct members drop X/Z on assignment (UVM register reads of a status
  field returned X); inline constraints tying rand sub-objects together
  are solved jointly; parked `wait(cond)` statements re-check only when a
  name they read changes; SIGTERM and Ctrl-C end a run stuck in a
  constraint solve within 5 s.
* The `--features jit` build compiles again.
* Functional coverage: covergroups work in instantiated modules,
  interfaces, packages, file scope, multi-top designs and classes declared
  in modules (each module instance gets its own covergroup, named `u0.cg`
  in `xezim_cov.json`). Cross bodies support `binsof`, `intersect`, `!`,
  `&&`, `||`, `with` and cross `ignore_bins`/`illegal_bins`; `bins x[N]`,
  transition sets, lists and repetitions work; `option.at_least` applies to
  automatic and cross bins; `@(clk iff en)` and named-event sampling work;
  `cg_type::get_coverage()`, `(covered, total)`, `start()`/`stop()` and
  `cg.option.<name>` reads are supported; `illegal_bins` hits are errors
  (counted by `--error-exit`); unlabeled coverpoints are named after their
  variable; `cover sequence` counts every match; and assertion entries in
  `xezim_cov.json` carry `file` and `line`. Coverage numbers match the
  reference simulator. See docs/coverage-guide.md.
* UVM examples that hung now finish: a clock generator on an interface
  member (`BUS.clk`) toggles its own signal; a non-root module drives
  members of its own interface array (`assign INT[0].irq = ...`); class
  handles in child instances start as null; `semaphore s = new(N)` as a
  class member gets N keys; `new` through a typedef of a parameterized
  class builds that specialization (UVM transaction event pools);
  a redeclared base-class property keeps its own initializer; fixed-size
  arrays declared in class methods are separate per call; a class
  property takes precedence over a same-named module signal; and
  `randomize() with {}` constraints on members of nested rand objects
  (register-model fields) are solved.
* sv-tests: 98.9% pass (from 97.6%). Strict checks reject malformed UDP
  table rows, duplicate non-ANSI subroutine port declarations, constructor
  body port declarations, end labels on unnamed blocks, `#([7:0] A)` without
  `parameter`, `for (var [7:0] i ...)`, `void'` of a non-call, mixed
  positional and named connections, inout port defaults, generate loops
  without a genvar, self and generate-local `defparam` targets, and more;
  non-ANSI port expressions (`.b(a[2:1])`, `{a, b}`) are supported, and a
  ranged non-ANSI subroutine port redeclared as a `reg` is one port.
* `obj.randomize() with {...}` binds names in the object first and then in
  the calling scope (§18.7): caller locals, inherited members, array and
  queue elements, handle members and `local::` names now work, and a
  caller local no longer hides an object member. A receiver-less
  `randomize() with {...}` in a class method applies its inline block.
* Randomization semantics follow the reference simulator: `dist` weights
  hold in coupled constraint sets (`:=` weighs every declared value, `:/`
  the whole item), `solve a before b` picks `a` uniformly, `randomize(a,
  b)` makes exactly the named members random (even non-`rand` ones), and
  an `inside {[hi:lo]}` range with the bounds reversed is empty.
* Processes waiting on a net driven by a continuous assignment (`assign
  CLK2 = PCLK;`) resume after those waiting on its source, and waiters on
  an interface's clock port after both, as in the reference simulator.
  Testbenches that race on this order (the uart UVM example's modem tests)
  now agree with it.
* `%m` and the "Scope:" line of `$info`/`$warning`/`$error` name the
  declaring scope (`pk.f`, `pk.C.show`, `tb.u.E.show`); generate blocks,
  named `always` blocks and labelled assertions are scopes. Auto-detected
  tops run in source order. A class and an interface may share a name,
  a blocking `randcase` branch suspends its process, and package-scope
  initializers may call `$sformatf`.
* Absolute hierarchical writes (`tb.u.sig = v`) inside tasks, functions
  and class methods take effect; a callee's local declaration no longer
  changes a same-named variable's type in the caller (a signed `int` read
  back through `inout` printed unsigned); arithmetic wider than 128 bits
  keeps every bit; a forked package task runs as its own process;
  `s.h = new` on a struct's class-handle member constructs it; `defparam`
  paths resolve upward; a bare name in a class method must be visible from
  that class (UVM 1.2's removed global `factory` is rejected, as the
  reference simulator does).
* sv-tests: 97.7% pass (from 94.8%). New legality checks reject what the
  LRM forbids and the reference simulator rejects: enum, unpacked-array
  and class-handle assignment compatibility, subroutine argument binding,
  constant expressions in ranges/parameters/part-selects, automatic
  variables in NBAs and procedural assigns, enum base types, packed struct
  members, net output ports, replication counts and casting sizes, gate
  terminal counts, package exports and scoped names, and parameter
  overrides. Parser: min:typ:max delays, `and #6 (q, a, b)`, net
  declaration delays after the data type, nameless UDP instances,
  `this.super.x`, and `begin_keywords "1364-2001-noconfig"`.
* UVM 1800.2 (2020.3) DPI: `uvm_re_comp`/`uvm_re_exec`/`uvm_re_compexec`/
  `uvm_re_deglobbed` follow UVM's C code, and `uvm_hdl_signal_size` and
  the `uvm_polling_*` value-change API are built in. UVM testbenches
  compiled without `UVM_NO_DPI` used to abort at time 0 on unresolved
  regex symbols.
* An `inout` or `output` formal passes a virtual-interface handle back to
  its caller even when the actual was null on entry (`uvm_resource_db::
  read_by_name` returned nothing), and a formal no longer leaks into a
  same-named class property.
* An unconnected 2-state `output` port of an interface or module starts at
  0 instead of x, so a clock driven through one toggles.
* Deferred immediate assertions (`assert #0`, `assert final`) run their
  action blocks at the end of the time slot; a report whose process
  resumes first is dropped, and one still pending at `$finish` prints a
  note instead.
* A path-delayed output also delays its first change at time 0, as the
  reference simulator does.
* `randomize() with { ... }` over struct members is about 13x faster.
* UVM tables print their rows: copying a whole element out of a
  class-property collection of unpacked structs (`row = m_rows[i]`, queue,
  dynamic, fixed or associative) gave zeros, so the topology print and
  `sprint()` tables were blank. Such elements now copy, return, compare and
  print with `%p` correctly, and `this.q[i].m` reads and writes them. `%s`
  of a string member reached through a select no longer pads, `%p` of a
  string-valued call prints the string, and `%0p` prints it unquoted.
* Unpacked-struct locals in `initial` blocks and subroutines: member writes
  through selects, packed-member fields and declaration initializers take
  effect, 2-state members start at 0, and members that are arrays of
  structs survive whole-struct assignment.
* Time-0 activation order follows the reference simulator: depth-first
  source order through the hierarchy, bound instances after their host's
  own items (several binds into one host in reverse order), and `initial`
  blocks that cannot suspend run as one group.
* Assertions: named properties and sequences declared in sub-modules and
  interfaces work in `assert property`, every instance of an assertion
  interface evaluates its own assertions (only the first one did), `bind`
  accepts interface targets by name or path, and an action block reports
  its assertion's own scope.
* A virtual interface can be bound to a nested interface instance by
  hierarchical path (`a.d`, `g[0].a.d`), and tasks can be called through a
  generate-block path.
* UVM's DPI-C functions are built in, so `+define+UVM_NO_DPI` is optional:
  regular expressions and globs for config_db, resource_db, factory
  overrides and `+uvm_set_*` plusargs, the command-line processor, and the
  `uvm_hdl_*` backdoor (read, deposit, force, release by hierarchical
  path). A `--dpi-lib` that defines a symbol still takes precedence.
* A second hierarchical write such as `u_sub.sig = v` went into a class
  object instead of the signal once any class object existed (every UVM
  testbench). 2-state variables in instantiated modules no longer hold x/z,
  and a released net takes its drivers' value immediately.
* Specify path delays count the declaring module's timeunit (they ran 1000x
  short in a 1ns/1ps module). All path forms are modelled (`*>`, polarity,
  edge-sensitive, `if`/`ifnone`, 2/3/6/12-value delay lists), the delay is
  chosen per transition and enabled path, and outputs reject pulses
  narrower than the delay. SDF IOPATH still overrides them.
* Identifiers declared nowhere in the design are an error inside task,
  function, class-method, package, interface and program bodies, as they
  already were elsewhere.
* Untyped parameters take the width and signedness of their initializer
  (`localparam C = {8'h1, 8'h2}` is 16 bits, `{4{B}}` and string literals
  keep all their bits, `parameter unsigned P = 5` is unsigned). A `string`
  parameter prints with `%s` like a string variable.
* Several tops each act as their own root: the internal wrapper name no
  longer appears in `%m`, messages, VPI or VCD/FST/XTrace scopes, a
  `defparam` path may start at a top, and `$bits(<type>)` in a child
  instance uses that instance's parameters.
* From the sv-tests suite (now 94.8%): `` `include `` of a function-like
  macro expands fully; paren-less `aa.size` counts entries; `item.index`
  works in locator `with` clauses; `repeat` rounds a real count; `expect`
  blocks until its attempt finishes; `= @ev rhs` without parentheses waits;
  input port defaults use the instance's own parameters; subroutines in
  labelled generate branches resolve; `$bits` of a class type parameter
  works in class constants. Strict mode rejects a second or mis-sized
  non-ANSI port redeclaration, `specparam`/module declarations inside
  generate blocks, class/string/chandle/event nets, and an unqualified
  interface-class typedef used by an implementing class.
* Casts evaluate their operand at the cast type's width (IEEE 1800-2017
  §6.24.1): `int'(a + b)` over 8-bit operands is 300, not 44. This holds
  in procedural code, continuous assigns, constants, packed dimensions and
  constraints; `signed'`/`unsigned'` keep the operand's own width.
  `pkg::T'(x)` casts are no longer dropped, and interpreted `/` and `%`
  size by both operands (`(a + b) / 3` gave 14 instead of 100).
* Typed parameters use their declared width as the context of their value
  (`localparam int P = A + B`), and module header parameters keep their
  declared signedness (`parameter bit [7:0] P = 200` read -56).
* Reductions and sorts with a `with` clause work on class properties
  (`o.arr.sum() with (item * 2)`, `this.arr`, `objs[i].arr`), and
  associative arrays reduce over their keys (`aa.sum()` returned 0).
* Associative-array elements follow their declared type: a missing key
  reads 0 for `int` and x for `integer`/`logic` (function and task locals
  read a 1-bit x), stores take the element's signedness, and `++`/`--`
  keep the operand's signedness (`seen[k]++` on a new key gave x).
* Specify-block timing checks are modelled: `$setup`, `$hold`,
  `$setuphold`, `$recovery`, `$removal`, `$recrem`, `$skew`, `$timeskew`,
  `$fullskew`, `$period`, `$width` and `$nochange`, with edge qualifiers,
  `&&&` conditions, notifiers (toggled in the NBA region, once per time
  step) and negative `$setuphold`/`$recrem` limits. A violation prints one
  `** Error: ... violation in <instance> at time <t>` line, counts toward
  `--error-exit`, and does not stop the run. `+notimingcheck(s)` and
  `+nospecify` disable the checks (the flag used to be a no-op), and
  `+no_notifier` / `+no_tchk_msg` are honoured. A `specparam` declared
  inside a specify block is now a module-scoped constant instead of being
  dropped.
* SDF TIMINGCHECK entries (with edges, `COND` and `INSTANCE *`)
  back-annotate check limits through `--sdf` and `$sdf_annotate`. SDF
  delays now scale to the simulation tick: designs with ps precision got
  delays 1000x too short.
* A package parameter takes its signedness from its declared type:
  `parameter bit B = 1` is 1, not -1, and a ranged untyped package
  parameter takes the declared range's width. The apb AVIP never built its
  master driver because of this.
* A task of an interface or module instance, called in a `forever` loop
  through a virtual interface or a hierarchical path, keeps running. The
  loop used to stop silently or with a false "null receiver" error.
* Clock generators keep first-in-first-out order with the other events of
  their time slot: a `#delay` scheduled after the generator's previous
  toggle resumes after this one. A reset asserted and released around a
  clock edge now spans that edge as it does in the reference simulator.
* A one-element array of instances (`bus_if b[1]`) has its element `b[0]`.
* `@(cb)` for a clocking block declared in a module or interface instance
  waits for the block's clock inside that instance's tasks and processes
  instead of returning at once.
* `randomize()` solves constraint sets that tie many variables together:
  an array `sum()` (including `with (... item.index ...)`), `unique`,
  orderings between elements or arrays, and `->`/`if` around them. When
  the per-variable solver fails, a bounded joint search takes over.
  Infeasible sets of this kind return 0 promptly and leave the random
  variables, array elements included, unchanged. Sums such as
  `a + b + c == K` compare at the full context width instead of wrapping
  at the operand width. A random size variable tied to `arr.size()` is no
  longer pinned to the previous size, and `item.index` reads the element
  index inside reduction `with` clauses.
* String methods on a subroutine formal or local (`name.len()`,
  `name.getc(i)`, `name.substr(i, j)`) read that variable, not a same-named
  signal of some design instance (an interface's `string name`). UVM's
  resource-name check read the wrong string, so its `UVM/RSRC/NOREGEX`
  warning never fired on testbenches with such interfaces.
* A module or interface task reached through a virtual interface or a
  hierarchical path resolves names in its own scope. Called from a class
  method, an unqualified call in its body used to bind to the calling
  class's method of the same name — which is how `uvm_info` inside a BFM
  task was attributed to the calling component instead of the global
  reporter.
* Covergroup coverage numbers match the LRM: `ignore_bins` and
  `illegal_bins` values are excluded from array and automatic bins; an
  automatic cross has the product of its coverpoints' bins (not of their
  value ranges); a crossed variable without a coverpoint is an implicit
  coverpoint that is sampled and counts in the group; `cg.cp.get_coverage()`
  and `cg.cp.get_inst_coverage()` report that coverpoint or cross (they
  returned the group's number); type coverage averages the instances unless
  `type_option.merge_instances` is set; `$get_coverage` weights each type by
  its `type_option.weight`; a `ref` constructor formal reads its actual at
  every sample; bin bounds may be expressions of constructor formals.
* A concurrent assertion clocked by an event without an edge (`@(clk)`, or
  `@clk` on a checker's event formal) samples on every change of the clock,
  as §9.4.2 defines; it used to sample on the rising edge only.
* A checker's event formal accepts an edge actual (`chk u(v, posedge clk)`),
  which used to be a parse error, and the checker's assertions clock on
  that edge.
* A declaration after a statement in a `begin`-`end` or `fork`-`join` block
  or a subroutine body is rejected (§9.3.1); `--no-strict` still accepts it.
* A replication whose count is a signed constant expression is read as
  signed: `{$bits(T) - 1{1'b1}}` in a type-parameterized class whose type
  parameter is unresolved replicates nothing instead of wrapping to about
  four billion copies, which never finished elaborating. Specializations
  keep their widths (`int` gives 31 ones, `byte` gives 7).
* `mailbox` and `semaphore` objects are constructed by every form of
  `new`: a parenthesis-less `mailbox mb = new;` or `mb = new;`, and a
  declaration inside a block (`automatic mailbox #(int) mb = new(2);`,
  `automatic semaphore s = new(1);`). These left the mailbox null (the run
  stopped at "null mailbox handle") or the semaphore without its keys.
* Reading an unpacked-array element with an out-of-range index yields x at
  the element's width (§7.4.6). Three paths produced a 1-bit x that the
  store then zero-extended to `0000000X`: the fused memory-read flop
  (`q <= mem[i]`), a blocking read in a process (`a = mem[i]`) and the same
  read through a task output. Combinational reads were already right.
* Selecting from a class property inside an `always` block or an `assign`
  reads the property instead of zero. `bk.arr[i]`, `bk.arr[3][0]` and
  `bk.arr[i][3:0]` asked the interpreter for `bk.arr` alone, which is an
  array and does not reduce to one number, and then selected from that
  number; an accumulator fed by `bk.arr[i]` stayed at 0 while `$display` of
  the same expression printed the right element.

**Usability**

* Code coverage: `--code-coverage[=stmt,branch,toggle]` (all three by
  default), `--code-coverage-scope=<path>[,...]` and `XEZIM_CODE_COVERAGE`
  turn on statement, branch (if/else and case arms including the implicit
  ones, `?:`) and toggle (per-bit rise/fall) coverage; `+cover[=sbt]` and
  `-coverage` now enable it too. Results go in `xezim_cov.json` under
  `code_coverage`, per instance and per design unit, with a per-scope
  summary under `--verbose`. It is off by default and costs nothing when
  off. See docs/coverage-guide.md.
* `$fwrite`/`$fdisplay` to regular files are buffered (64 KB per handle)
  and flushed on `$fflush`, `$fclose`, `$finish`, `$system`, `$fopen`,
  `$readmem*`/`$writemem*`, DPI/VPI calls and before any read of the same
  file; a 400k-line trace testbench went from 1.78 s to 1.15 s. A
  `tail -f` on a trace file now lags until the next flush.
* The default simulation time limit is 100 ms instead of 100 µs, so UVM
  tests that run for milliseconds (for example 2–25 ms of simulated time)
  finish instead of stopping early. A design that never calls `$finish`
  still stops at the limit; `--max-time` sets a different one, and
  `-do "run -all"` runs until `$finish`.
* Command lines written for other simulators run as-is: bare or `work.`
  top names, `-F`, `-g`/`-G` parameter overrides, `-sv_seed`,
  `-sv_lib`/`-sv_root`, `-svNNcompat`, and a `-do` subset (`run -all`,
  `run <time>`, `quit`, `exit`, `do <file>`; `log`, `add wave` and
  `coverage save/report` are accepted with a warning; anything else is an
  error). Library options (`-work`, `-L`, `-lib`) are ignored with one
  warning; `-c` and `-l` keep their xezim meanings. `run -all` runs past
  the default time cap, and after `run <time>` the closing line and
  `final` blocks see the stop time.
* Runs are quiet by default. The transcript holds the design's output,
  warnings and errors, and one closing line, `Simulation finished at time N
  ($finish called)`. The version banner, `[PHASE]` timings,
  `[PROF]`/`[FUSE]`/`[EVENT-EDGE]`/`[COV]` counters, `[CACHE]` hits and
  `--compile`'s design summary now need `--verbose` (or `XEZIM_VERBOSE=1`,
  `--profile` or `--sim-debug`). The apb AVIP transcript went from 189 lines
  to 150.
* Parse, preprocessor and elaboration errors print `file:line:col` with the
  source line and a caret. A line that came from an `include`d file names
  that file, with an "In file included from" chain, and text produced by a
  macro names the macro invocation. Runtime locations (hang reports,
  port-width warnings) are no longer shifted by `include`s.
* Preprocessor errors and warnings print once per run instead of once per
  pass. Parser warnings, such as an unsupported UDP table, now carry their
  location, and `` `__LINE__ `` after a multi-line `define` reports the right
  line.

**Performance** (instruction counts, output identical)

* UVM class code, round three: member reads, calls, member-target
  assignments and comparisons take direct paths, and flat names, handle
  keys and element names are built without `format!` or clones. UVM stress
  bench: 10.8 M -> 9.0 M host instructions per item (-17%); the six AVIPs
  run 13-15% fewer instructions (axi4 46.6 G -> 39.8 G).
* RTL: process FSMs resolve `<top>.path` reads (a testbench monitor ran on
  the AST path with name lookups every clock), `check_edges` reuses its
  fired-edge buffers, and FSM wait terms are cached: c906 CoreMark 471.5 G
  -> 459.5 G (-2.5%), c906 memcpy -2.1%.
* UVM class code, round two: formal snapshots by position, plain-type
  fast paths for locals and formals, per-class property-owner indexes,
  forward-declared classes (`typedef class X;`, 110 in UVM) on the plain
  paths, and name-set gates in member and call lookup. UVM stress bench:
  11.5 M -> 10.1 M host instructions per item (-12%); axi4 AVIP -6.2%.
* c906 CoreMark -0.4% (elaboration -2.4 G): loop-feedback analysis only
  walks reads when a write reaches a combinational block, waiter wake
  ranks are tracked only once a nonzero rank fires, and the legality
  checker hashes scopes faster and builds messages lazily.
* UVM class code: name-kind checks answer from per-design name tables and
  per-class memos, bare names read and write on direct paths, class task
  bodies are shared instead of cloned per call, and `foreach` over
  associative arrays uses the element index. UVM stress bench: 20.6 M ->
  11.5 M host instructions per sequence item (-44%); the six AVIPs run
  19-27% fewer instructions; c906 CoreMark unchanged.
* A two-state block that reads an x or z bit no longer re-runs on the
  four-state VM: the same lowered stream runs on an x-plane executor that
  applies the VM's four-state rules (Kleene logic, `&&`/`||`/`!` through
  definite-1/definite-0/unknown, ambiguous equality, all-x arithmetic,
  plane shifts, an x selector merging its arms, `if (x)` taking the else
  arm, an x index reading all-x and writing nothing). On the SoC
  benchmarks three quarters of what the VM still executed were such
  re-runs — tiny muxes whose unselected arm or an unwritten register file
  holds x. `XEZIM_TS_X=0` restores the VM re-run; `x_plane_runs=` counts
  them in the profile report.
* Dynamically indexed reads of memory elements wider than 64 bits — a
  vector register file, a cache-line array — now run on the two-state
  executor, both as operands (`vrf[rs]` in wide logic) and as the fused
  memory-read flop (`rdata <= line[raddr]`). They were the largest labelled
  reason for a clocked or combinational block to stay on the four-state VM
  on both SoC benchmarks (21% of a C910 SoC's interpreted combinational
  evaluations, 31% of a C906's).
* `scripts/build-pgo.sh` run without a training command builds a
  profile-guided binary from a bundled trainer (the `tests/perf` shapes,
  `scripts/pgo-train`, `xezim-bench`): about −0.5% host instructions on the
  SoC benchmarks, −12% on a loop-heavy DRAM model, output identical. It is
  the recommended release build; see README.
* Loop-heavy clocked blocks with `int` counters — memory models that walk
  lanes, byte-lane writes into a packed memory, per-lane write pointers —
  now run on the two-state executor instead of the four-state VM. The
  counter's signed tag, its increment, a slice read at a run-time offset and
  range stores at a run-time offset (blocking and non-blocking, into
  vectors wider than 64 bits) all lower now. A DRAM-model reproducer runs
  in a third of the instructions.
* Clocked blocks whose range-store bounds only become constants after
  folding — a generate arm writing `v[g*8 +: 8]` or `mem[g][7:4]` — now
  compile to constant range stores on the element, which the two-state
  executor runs; the dynamic and array forms they used to take kept the
  whole block on the four-state VM (16 such flops on a c906 SoC, 400 on a
  C910 SoC).
* A block that bails on an x read every time it runs (an unwritten memory
  element it keeps reading) no longer pays the two-state entry and guard on
  every evaluation before running interpreted: after eight bails in a row
  it sleeps, doubling the sleep while the bails continue, and wakes for one
  attempt so a value that clears after reset gets its fast path back. x-read
  bails on a c906 SoC fall by 72%.
* Combinational blocks with registers wider than 128 bits — up to 512 —
  run on the two-state executor by default now (`XEZIM_TS_WIDE512=0`
  restores the old behaviour). Three shapes that kept such blocks on the
  four-state VM lower as well: a bus read and then rewritten in the same
  block (`bus = {bus[..], ..}`), a mux between two wide values, and a
  wide `'x` reset default (`{N{1'bx}}`). c906 memcpy runs 1.2% fewer
  instructions from the wide class alone, a C910 SoC 2.5%.
* `tests/perf/loop_block_counters.rs` guards this path with work-counter
  ceilings (two-state admission, bytecode length, backoff engagement).
* The bytecode such blocks compile to is leaner first: a loop variable's
  reads are forwarded into their consumers instead of being copied into a
  temporary each time, `& K`, `* K`, `- K` and `| K` fold their constant
  operand like `+ K` already did, a constant that only becomes one after
  folding is fused too, and `i = i + 1` is two instructions rather than
  five. The same reproducer executes 34% fewer VM instructions before the
  two-state gain above.
* A clocked block whose inputs did not change may now skip an idle edge even
  when another block writes a different part of the same register or a
  different element of the same array. Generated logic that gives
  `status[0]` its own `always` block beside one for `status[6:1]`, or
  `mem[0]` beside `mem[1]`, used to keep every such block firing every
  cycle; each owns its own bits, so all may rest. Blocks that write
  overlapping bits, and any block beside a writer whose element index is
  computed at run time, still fire on every edge. A C910 SoC runs 6.6% fewer
  instructions, a c906 SoC 1.2%.
* Writes that combine two dynamic steps into a packed vector now compile
  instead of falling back to the interpreter: `q[i][j]`, `mem[a][(i*W) +: W]`,
  `s.arr[i].field` and their blocking forms, with either index dynamic. A
  fallback inside a loop over a register-held variable demotes the whole loop,
  so these statements cost microseconds each; a memory model built from them
  runs 41x faster here, and a c906 run is unchanged.
* Selects whose declared dimension does not start at zero or runs ascending
  compile instead of falling back: `v[hi:lo]`, `v[b +: w]`, `v[b -: w]` and
  bit selects on such a vector, and on an element of a packed array. A lane
  vector selected in a loop runs 11x faster here. An element of an UNPACKED
  array keeps the interpreter path, where its label mapping already agrees
  with the writes.
* `XEZIM_FALLBACK_SITES=1` reports every construct handed to the interpreter
  with its reason, source byte span and scope, so the statements worth
  compiling on a slow design can be found without guessing. It now also
  reports the expensive case, a statement that takes its whole loop to the
  interpreter because a fallback cannot be emitted inside one.
* Merging same-sensitivity clocked blocks no longer costs the idle-edge
  skip. The blocks folded into a merged one keep their original statements,
  and the skip census still counted those writes, so every merged output
  looked like it had two drivers and the merged block was disqualified: on a
  c906 SoC only 618 of 3605 blocks could skip, and 55 million flop fires that
  used to be skipped ran. Merging is now worth 6.9% on that design instead of
  costing 18%.
* Reading an element of a packed memory no longer copies the whole memory.
  `mem[addr]` on a `logic [N-1:0][W-1:0]` loaded every bit of `mem` into a
  register and selected the word from that, so each read cost as much as the
  memory is big: a 16x deeper memory cost 3x per read. The slice is taken
  where it lies now, read cost is flat in the memory's size, and a
  32-port read benchmark runs 42% faster.
* Starting a design with large memories is faster again: deciding which
  clocked blocks may skip idle edges asked a hash map, once per element of
  every memory a block writes, whether anything else wrote it. A c906 SoC
  spent 1.8 seconds and several hundred megabytes on 19 million of those
  questions; one byte per signal answers them now, and whole arrays are
  counted as ranges. The pass went from 2.8 seconds to 30 milliseconds and a
  c906 run drops another 4%.
* Designs with large memory arrays start simulating sooner: the pass that
  decides which clocked blocks may skip idle edges named every element of
  every memory a block writes, one string per element, and then read names it
  discarded. A c906 SoC spent 33 seconds there, a second per one-million-entry
  SRAM; that is now arithmetic on the element range, with the same skip
  decisions. The whole run drops 36% of its instructions.

# What's new in 0.10

### 0.10.6 — assertion engine, instance-scoped collections, faster small testbenches (September 2026)

**Correctness**

* Concurrent assertions evaluate as attempts with real sequence matching
  (issues #176–#183): a multi-cycle antecedent (`a ##1 b |-> c`) triggers on
  its last cycle; a ranged consequent (`##[1:2] b`) fails only when the whole
  window has passed; `not (a ##1 b)` fails only on a match; `$past` inside a
  deferred consequent reads the previous clock cycle and returns the type's
  default before enough history exists; `disable iff` cancels attempts in
  flight; property `and`/`or` parse and evaluate; and `(##2 (b))` means the
  same as `##2 b`.
* Sequence operators that used to be accepted and ignored now evaluate:
  repetition `s[*n]`, `s[*m:n]`, `b[->n]`, `b[=n]`; `throughout`, `within`,
  `intersect`, sequence `and`/`or` (also inside an antecedent);
  `first_match`; `strong(...)`/`weak(...)`, with a strong property still
  pending at the end of simulation reported as a failure; `@(negedge clk)`
  and `@(posedge clk iff en)` clocking events; a clockless `assert property`
  under `default clocking`; and named sequences and properties with formal
  arguments used inside a property body.
* Package-qualified variables inside tasks and functions: a write such as
  `store_pkg::scalar = d;`, `pkg::arr[i] = v;` or `pkg::v[3:0] = x;` in a
  subroutine body was silently dropped, and a read of `pkg::arr[i]` or
  `pkg::v[h:l]` there returned 0; both worked from an initial block.
* `%m` inside a continuous assignment whose expression falls back to the
  interpreter names the assignment's instance, and `$time` there scales to
  that instance's timescale, as always-block fallbacks already did.
* With the native compiler on (`XEZIM_JIT=1`), a `$display` or other
  interpreted statement inside a compiled clocked block now runs under the
  block's own instance: `%m` names the instance, bare names resolve there,
  and `$realtime`/`%t` use its timescale. Previously such statements ran
  under the top scope.
* With the native compiler on, a bit-select, part-select or array element
  read whose index or bound carries x/z now yields x across the full
  width, and an element or part-select write with such an index modifies
  nothing, matching the interpreter and IEEE 1800 7.4.6 / 11.5.1. The
  native code previously zeroed the unknown bits and used the result as
  the index.
* A constant part-select write with a negative label (`x[4:-1] = v`,
  `x[0:-1] <= v`) in a clocked block or compiled process keeps its in-range
  bits (IEEE 1800 §11.5.1); the compiled path folded the bounds unsigned,
  dropped the write, and the non-blocking form stored a bit past the MSB.
* A non-blocking read of an array element through an index that holds x or
  z (`q <= mem[idx]`) queues an all-x element instead of element 0, in the
  two-state and four-state engines alike.
* A constant part-select `[l:r]` whose bound is a variable is now an
  elaboration error, as IEEE 1800 §11.5.1 requires; only `[base +: width]`
  and `[base -: width]` take a variable base. Every engine previously read
  the bound from the variable's current value.
* Bit- and part-selects follow IEEE 1800 §11.5.1 in every engine: an
  index or bound with an x or z bit reads x and discards the write instead of
  using bit 0; a constant select below a vector's declared low bound reads x
  instead of the low bits; an ascending vector (`logic [3:10] a`) places label
  `p` at bit `10 - p` for reads and writes alike, so `a[3] = 1` sets the MSB;
  an out-of-range or unknown element index into a packed 2-D value reads a
  whole-x element. A part-select that is partially out of range keeps the
  §11.5.1 per-bit form (only the out-of-range bits read x);
  `XEZIM_OOB_SELECT=whole` makes such a select read x as a whole and
  discards a write through it, as some simulators do.
* An intra-assignment delay inside an edge-triggered `always` block is
  honoured: `q <= #5 v;` schedules the update five time units out and
  `q = #5 v;` suspends the block, as in an `initial` block. Both forms
  previously assigned at once with no warning (#160).
* A class property that is a fixed array of collections (`int q[2][2][$]`,
  `int d[3][]`, `int a[2][int]`) has storage for every element: `q[i][j]`
  accepts `push_back`, `size`, `new[n]`, `exists` and element reads and
  writes, from inside the class and through a handle. Previously each
  element collection was silently empty while `$size(q)` and `foreach`
  answered off the outer shape.
* An unpacked array parameter whose elements are assignment patterns
  (`localparam cfg_t A [3] = '{'{4,2}, …}`) evaluates each element instead
  of reading 0, for packed-struct, unpacked-struct and packed-vector
  element types declared at compilation-unit scope. A constant function
  containing `signed'(e)` or `unsigned'(e)` is now evaluated at
  elaboration, so a `localparam` or typedef width derived from it in a
  sub-instance is correct (it read 0, giving one-bit typedefs).
* A continuous assignment accepts the rise/fall/turn-off delay form,
  `assign #(rise, fall[, turnoff]) net = expr;`, and applies the delay by
  transition as §10.3.3 specifies; a transition to x takes the smallest.
* Collections declared in a module keep one copy per instance. Sibling
  instances of the same module no longer share a queue, dynamic array or
  associative array, and a packed-struct element of such a collection
  (`q[i].field`) reads and writes correctly inside any sub-instance. A
  UVM-style BFM with ten per-client request queues now grants requests.
* Constrained random: without `solve … before`, the antecedent of an
  implication is drawn in proportion to the solution space it selects, as
  §18.5.10 requires, and the consequent's variables are drawn inside the
  implied ranges. `solve … before` keeps the antecedent uniform.
* VPI: `vpi_iterate(vpiPort, module)` yields port objects with name,
  full name, direction and size for the top module and sub-instances, and
  values read through the connected signal; nets and variables keep their
  `vpiNet`/`vpiReg` types. `vpiPort`, `vpiPortBit`, `vpiDirection` and the
  direction values are in `include/vpi_user.h`.
* Write-path fixes: a bit-select write whose index is x or z modifies
  nothing; a continuous assign with a constant right-hand side drives its
  net in a UVM testbench; a non-blocking assignment to a packed-array
  element through a virtual interface keeps its width; a write to a nested
  packed-struct member (`f.hdr.d = v`) lands; elements of a class
  unpacked-struct array read back what was written.
* `always @(sig)` keeps firing after a write made by a process that a
  clock edge resumed.
* A named event or signal written by a process that a clocking block
  resumed (`##2; -> ev;`) wakes its waiters in the same time step instead
  of one clock toggle later.
* A narrow actual bound to an `int`, `logic signed` or `bit signed`
  class-method or constructor formal is extended correctly (`new(2'b10)`
  read −2).
* `#delay` inside a package class, a compilation-unit class, a `$unit`
  task or function, or a `program` scales by the timescale in effect; a
  `timeunit` declared inside a package is honoured.
* Handle chains of any length (`w.r.c`) read correctly from a task inside a
  sub-instance, including a task-local handle named like a sibling
  instance.
* Locals declared inside an instance's tasks, functions and blocks shadow
  the module's own names.
* `bind` with a parameter value assignment is applied; previously the
  bound harness never existed.
* A `ref` formal named like its actual no longer overflows the stack.
* Class methods reach sibling module instances by hierarchical reference
  (issue #155): `core.seq`, `core.get_seq()` and `u_w.p.peek()` work from a
  method of a class declared inside a module.

**Performance** (instruction counts, output identical)

* A compiled stimulus process (the default for clocked initial-block loops)
  now runs its wait-to-wait segments on the two-state executor: waits are
  opcodes that suspend the executor, the process keeps its own two-state
  register file, and a segment that reads an unknown value re-runs on the
  four-state VM from the values it started with, backing off after repeated
  bails. The 100k-cycle self-checking testbench: 2.20G to 2.08G
  instructions; c906 neutral. `XEZIM_PROC_FSM_TS=0` keeps the VM.
* Two more per-tick trims for small testbenches: the check of whether a
  compiled stimulus process can clobber a combinational entry's outputs is
  cached per entry, and a compiled block's two-state stream is no longer
  reference-counted on every evaluation. The 100k-cycle self-checking
  testbench: 2.29G to 2.20G instructions; c906 neutral.
* A clocked block whose only uncompilable statement is a `$display`-style
  call on a cold branch (a check macro's failing arm) now runs on the
  two-state fast path; the interpreter is called for that one statement
  only when it is reached. Blocks that read a signal they later overwrite
  (`failures++`) are admitted too, with those signals restored on a bail
  so the four-state re-run stays exact, and `'0`/`'1` fill literals lower.
  A 100k-cycle self-checking testbench: 2.50G to 2.28G instructions;
  c906 neutral.
* Small clocked testbenches run about 15% fewer instructions: the per-tick
  scratch vectors of the waiter drain, the clock generators and the
  in-process combinational snapshot are reused instead of reallocated,
  parked waiters that do not fire stay in place, and a compiled stimulus
  process skips snapshotting the outputs it can never write. A 100k-cycle
  self-checking testbench: 2.94G to 2.50G instructions, output identical;
  c906 neutral.
* Experimental, opt-in: `XEZIM_TS_WIDE512=1` lets the two-state path carry
  registers up to 512 bits (the c906 vector-unit buses) instead of 128. It
  is off by default because on c906 it costs 5% more instructions: the
  admitted blocks read x-holding buses and fall back every evaluation.
* A testbench's stimulus loop in an `initial` block — clocked waits,
  blocking or non-blocking assignments, `if`/`case`, counted loops and
  system tasks — now runs as a compiled process by default instead of on
  the AST interpreter. A 100k-cycle self-checking testbench went from
  2.8 s to 0.37 s. `XEZIM_PROC_FSM=0` restores the interpreter for every
  initial block; `XEZIM_PROC_FSM=1` still compiles every body that can be.
* The `--profile` report prints the time that fell outside combinational
  entries and clocked blocks (interpreted processes, waiters) as its own
  line, so a run dominated by an interpreted testbench loop no longer
  reports 90% attributed to the little that was sampled.
* `--profile` no longer slows the run it measures: construct times come
  from a 10 kHz sampler thread instead of two clock reads around every
  evaluation. On a 16k-cell gate-level DRAM the profiled simulation phase
  went from 39% slower than an unprofiled run to about 5%; the report's
  percentages are unchanged and its header now states the sample count.
* Two- and three-part concatenations on the two-state fast path carry their
  operands in the instruction, and the settle loop prefetches the header of
  the next injected entry. C906 memcpy at 300 iterations: 2 % fewer cycles
  across both changes, output identical.
* A testbench loop that writes a memory through an absolute hierarchical
  path (`tb.x_soc.<...>.ram0.mem[i][7:0] = ...`) now compiles to bytecode
  like a local-array store. The XuanTie C910 and C906 memory-image loops
  (2.1 million stores at time 0) run in 0.9 s instead of 2.9 s; C906
  memcpy at 300 iterations: 7.7 % fewer instructions, output identical.
* A successful run exits as soon as its output is complete instead of
  first freeing the whole design; on the C910 that was 1.6 s after the
  last line of output.
* Statements run by the interpreter no longer scan the design's whole
  instance list to tell an interface instance from a signal on every
  execution; C910 memcpy at 200 iterations: 135 s -> 127 s.
* The edge detector no longer re-baselines every edge signal after each
  pass: under the dirty-edge scan only the signals that changed are
  re-baselined (plus the operands of sampled-value functions), which is
  what the scan already did for them. C906 CoreMark: 4.0 % fewer
  instructions, output identical; UVM benchmarks unchanged.
* `casez`/`casex` decoders compiled to a jump table now lay their wildcard
  chains out with forward jumps only, and a `casez`/`casex` compare against
  a constant pattern runs on the two-state fast path. The C906 instruction
  decoders (up to 7,500 instructions each) leave the 4-state interpreter;
  CoreMark 0.3 % fewer instructions, output identical.
* The bytecode compiler folds constant register chains: an unrolled
  `i = 0; bus[i] = v; i = i + 1; …` sequence (the C906 decode blocks carried
  230 chained constant adds each) becomes static bit writes, and constants
  nothing reads are dropped. C906 CoreMark: 5.2 % fewer instructions,
  output identical; UVM benchmarks unchanged. `XEZIM_FOLD_CONST_REGS=0`
  disables it.
* The idle-edge prefilter that decides whether a clocked block runs at a
  clock edge now reads one packed state byte per block instead of four
  flag arrays. C906 CoreMark: 1.3 % fewer instructions, output identical.
* Combinational blocks that write one bit or a constant-bound slice into a
  bus wider than 64 bits (`bus[k] = v;`, `dst[63:0] = src[127:64];`, the
  C906 decode-bus shapes) now run on the two-state fast path instead of the
  4-state interpreter, and clocked blocks that read wide buses skip idle
  edges in the prefilter. C906 CoreMark: 2.6 % fewer instructions on top of
  the array-arming change, output identical; UVM benchmarks unchanged.
* Edge-triggered blocks that read or write an unpacked array through a
  dynamic index (register files, memories: `q <= mem[raddr]`,
  `mem[waddr] <= d`) now take part in the idle-edge skip. Every element of
  the array arms the block on write, so an edge with no input change is
  skipped instead of re-executed. On the C906 CoreMark run 858 of 906
  previously always-executed flop blocks now skip: 8.1 % fewer
  instructions, 11 % fewer cycles. UVM benchmarks unchanged.
* `XEZIM_CYCLE_MODE=cycle` selects the cycle-based engine (default
  `event` is the engine as before). Its first stage evaluates the clock
  tree eagerly at each clock-generator edge instead of through the
  combinational worklist; on the C906 CoreMark run it converts the clocks
  of 64 % of the edge blocks, cuts settle passes by 12 %, and produces
  identical output for 0.4 % fewer instructions. Later stages will add
  cycle stepping after reset with event-driven fallback.
* The statement interpreter's three largest routines keep smaller stack
  frames (the statement dispatcher went from 7.8 KB to 3.8 KB per nested
  call), so a deeply nested testbench statement chain stays in cache: the
  UVM benchmark runs about 1.7 % fewer cycles, output identical.
* Process wake-ups are cheaper: the scheduler no longer hashes with
  SipHash, allocates an empty continuation, or clones the process scope
  string on every wake-up, and the timing wheel covers 4096 ticks before
  spilling to the ordered overflow; the next event time is memoized and
  an empty waiter list is skipped. A timed real-number model runs 26.9 %
  fewer instructions; the UVM and CPU benchmarks are unchanged.
* A delay-driven `always` block with a compound body, the timed
  integration step of a real-number model, runs from compiled bytecode
  instead of the AST interpreter: 3.8x faster per step on a fitted-lag
  model (4.1 µs to 1.07 µs), results unchanged (#159).
* Combinational settle passes track entries triggered mid-pass in a bitset
  instead of a heap, array element accesses in compiled blocks resolve
  inline, and an assignment whose value already has the target width copies
  it directly: 5.6 % fewer instructions on the C906 CoreMark run.
* Reads and writes from class methods no longer build a scoped name string
  for every lookup, and virtual-interface bindings are probed without
  allocating, an assignment no longer probes for a pending interface
  return on every write, and the width of a plain variable target is
  remembered per statement: 3.6 % fewer instructions on the axi4 AVIP.
* Clocked monitor blocks that contain a rare `#delay` run compiled instead
  of interpreted, with the same process semantics: 0.3 % fewer instructions
  on C906 CoreMark.
* Combinational settle passes evaluate each entry once per pass, and
  clocked blocks with a blocking statement no longer copy their body on
  every activation: 5.3 % fewer instructions on the C906 CoreMark run.
* Two-state blocks check for x/z as they load: 3.6 % fewer on C906
  CoreMark.
* Wide values (over 64 bits) are copied, tested and resized a word at a
  time; 128-bit concatenations and single-bit replications are built in
  place: 20 % fewer on C906 CoreMark.
* Faster process re-parks and two-state block execution:
  2 % fewer on C906 CoreMark.
* Arithmetic operands are evaluated once when their width is needed: 9 %
  fewer on the axi4 AVIP.
* Parked `wait(cond)` processes that read only class state stay parked
  until that state changes: 11 % fewer on a UVM bench.
* Fewer per-identifier lookups inside class methods: 4.9 % fewer on the
  axi4 AVIP.
* Clocked blocks that only need arming skip the value compare, two-state
  blocks run from one contiguous code arena with a packed per-entry
  header, and the settle loop takes the two-state path before touching
  the entry table: C906 memcpy (2000 iterations) 375 s to 313 s, output
  identical.
* Two-state blocks may now carry signed narrow registers (`integer` loop
  counters and their compares), dynamic bit selects, non-blocking dynamic
  bit writes (`q[i] <= v`) and range writes into buses wider than 64 bits;
  a block is admitted after a read-before-write analysis of its control
  flow instead of a fixed statement-order rule. Every clocked block is
  offered to the two-state lowering regardless of size, and the eight most
  common adjacent instruction pairs run fused. The four `for`-loop flop
  blocks that dominated the C906 interpreter time (arbiters, fill buffer,
  GPIO) now run two-state: memcpy 313 s to 295 s, CoreMark 18 % fewer
  cycles, output identical; UVM benchmarks unchanged.
* Single-bit gates whose output only clocked blocks read (half of all
  combinational evaluations on the C906) are evaluated in one batch at the
  end of each settle pass instead of through the worklist; a default
  assignment of a wide bus (`bus = {265{1'b0}}`) and a 65..128-bit window
  written into a wider bus now lower to the two-state path; the signal
  mirror that only native (JIT) code reads is no longer maintained on
  every write in ordinary runs. C906 memcpy (2000 iterations) 295 s to
  275 s, output identical; UVM benchmarks unchanged.
* A write to a signal that no clocked block or edge sensitivity observes
  (59 % of all writes on the C906) skips the write observer after one
  lookup, and single-bit gates feeding only clocked blocks commit through
  a direct inline path. C906 memcpy 275 s to 263 s, output identical; UVM
  benchmarks unchanged.

### 0.10.5 — class covergroups, DPI exports and unit scope, faster UVM (September 2026)
* **Typedef'd packed arrays keep their dimensions inside instances**: a
  `u7_t [4:0][1:0] a` declared in an instantiated module (including every
  top of a multi-top design, which runs under the synthetic wrapper) had no
  packed geometry recorded, so `foreach (a[i, j])` walked its 70 bits
  instead of its 10 elements while the same module run as the selected top
  was right. The declared dimensions are now chained with the typedef's for
  instance variables, ports and nets alike.
* **`--profile`** prints the end-of-run profile report (by design unit,
  instance and construct, plus the opcode and entry histograms); the same
  as `XEZIM_PROFILE_REPORT=1`.

* **`foreach` and `std::randomize` over multi-dimensional targets**: a
  `foreach (a[i, j])` over a purely packed array (`u7_t [4:0][1:0]`,
  `bit [6:0][4:0][1:0]`) now iterates every named dimension, declared
  dimensions first and then the typedef's (it used to iterate one and leave
  `j` x). `std::randomize(...) with { foreach (a[i, j]) ... }` now draws a
  packed target wider than 64 bits and every element of a 2-D or N-D unpacked
  array (both were left at 0), checks the constraint body with all loop
  variables bound (it passed vacuously before), and repairs per element:
  relational bounds, `elem == e` pins, and `$countones(mask[i][j]) ==
  count[i][j]` couplings, which draw the mask with exactly that many ones.
  A `rand` class property wider than 64 bits is drawn in full as well.
* **`export "DPI-C"` aliases and package-scope exports reach C**: an export
  with a C linkage name (`export "DPI-C" c_reg_write = task reg_write;`)
  now emits the `c_reg_write` symbol the loaded library calls (it emitted the
  SV name, and the library died with `undefined symbol: c_reg_write` on its
  first call). Exports declared inside a package are registered whether the
  package is wildcard-imported, imported by name, or never imported (they
  name a global symbol either way); an unimported package's subroutine is
  reached under its qualified name.
* **Loop variables shadow a same-named variable of an inlined instance**: a
  `for (integer i = 0; ...)` or `foreach (a[i])` inside a child module that
  also declares `integer i` at module scope now binds `i` to the loop. The
  inliner used to prefix every use of `i` to the child's module variable
  while the loop's own declaration stayed bare, so the loop compared an
  x-valued `u.i` and never ran (a gray-code pointer decoder stayed at x and
  an asynchronous FIFO popped the same word forever). The interpreted form
  had the matching runtime defect: the loop variable was written by name
  through the process scope, which for a `foreach` re-triggered the block
  on its own write.
* **Associative-array probes no longer scan the whole signal table**:
  `exists()` on an absent key, the nested-element probe behind every
  associative-array check, and `first()` / `next()` key enumeration now read
  the per-array element index (one set per array) instead of comparing
  every signal name in the design against a prefix. The associative-array
  check itself exits after one byte scan when the name can only be a plain
  collection, the static-collection key is borrowed instead of allocated on
  every builtin-method call, and a dozen per-call debug and tuning flags
  (`XEZIM_ACTIVE_REGION`, `XEZIM_TRACE_SPIN`, `XEZIM_PSETTLE_STATS`, the
  `*_DBG` switches) are read once. The axi4 AVIP retires 6.7 % fewer
  instructions, output identical. `XEZIM_BM_CENSUS=1` prints every builtin
  method call as `[bm] <receiver> <method>` for aggregation.
* **`obj.randomize()` over multi-dimensional properties**: a packed
  multi-dimensional class property (`rand u7_t [4:0][1:0] d`) now has element
  geometry, so `d[i][j]` reads and writes address the element (they were
  single-bit selects) and `foreach (d[i, j])` iterates every element from a
  method or from the module. Elements of a 2-D array property wider than
  64 bits are drawn (they stayed 0). Every fixed array property is drawn on
  every call and the constraint repair then runs over the fresh draws: arrays
  under a `foreach` used to be skipped by the draw and repaired from their
  previous values, so `e[i] < 100` kept zeros and repeated calls returned the
  same values, and the draw used to clobber element pins (`a[0] == 5`
  returned 0) and `foreach` bodies that read another drawn array
  (`$countones(m[i][j]) == e[i][j]`).
* **A `forever` / `always` process no longer re-clones its loop body on every
  wake-up**: the continuation it parks with is built once per loop and
  shared afterwards (C906 memcpy retires 4.2 % fewer instructions, output
  identical). A subroutine-local `virtual` interface variable now binds in
  the frame that owns it, so two class tasks interleaved on delays keep their
  own bindings instead of reading each other's. `cover property` sites are
  tallied as covers in every clocked path, including `s_eventually` /
  `s_always` watchers and vacuous implications. From Thomas Burg's PR #150:
  the two condition-waiter drains are one parameterised routine, the
  `--max-time` hang report lists processes parked for the NBA region, and the
  `this`-property probe no longer clones the class name per lookup.
* **Packed-struct member selects no longer collide with same-named arrays**:
  inside an instance, `inp.sram_renA[2]` on a struct port compiled as a
  two-bit element select whenever any other module declared a packed
  multi-dimensional array called `sram_renA`, because the compiler's
  element-width and dimension lookups fell back to the bare leaf name. They
  now try the exact name, then the instance-scoped name, and use the bare
  leaf only for single-segment names. Elaboration now also removes the bare
  declarator keys that inlining a submodule registers for its own body
  (element widths, packed dimensions, struct layouts, string signals) once
  that instance is fully inlined, so they can no longer be matched from
  anywhere else in the design.
* **System-function results keep their LRM width in compiled blocks** (§20,
  §21): `$countones`, `$clog2`, `$bits`, `$size`, `$countbits`, and the other
  `int`-valued functions contribute 32 bits to an expression's context, the
  `bit`-valued ones 1, `$time` 64, and `$signed`/`$unsigned`/`$past` their
  argument's width. Inside an `always_ff`, `narrow <= $countones(be) >> 3`
  used to size the shift at the 4-bit target and truncate the count before
  shifting; the procedural path was already right. From the audit that
  followed: `int`-valued results are now SIGNED everywhere (`$countones(x) - 8
  < 0` compares signed, `$fgetc` end-of-file tests below zero), the
  interpreter no longer sizes a system call by evaluating it (`$fgetc(fd) &
  mask` consumed two bytes and `$urandom % n` advanced the generator twice),
  `$test$plusargs`/`$value$plusargs` return `int`, a procedural `$past(v)` is
  no longer one edge late and reports "no history" at the operand's width,
  `$sampled(e)` evaluates outside properties, and `$onehot`/`$onehot0`/
  `$isunknown` fold to one bit in constant expressions.
* **Performance round (measured with interleaved `perf stat`, output
  byte-identical in every case):** whole-net identity buffers (`assign y = x`)
  now collapse onto their source by default (`XEZIM_BUF_COLLAPSE=0` opts
  out) — the pass leaves alone any net that is a `force`/`release`/procedural
  `assign` target, any source a process writes (the copy's delta step stays
  observable), gate-driven nets, 2-state/4-state pairs, SDF designs, and
  designs with DPI/VPI libraries; C906 memcpy runs 10.7 % fewer instructions
  and 14 % less wall time, bit-exact against the reference transcript. On UVM
  workloads the runtime scalar-index helper no longer hands calls and member
  accesses to the elaboration-time constant folder (which cloned the whole
  function table per attempt), process contexts are moved rather than cloned
  across wakeups, and clocking blocks poll their clock by signal id; the axi4
  AVIP base test retires 3.7 % fewer instructions.
* **Default timescale for untimed units is `1ns/1ns`** for any module,
  interface, or package without a `` `timescale `` directive (IEEE 1800
  §3.14.2.2 leaves the default tool-defined; this matches the reference
  simulator). Previously an untimed unit reported `1s/1s` while its delays
  counted the design's global tick; now `#1`, `$time`, and `$realtime` all agree
  on nanoseconds and `--dump-timescales` flags every defaulted unit. Pass
  `--module-timescale` to pick a different default.
* **Covergroups declared inside classes work** (§19.3): the class-body
  covergroup is registered, the implicit variable it declares exists, `cg = new`
  in the constructor instantiates it, `cg.sample()` reads the object's
  properties (also when sampled from outside through `obj.cg`), a derived class
  that redeclares `cg` gets its own coverpoints, constructor formals
  (`covergroup cg (int lo, int hi)`) reach the bins, `with function
  sample(...)` formals are bound per call, `option.auto_bin_max` (coverpoint or
  covergroup level) and `cg::type_option.<field>` are honoured, and
  `$get_coverage()` reports the mean over covergroup types. Covergroup and class handles no longer share one
  integer namespace, which had dispatched class object 1 as covergroup 1.
* **DPI at compilation-unit scope** (§35.5.4): `import "DPI-C"` and
  `export "DPI-C"` written at the top of a file are visible in every module,
  like a `$unit` function; they used to be reported as undeclared. Small
  integral returns (`byte unsigned`, `shortint`) read at their declared width
  and sign in expressions, and a 1-bit `logic` argument carries x/z as svLogic.
* **A real assigned to an integral subroutine local rounds** (§6.12.2), as it
  always did for module variables; the local used to keep the real value, so
  `int div = freq / rate;` compared as 32.55 forever and a baud-clock divider
  written that way never toggled.
* **Concurrent assertions inside instantiated modules and interfaces** are
  registered and fire; inlining used to drop them silently. Sequence
  consequents (`a |-> a ##1 b ##1 c`, `a |=> s`) walk their steps cycle by
  cycle, named sequences with unclocked bodies expand, and `cover property`
  is tallied as cover with misses not counted as failures.

### 0.10.4 — power intent, packed-struct codegen, opt-in waveforms (September 2026)

* **Packed-struct member assignments compile** instead of falling back to the
  AST interpreter. `s.m`, nested `s.p.m` (and every `union`-in-struct form),
  `arr[i].m`, an assignment pattern into an array element (`arr[i] <= '{...}`),
  and a function whose body is `return '{...}` were all interpreted at roughly
  3.8 µs per statement. On a struct-payload pipeline benchmark — 8 lanes × 3
  stages of an 88-bit struct, 20k cycles — this took the run from **16.05s to
  0.83s**, reference-exact throughout. Neutral where the shape is absent
  (Ibex is instruction-identical).
* **Streaming concatenations and 2-D array stores compile.** `{>>{…}}` and
  `{<<N{…}}` lower to constant range selects plus one concat instead of the
  AST interpreter (a byte swap written `{<<8{x}}` was ~32% slower than the
  same swap written by hand; it is now within 7%). A store to a 2-D unpacked
  element (`a[i][j] <= v`) reuses the row-major flat index the read path
  already had — a 4×4 array written element-wise every cycle went from 1.92s
  to 0.16s (**12×**), and a loop containing one no longer drops to the AST
  path wholesale. The 1-D memory case always compiled.
* **Mailbox and semaphore ARRAY elements allocate on `new()`.** `mb[i] = new()`
  stored a live-looking handle with nothing behind it, so every `put` silently
  vanished, `num()` stayed 0 and `try_get` always failed, while the same
  mailbox declared as a scalar worked. Fixed for every lvalue shape: module
  scope, inside a class method, through `this.`, through a class handle, and
  in associative / dynamic / queue / multi-dimensional collections.
* **Waveform dumping is opt-in** via `--wave` (see Features). An active dump
  forces loops that would otherwise compile onto the AST path and builds a
  per-signal trace table, so a run that never dumps no longer pays for it, and
  a design that calls `$dumpvars` no longer starts writing a file
  unannounced. `--fst`/`--xtrace` imply it, so existing command lines are
  unchanged.

* **IEEE 1801 power intent** via `--upf` / `--upf-top`: supply nets with
  state and voltage, power switches, corruption of powered-down elements,
  isolation clamps and retention, driven from the testbench through the
  standard `UPF` package (`supply_on` and friends). Multi-file intent chains
  with `load_upf -scope`, `-update` merges into a named strategy, and
  `-elements {.}` names the scope instance. `examples/upf/` is a runnable
  example; see "Power intent (UPF)".
* **`release` inside a level-sensitive block** (`always @(en)`, `@*`, or a
  process resumed by `@(en)`) now returns the net to its continuous drivers
  immediately. It used to keep the forced value until the driver happened to
  change again, because the re-drive was lost inside the settle pass.
### 0.10.1 – 0.10.3 — native compilation and process conformance (August 2026)

* **AOT native backend** (`XEZIM_JIT=1 XEZIM_AOT=1`, needs a `--features jit` build) — the
  compiler emits Rust for eligible combinational entries, edge blocks, and
  process FSMs, builds it with `rustc`, and loads it through a single exported
  API symbol. On the C910 CoreMark run 18,916 / 21,305 edge blocks and
  108,248 / 215,494 combinational entries compile natively.
* **Persistent native cache** — the generated library is keyed on the source,
  optimization level, and xezim build, then stored under
  `$XEZIM_CACHE_DIR` / `$XDG_CACHE_HOME/xezim/native` / `~/.cache/xezim/native`.
  The first run pays the `rustc` cost; later runs load the cached `.so`
  directly. `XEZIM_NO_NATIVE_CACHE=1` opts out.
* **Compiled process FSMs** (`XEZIM_PROC_FSM=1`) — a blocking `always` body
  compiles into a bytecode state machine with explicit wait instructions, so a
  resume re-enters at the saved program counter with per-process registers
  instead of re-walking the AST continuation chain. Blocking tasks and
  `initial` blocks inline into the same FSM, and the FSMs themselves are
  eligible for the native backend.
* **Blocking task calls inside clocked blocks follow process semantics**
  (§9.2.2) — an `always @(posedge clk)` body that calls a task which consumes
  time is no longer executed on the fast edge path. Previously the callee's
  delay advanced simulation time while that slot's non-blocking updates were
  still queued, so a `q <= d;` scheduled before the call committed a few
  picoseconds late; edges arriving mid-call were also mishandled. Such blocks
  now run as processes: NBAs commit in their own slot, and edges that arrive
  while the body is busy are missed, matching the reference simulator.
* **Delays quantize at the declaring scope's precision** (§3.14.3) — a constant
  fractional delay such as `#0.002` is folded and snapped to the precision grid
  of the scope that declares it, at elaboration time, including delays inside
  interface and class methods.
* **`bind` by instance path** (§23.11) — `bind top.u_dut.u_sub tb u_tb();` and
  the colon form specialize only the named instances; module-name binds are
  applied before path binds, and upward references from the bound module
  resolve against the instance it was bound into.
* **Opt-in combinational region fusion** (`XEZIM_REGIONS=1`) — dependency-
  connected compiled entries fuse into topologically ordered region blocks.
  Measured net-negative on the current benchmark set (recompute cost outweighs
  the dispatch saving), so it ships off by default and stays available for
  experiments.

### 0.10.0 — waveform integrity, cocotb, and class-storage fixes (August 2026)

* **FST dumps are correct at scale** — a break-even compression case wrote the
  time table raw while flagging it compressed, corrupting large dumps in
  GTKWave; the writer now records what it actually wrote, dumps are finalized on
  `Ctrl-C`, the final time slot is flushed, and values render on the writer
  thread instead of the simulation thread. Cross-format agreement is checked by
  decoding VCD, FST, and XTrace, not by comparing file sizes.
* **cocotb backend** — Python testbenches run against xezim via
  `contrib/cocotb/xezim_runner.py`, backed by VPI timed and synchronous
  callbacks and a repaired VPI object model.
* **Scheduling-region fixes** — the postponed region is serviced from the nested
  event loop and on livelock recovery, and a delay closes out the slot it
  resumed in, which removed a `$monitor`-vs-waveform timestamp skew.
* **Class and scope storage** — class member arrays resolve through the runtime
  class, `localparam` arrays inside classes elaborate, each instance gets its
  own static task local under non-blocking assignment, packed-struct formals
  read their members from the call frame, and `%m` no longer leaks the scope of
  a suspended task.

---

# What's new in 0.9

### 0.9.8 — reference-parity audit campaign (August 2026)

Dozens of differential test batteries were run against a commercial reference
simulator; every divergence found was measured construct-by-construct, fixed,
and pinned with a regression test citing the LRM section:

* **Per-evaluator continuous-assign propagation is now the default** (#35) —
  combinational updates propagate with LRM evaluation ordering instead of a
  single batched settle, resolving process-observation orderings that were
  previously unattainable with either batching mode. Escape hatches:
  `XEZIM_EAGER_PROC_SETTLE=1` (previous default) and `XEZIM_LAZY_PROC_SETTLE=1`.
* **UVM `run_test()` termination** (#109) — the phase scheduler advances time
  through run-phase objections; live regression pins run the real Accellera
  library (1.2, 1800.2-2017, 1800.2-2020) in every CI gate.
* **Package export semantics** (§26.6) — `export P::*`, `export P::sym` and
  `export *::*` are honored: a wildcard import re-exposes a package's own
  imports only when exported, and a wildcard export covers only names the
  exporting package references — unexported/unreferenced names are rejected
  exactly as the reference rejects them.
* **Implicitly-static initializer legality** (§6.21) — a local variable with an
  initializer in a static-lifetime task/function is now a compile error
  (explicit `static`/`automatic` required), matching reference behavior;
  for-header declarations, block locals and class methods stay accepted.
* **`alias` as true net unification** (§10.11) and `trireg` charge storage
  (§6.6.4) — aliased nets share one signal slot rather than lowering to an
  assign cycle.
* **Cycle delays synchronize** (§14.11) — `##0` (and a runtime `##(n)` that
  evaluates to 0) waits for the default clocking event when off-edge and is a
  no-op at the edge; `##n` without a designated `default clocking` is rejected.
* **Formatting parity** (§21.2.1.7, §21.2.1.3) — associative arrays print with
  the reference's `'{k:v, ... }` spacing; explicit-width `%h`/`%b`/`%o`
  zero-pad to the minimal core without truncation.
* **Array-method iterators** (§7.12) — `q.sort(x) with (x)` binds the declared
  iterator (sorts and `with`-reductions no longer act on zeros); event controls
  on packed-struct fields (§9.4.2) arm the base vector with a field-value
  compare instead of waking spuriously.
* **`ref` formals alias the actual** (§13.5.2) — callee writes are visible to
  parallel observers mid-call, observer writes reach the callee, and the
  element identity of `ref arr[i]` is frozen at call time.

* **UVM 1800.2-2020.3.1 runs green** — the reference testbench passes against the
  2020.3.1 library (`UVM_ERROR : 0` / `UVM_FATAL : 0`, in/out monitors agree).
  Closing this required a general preprocessor fix (inline
  `` `ifdef ``/`` `endif `` mid-line, §22.6), class-body `localparam` constants,
  and sequencer-path fixes (`process::self()`, fork/join_none automatic-variable
  sharing).
* **User-defined nettypes** (LRM §6.6.7) — `nettype` declarations with
  user resolution functions, Z-skip, and built-in resolution.
* **Per-module timescales** — `$time`/`$realtime` scale to the calling module's
  unit; `timeunit`/`timeprecision` declarations scale delays; `$timeformat`/`%t`
  and `$printtimescale` honored; sub-ns precision down to `fs`; new
  [`--module-timescale`](docs/user-guide.md#module-timescale-extension) CLI extension for
  legacy RTL with no source-level timescale.
* **String & aggregate conformance fixes** — `s[i]` read/write on string
  variables (§11.4.13), `ref`/`output` queue arguments copy back on return
  (§13.5.2), `%p` renders function-local queues/associative arrays (§21.2.1.7),
  `foreach` over a string iterates its content length, `q = {}` clears string
  queues, and a never-touched module-scope queue reports `size() == 0`.
* **Free functions no longer see the caller's class context** (§13.4) — a bare
  name in a package/module function that collided with a caller class property
  used to silently alias the property; queue-property access from outside the
  class (`obj.q.push_back(x)`, `%p` of `obj.q`) now resolves correctly.
* **Gate-level & structural robustness** — multi-dimensional packed arrays of
  unpacked elements (`arr[i][j]`, §7.4), `foreach` over negative/descending and
  packed dimensions (§12.7.3), non-ANSI ports completed by a `reg`/`logic`
  declaration (§23.2.2.1), and per-iteration uniquification of declarations
  inside **nested** generate-for loops (`for(a) for(b) localparam Idx = f(a,b)`).
* **Behavioral clocks & PLLs** — a clock generator whose delay reads a runtime
  variable (`always #(half) clk = ~clk`) now re-evaluates its period every
  toggle, so a PLL reprogrammed at runtime actually changes frequency; verified
  against a commercial simulator alongside UDP primitives, tristate/pull
  strengths, `specify`/timing-check, and divider chains.
* **Dead-clock watchdog** — `XEZIM_STUCK_CLOCK` flags a process parked on a
  clock/reset that never changes while the design keeps churning edges (an
  undriven-net / dropped-cell hang), turning a silent multi-minute grind into an
  immediate, actionable diagnostic (`warn` by default; `abort` for CI).

---

# Verified Workloads

End-to-end TEST PASSED with bit-identical results vs the workloads' own
golden expectations:

| Design | Test | sim_time / cycles | baseline wall | +O1 wall |
|---|---|---|---|---|
| XuanTie C910 (dual-core) | hello | sim_time 44695 | 95s | **73s** (1.30×) |
| XuanTie C910 | memcpy ×7000 | sim_time 101965 | 216s | **166s** (1.30×) |
| XuanTie C910 | cmark ×1 (`+iterations=1`, INIT_ZERO=1) | 167124 cycles | 87 min | **73 min** (1.19×) |
| XuanTie C906 (single-core) | memcpy ×50 | — | 99s | **88s** (1.13×) |
| XuanTie C906 | cmark ×1 (INIT_ZERO=1) | 295294 cycles | 714s | **587s** (1.22×) |
| riscv-dv (UVM 1.2) | `+num_of_tests=10` random RV32IMC | — | — | 10/10 assemble clean |

Larger runs measured during the 0.10 campaign:

| Design | Test | Result | wall |
|---|---|---|---|
| lowRISC Ibex (`simple_system`) | CoreMark ×10 | score 2.477304 CoreMark/MHz, 2,765,321 instret, halt at 41,454,505 ns — byte-identical | 447s |
| XuanTie C906 | cmark ×2 | TEST PASSED, 286,469 cycles/iteration | 516s |
| XuanTie C910 (dual-core) | cmark ×2 | TEST PASSED, CoreMark 6.327752, halt at 34,985,250 | 8,028s, including a cold native compile of the whole design |
| mbits-mirafra AVIP suite (UVM) | apb / spi / i3c / axi4 / axi4Lite / uart base tests | 6 of 6 reproduce the reference's `UVM_ERROR` counts and end times, run unmodified with no `--module-timescale` (the untimed BFMs take the `1ns/1ns` default; uart alone needs `--module-timescale 1ps/1ps`); `ahb` runs in xezim but the reference fails to elaborate it | 33s for axi4Lite (28s with FSM + AOT), about 60s for uart, seconds for the rest |

On these CPU workloads a commercial reference simulator is still roughly
4–5× faster; the campaign narrowed the Ibex CoreMark gap from about 30× to
4.3×. **Where the remaining cost sits depends on the design**, and the two
cores profile as opposites:

* **C906 is scheduling-bound.** Running the reference with its optimizer
  disabled (321s) against optimized (77s) and xezim (489s) puts ~4.2× on its
  optimizer and only ~1.5× on the kernel itself, and a symbol profile spends
  ~34% of the run evaluating the design against ~22% deciding what to
  evaluate. Every net stays externally visible, so each combinational result
  is published and its readers notified — the cost the reference's optimizer
  removes by keeping intermediate nets in registers.
* **Ibex is evaluation-bound.** ~62% of the run is in the bytecode
  interpreter (`exec_insns` alone is 38%) against ~22% scheduling. It has
  1,553 combinational entries to C906's 35,267, so the same work is spread
  over ~23× fewer, ~37× hotter blocks.

That split is why native compilation is opt-in rather than default: it is
worth ~23% on Ibex and a net loss on C906 (see **Native compilation**).

The picture is design-shape dependent, and the benchmark set above — all
CPU cores and class-based UVM — under-represents struct-heavy modern RTL. On a
struct-payload pipeline microbenchmark (8 lanes × 3 stages of an 88-bit packed
struct written member-wise, 20k cycles) xezim runs it in 0.83s against the
reference's 59.5s. That is a microbenchmark, not a workload, but it is the
shape the table above contains none of.

UVM run-phase (see [docs/uvm-guide.md](docs/uvm-guide.md)):

| Testbench | Result |
|---|---|
| GettingVerilatorStartedWithUVM vs **1800.2-2017** (`data0`/`data1`/`random`/`many_random`) | 4/4 — exact Verilator parity (monitors agree, `UVM_ERROR`/`UVM_FATAL` = 0) |
| GettingVerilatorStartedWithUVM vs **1800.2-2020.3.1** | green — in/out monitors agree (77/77 packets), `UVM_ERROR`/`UVM_FATAL` = 0 |
| sv-tests UVM 1800.2-2017 example suite | 32/35 pass (3 out of scope: deprecated UVM-1.0 macros, DPI backdoor) |

---

# Compliance

Full [sv-tests](https://github.com/chipsalliance/sv-tests) run with the
suite's own `xezim` runner (`make report RUNNERS=Xezim`), xezim 0.8.1. The
generated HTML report and per-test CSV are checked in under `reports/`
(`svtests_index.html`, `svtests_report.csv`, and `sv-tests-compliance.md`).

| Category | Pass / Total | Rate |
|---|---|---|
| **All tests** | **4354 / 4768** | **91.3 %** |
| &nbsp;&nbsp;UVM (1800.2-2017) | 484 / 487 | 99.4 % |
| &nbsp;&nbsp;non-`ivtest` | 2153 / 2237 | 96.2 % |
| &nbsp;&nbsp;Icarus `ivtest` suite | 2201 / 2531 | 87.0 % |

An earlier run scored only 52 % because a `-I` library directory
(`ivtest/ivltests/`, ~1000 mutually independent single-file tests) was scanned
too eagerly: xezim honors IEEE §23.3.2 library semantics — an `-I` dir supplies
module definitions to satisfy unresolved instantiations — but it was adopting
*every* definition in the directory, so typedefs/enums from unrelated sibling
files leaked into the primary design and failed a spurious §6.18 base-type
check. `resolve_library_modules` now pulls in only the library modules actually
reachable from the compiled design (transitively), which reclaimed ~1870
`ivtest` cases with no change to the native LRM/UVM results.

---
