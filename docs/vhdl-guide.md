# VHDL (IEEE 1076-2008, 1076-2019)

Pass `--ena-vhd` to enable the VHDL front end. The flag is required on
each invocation, including when running a compiled VHDL artifact.
For a syntax check, run `sv-parse --ena-vhd --check tb.vhd`.

xezim simulates VHDL-2008 designs, and VHDL-2019 designs with `--std=19`
(see [VHDL-2019](#vhdl-2019) for what it adds and what is not supported
yet). Give it the `.vhd`/`.vhdl` files like
any other source:

    xezim --ena-vhd tb.vhd
    xezim --ena-vhd --work=mylib pkg.vhd --work=work top.vhd   # design libraries

Each file is analysed into the library named by the last `--work=<lib>`
before it (default `work`). The order of the files does not matter: design
units are analysed when something refers to them. `--std=08` (the default)
or `--std=19` selects the revision. The top is the last entity no other unit
instantiates. Output, messages and exit status follow GHDL:

    tb.vhd:12:5:@10ns:(report note): hello
    ghdl:error: bound check failure at tb.vhd:20

Without `--max-time`, a VHDL simulation runs until no events are left.
GHDL's run options `--ieee-asserts=enable|disable|disable-at-0` (the
assertions of the IEEE packages) and `--assert-level=note|warning|error|failure|none`
(the severity that stops the simulation; default failure) are accepted.

## Native JIT for synthesizable RTL

For a VHDL-2008 RTL design driven through its top-level pins, the
repository includes an opt-in netlist simulation command. Build xezim
with `cargo build --release --features jit` and put a synthesis-capable
GHDL on PATH (tested with GHDL 6). List the files of library `work` in
dependency order. Pass xezim simulation options, including `--vpi-lib`
for a testbench, after `--`.

    XEZIM_JIT_VERBOSE=1 scripts/run-vhdl-rtl.py --xezim target/release/xezim \
        --top counter counter_pkg.vhd counter.vhd -- --max-time 100ns

GHDL synthesizes the design to a temporary Verilog netlist. xezim runs
the netlist and Cranelift compiles eligible combinational and edge
blocks to machine code. `XEZIM_JIT_VERBOSE=1` reports the compiled block
counts. Unsupported blocks still run in xezim's interpreter.

Use the regular VHDL command for source-level delta cycles, nine-value
logic, delays, simulation-only assertions and access to the original
design hierarchy. The netlist uses synthesis semantics and generated
signal names. VPI clients should drive and sample simple top-level port
names.

## How it works

xezim-core parses VHDL with the parser of the rust_hdl project
(`vhdl_lang`, vendored with a few patches) and does the rest itself: design libraries, visibility, types, overload resolution, static
evaluation, and lowering of the elaborated design to SystemVerilog, which
the simulator runs. The packages of libraries `std` and `ieee` are the
IEEE P1076 Working Group sources, built in. VHDL's own simulation cycle
(signal update, events, delta cycles, process resumption in elaboration
order) is generated with the design, so its timing does not depend on the
SystemVerilog scheduler.

`XEZIM_VHDL_DUMP=1` lists the design units and prints the generated
SystemVerilog; `XEZIM_VHDL_DEBUG=1` explains rejected overloads.

