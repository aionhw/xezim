<h1 align="center">Xezim</h1>

<p align="center">
  <b>Xezim — Extensible SystemVerilog Simulator. Zero lock-in.</b>
</p>

<p align="center">
  Xezim, formerly known as <code>sisvsim</code>, is an open-source SystemVerilog simulator written in Rust.<br>
  RTL, gate-level and UVM simulation in one command, from source to results.
</p>

<p align="center">
  <a href="https://github.com/aionhw/xezim/actions/workflows/test.yml"><img alt="CI" src="https://github.com/aionhw/xezim/actions/workflows/test.yml/badge.svg"></a>
  <a href="https://github.com/aionhw/xezim/tags"><img alt="Release" src="https://img.shields.io/github/v/tag/aionhw/xezim?label=release&amp;color=informational"></a>
  <a href="https://github.com/chipsalliance/sv-tests"><img alt="sv-tests: 99.0%" src="https://img.shields.io/badge/sv--tests-99.0%25-brightgreen"></a>
  <a href="docs/building.md#requirements"><img alt="Rust 1.100+" src="https://img.shields.io/badge/rust-1.100%2B-orange"></a>
  <a href="LICENSE"><img alt="License: Apache 2.0" src="https://img.shields.io/badge/license-Apache%202.0-blue"></a>
</p>

<p align="center">
  <a href="https://github.com/aionhw/xezim-bin">Download Xezim</a> ·
  <a href="docs/user-guide.md">User guide</a> ·
  <a href="docs/command-line.md">Command line</a> ·
  <a href="docs/vhdl-guide.md">VHDL</a> ·
  <a href="docs/uvm-guide.md">UVM</a> ·
  <a href="docs/dpi-guide.md">DPI &amp; VPI</a> ·
  <a href="NOTES.md">Release notes</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

---

## Welcome to Xezim

<table>
<tr>
<td width="50%" valign="top">

**From source to results in one command**
- Verilog and SystemVerilog, IEEE 1800-2023 (1800-2017 on request)
- Preprocess, elaborate and simulate in one step: no library, compile or
  elaboration stages to manage, and no license server
- Accepts the compile and run options of existing flows: args files,
  `+define+`/`+incdir+`, `-do` scripts, parameter overrides
