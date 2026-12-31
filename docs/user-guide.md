# xezim user guide

How to run simulations with xezim and use its main facilities. The full list
of options and environment variables is in the
[command-line reference](command-line.md). Topic guides cover
[VHDL](vhdl-guide.md), [UVM](uvm-guide.md), [DPI-C and VPI](dpi-guide.md),
[coverage](coverage-guide.md), [power intent (UPF)](upf-guide.md) and
[debugging](DEBUGGING.md).

* [Upgrading to 0.12.0](#upgrading-to-0120)
* [Input port defaults](#input-port-defaults)
* [Running a simulation](#running-a-simulation)
  * [Checking and reusing a design](#checking-and-reusing-a-design)
* [VHDL designs](#vhdl-designs)
* [Saving a transcript](#saving-a-transcript)
* [Cocotb Python testbenches](#cocotb-python-testbenches)
* [VPI assertion integration](#vpi-assertion-integration)
* [Random seeds and weighted distributions](#random-seeds-and-weighted-distributions)
* [Parameterized class collections](#parameterized-class-collections)
* [Associative arrays of structs](#associative-arrays-of-structs)
* [Scoped packed reads](#scoped-packed-reads)
* [Selects and procedural timing](#selects-and-procedural-timing)
* [Memory files](#memory-files)
* [Waveforms](#waveforms)
* [Checkpoints](#checkpoints)
* [Warm design cache](#warm-design-cache)
* [Diagnosing memory growth](#diagnosing-memory-growth)
* [Native compilation](#native-compilation)
* [Reducing a multi-file build](#reducing-a-multi-file-build)
* [Module-timescale extension](#module-timescale-extension)
* [Sources written for other simulators](#sources-written-for-other-simulators)
* [Non-standard extensions](#non-standard-extensions)

## Upgrading to 0.12.0

1. Check the installed version and revision with `xezim -V`. If building from
   source, use the matching core and parser revisions pinned in `Cargo.toml`.
2. Recompile saved designs from their sources. The automatic design cache
   includes the version, so the first run rebuilds it.
3. Regenerate [checkpoints](#checkpoints) with the new executable. Save and
   restore with the same build. Older snapshots lack some of the state needed
   to resume suspended processes and pending aggregate assignments.
4. Existing Verilog and SystemVerilog commands work without a language flag.
   Add `--ena-vhd` for [VHDL and mixed designs](#vhdl-designs), including
   when loading a compiled design that contains VHDL.

## Input port defaults

An omitted connection and an explicitly open named connection have different
meanings. For example, save this as `ports.sv` and run `xezim ports.sv`.

```systemverilog
module leaf(input wire rst = 1'b1);
endmodule

module top;
  leaf omitted();
  leaf fallback(.*);
  leaf disconnected(.*, .rst());
  initial #1 $display("%b %b %b", omitted.rst, fallback.rst, disconnected.rst);
endmodule
```

The output is `1 1 z`. The omitted input uses its default. The wildcard finds
no `rst` in the parent, so it also uses the default. The explicit `.rst()`
leaves the wire undriven. If you declare `wire rst = 0;` in `top`, the
wildcard connects that wire and the output becomes `1 0 z`.

A blank ordered argument uses the input default when one exists. The shorthand
`.rst` requires a same-named signal even when the input has a default.
See IEEE 1800-2023 §§23.2.2.4 and 23.3.2.1–4.

## Running a simulation

```bash
xezim <source files> [+plusargs] [options]
```

Xezim preprocesses, parses, elaborates and simulates in one invocation.
It finds top modules automatically. Use `-s <top>` to choose one, or repeat
the option for several roots, such as `-s hdl_top -s hvl_top`. From a source
checkout, `cargo run --release --bin xezim -- counter.sv` builds and runs
the [quick-start counter](../README.md#quick-start).

Simulation prints the version and Git revision before the design's output.
The closing line gives the final simulation time and indicates whether the
design called `$finish`. Add `--verbose` for phase timings and engine counters,
or `--profile` for a profiling report.

Preprocessor, parser and elaboration diagnostics identify the source file,
line and column. For included code, Xezim also shows the include location.

```text
In file included from top.sv:2:
body.svh:4:10: error: expected expression, found Semicolon ';'
    4 |   x = 3 +;
      |          ^
```

Example — run the picorv32 testbench against a gate-level netlist:

```bash
xezim testbench.v synth.v +firmware=firmware/firmware.hex --max-time 50000000
```

The exit status is 1 for parse and elaboration errors (among them a
hierarchical name that does not resolve, §23.8), `$fatal`, a run-time error
that ends the run (a read or call through a null handle in a process, a wait
on a mailbox that was never constructed, a loop or delta cycle that can never
let time advance, such as a task that calls itself without waiting, an SDF
file `$sdf_annotate` cannot read), a `--dpi-lib` library that cannot be
loaded, and an `-s` that names no module (`--no-strict-top` falls back to
finding tops automatically). `$error` exits 0 unless `--error-exit` is given.
A run that Ctrl-C or SIGTERM stopped exits 130 or 143.

Since 0.11.7, a type name that is neither declared nor imported is an error,
and so are two class definitions of one name in a scope (a forward class
typedef is not a second definition), two packages of one name, and two
typedefs of one name with different text. A typedef repeated with identical
text in another file, and a second definition of an interface, program or
primitive, are warnings (§3.13).

C and C++ DPI sources can be named with the SystemVerilog files, on the
command line or in a `-f` file (`xezim add.c t.sv`): xezim compiles them,
links them into one cached library and loads it like `--dpi-lib`. A compiled
artifact (`--compile -o design.xzc`) holds the elaborated design only, so name
the C files again when running it (`xezim design.xzc add.c`); `--compile`
warns when it leaves them out. An image compiled with no C file and no
`--dpi-lib` or `--vpi-lib` needs `--vpi-net-drivers` if a library loaded when
it runs deposits values on driven nets with `vpi_put_value`. See the
[DPI and VPI guide](dpi-guide.md#c-and-c-sources-in-the-file-list).

### Checking and reusing a design

Use the [quick-start counter](../README.md#quick-start) to try each stage.
The first three commands stop before simulation.

```bash
xezim --parse counter.sv                    # Check syntax
xezim --compile counter.sv                  # Check elaboration
xezim --compile -o counter.xzc counter.sv   # Save the elaborated design
xezim --tee run.log counter.xzc             # Start a new run and save its output
```

Each run of `counter.xzc` starts at time zero. Recompile after changing
the sources, compile options or Xezim build. To resume a simulation at a
saved time, use a [checkpoint](#checkpoints). For repeated source runs,
the [warm design cache](#warm-design-cache) handles reuse automatically.

## VHDL designs

Xezim defaults to Verilog and SystemVerilog. Add `--ena-vhd` whenever a
command uses a VHDL source, a VHDL option or a compiled design containing
VHDL. This includes sources listed in a `-f` file. Xezim recognizes
`.vhd` and `.vhdl` regardless of case.

```bash
xezim --ena-vhd tb.vhd                                    # VHDL-2008
xezim --ena-vhd --std=19 tb.vhd                           # VHDL-2019
xezim --ena-vhd --work=mylib pkg.vhd --work=work top.vhd  # design libraries
xezim --ena-vhd top.sv counter.vhd                        # SV testbench
xezim --ena-vhd -f sources.f                              # mixed file list
```

Each `--work` selects the library for the VHDL files that follow it.
The default library is `work`. For a free-running clock, set a limit such
as `--max-time 100ns` or arrange for the testbench to stop the simulation.

To check syntax with the standalone parser, use `sv-parse --ena-vhd --check tb.vhd`.
To compile once and rerun, pass the flag at both stages.

```bash
xezim --ena-vhd --compile -o tb.xzc tb.vhd
xezim --ena-vhd tb.xzc
```

If Xezim asks for `--ena-vhd` on a SystemVerilog run, check the file list
and any shared options for `--std`, `--work`, `--ieee-asserts` or
`--assert-level`. Remove unused VHDL options to keep the default mode.

The [VHDL guide](vhdl-guide.md) covers supported features, limitations and
[how to read record arrays from SystemVerilog](vhdl-guide.md#reading-a-record-array-from-systemverilog).

### Checking a shared clock across languages

Run this example from the repository root with `xezim` on your search path.

```bash
xezim --ena-vhd tests/vhdl/mixed/mixed_clocked.sv tests/vhdl/mixed/mixed_clocked.vhd
```

The [SystemVerilog testbench](../tests/vhdl/mixed/mixed_clocked.sv) and
[VHDL counter](../tests/vhdl/mixed/mixed_clocked.vhd) sample each other's
registers on the rising edge. The testbench prints the settled values on
the falling edge. The first two samples are

```text
20 q=1 dec=14 svq=0 svc=9 seen=8
30 q=2 dec=13 svq=1 svc=10 seen=9
```

At time 30, `svq=1` holds the previous VHDL count and `seen=9` holds the
previous SystemVerilog count. Both sides sampled the values from before
the rising edge.

## Saving a transcript

Use `--tee` to save standard output and standard error, including output
from DPI and VPI libraries, while keeping both streams visible on the
console. Use `--log` to send the transcript to a file only.

```bash
xezim --tee run.log top.sv
```

The transcript keeps output produced before a fatal error or termination.
The exit status remains available to scripts, including 130 for Ctrl-C
and 143 for SIGTERM.

## Cocotb Python testbenches

The runner in `contrib/cocotb/xezim_runner.py` supports cocotb 2.0.x and, since
xezim 0.11.7, 2.1.0; its integration tests cover 2.0.1 and 2.1.0.

From the repository root, make the runner importable and select your binary:

```bash
export PYTHONPATH="$PWD/contrib/cocotb${PYTHONPATH:+:$PYTHONPATH}"
export XEZIM_BIN="$PWD/target/release/xezim"
python run_test.py
```

A minimal `run_test.py`, with your `dut.sv` and cocotb `test_dut.py` beside it:

```python
import xezim_runner  # registers the xezim backend
from cocotb_tools.runner import get_runner

runner = get_runner("xezim")
runner.build(sources=["dut.sv"], hdl_toplevel="dut", build_dir="sim_build")
runner.test(hdl_toplevel="dut", test_module="test_dut")
```

`build()` records the source files and options; `test()` invokes xezim to
elaborate and simulate them. Use `parameters={"WIDTH": 8}` for parameter
overrides and `waves=True` for an FST waveform in the build directory.

Macro values follow the installed cocotb version. For a macro that expands
to the SystemVerilog string literal `"hi"`, use `defines={"MSG": "hi"}` with
2.0, or `defines={"MSG": '"hi"'}` with 2.1. Version 2.1 takes HDL text as
written; it does not add quotes. In either version, `None` defines a macro
without a value. See the [runner documentation](../contrib/cocotb/xezim_runner.py)
for option and parameter-rebuild behavior.

## VPI assertion integration

Since 0.11.7, VPI clients can discover concurrent assertion objects,
register callbacks with `vpi_register_assertion_cb`, query assertion coverage,
and control assertions through `vpi_control`. Build the client against
`include/vpi_user.h` and `include/sv_vpi_user.h`, then load its shared library:

```bash
xezim --vpi-lib ./assertion_monitor.so top.sv
```

Step controls select an attempt by its start time. `vpiAssertionEnableStep`
takes the assertion handle, a time pointer and `vpiAssertionClockSteps`;
`vpiAssertionDisableStep` takes only the handle and time pointer after its
operation code. `vpiAssertionSysKill` discards pending attempts and disables
new ones while retaining callbacks. `vpiAssertionSysOn` allows new attempts
to start again; it does not revive discarded attempts.
`vpiAssertionSysEnd` removes callbacks and ends the assertion system; later
controls or callback registrations cannot restart it.

This is the Phase 1 interface. Phase 2 action and lock callbacks are not
supported. Step callbacks report clock-level progress, callback `detail` is
NULL, and some coverage counts are approximations. See the
[DPI and VPI guide](dpi-guide.md#classic-vpi-modules---vpi-lib) for the supported
objects, callback semantics, coverage limits and checkpoint behavior.

## Random seeds and weighted distributions

Use `+seed=<integer>` to reproduce a randomized run. Compare the sequence
of generated values when checking that a seed changes a run; a histogram
alone can hide the difference.

For a class variable constrained only by a `dist` list, xezim can deal
items from a balanced schedule. Each complete schedule contains items in
their declared weight proportions. The seed changes their order and the
starting position, so different seeds can produce identical total counts.
For example, singleton weights `40,20,12,10,8,5,3,2` give counts
`800,400,240,200,160,100,60,40` over 2,000 successful calls, even though
the generated sequences differ. This is intentional xezim solver policy,
not a requirement that SystemVerilog distributions have exact counts.

Schedules belong to an object and variable and are selected using the
evaluated weights. They are used only when the reduced schedule fits within
4,096 entries. Other solver paths, including the same distribution combined
with a separate range constraint, can use independent weighted draws instead;
their counts need not match the proportions exactly. Adding a redundant
constraint can therefore change both the sequence and its histogram.
Values within a range item are sampled, so balanced item counts do not imply
exact counts for each value inside the range. Do not rely on a particular
sequence or solver strategy remaining unchanged across releases.

## Parameterized class collections

A module can select a base class through a type parameter. For example,
with `module wrapper #(type T = base);` and a nested `class child extends T;`,
each instance inherits the members of its chosen base. Within a parameterized
class, `logic [$bits(T)-1:0]` uses the specialized type for properties,
function results and local variables (§6.20.3, §8.13, §8.25).

Fixed unpacked bounds on a class property use that object's specialization
(IEEE 1800-2023 §7.4.2, §8.25). This also applies when each element of a
fixed outer array is a queue. The array query functions and `foreach` use
the specialized bounds and their declared order.

```systemverilog
class bank #(int N = 2);
  int values[N-1:0];
  int pending[N-1:0][$];
endclass

module top;
  bank #(4) b = new;
  initial begin
    b.pending[3].push_back(7);
    $display("%0d %0d %0d", $left(b.values), $size(b.pending),
             b.pending[3].size()); // 3 4 1
  end
endmodule
```

## Associative arrays of structs

An unpacked struct can be the key or the element type of an associative
array (IEEE 1800-2023 §7.8). A write to a whole element or to one of its
members creates the entry, including a write through a fixed-array member
of that element. `exists()`, `num()` and `foreach` then see the entry.
With a struct key, the `foreach` iterator carries the full key in the
loop's scope.

```systemverilog
module top;
  typedef struct { int id; int lane; } key_t;
  typedef struct { bit valid; int data; } entry_t;
  entry_t entries[key_t];
  key_t key = '{7, 2};
  entry_t item = '{1, 42};

  initial begin
    entries[key] = item;
    $display("exists=%0d count=%0d", entries.exists(key), entries.num());
    foreach (entries[k])
      $display("id=%0d lane=%0d data=%0d", k.id, k.lane, entries[k].data);
  end
endmodule
```

The example prints `exists=1 count=1` and `id=7 lane=2 data=42`.
These rules also apply to associative properties of classes, including
static properties and nested associative dimensions.

## Scoped packed reads

A scope qualifier selects both the variable and its declared dimensions.
For example, a package and a class can each declare a packed array named
`bytes`. In a class method, `pk::bytes[1]` reads the package element and
`C::bytes[1]` reads the class static. For a declaration of
`logic [1:0][7:0] bytes`, each read returns eight bits (§7.4.1, §8.9, §26.3).

Run the [complete example](../tests/issue_cases/packed_calls.sv) from the
repository root.

```bash
xezim -s top tests/issue_cases/packed_calls.sv
```

The line `bytes 11 81 56 1182` shows the package byte, the class byte,
element 3 of an ascending `[2:3]` array and the concatenation of the package
high byte with the class low byte. The example checks all 40 iterations.
See [comparing method execution](DEBUGGING.md#comparing-method-execution)
to repeat it with different compilation settings.

## Selects and procedural timing

- A fixed part-select needs constant bounds (§11.2.1, §11.5.1). Inside
  a block, `localparam int N = int'(1.5 * 2.0);` makes `v[N:0]` a four-bit
  select. Casting `$time`, `$stime` or `$realtime` to an integer still
  reads simulation time, so it cannot supply a parameter value. For a
  variable starting position and a fixed width, use `v[pos +: 4]`.
- A signed select uses its signed value. For a vector with a declared
  range of `[1:-1]`, `v[2'sb11]` selects bit `-1`. An out-of-range read
  from a four-state vector produces `x`, and an out-of-range write leaves
  the vector unchanged, including when the index is wider than 32 bits
  (§11.5.1).
- Tasks and functions can access multidimensional unpacked arrays through
  instance paths such as `u.mem[1][0]` (§7.4.5, §23.6).
- A partial `release` on a forced net returns the selected bits to their
  normal drivers. The other bits continue to follow the forcing
  expression (§10.6.2).
- A forked process can wait on a shared automatic variable. A parent
  assignment or a write through a `ref` formal can satisfy that wait when
  the value changes, even while the writing task is still active
  (§9.3.2, §9.4, §13.5.2).

## Memory files

`$readmemh` and `$readmemb` load a memory from a text file, and `$writememh`
and `$writememb` write one (§21.4, §21.5). The memory can be a fixed-size or
dynamic unpacked array, a multidimensional array or the subarray a partial
index leaves (`ram[1]`), an associative array with an integral index type,
or a class property.

The words of a multidimensional array are in row-major order: the rightmost
dimension varies fastest, and each dimension runs from its low index to its
high one, whichever way it is declared. Start and finish addresses and the
`@` addresses in a file count words in that order, from the low index of the
leftmost dimension.

`$writemem*` writes one word per line with no `@` address for a fixed-size,
dynamic or multidimensional array, also when the start address is not the
lowest one (§21.5.3), so `$writememh("m.hex", m, 2, 3)` writes the two words
`m[2]` and `m[3]`; read such a file back with the same start address. A
dynamic array writes the elements its size counts, and an empty one writes an
empty file. An associative array writes the elements that exist, in index
order, each as `@<address> <word>`; loading one makes each address in the
file a key and keeps the keys the file does not name.

## Waveforms

Waveform support is compiled into the model only on request, because it is
not free: an active dump keeps some loops on the slower path and builds a
per-signal trace table. Pass `--wave` to enable `$dumpfile`/`$dumpvars`
(without it, `$dumpvars` warns once and does nothing). Three formats:

* **VCD** — `$dumpfile`/`$dumpvars` (IEEE 1800-2017 §21.7); it shows the same
  in GTKWave as the output of other open-source simulators.
* **Extended VCD** — `$dumpports(<instances>, "<file>")` and its control tasks
  (IEEE 1800-2023 §21.7.3) write the ports of instances with the side that
  drives them and both strengths. A constant that drives an `inout` port counts
  as a driver outside the instance.
* **FST** — `--fst <file>`, GTKWave's binary format, written on a dedicated
  thread; `--fst-scope <hier>` limits it to a subtree, and `--fst-repack`
  gzip-wraps the finished file (about 1.5x smaller). Fixed-width signals,
  reals, and events are supported. Variable-length string variables are
  omitted with a warning naming them; their values are never truncated.
* **XTrace v1.0** — `--xtrace <file>`, optionally zstd-compressed
  (`.zst`/`.zstd`), with `--xtrace-scope` filtering.

`--fst` and `--xtrace` imply `--wave`. The three formats are cross-checked
against each other by decoding them.

The scope options above select what to dump; `--wave-suppress <entry>`
excludes, and one list applies to all three formats. A bare name is a module
definition: `--wave-suppress mem_bank` drops every instance of `mem_bank` at
any depth. A dotted name is one hierarchical path, with or without the
top-module name: `--wave-suppress tb_top.u_blk.u_bank0` drops that instance
and everything below it. A path can also name an instance array or a generate
loop (all of its elements, or one as `g_lane[1]`) or a variable (an unpacked
array with all of its elements, or one element). A bare name that is not a
module is read as a path below the top module, so `--wave-suppress u_blk`
works like `--fst-scope u_blk`; `--wave-suppress-module <name>` forces the
module reading when an instance has the same name as a module.
`--wave-suppress-file <file>` reads entries from a file.

Excluded signals are dropped while the dump collects its signals, so they
cost nothing in the header, the identifier tables or the per-step change
detection. Each entry reports how many signals it removed, and an entry that
removed nothing is reported with a warning when the whole design was
selected. An `--fst-scope`, `--xtrace-scope` or `$dumpvars` argument that
names an excluded scope, or something inside it, dumps what it names; other
entries still apply inside it. A compiled artifact takes the options when it
is run.

Ctrl-C (SIGINT) or SIGTERM stops the run at the current time and closes the
dumps normally; this includes a long loop inside one time slot. The run then
exits 130 or 143 (128 + the signal number), as a shell reports a process the
signal ended, so a harness does not take it for a run that passed. If the run
cannot stop (a DPI call that does not return), the FST dump is closed at the
current time after half a second, and the process ends 5 seconds after the
signal. A second Ctrl-C ends it at once. An FST dump is also written out every
2 seconds (`XEZIM_FST_FLUSH_SECS`), and its first block as soon as the run
starts. Each block reaches the file whole or not at all, so after a `kill -9`,
an out-of-memory kill or a second Ctrl-C, at any moment, the file is readable
and holds everything up to the last block written.

## Checkpoints

A run can be saved at the end of a time slot and continued later, from the
same design and the same xezim build:

```bash
# save at the end of the last slot at or before 2 ms (repeatable)
xezim <sources> -s <top> --save-at 2ms,warm.ckpt

# continue from it: the output is what the uninterrupted run prints after
# that slot
xezim <sources> -s <top> --restore warm.ckpt +test=second
```

`$save("file")` and `$incsave("file")` save from the design, and
`$restart("file")` replaces the running state with a saved one; each is served
at the end of the slot that calls it (IEEE 1800 Annex D). A bare `--save-at`
time is nanoseconds, like `--max-time`, and the file defaults to `xezim.ckpt`.
The run continues after a save.

A checkpoint holds every process, variable, net, class object, queue,
covergroup and random state, and the open files with their positions; a file
written to is cut back to the length it had at the save. Plusargs are read
from the restoring command line, so one saved warm-up can start several tests.
Waveform dumps start afresh after a restore, and the memory of DPI and VPI
libraries is not saved; a save waits for a slot in which no DPI task is
suspended in C. A checkpoint of another design or written by another xezim
build is refused.

Writable files from a checkpoint are reopened inside the simulation's
working directory. Set `XEZIM_RESTORE_EXTERNAL_WRITES=1` to allow a trusted
checkpoint to reopen output files elsewhere. Checkpoints and compiled design
artifacts are limited to 8 GiB of decoded data on 64-bit targets and 1 GiB on
32-bit targets.

Native compilation (`XEZIM_JIT`, `XEZIM_AOT`) may differ between the saving
and the restoring run, except that a process state machine saved while running
natively (`XEZIM_PROC_FSM=1` with `XEZIM_AOT=1`) needs `XEZIM_AOT=1` again.

One state is not saved yet: a process forked to call a task, while it is still
inside that task. A save that meets one fails with `Error: cannot save
'<file>': ...`, which counts as an error, and the run goes on.
`XEZIM_CKPT_AUDIT=<file>` appends to `<file>` the names of the simulator
fields a run changes after setup, the state a checkpoint has to hold.

## Warm design cache

Simulation mode stores a content-addressed elaborated design and compiled
combinational worklist after the first run, then reuses both on identical later
runs. A cache hit skips parsing, elaboration, and combinational dependency-index
construction, while simulator state, plusargs, time-zero initialization, and
event scheduling are rebuilt for every invocation. Timing-annotated and UDP
designs conservatively rebuild the worklist. The key covers source and library
contents, defines, include paths, top selection, language/strictness, timescale
and delay settings, and the xezim executable build.

The default directory is `$XEZIM_CACHE_DIR`, then
`$XDG_CACHE_HOME/xezim/designs`, then `$HOME/.cache/xezim/designs`. Use
`--cache-dir` for a workload-local cache or `--no-cache` for a cold run. With
`--verbose`, xezim prints `[CACHE] miss`, `[CACHE] stored`, or `[CACHE] hit` on
stderr.

## Diagnosing memory growth

For a large design that exhausts memory during compilation, capture a cold
run with the same sources, top and options as the failing command:

```bash
XEZIM_OOM_TRACE=memory.jsonl xezim --compile --no-cache -f files.f -s top
```

Use `--simulate` instead when growth occurs during simulator setup or execution.
The trace appends JSONL records with the active phase, source location,
instance, latest table counts and process RSS. Periodic samples continue
during long phases. RSS is available on Linux; other platforms report `null`.
Complete records remain readable after a kill, although the last line may
be incomplete. `XEZIM_OOM_TRACE=1` writes to stderr; `0` disables tracing.

Trace files contain design names and source paths. Keep the raw trace private
and share redacted phase/count summaries with the tested revisions, command
options, peak RSS and exit or kill evidence. RSS is process-wide: a rise near
one source location does not establish which allocation owns the memory.
See the [tracing guide](DEBUGGING.md#tracing-memory-growth) for record fields
and commands to inspect the largest jumps.

Leave tracing off for performance measurements and compare equivalent cache
conditions. Recent memory improvements apply automatically, including shared
net-initializer targets across child instances; no new switch or source rewrite
is required. Instance-specific destinations, delays and strengths are preserved.
The synthetic results in the [README](../README.md#performance) do not establish
that the original large-design OOM in #721 is resolved.

## Native compilation

Built with `--features jit`, xezim can turn hot bytecode into machine code.

```bash
cargo build --release --features jit

# in-process JIT
XEZIM_JIT=1 ./target/release/xezim <sources> -s <top>

# AOT: generate Rust, build it with rustc, load the result
# (XEZIM_JIT=1 is required — XEZIM_AOT selects the backend, it does not
#  enable native compilation on its own)
XEZIM_JIT=1 XEZIM_AOT=1 ./target/release/xezim <sources> -s <top>

# AOT plus compiled process state machines
XEZIM_JIT=1 XEZIM_AOT=1 XEZIM_PROC_FSM=1 ./target/release/xezim <sources> -s <top>
```

**Whether it pays depends on the design — measure before adopting it.** Same
binary, warm native cache, wall-clock:

| | interpreter | `XEZIM_JIT` | `+AOT` | `+AOT +PROC_FSM` |
|---|---|---|---|---|
| Ibex CoreMark | 50.8s | **39.0s** (−23%) | **38.8s** | 39.1s |
| C906 memcpy ×100 | 49.3s | 55.7s (**+13%**) | 49.5s | 47.8s (−3%) |

The C906 loss is entirely compile time, not slower simulation: JIT takes its
simulation phase from 43.6s to 42.9s but spends 7.0s more compiling, because
the design has 35,267 combinational entries to Ibex's 1,553 and the per-block
cost is amortized ~37× less. Compiling only the hot subset does not rescue it
— the eval distribution is steep enough (15% of entries carry 99.2% of
evaluations) that a threshold looked promising, but JIT is only worth 2.3% of
C906's simulation phase in the first place, and on Ibex the warmup needed to
measure hotness costs more than the compile it saves. Rule of thumb: native
compilation pays on designs with relatively few, very hot blocks.

The table was measured with every block compiled at elaboration. The
cranelift JIT now compiles on demand: a block runs on the bytecode VM until
it has woken `XEZIM_JIT_HOT` times (default 64), and the blocks that crossed
that count during a time slot are compiled together at its end, so a block
switches to native code between two wakes. Blocks that never get hot cost
nothing, and elaboration does no native compilation at all.
`XEZIM_JIT_EAGER=1` restores compilation at elaboration. The AOT backend
always compiles at elaboration.

The AOT backend covers combinational entries, edge-sensitive blocks, and — when
`XEZIM_PROC_FSM=1` is also set — process FSMs. Blocks it cannot lower (values
wider than 64 bits, unsupported opcodes, X/Z-carrying shapes) stay on the
interpreter, so coverage is partial by design; `XEZIM_JIT_VERBOSE=1` prints the
`[AOT] … compiled N/M` summary.

Generating and compiling that Rust is the dominant cost on a first run — minutes
on a large SoC — so the resulting library is cached under `$XEZIM_CACHE_DIR`,
`$XDG_CACHE_HOME/xezim/native`, or `~/.cache/xezim/native`, keyed on the
generated source, `XEZIM_AOT_OPT`, and the xezim build. Repeat runs load the
cached `.so` directly. Set `XEZIM_NO_NATIVE_CACHE=1` to force a rebuild, and
`XEZIM_AOT_OPT=0` to trade steady-state speed for a faster build.

## Reducing a multi-file build

Three flags answer the questions that come up when a large `-f` build does not
behave: *which* files were read, *what* each contributed, and *what does the
code look like after preprocessing*.

```bash
xezim -f build.args --dump-files-list          # the resolved file list, then exit
xezim -f build.args -s testbench --verbose     # each file as it is parsed, and what it defined
xezim --parse -f build.args -s testbench --dump-merged-sv repro.sv
```

`--dump-merged-sv` writes every source into one self-contained `.sv` with
`` `ifdef `` branches resolved, macros expanded and `` `include ``s inlined — a
125-file build becomes a single re-runnable file. Given `-s <top>` it keeps only
the files that top actually needs, which is what makes the result small enough
to hand to someone else.

Two properties are worth knowing before relying on it:

* **The reduction is per file, not per module.** A file defining both a module
  you need and one you do not drags the second one's dependencies in too.
* **The closure is lexical and runs before parsing**, so the dump still works on
  a design that does not elaborate — the case the flag exists for. It is
  conservative in the safe direction: it may keep a file more than strictly
  needed, never one fewer. Files that declare no design unit at all (a
  file-scope `typedef`/function, a top-level `bind`) are always kept, since
  nothing references them by name and dropping them would change behaviour.

Note `--parse` above: the dump is produced before elaboration, so a design whose
elaboration takes minutes still dumps in seconds. Only the step that appends
adopted `-v`/`-y` library files needs `--compile` or `--simulate`. The appended
text of a library file is the text the build read: it is preprocessed with the
command-line defines only, or with `--carry-src-macros` also with the macros
of the design files, or with `--carry-lib-macros` also with those of the
library files read before it (§22.5.1).

## Module-timescale extension

`--module-timescale` is an xezim-specific command-line extension. It assigns a
time unit and precision to module *definitions* that have **no explicit
source-level timescale**, without changing the semantics of the source. It is
handy for retrofitting a timescale onto legacy RTL that omits one, or onto a
mix of files where only some carry `` `timescale ``. The extension is specified
in [Xezim_Module_Timescale_LRM_Extension.pdf](Xezim_Module_Timescale_LRM_Extension.pdf)
and [Xezim_Module_Timescale_User_Guide.pdf](Xezim_Module_Timescale_User_Guide.pdf).

```bash
# Every module without an explicit timescale gets 1ns/1ps:
xezim --module-timescale 1ns/1ps design.sv

# Only the listed definitions (comma-separated), 10ns/1ns:
xezim --module-timescale cpu,cache=10ns/1ns design.sv

# Repeatable; the named form wins over the global one:
xezim --module-timescale 1ns/1ps --module-timescale mem_ctrl=1ps/1fs design.sv
```

**A module has an explicit source-level timescale** — which the option never
overrides — when it has a `timeunit`/`timeprecision` declaration, **or** a
`` `timescale `` directive is active where it is declared (`` `resetall ``
clears that). Effective precedence, highest first:

1. module-local `timeunit` / `timeprecision`
2. an active `` `timescale `` directive
3. a named `--module-timescale mods=<unit>/<prec>`
4. a global `--module-timescale <unit>/<prec>`
5. the 1ns / 1ns default

The precision must be equal to or finer than the unit (`1ns/1ps` is legal,
`1ps/1ns` is an error). Two *different* named assignments for the same module
are an error; an unmatched name, or one that lands on a module that already has
an explicit timescale, is a warning (the assignment is ignored). Assignments
apply to a definition, so every instance of it shares the timescale.

Sub-nanosecond precision is honoured — the simulation tick is the finest
precision declared anywhere in the design, down to `fs`. `--max-time` is
independent of that: it is given in nanoseconds and converted to the tick, so
`--max-time 100` stops at 100 ns whether the design runs at `1ns` or `1fs`
precision. What a finer precision does change is the *number of ticks* covered,
and hence the wall-clock cost of reaching the same simulated time. Reported
times (`$time`, the closing `Simulation finished at time …`) are in ticks, so
the same run prints `100` at `1ns/1ns` and `100000` at `1ns/1ps`.

Because the cap is held in whole nanoseconds, a sub-nanosecond `--max-time`
(`--max-time 1ps`) is rejected rather than silently rounded to zero. To stop a
run as early as possible, prefer `--parse` or `--compile`, which never start a
simulation at all.

### Inspecting resolved timescales

`--dump-timescales` prints the resolved timescale of every module *before* the
run — no source `$printtimescale` calls required. It reports each definition's
`` `timescale `` semantics (an explicit/`--module-timescale` value, or the
`1ns/1ns` default when a module has none) and flags the modules that carry no
`` `timescale ``. Combine it with `--module-timescale` to confirm an assignment
landed where you intended.

```bash
$ xezim --dump-timescales design.sv
=== module timescales (3 modules) ===
  cache                        10ns / 1ns
  cpu                          1ns / 1ps
  glue                         1ns / 1ns   (no `timescale — 1ns/1ns default)
======================================
```

A flagged module also emits the `has no timescale directive` warning in a
mixed-timescale design; give it a source `` `timescale `` or a
`--module-timescale` assignment to resolve it. (The default is tool-defined by
IEEE 1800 §3.14.2.2; xezim uses `1ns/1ns` for both delays and `$realtime`, so
an untimed module's `#1` is one nanosecond — declare a timescale explicitly when
you mean something else.)

## Sources written for other simulators

xezim follows IEEE 1800 strictly by default: a construct the standard does not
allow is an error, even where another simulator accepts it. Sources that cannot
be edited (vendor IP, generated code, testbenches shared with other teams) can
turn on the relaxation they need, one construct at a time. Each switch is off
by default, prints a warning naming the clause wherever it applies, and is part
of the [design cache](#warm-design-cache) key, so a strict run never reuses a
relaxed run's design. Every switch also has an environment variable,
`XEZIM_RELAX_<NAME>=1` (e.g. `XEZIM_RELAX_DUPLICATE_DECLS=1`), except
`--relax-implicit-static`, whose variable is `XEZIM_ALLOW_IMPLICIT_STATIC=1`.

| Switch | Accepts | Read as |
|---|---|---|
| `--relax-duplicate-decls` | a name declared twice in a task, function, method or block (§3.13) | the first declaration; the second is ignored. In any other scope a name declared twice is not reported |
| `--relax-enum-no-base` | `enum [1:0] {...}` (§6.19) | `enum bit [1:0] {...}` |
| `--relax-static-const` | `static const int k = 3;` in a subroutine or block (§6.20.6) | `const static int k = 3;` |
| `--relax-event-this` | `@this.ev;` (§9.4.2) | `@(this.ev);` |
| `--relax-casex-inside` | `casex (e) inside`, `casez (e) inside` (§12.5.4) | `case (e) inside` |
| `--relax-macro-space` | `` ` NAME `` (§22.5.1) | `` `NAME `` |
| `--relax-nul-bytes` | a NUL byte in the source (§5.3) | white space |
| `--relax-cross-hier-item` | `cross vif.mode, cp_a;` (§19.6), and `binsof(vif.mode)` in its bin selects (§19.6.1) | a cross over an implicit coverpoint of `vif.mode` |
| `--relax-use-before-decl` | a reference to module data before its declaration, including in call arguments (§6.5), or a type before its declaration (§6.18) | a reference to the later declaration, with a warning |
| `--relax-library-packages` | a package declared in a `-v` library file, which supplies only modules, interfaces, programs and primitives (#937) | a package compiled as if the file were also a source file |
| `--relax-implicit-static` | `int x = ...;` in a static subroutine (§6.21) | a static variable with that initializer |
| `--relax-driver-conflicts` | a variable written by conflicting drivers (§6.5, §9.2.2) | a warning instead of an error |
| `--relax-format-zero-pad` | a leading-zero decimal field width, `%02d` (§21.2.1.3) | C-style zero-fill (`00`) instead of the space-pad (` 0`) |

Code written before IEEE 1364-2001 may use later keywords as names (`instance`,
`cell`, `use`, `generate`, `signed`, ...). `` `begin_keywords `` regions in the
source still work; for text outside them, choose the keyword set on the command
line:

```bash
# the ten configuration keywords (instance, cell, use, library, ...) are names
xezim --no-config-keywords tb.sv
# Verilog-1995 code: every word added since 1364-1995 is a name
xezim --keywords 1364-1995 old_rtl.v
```

`--keywords` takes any §22.14 version, `1364-1995` to `1800-2023`, each also with
`-noconfig` (environment: `XEZIM_KEYWORDS`, `XEZIM_NO_CONFIG_KEYWORDS=1`).

Without `--keywords`, the file name picks the keyword set: a `.v` or `.vh` file
is read as Verilog-2005 (the last IEEE 1364 keyword set, so `uwire` is a net type there), so a port or net named `int`, `logic`, `bit` or any
other word SystemVerilog later reserved is an ordinary identifier there, while
a `.sv` or `.svh` file is SystemVerilog. A mixed file list works per file,
library (`-v`/`-y`) files included; an `` `include ``d file takes its
includer's mode, and a `` `begin_keywords `` region still wins. Only the
keyword set changes — the grammar stays SystemVerilog's — so a `.v` file that
uses SystemVerilog constructs (`logic` declarations, `always_ff`, …) is a
parse error until the run passes `-sv` (or `--sv`), which reads every file as
SystemVerilog; `--v2001` (also `-v2001`) does the reverse for `.sv` files. The
last of the two given wins. An explicit `--keywords` choice wins over
the extension and over `-sv` — `-sv` only lifts the `.v` default, so a
flow that passes both keeps the keyword set it named; `--v2001` is a
force, not a default-lift, and wins over `--keywords`.

## Non-standard extensions

These are **not** part of IEEE 1800 — they are de-facto extensions of commercial
simulators, supported for compatibility with existing gate-level and testbench
flows. Portable code should not rely on them.

* **`$deposit(target, value)`** — sets `target` to `value` immediately *without*
  installing a persistent driver: the value holds until the next driver
  transaction overwrites it (on an undriven net it simply sticks). xezim
  matches the commercial semantics — a variable keeps the deposited value, and
  a real driver on a net overrides a deposit on its next update.
* Gate-level-simulation CLI flags — `+nospecify`, `+notimingcheck`,
  `+no_notifier`/`+no_tchk_msg`, `+delay_mode_zero`/`+delay_mode_unit`,
  `+mindelays`/`+typdelays`/`+maxdelays`, `+pathpulse`, `+neg_tchk`, and the `-v`/`-y`/`+libext+` library
  flags — mirror the commercial spellings.