The generated code is shaped for the simulator's compiled tier. A
one-dimensional array with static bounds of an enumeration element
(`std_ulogic_vector`, `bit_vector`, `unsigned`) is a packed vector of a few
bits per element; arrays with run-time bounds are structs of dynamic
arrays, and values are converted where they cross. A subprogram on
unconstrained arrays (`"+"` of numeric_std) is lowered once per static shape
of its actuals, with its locals' bounds folded, so the copy takes and
returns packed vectors. The hot subprograms of std_logic_1164 and
numeric_std (logic operators, `+`, `-`, comparisons, TO_INTEGER,
TO_UNSIGNED) compute natively on operands of '0' and '1' and call the IEEE
body otherwise, so their warnings and results stay the IEEE source's. The
simulation cycle itself (signal update, the resumption of the processes
with a sensitivity list, the next cycle's time) runs in compiled `always`
blocks; a kernel thread advances time and hands control to processes that
wait. Zero-delay assignments keep a pending value instead of a queued
transaction.

## Supported (so far)

- Signals driven by parts from several processes (§14.7.2): elements and
  slices of arrays, elements of records, and any nesting of them
  (`a(i)(j)`, `r.f(3 downto 0)`, `a(i).f`), with per-scalar resolution;
  parts of signals as port actuals. An actual of a constrained array
  parameter takes the formal's bounds.
- Static expressions that call functions (constants, generics, generate
  conditions and ranges computed by package functions, `'image`), as
  elaboration evaluates them (§9.4).
- Library IEEE also holds the Synopsys packages STD_LOGIC_ARITH,
  STD_LOGIC_UNSIGNED, STD_LOGIC_SIGNED and STD_LOGIC_MISC (as GHDL's
  `-fsynopsys` and Questa provide them).
- The VITAL packages (IEEE 1076.4: VITAL_TIMING, VITAL_PRIMITIVES) are not
  part of xezim, as their sources are not openly licensed. Give your copy
  of them on the command line, analysed into IEEE:
  `xezim --ena-vhd --work=ieee timing_p.vhd timing_b.vhd --work=work model.vhd tb.sv`.
- Subprograms nested in subprograms, which name the parameters, variables
  and constants of the enclosing ones (§12.1).
- Entities and architectures, processes (with or without sensitivity
  lists, `process (all)`), concurrent signal assignments (simple,
  conditional, selected), concurrent assertions and procedure calls, all
  of them also `postponed` (run at the end of a time step; causing a
  delta cycle there is an error).
- Hierarchy: entity instantiation (`entity work.e(a)`), component
  instantiation, configuration instantiation, with port maps and generic
  maps. A port associated with a signal or a static part of one is that
  signal (no extra delta); `open`, unassociated and literal actuals get a
  signal of their own. Each distinct set of generic values is analysed on
  its own, so subtypes may depend on generics. Generic types; an out
  port's default value is its drivers' initial value.
- Generic packages, instantiated as library units or in declarative
  parts, with generic constants, types, subprograms and packages; generic
  subprograms and their instantiation. Each instance is analysed with its
  generics bound, so it has its own types and subprograms.
- External names (`<<signal .top.u.s : t>>`, relative paths, `^`) of
  signals and constants.
- Components bind by default to the entity of the same name, by
  configuration specifications (`for u1 : c use entity ...`, `for others`,
  `for all`, `use open`), or by a configuration declaration, which may also
  be the top: block configurations of architectures, blocks and generate
  iterations (by index, range or alternative label), component
  configurations with nested block configurations.
- Block statements (with generics and ports, guarded with a GUARD
  signal) and for-, if- and case-generate statements, with their own
  declarations.
- Port maps with conversion functions and type conversions (in and out),
  partial association of formals (`v(3 downto 2) => x`), `inout` and
  `buffer` ports; a non-static actual expression goes through an implicit
  signal, one delta behind, as in GHDL.
- Types: enumeration, integer, real, physical (TIME), arrays (any number
  of dimensions; constrained, unconstrained, and with bounds computed at
  elaboration), records (also with unconstrained elements and record
  constraints), access types, subtypes with range checks.
- Signals of those types with inertial and transport delays, `reject`,
  multi-element waveforms; `'event`, `'active`, `'last_value`,
  `'last_event`, `'last_active`, also of elements; `'driving`,
  `'driving_value`. Several processes may drive a signal: resolved signals
  (`std_logic`, user resolution functions, element-wise resolution of
  `std_logic_vector`) and drivers of single elements or slices.
- Implicit signals `'stable(t)`, `'quiet(t)`, `'delayed(t)`,
  `'transaction`, updated in the cycle of their prefix's event or
  activity; usable in sensitivity lists, waits and expressions.
- Guarded assignments, guarded signals of kind `bus` and `register`,
  disconnection specifications and null transactions (`s <= null after
  t`): a bus with no driver on resolves an empty array, a register keeps
  its value.
- `wait on/until/for`, every sequential statement (also `case?` and
  `select?`), labelled `next`/`exit`; `force`/`release` of signals (the
  modes `in` and `out` act alike: a port shares its actual's signal).
- Functions and procedures: overloading, default and named parameters,
  `out`/`inout`, signal parameters of every mode, procedures that wait and
  assign signals (lowered once per calling process and signal actuals),
  recursion, packages with deferred constants, aliases (also with a
  subtype).
- Expressions: all predefined operators (short-circuit `and`/`or`,
  matching `?=` etc.), aggregates, slices, concatenation, type
  conversions, attributes, allocators, `'value` of scalar types (decimal,
  based and exponent literals), `'image` and TO_STRING in GHDL's
  format.
- IEEE `std_logic_1164`, `numeric_std` and the other IEEE packages,
  `fixed_pkg` and `float_pkg` among them, are compiled from their sources.
  Their bodies run as ordinary compiled code, without native intrinsics,
  so wide arithmetic such as `float64` division is slow.
- Protected types: declarations and bodies (also split between a package
  and its body), shared variables, variables of protected types in
  processes and subprograms, methods calling each other, objects passed to
  subprograms.
- Files: FILE_OPEN (with or without a status), FILE_CLOSE, READ (with
  LENGTH for an unconstrained array), WRITE, FLUSH, ENDFILE, and files
  declared with open information. Values are stored in GHDL's binary
  format, so files written by one simulator read in the other.
- TEXTIO: READ of the standard types with or without GOOD, SREAD, HREAD,
  OREAD (with GHDL's acceptance rules and failure messages), WRITE of the
  standard types (justification, field, DIGITS, UNIT), SWRITE, HWRITE,
  OWRITE, BWRITE, JUSTIFY, READLINE, WRITELINE, TEE, on TEXT files and on
  INPUT/OUTPUT; TO_BSTRING/TO_OSTRING/TO_HSTRING of BIT_VECTOR.
- `report`/`assert` and run-time checks (range, index, overflow, null
  access) with GHDL's messages and exit status; `std.env.stop`/`finish`.

## Mixed with SystemVerilog

VHDL and SystemVerilog sources can be given together:

    xezim --ena-vhd tb.sv dut.vhd          # an SV testbench around a VHDL entity
    xezim --ena-vhd tb.vhd counter.sv      # a VHDL testbench with an SV module

- An SV module may instantiate a VHDL entity by its name (any case). The
  parameter overrides of the instance set the entity's generics; they must
  be constant expressions of literals, the module's parameters and the
  parameters of packages (imported, or as `pkg::name`)
  (integer, real, string and bit values; a based literal gives a
  std_logic or std_logic_vector generic its bits, right-aligned). Ports
  connect by name or position.
- A VHDL component with no entity of its name binds to the SV module of
  that name (§7.3.3 leaves the default binding to the tool). Its generics
  become the module's parameters and its ports connect to the module's
  ports by name (any case); actuals may be signals, parts of signals,
  static values (inputs) or `open`.
- The top is the SV module no other module instantiates; a VHDL top level
  is the top only when no SV module is left over (or when `-s` names it).
  An SV testbench may read the signals and constants of the VHDL entity it
  instantiates by hierarchical names (`dut.count`).

Ports cross the boundary as Questa passes them: std_ulogic and its
vectors become 4-state logic (`U X W -` → x, `0 L` → 0, `1 H` → 1, `Z` →
z; back as 0 1 x z → `'0' '1' 'X' 'Z'`), the left element of a vector
being the most significant bit (`(0 to 3)` too); bit and boolean are 0/1
(x and z become `'0'`); integers are 32-bit; reals are reals. Arrays of
integers or reals (outputs and hierarchical reads) are unpacked arrays
with the VHDL bounds. Any other composite (a record, a multi-dimensional
array, an array of records or of vectors) crosses as one packed `logic`
vector. The left index of each dimension and
the first field are the most significant bits, each `std_logic`, bit or
boolean one bit and each integer 32 bits; a composite holding a real
cannot cross. A slice as the actual of an SV module's port passes only the
slice's elements. Such a port cannot connect to an SV port declared with
an unpacked dimension or an unpacked struct. An `inout` port of an entity
instantiated from SystemVerilog is one net that both sides drive, when its
type is std_logic or a std_logic_vector with static bounds: the entity's
drivers drive the net (`'Z'` leaves it to SystemVerilog, `'W' 'L' 'H'`
drive it weakly) and the entity reads the net's value. It may be left
unconnected. Other `inout` ports cannot cross. Hierarchical reads of the
entity's signals cover those up to 2048 bits (a larger memory is left out:
its copy would be refreshed on every change).

With a VPI library (`--vpi-lib`, `-m`, as a cocotb testbench loads it) the
ports of a VHDL top level are visible and drivable by name
(`vpi_handle_by_name("top.d")`), and the simulation waits for the
testbench as for SV. An input keeps its VHDL default until the testbench
writes it a value other than z. A port that cannot cross (a mode view, an
`inout` port of another type than those above, an input array of integers or reals, a type listed above as
not crossing) is left out with a warning. The choice is made when the
design is elaborated: with `--compile`, pass `--vpi-lib` there too.

VHDL keeps its own simulation cycle inside each instantiated entity. A
change of an SV input runs the VHDL cycles of that time at once, the way
xezim settles SV combinational logic, so an SV check one step after the
stimulus sees the VHDL outputs settled (a process that waits resumes from
the kernel instead). Clocked VHDL logic behaves like an SV flip-flop: once
a process that tests `'event` (`rising_edge`, `falling_edge`) has run, the
next VHDL cycle waits for SV's NBA region, so SV and VHDL registers on one
clock edge sample each other's values from before the edge. Each SV
instance of a VHDL entity is a separate elaboration: signals and shared
variables of packages are per instance.

### Reading a record array from SystemVerilog

In the [mixed-language example](../tests/vhdl/mixed/mixed_packed_record_array.vhd),
the VHDL signal `m` has four elements indexed `0 to 3`. The
[SystemVerilog testbench](../tests/vhdl/mixed/mixed_packed_record_array.sv)
reads `dut.m` as a 52-bit value. Each element occupies 13 bits in field
declaration order.

| VHDL field | Bits of the 52-bit value |
|---|---|
| `m(0).v(7 downto 0)` | `[51:44]` |
| `m(0).b` | `[43]` |
| `m(0).n(0 to 3)` | `[42:39]` |
| `m(1)`, `m(2)`, `m(3)` | `[38:26]`, `[25:13]`, `[12:0]` |

The leftmost element occupies the high bits in either direction. For
example, `n(0)` maps to bit 42 and `n(3)` to bit 39. The final test cycle
shows how `X` and `Z` appear in the packed value.

### Drivers and activity in nested records

Separate processes can drive different fields of a record array inside
another record. When drivers overlap on a `std_logic_vector` field, Xezim
resolves each element independently. A driver supplying `'Z'` lets the
other driver determine that bit. Conflicting `'0'` and `'1'` produce `'X'`.
See the [driver example](../tests/vhdl/designs/nested_record_drivers.vhd).

A transaction that writes the current value makes the selected part
`'active` without causing an `'event`. It resets that part's `'last_active`
without resetting the time for an untouched sibling. The
[activity example](../tests/vhdl/designs/nested_record_activity.vhd)
checks this after a zero-time wait.

## VHDL-2019

With `--std=19` the VHDL-2019 keywords (`view`, `private`) are reserved and
these VHDL-2019 additions work, checked against nvc 1.23 (`tests/vhdl/designs19/`):

- conditional analysis (`` `if ``, `` `elsif ``, `` `else ``, `` `end ``,
  `` `warning ``, `` `error ``) over `VHDL_VERSION`, `TOOL_TYPE`
  (`"SIMULATION"`), `TOOL_VENDOR`, `TOOL_NAME` (`"xezim"`), `TOOL_EDITION`
  and `TOOL_VERSION`;
- `return x when c [else ...]`, `else unaffected` and `return when c`;
- conditional expressions (`a when c else b`) in initial values, actuals,
  assignments and returns, only the selected value evaluated;
- sequential `block` statements, their objects initialised each time the
  block runs;
- classes of generic types (`type t is (<>)`, `range <>`, `private`,
  `array ... of ...`, ...), the actual checked against the class;
- mode views (`view v of rec_t is ... end view`, `'converse`, `view (v)`
  for arrays) on ports and procedures' signal parameters, with a port's
  elements associated together or one by one;
- empty record types, subtypes of variables and signals inferred from a
  static initial value, function return identifiers (`return r of t`), and
  private variables of protected types (with aliases of their methods),
  and generic protected types (`type t is new pt generic map (...)`);
- `'image`, `'value` and `TO_STRING` of records and arrays (aggregates of
  the elements' images; of each dimension's), and the type marks `t'base`,
  `x'subtype`, `a'element`, `p'designated_subtype` and `a'index(n)`;
- STD.ENV: `VHDL_VERSION`, `TOOL_*`, `GETENV`, `EPOCH`, `LOCALTIME`,
  `GMTIME` and the time-record conversions, `TIME_TO_SECONDS`,
  `SECONDS_TO_TIME`, `FILE_NAME`, `FILE_PATH`, `FILE_LINE`, `DIR_SEPARATOR`,
  the directory functions (`DIR_OPEN`, `DIR_CLOSE`, `DIR_ITEMEXISTS`,
  `DIR_WORKINGDIR`, `DIR_CREATEDIR`, `DIR_DELETEDIR`, `DIR_DELETEFILE`,
  ...), and the
  assertion counts and enables (`GetVhdlAssertCount`, `SetVhdlAssertEnable`,
  ...);
- STD.REFLECTION: `'reflect` of types (subtype mirrors) and objects (value
  mirrors) of enumeration, integer, floating, physical, record,
  one-dimensional array, access, file and protected types, with the
  mirrors' methods (names in upper case as in nvc; a value mirror is a
  snapshot, an access value's designated object included);
- access types of protected types (`new`, method calls through the access
  value);
- the file operations `FILE_STATE`, `FILE_MODE`, `FILE_POSITION`,
  `FILE_SIZE`, `FILE_CANSEEK`, `FILE_SEEK`, `FILE_REWIND` and
  `FILE_TRUNCATE` (positions in bytes of xezim's GHDL-format files).

Not yet (each a located error): a port with a mode view at the
SystemVerilog boundary, `GET_CALL_PATH`, the assertion formats
(`SetVhdlAssertFormat`), the function form of `DIR_OPEN`, and value mirrors
of multi-dimensional arrays (and of cyclic access structures, which are
mirrored eagerly).

## Not supported yet

Each is reported at its source location: conversions and partial
association of `inout` ports, compound configuration specifications,
configuration declarative parts, null transactions to part of a signal,
implicit signals and `'last_active` of a function's signal parameter,
calls of procedures that wait or assign signals from outside a process,
forcing part of a signal,
external variable names and package paths (`@lib.pkg`) in external names,
ranges in the choices of `case?`, READ of a TEXT file (READLINE is
supported), WRITE of a REAL with a FORMAT (VHDL-2019), `inout` ports
across the language boundary that are not std_logic or a std_logic_vector,
and a nested procedure that waits or assigns signals and names objects of
its enclosing subprogram. A NUL character in a report message is
dropped (GHDL prints it).

## Limits

Functions and processes on scalars and on vectors of static length (arrays
of an enumeration type, such as `std_ulogic_vector(7 downto 0)`) run
compiled. One that works on a record, on another array, such as one of
integers, of vectors or of characters, or on an array sized at run time (a
slice with non-static bounds, a parameter or result of an unconstrained
array type), stays in the interpreter and is slower. So does one that calls
a function or procedure that does, at any depth. The reason: such a value
becomes a struct, mostly with a dynamic array. A compiled call hands a
struct on without that array, and a compiled function in an instance can
lose the copy of a whole struct. This process stays there because its
function returns a `std_ulogic_vector`:

    process (clk)
      variable value : std_ulogic_vector(63 downto 0);
    begin
      value := pseudorand(64);

## Verification

The designs under `tests/vhdl/designs/` have expected output and exit
status files (`*.golden`, `*.exit`). Use `regen.sh` to regenerate reference
runs with GHDL. A design's run options go in `<name>.args` and Xezim-specific
environment settings go in `<name>.env`.

The
`vhdl-tests` feature selects the regression suite. The simulator and parser
use the runtime flag `--ena-vhd`. The default suite also checks that
VHDL inputs, options and saved designs require explicit opt-in.

    cargo test --test misc vhdl_opt_in
    cargo test --features vhdl-tests --test vhdl

The VHDL-2019 designs under `tests/vhdl/designs19/` are checked against nvc
1.23 (`regen.sh` there) under `--std=19`, by their TEXTIO output and exit
status. Where nvc lacks a feature or gives a wrong result, the golden is
written from the LRM and a `<name>.lrm` file says why.

Processes resumed in the same simulation cycle run in an order the LRM
leaves to the implementation (§14.7.5.3): xezim uses elaboration order and
GHDL its own, so output written by several processes in one delta may come
in a different order. The test designs print from one process per delta.

Each design runs in a directory of its own (and `regen.sh` runs GHDL in
its work directory), so designs may create files.

The mixed-language tests under `tests/vhdl/mixed/` compare output with
reference runs (`mixed/regen.sh`). For layouts specific to Xezim, a
`<name>.lrm` file explains the expected output.
Icarus Verilog's VHDL regression (ivtest `regress-vhdl.list`, not
vendored) runs with `scripts/ivtest_vhdl.py <ivtest dir> <xezim>`.

The NEORV32 RISC-V processor's testbench (`sim/neorv32_tb.vhd`, not
vendored) elaborates and runs; its start-up messages and the instruction
trace logs of its first microsecond equal GHDL's. Compiling the generated
design takes about 25 s and a microsecond of simulation about 7 minutes
(GHDL: seconds): the record signals assigned by parts and the calls into
the IEEE bodies still go through the simulator's interpreter. A small
clocked design with numeric_std arithmetic (a 16-bit counter, an
accumulator, an LFSR; 20,000 cycles) runs in 4 s against GHDL's 0.3 s.

GHDL 4.1's mcode backend cannot run a sequential null assignment
(`s <= null;` in a process stops with an internal error), so null
transactions are checked through guarded assignments, whose disconnection
is the same null transaction (§11.6).