- Opt-in [switches](docs/user-guide.md#sources-written-for-other-simulators)
  for non-standard constructs, including early module data references
  (`--relax-use-before-decl`), and older keyword sets (`--keywords 1364-1995`)

</td>
<td width="50%" valign="top">

**RTL to gate level**
- Event-driven simulation with the full IEEE 1800 scheduling regions
- UDPs, drive strengths, specify-block delays and timing checks
- SDF back-annotation through `--sdf` and `$sdf_annotate`
- Opt-in [VHDL and mixed-language simulation](docs/vhdl-guide.md) with `--ena-vhd`
- IEEE 1801 [power intent](docs/upf-guide.md), including supply switching,
  isolation, retention and collection corruption

</td>
</tr>
<tr>
<td valign="top">

**Verification**
- UVM 1.2, IEEE 1800.2-2017 and 1800.2-2020, with UVM's DPI-C helpers
  built in
- Parameterized classes, constrained randomization, covergroups and SVA
- `$random` and `$dist_*` follow the standard's Annex N, so a seed gives
  the same sequence as other simulators
- Functional, assertion and code coverage

</td>
<td valign="top">

**Debug and integration**
- VCD, FST and XTrace waveforms
- DPI-C, the IEEE 1800 VPI (routines, callbacks and the design object
  model), [assertion callbacks and controls](docs/user-guide.md#vpi-assertion-integration),
  and [cocotb 2.0/2.1](docs/user-guide.md#cocotb-python-testbenches) Python testbenches
- Diagnostics that name the file, line and macro a problem came from
- Opt-in [memory tracing](docs/user-guide.md#diagnosing-memory-growth) during
  parsing, elaboration and simulation setup

</td>
</tr>
<tr>
<td valign="top">

**Fast to iterate**
- Elaborates large RISC-V SoCs
- Warm design cache for repeated runs
- Checkpoints: save a run at a time (`--save-at`, `$save`) and continue it
  later, for example under another test (`--restore`)
- Profile-guided builds, optional JIT and ahead-of-time native compilation

</td>
<td valign="top">

**Open**
- Apache 2.0 licensed, developed in the open
- More than 9,900 regression tests, including comparisons against a
  reference simulator
- Built with AI assistance as part of the engineering workflow

</td>
</tr>
</table>

The [feature list](docs/features.md) has the details.

## What's new in 0.11.8

- UPF clears unretained queues, dynamic arrays and associative arrays on
  every power-down. Power switches, input isolation and retention selections
  cover more configurations. See the [UPF guide](docs/upf-guide.md).
- Fixed unpacked class properties, including arrays of queues, use each
  object's specialized bounds and declared index order. Interface tasks can
  be defined by a connected module, including `extern forkjoin` tasks.
- SDF annotations support more delay constructs, and `$sdf_annotate` applies
  its scale and log arguments. VPI routines can use worker-thread calls
  while the simulator waits for the routine to return.
- Delayed-update processing skips work with no due events. Toggle coverage
  records time at `1` and at `x` or `z` for SAIF statistics.

Recompile previously saved compiled designs when upgrading. See the
[release notes](NOTES.md) for library macro options and the complete changes.

## Recent changes on main

- The standard build can run [VHDL and mixed-language designs](#try-vhdl-and-mixed-language-simulation)
  with `--ena-vhd`. A SystemVerilog testbench can read VHDL record arrays
  as packed vectors. Verilog and SystemVerilog remain the default.
- Associative arrays preserve struct keys in `foreach` loops. Writes into
  struct elements create entries that `exists()` and `num()` can see.
  See [associative arrays of structs](docs/user-guide.md#associative-arrays-of-structs).
- Signed and wide selects use the correct bit labels. Partial net release
  preserves the force on the remaining bits, and writes through a `ref`
  argument can wake a waiting fork before the task returns.
  See [selects and procedural timing](docs/user-guide.md#selects-and-procedural-timing).
- `--tee` keeps the console streams visible, saves a transcript, and
  preserves the exit status when a signal stops the run.
  See [saving a transcript](docs/user-guide.md#saving-a-transcript).

## What Xezim does

Xezim reads Verilog and SystemVerilog source files and simulates them. It
preprocesses and parses the sources, elaborates the design hierarchy, compiles
processes and continuous assignments into bytecode, and runs them on an
event-driven kernel that follows the IEEE 1800 scheduling semantics. Most
logic runs on fast two-state executors, which fall back to full four-state
evaluation wherever `x` and `z` values appear.

Everything happens in one invocation, so a design goes from source to results
without a separate build step, and a test suite made of many short runs gets
its answers quickly. The same command line works for an RTL unit test, a
gate-level netlist with SDF timing, or a full UVM environment.

## Quick start

Download a [prebuilt Xezim binary](https://github.com/aionhw/xezim-bin)
and add the directory containing `xezim` to your `PATH`.

To build from source, install the [build prerequisites](docs/building.md#requirements)
and run the following commands.

```bash
git clone https://github.com/aionhw/xezim.git
cd xezim
cargo build --release --bin xezim
export PATH="$PWD/target/release:$PATH"
```

Save this counter as `counter.sv`.

```systemverilog
// counter.sv
module counter_tb;
  logic clk = 0, rst = 1;
  logic [3:0] count;
  always #5 clk = ~clk;
  always_ff @(posedge clk) count <= rst ? '0 : count + 1;
  initial begin
    #12 rst = 0;
    repeat (3) @(posedge clk) $display("t=%0t count=%0d", $time, count);
    $finish;
  end
endmodule
```

Run `xezim counter.sv`. After the version and Git revision, expect these lines.

```text
t=15 count=0
t=25 count=1
t=35 count=2
Simulation finished at time 35 ($finish called)
```

To save the same output while watching it in the terminal, run
`xezim --tee run.log counter.sv`. The [user guide](docs/user-guide.md#checking-and-reusing-a-design)
shows how to check syntax and save a compiled design for later runs.

### Run a UVM testbench

Set `XEZIM_UVM_DIR` to a UVM release directory containing
`src/uvm_pkg.sv`. The `-uvm` flag adds the package and include path.
Try the [sample testbench](tests/uvm/uvm_complete_test.sv) from the
repository root.

```bash
export XEZIM_UVM_DIR=/path/to/UVM/1.2
xezim -uvm -s top tests/uvm/uvm_complete_test.sv
```

The test finishes at time 100 with zero UVM errors and fatal reports.
For your own testbench, replace the sample file with `-f files.f` and
select a test with `+UVM_TESTNAME=my_test`. See the [UVM guide](docs/uvm-guide.md)
for library selection and file lists.

### Try VHDL and mixed-language simulation

Xezim accepts Verilog and SystemVerilog by default. Pass `--ena-vhd` on
each VHDL or mixed-language invocation. These examples run from the
repository root after the release build above.

```bash
./target/release/xezim --ena-vhd tests/vhdl/designs/nested_record_drivers.vhd
./target/release/xezim --ena-vhd tests/vhdl/mixed/mixed_packed_record_array.sv \
    tests/vhdl/mixed/mixed_packed_record_array.vhd
```

The first design reports `PASS` at 5 ns after one driver releases
the conflicting bits. The second prints the VHDL record array from
SystemVerilog, including `x` and `z` values. See the
[VHDL quick reference](docs/user-guide.md#vhdl-designs) for file lists,
language revisions and compiled designs.

## Performance

Whole-run wall-clock time on one machine (Intel Core i7-9800X, six logical
CPUs, Linux). The Xezim 0.11.8 figures were measured with a plain release
build and cold caches. Reference figures are from earlier verified runs on
the same machine in optimized mode, without debug visibility. Both SoC
checks passed, and the AXI4 UVM messages matched the stored reference run.

| Workload | Xezim | Reference simulator |
|---|---|---|
| XuanTie C906 SoC, CoreMark ×1 (295,294 cycles) | 96 s, 0.51 GiB peak | 82 s, 44 s of it simulating |
| XuanTie C910 dual-core SoC, memcpy ×200, cold start | 126 s, about 15 s of it compiling | 136 s, 97 s of it simulating |
| AXI4 AVIP, UVM base test | 7.7 s | 97 s, 51 s of it simulating |

AXI4 is the median of five runs; each SoC figure is one run. Host load affects
elapsed time, so these figures describe the measured workloads rather than a
controlled comparison. Compilation and elaboration account for only a small
part of these Xezim runs, making startup cost useful to consider separately
from simulation time.

To get the most out of a build, measure a
[profile-guided build](docs/building.md#profile-guided-build) trained on your
own workload and keep the
[warm design cache](docs/user-guide.md#warm-design-cache) on.
[Native compilation](docs/user-guide.md#native-compilation) pays on designs
with few, very hot blocks, so measure it on yours.

### Elaboration memory

Xezim 0.11.6 also shares net-initializer targets across child instances.
On the synthetic [#721 fixture](https://github.com/aionhw/xezim/issues/721#issuecomment-6863295230)
(32,768 instances, 32 initialized nets each), median peak RSS fell from
1,431 to 1,105 MiB (22.8%), and compile time from 8.40 to 7.89 seconds.
These are three alternating runs per build with tracing and caches disabled,
Rust 1.100, no LTO and 64 codegen units. The explicit-assignment control's
memory and time changed by less than 1%. This measures one allocation cost;
the original full-design OOM remains unverified. See
[diagnosing memory growth](docs/user-guide.md#diagnosing-memory-growth) to
investigate your own workload.

Xezim 0.11.7 shares or releases much more of the elaborated design. The
[release notes](NOTES.md) give each change with its own synthetic fixture;
for example, 4,000 module definitions beside 200 compilation-unit
declarations now peak at 107 MiB instead of 1,500 MiB, and 1,024 instances of
a module whose class has 128 constraint expressions at 44 MiB instead of
1,672 MiB.

## Conformance

- **sv-tests:** Xezim 0.11.0 passes 4,722 of 4,770 tests (99.0%) of the
  [sv-tests](https://github.com/chipsalliance/sv-tests) suite.
- **UVM:** the mbits-mirafra AVIP base tests for AXI4, APB, I3C, SPI and
  AXI4-Lite print the same UVM messages as a commercial reference simulator,
  and 32 of 35 UVM 1800.2-2017 example testbenches pass.
- **Regression suite:** the 0.11.8 default suite passes 9,906 tests, with
  three ignored. CI also runs two JIT smoke tests. Many expected results
  were checked against a reference simulator. See
  [CONTRIBUTING.md](CONTRIBUTING.md#test-suites).

## Documentation

| Guide | Contents |
|---|---|
| [Supported features](docs/features.md) | Language, UVM, coverage, debug and integration features in detail |
| [VHDL guide](docs/vhdl-guide.md) | VHDL-2008, selected VHDL-2019 features, design libraries and mixed-language simulation |
| [User guide](docs/user-guide.md) | Running simulations, saving transcripts, SystemVerilog examples, waveforms, checkpoints, caching and troubleshooting |
| [Command-line reference](docs/command-line.md) | Every option and environment variable, and the spellings of other simulators that Xezim accepts |
| [UVM guide](docs/uvm-guide.md) | Running UVM testbenches, supported features, UVM's DPI-C library |
| [DPI and VPI guide](docs/dpi-guide.md) | Loading C and C++ libraries, the VPI surface |
| [Coverage guide](docs/coverage-guide.md) | Functional, assertion and code coverage, `xezim_cov.json` |
| [UPF guide](docs/upf-guide.md) | IEEE 1801 power intent |
| [Debugging guide](docs/DEBUGGING.md) | Tracing, diagnosing hangs, comparing against another simulator |
| [Building from source](docs/building.md) | Requirements, profile-guided builds, working on xezim-core |
| [Release notes](NOTES.md) | Changes per release, verified workloads, compliance results |

## Support

Questions, bug reports and feature requests go to
[GitHub issues](https://github.com/aionhw/xezim/issues). A small
self-checking testcase gets a bug fixed fastest; see
[CONTRIBUTING.md](CONTRIBUTING.md) for what to include. Pull requests are
welcome.

## Background

Xezim explores whether modern tools and AI assistance can sharply reduce the
cost of building core EDA infrastructure such as a simulator: work that has
traditionally taken large teams many years. It was built incrementally, from
simple combinational logic up to SoCs and UVM environments, with every step
verified against the language standard and against a commercial reference
simulator. Longer term, the project looks at cloud-scale and distributed
multi-CPU simulation.

The project was previously developed under the name `sisvsim`.

## Contributors

Thank you to everyone who contributes code, tests and bug reports to Xezim
and xezim-core.

See [CONTRIBUTORS.md](CONTRIBUTORS.md) for what each person contributed, and
[CONTRIBUTING.md](CONTRIBUTING.md) to get involved.

## Acknowledgements

- The Icarus Verilog project, for its public test suite
- The [sv-tests](https://github.com/chipsalliance/sv-tests) project
- The Rust community and the open-source EDA projects Xezim builds on

## License

Xezim is free software, licensed under the [Apache License 2.0](LICENSE).
