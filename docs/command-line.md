# Command-line reference

`xezim <source files> [+plusargs] [options]` parses, elaborates and simulates
in one step. This page lists the options, the environment variables, and the
compile and simulate spellings of other simulators that xezim accepts. For
how to use them together, see the [user guide](user-guide.md).

* [Options](#options)
* [Environment variables](#environment-variables)
* [Command lines from other simulators](#command-lines-from-other-simulators)

## Options

| Option | Purpose |
|---|---|
| `-D<MACRO>[=val]` | Define a preprocessor macro |
| `-I<dir>` | Add an include directory |
| `-uvm`, `--uvm` | Add the UVM library that `XEZIM_UVM_DIR` names: its `src` directory goes on the include path and its `uvm_pkg.sv` becomes the first source file, unless the file list already has a `uvm_pkg.sv`. Works in every mode and inside `-f`/`-F` files. Without `-uvm` nothing is added. See the [UVM guide](uvm-guide.md#adding-the-uvm-library-with--uvm) |
| `--simulate` | Run the simulation (vs `--parse` / `--compile` / `--preprocess`) |
| `-s <module>`, `-top <module>` | Select a top-level module. Repeat for multiple roots (e.g. `-s hdl_top -s hvl_top`); each is a root of its own in `%m`, messages, `$root` paths and waveform scopes, as when several tops are found automatically. A bare module name that is not a file does the same (see [below](#command-lines-from-other-simulators)). `-s cfg` naming a configuration (`config cfg; … endconfig`, §33.4) elaborates its design statement's cells with its `instance`, `cell` and nested-configuration bindings and its `use #(…)` parameter values (§33.4.3). Every source file belongs to the library `work` (no library map, §33.3), so a configuration that names another library is an error and `liblist` changes nothing. A configuration that `-s` does not name is set aside with a warning |
| `--no-strict-top` | When an `-s` names no module, warn and find the tops automatically instead of exiting 1 |
| `--sv2017` | Parse with the IEEE 1800-2017 grammar instead of the default 1800-2023 |
| `--no-strict` (`--lenient`) | Accept some LRM-illegal constructs that are errors by default, among them a hierarchical name that does not resolve (§23.8), which is then left unchecked |
| `--ena-vhd` | Enable VHDL inputs, mixed designs, VHDL options and compiled VHDL artifacts. Off by default. |
| `--std=08`, `--std=19` | VHDL revision of the `.vhd`/`.vhdl` sources: VHDL-2008 (the default) or VHDL-2019 (also `2008`, `2019`). See the [VHDL guide](vhdl-guide.md#vhdl-2019) |
| `--work=<lib>` | VHDL design library the `.vhd`/`.vhdl` files that follow are analysed into (default `work`). Repeatable |
| `--ieee-asserts=<enable\|disable\|disable-at-0>` | VHDL assertions of the IEEE packages, as GHDL's option (default `enable`) |
| `--assert-level=<note\|warning\|error\|failure\|none>` | VHDL severity that stops the simulation, as GHDL's option (default `failure`) |
| `--dpi-lib <path>` | Load a DPI-C shared library (`.so`/`.dylib`/`.dll`). Repeatable. See the [DPI and VPI guide](dpi-guide.md) |
| `<file>.c`, `.cc`, `.cpp`, `.cxx`, `.c++`, `.C` | A DPI-C source, on the command line or in a `-f`/`-F` file. The C/C++ sources of a run are compiled with `$CC`/`$CXX` (else `clang`/`clang++`, else `cc`/`c++`), with xezim's `svdpi.h`, `vpi_user.h`, `sv_vpi_user.h` and `veriuser.h` on the include path, linked with any `.o`/`.a` files named the same way into one shared library, and loaded like `--dpi-lib`. The build is cached under `xezim/dpi` in `$XEZIM_CACHE_DIR`, `$XDG_CACHE_HOME` or `~/.cache` (else in a private `xezim-<uid>` in the temporary directory), keyed by the preprocessed sources and the commands, so an unchanged build is not recompiled; with `-LDFLAGS` the library is linked again every run. A `.so`/`.dylib`/`.dll` named among the files is loaded as `--dpi-lib`. See the [DPI and VPI guide](dpi-guide.md#c-and-c-sources-in-the-file-list) |
| `--vpi-lib <path>` (`-m`) | Load a VPI module and run its `vlog_startup_routines`. Repeatable. See the [DPI and VPI guide](dpi-guide.md) |
| `--vpi-net-drivers` | With `--compile -o`: keep each net driver's own value in the image, as a run with a DPI or VPI library does, so that a `vpi_put_value` deposit on a driven net made when the image runs holds until a driver's value changes (§38.34). An image compiled with a `--dpi-lib`, `--vpi-lib` or C file named has them already. Without them a deposit on a driven net is replaced when any input of a driver changes. Costs a signal and an assignment per net driver |
| `--vpi-start-sampled-defaults` | Make a value a VPI routine writes from `cbEndOfCompile` or `cbStartOfSimulation` (cocotb's `Immediate` write) the default sampled value of what it wrote (§16.5.1), as a declaration initializer is, so an assertion attempt at a time-0 clock edge and `$past` at the first clock tick read it. A part-select write sets the default of its own bits only. A write from the time-0 `cbReadWriteSynch` (cocotb's ordinary write and its `Clock`) lands in the time-0 slot and is never one. Without the flag, only the declaration initializer or the type's default is. Same as `XEZIM_VPI_START_SAMPLED_DEFAULTS=1` |
| `--sva-or-settle-early` | Settle a property `or` (§16.12.4) as soon as one operand holds vacuously while the other is still pending: a nonvacuous success if the pending operand's evaluation is already known to be nonvacuous (a sequence, or an implication whose antecedent has matched), else a vacuous success. Without the flag the attempt waits for the pending operand, whose later result decides the vacuity (§16.14.8), so an attempt whose pending operand never completes is never reported. Same as `XEZIM_SVA_OR_SETTLE_EARLY=1` |
| `--module-timescale [mods=]<unit>/<prec>` | Assign a timescale to modules with no explicit source-level one. Repeatable. See the [user guide](user-guide.md#module-timescale-extension) |
| `--dump-timescales` | Print every module's resolved timescale before the run (no source `$printtimescale` needed); modules with no `` `timescale `` are flagged |
| `--max-time <N>[fs\|ps\|ns\|us\|ms\|s]` | Stop simulation after `N` of simulated time (default `100ms`) — **nanoseconds** when no unit is given. The cap is resolved to whole nanoseconds (a sub-ns value rounds to the nearest one; below half a nanosecond is rejected) and then converted to the design's tick, so the same `--max-time` covers the same simulated time whatever the precision. `--max-time none` (or a bare `0`) lifts the cap: the run goes until `$finish` or no events remain, like `-do "run -all"` (both stop at 9,000 s of simulated time, which leaves headroom in the tick count at a 1 fs precision); zero with a unit (`0ns`) is still an error |
| `-V`, `--version`, `-version` | Print the version, the git revision and the tag, then exit 0 |
| `--save-at <time>[,<file>]` | Save a checkpoint at the end of the last time slot at or before `<time>` (`<n>[fs\|ps\|ns\|us\|ms\|s]`, **nanoseconds** when no unit is given) into `<file>` (default `xezim.ckpt`); repeatable, and the run continues. See the [user guide](user-guide.md#checkpoints) |
| `--restore <file>` | Start from a checkpoint (`--save-at`, `$save`) of the same design written by the same xezim build |
| `+trace`, `+<plusarg>` | Passed through to `$value$plusargs` / `$test$plusargs` |
| `+seed=<n>` | Seed the RNG for a reproducible run (same seed ⇒ byte-identical output; affects e.g. the number of packets a random UVM test collects). The run prints `[xezim] seed: <n>` on stdout, so the output and the `-l` log name the seed; `+seed=random` prints `[xezim] random seed: <n> (replay with +seed=<n>)`. With several seeds, the last one counts |
| `--sdf <file>` `--sdf-{min,typ,max}` | Annotate SDF delays (IOPATH/INTERCONNECT) and TIMINGCHECK limits |
| `--upf <file>`, `--upf-top <instance>` | Apply IEEE 1801 power intent. See the [UPF guide](upf-guide.md) |
| `--sim-debug` | Print `[DEBUG]` / `[OPT]` diagnostics (`--sim_debug` still accepted); implies `--verbose`'s engine lines |
| `--verbose` | Show per-file compile progress, the design summary for `--compile`, phase timings, engine counters and cache diagnostics. Parse and compile modes also show the version and Git revision. Simulation prints those two lines by default. Equivalent to `XEZIM_VERBOSE=1`. |
| `--dump-files-list` | Print the fully resolved file list after `-f` expansion, then exit — confirms *which* sources a build actually reads |
| `--dump-merged-sv <file>` | Write the sources as one preprocessed, self-contained `.sv`. With `-s <top>`, keeps only the files that top needs. See the [user guide](user-guide.md#reducing-a-multi-file-build) |
| `-o <file>` | With `--compile`, write the elaborated design to a compiled artifact; `xezim <file>` runs it. DPI C/C++ sources named among the files are not part of it: name them again when running it (`xezim design.xzc add.c`); `--compile` warns when it leaves them out |
| `--artifact-compression <none\|1-22>` | Compression level for the `-o` compiled artifact (`none` writes it raw) |
| `--cache-dir <dir>` | Select the automatic elaborated-design cache directory |
| `--no-cache` | Disable the automatic elaborated-design cache |
| `-l`, `--log <file>` | Redirect all stdout/stderr — including DPI/VPI C output — to a log file |
| `--tee <file>` | Copy stdout/stderr, including DPI/VPI C output, to a log file while retaining each stream on the console |
| `-v <file>` | Library file: modules compiled only to resolve unresolved instantiations. A library file is preprocessed with the command-line defines (`+define+`, `-D`) only: no macro of a source file or of another library file reaches it, as in the reference simulator (§22.5.1, §3.12.1). Bytes that are not UTF-8 (a Latin-1 comment) are replaced, not a reason to drop the file |
| `-y <dir>` | Library directory: `<module>.<ext>` loaded on demand, preprocessed like a `-v` file |
| `--carry-src-macros` | A `-v`/`-y` library file also starts from the macros the source files left defined |
| `--carry-lib-macros` | As `--carry-src-macros`, and the macros a library file defines (itself or through an `` `include ``) stay defined for the library files read after it: `-v` files in command-line order, `-y` files in the order their modules are resolved. With both switches, this one applies |
| `+libext+<ext>+…` | Extension list for `-y` search (replaces the default `.v`/`.sv`/`.V`) |
| `+nospecify` | Suppress specify-block path delays and timing checks — zero-delay gate simulation (`-nospecify` also accepted) |
| `+notimingcheck` | Disable the specify-block timing checks (`$setup`, `$hold`, `$width`, …; also `+notimingchecks`/`-notimingchecks`). A violation otherwise prints one `** Error:` line (counted by `--error-exit`) and toggles the check's notifier |
| `+no_notifier` / `+no_tchk_msg` | Report timing violations without toggling notifiers / toggle notifiers without reporting |
| `+delay_mode_zero` / `+delay_mode_unit`, `+mindelays` / `+typdelays` / `+maxdelays` | Gate-level delay modes and min/typ/max selection. A delay mode option overrides the `` `delay_mode_zero `` and `` `delay_mode_unit `` directives of the source |
| `+pathpulse` | Apply the `PATHPULSE$` reject and error limits of specify blocks (§30.7.1). Without it a path output rejects every pulse narrower than the path delay, as in the reference simulator. SDF `PATHPULSE` and `PATHPULSEPERCENT` limits apply without it. |
| `-vcd [dumpon]` | Enable source-driven VCD dumping, like `--wave`; the optional compatibility token `dumpon` is consumed |
| `--wave` | Compile the model with waveform support, enabling `$dumpfile`/`$dumpvars` (off by default; `--fst`/`--xtrace` imply it) |
| `--control <socket>` | Listen on a Unix socket and wait for one client before time 0. The simulation then stops at the end of a time slot to take line commands: `run <ticks>` (stop again at the end of the last slot at or before now + ticks), `run -all`, `time`, `examine <hierarchical name>` (answers `value <name> <bits>`), `quit` (detach). It answers `paused <ticks>` at each stop and `finished <ticks>` at the end. Times are simulation ticks, the units of the FST dump; the dump is flushed at each stop. Unix only. Use a new path in a directory you control. Used by `xezim-wave --interactive` |
| `--gui` | Run the design and show its waveforms live in the `xezim-wave` viewer (built separately from `xezim-wave/`, found next to `xezim` or on `PATH`). Takes the usual arguments; do not combine with `--fst` |
| `--fst <file>` | Emit an FST (GTKWave binary) waveform dump |
| `--fst-scope <hier>` | Restrict the FST dump to signals under `<hier>` (repeatable). `LEVEL:<hier>` limits the depth: `1:top.u1` dumps only `top.u1`'s own signals, `2:top.u1` one level of children too, and `0:` or no prefix every level (§21.7.1.4) |
| `-fst_scope_file <file>` (also `--fst-scope-file`, `=` form) | FST scopes from a file, each optionally `LEVEL:SCOPE`: one or more per line, separated by spaces or commas, with `#` or `//` comments. Each adds a `--fst-scope`. Works in `-f`/`-F` files, where a relative path resolves as given, else next to the args file |
| `--fst-repack[=N]` | gzip-wrap the finished FST dump on a clean close, as GTKWave's repack-on-close does (deflate level `N`, 1..9, default 6). About 1.5x smaller on top of the per-block LZ4; readers inflate it on open. A run that dies before the close leaves the unwrapped, crash-safe dump |
| `-xezim_env <file>` (also `--xezim-env`, `=` form) | Set `XEZIM_*` variables from a file before xezim reads any of them: `NAME=value`, `export NAME=value`, `setenv NAME value`, `NAME value`, `unsetenv NAME`; `#`/`//` comments, quoted values. Values override the shell; several files apply in order. Command line only (an args file is read too late) |
| `--xtrace <file>` | Emit an XTrace v1.0 dump (`.zst`/`.zstd` ⇒ zstd-compressed) |
| `--xtrace-scope <hier>` | Restrict the XTrace dump to signals under `<hier>` (repeatable) |
| `--wave-suppress <entry>` | Exclude signals from the VCD, FST and XTrace dumps (repeatable, `=` form). A bare name is a module definition and excludes every instance of it at any depth (`--wave-suppress mem_bank`). A dotted name is one hierarchical path, top-module name optional: an instance and everything below it, an instance array or generate loop, or a variable with its array elements (`--wave-suppress tb_top.u_blk.u_bank0`). A bare name that is not a module is a path below the top module. An `--fst-scope`, `--xtrace-scope` or `$dumpvars` argument naming an excluded scope dumps what it names |
| `--wave-suppress-module <name>` | Like `--wave-suppress`, but reads `<name>` as a module definition even when an instance carries the same name (repeatable, `=` form) |
| `-wave_suppress_file <file>` (also `--wave-suppress-file`, `=` form) | Exclusions from a file, one or more per line, separated by spaces or commas, with `#` or `//` comments. Each adds a `--wave-suppress`. Works in `-f`/`-F` files, where a relative path resolves as given, else next to the args file |
| `--relax-implicit-static` | Accept `int x = ...;` inside a static task/function (§6.21) with a warning instead of an error — for third-party sources you cannot edit |
| `--relax-driver-conflicts` | Report a variable with conflicting drivers — two continuous assigns, a continuous assign plus procedural writes, or an `always_comb`/`always_latch`/`always_ff` variable also written by another process (§6.5, §9.2.2) — as a warning instead of an error, so existing designs (e.g. an `initial` block that initializes an `always_ff` register) still run |
| `--relax-format-zero-pad` | Zero-pad a leading-zero decimal field width (`%02d` of 0 is `00`, as in C and in UVM env naming such as `master_agent[00]`) instead of the §21.2.1.3 space-pad (` 0`). Works in `-f`/`-F` files too |
| `--relax-duplicate-decls` | Ignore a second declaration of a name in a task, function, class method or `begin`/`fork` block, keeping the first's type and initializer (§3.13), with a warning, and do not report one in a module, package, class or other scope — for sources written against tools that accept it |
| `--relax-enum-no-base` | Read `enum [N:0] {...}`, a packed dimension with no base type, as `enum bit [N:0]` (§6.19), with a warning — for sources written against tools that accept it |
| `--relax-static-const` | Read `static const` / `automatic const` in a task, function or block as `const static` (§6.20.6), with a warning — for sources written against tools that accept it |
| `--relax-tagged-member` | Downgrade the run-time tag-mismatch error when a tagged-union member is read or dot-written out of tag (IEEE 1800-2023 §7.3.2, §11.9) to a warning, so the write takes effect and the run continues — reference tools report the same error as suppressible rather than aborting. Same as `XEZIM_RELAX_TAGGED_MEMBER=1` |
| `--relax-event-this` | Read `@this.ev` without parentheses as `@(this.ev)` (§9.4.2), with a warning — for sources written against tools that accept it |
| `--relax-casex-inside` | Read `casex (e) inside` and `casez (e) inside` as `case (e) inside` (§12.5.4), with a warning — for sources written against tools that accept it |
| `--relax-macro-space` | Read white space between a backtick and a macro or directive name (`` ` NAME ``) as none (§22.5.1), with a warning — for sources written against tools that accept it |
| `--relax-nul-bytes` | Read a NUL byte in the source as white space (§5.3), with a warning — for sources written against tools that accept it |
| `--relax-cross-hier-item` | Accept a hierarchical reference as a cross item (`cross vif.mode, cp;`) and in `binsof(hier)` in a cross bin select (§19.6.1), with an implicit coverpoint (§19.6), with a warning — for sources written against tools that accept it |
| `--relax-use-before-decl` | Accept a reference to module data before its declaration (§6.5), including in call arguments, with a warning naming the module and data, and a class or type used before its declaration (§6.18) |
| `--verilog-2005-initializers` | Treat module variable declaration assignments in `.v` inputs as time-zero procedures (IEEE 1364-2005 §6.2.1). Without this flag, variable declaration initialization uses SystemVerilog semantics. |
| `--time0-arm-all-roots-first` | With several top-level modules, arm the `always` blocks that start with an event control and no `iff` guard (`always @(e) ...`) in every top before the other time-0 processes of any top, so one top's `always @(e)` sees an `initial` block in another top that writes `e` at time 0. Without the flag each top starts as one block, in elaboration order, and arms its own event-headed `always` blocks before its own other processes only. The LRM leaves this order unspecified (§4.7, §9.2). Same as `XEZIM_TIME0_ARM_ALL_ROOTS_FIRST=1` |
| `--always-rerun-late-inputs` | Run a level-sensitive `always` block that reads a variable and then overwrites it (`always @(*) begin d = sel ? in : q; q = aq; end`) a second time when the source of the overwritten variable changed two or more logic levels before another of its inputs in the same settle, so the second run reads the new value, as an event-driven simulator that runs the block for each input change does. A block keeps its single run when the new value, a condition, a case selector or an index depends on something it writes. Without the flag the block runs once, after its inputs have settled. The LRM leaves this order unspecified (§4.7, §9.2.2). Same as `XEZIM_ALWAYS_RERUN_LATE_INPUTS=1` |
| `--late-zero-delays` | Update the target of a continuous assignment, net declaration or primitive with an explicit zero delay (`assign #0 y = x;`, `assign #(0, 0) y = x;`, or `assign #(d) y = x;` while `d` is 0) late in the Active region: after the events already queued there, and before `#0` waits and nonblocking assignments. A flop clocked by a zero-delay copy of a clock then samples what the blocks on the clock itself have just written, which models of clock distribution rely on. Each hop of a chain of zero delays is a round of its own; a loop of them stops at `--settle-limit` with its warning. Without the flag such an assignment updates at once, as one without a delay does. The LRM leaves this order unspecified (§4.7, §10.3.3). Same as `XEZIM_LATE_ZERO_DELAYS=1` |
| `--keywords <ver>` | Keyword set outside `` `begin_keywords `` regions (§22.14): `1364-1995`, `1364-2001`, `1364-2005`, `1800-2005` … `1800-2023`, each also with `-noconfig`; an explicit region still wins, and an explicit `--keywords` wins over the per-extension language mode below and over `-sv` (but not over `--v2001`) |
| `--no-config-keywords` | Read the ten configuration keywords (`instance`, `cell`, `use`, `library`, …) as names outside `` `begin_keywords `` regions |
| `-sv`, `--sv` | Read every file as SystemVerilog. By default the file name picks the language mode: a `.v`/`.vh` file uses the Verilog-2005 keyword set (§22.14), so a name SystemVerilog later reserved (`int`, `logic`, `bit`, …) is an ordinary identifier there, and a `.sv`/`.svh` file is SystemVerilog; a mixed list works per file, `-v`/`-y` library files included. An `` `include ``d file takes its includer's mode, and a `` `begin_keywords `` region still wins. Only the keyword set changes, so a SystemVerilog construct in a `.v` file is a parse error until `-sv` is passed. An explicit `--keywords`/`XEZIM_KEYWORDS` choice wins over `-sv`: `-sv` only lifts the `.v` default |
| `--v2001` (also `-v2001`, `--verilog-2001`, `-vlog01compat`) | Read every file with the Verilog-2001 keyword set, `.sv` files included. The last of `-sv`/`--v2001` given wins, on the command line or in an args file; `--v2001` also wins over an explicit `--keywords` |
| `--error-exit` | Exit nonzero if any `$error` was reported (`$fatal` always does) |
| `--compat` | Other simulators' defaults in one flag, for flows written for them: no time cap (an explicit `--max-time` or a `-do` run time still sets the length), `--relax-implicit-static`, `--relax-driver-conflicts` and `--error-exit`. Works in `-f`/`-F` files too. Same as `XEZIM_COMPAT=1`. See [below](#other-simulators-defaults---compat) |
| `--code-coverage[=<kinds>]` | Collect code coverage: `stmt`, `branch`, `toggle`, `condition`, `expression` (comma-separated) or `all` (the default). Results go to `xezim_cov.json` next to the functional coverage; `--verbose` adds a per-instance summary. See the [coverage guide](coverage-guide.md#code-coverage) |
| `--code-coverage-scope=<path>[,<path>...]` | Only cover these instance subtrees (`tb.dut`) and packages (repeatable) |
| `--profile` | Print the `[PROF]` end-of-run profile report (edge-block, settle and timing counters) together with the `--verbose` engine lines. Same as `XEZIM_PROFILE_REPORT=1`. Adds overhead |
| `--show-env-avail` | List every `XEZIM_*` environment variable with a one-line description, then exit |

## Environment variables

Selected variables; `xezim --show-env-avail` lists them all. Off by default
unless noted.

| Variable | Effect |
|---|---|
| `XEZIM_EVENT_EDGE=0` | On by default: clocked flop fires whose data inputs have not changed are skipped (1.13–1.30× wall on the C910/C906 benchmarks). `0` turns it off |
| `XEZIM_PACKED_MEM=0` | On by default: large integral memories (elements up to 64 bits, arrays of more than 100,000 cells) live in a packed arena. `0` turns it off |
| `XEZIM_CLASS_GC=0` | On by default: class objects that no handle reaches are reclaimed, with their owned storage, at a time advance once 20,000 objects (or the previous live count, or half the objects ever allocated, if larger) have been allocated since the last collection, and never while a DPI task is suspended (its C stack cannot be traced). `0` turns it off; `stress` collects at every time advance that allocated an object |
| `XEZIM_COMPILE_METHODS=1` | On by default (see `XEZIM_METHOD_TIER`): compile class methods, wait-free class tasks and package or module functions to bytecode and execute them. `0` forces the AST interpreter |
| `XEZIM_METHOD_TIER=N` | Attempt bytecode compilation of eligible methods and functions after N calls (default 32). Set `0` to try on the first call. Setting N explicitly also lets measured loop iterations in eligible wait-free methods trigger compilation on the next call. See [comparing method execution](DEBUGGING.md#comparing-method-execution). |
| `XEZIM_FAST_CALLS=1` | On by default: direct VM-to-VM dispatch of compiled methods without re-entering the interpreter's formal binding loop. `0` disables it |
| `XEZIM_METHOD_CACHE=<dir>` | Persistent compiled-method cache directory across runs. `1` uses `~/.cache/xezim/method-cache`; unset (default) disables it. Corrupt entries transparently trigger recompilation |
| `XEZIM_METHOD_PROFILE=1` | In-process sampling profiler for class methods. When `1`, prints AST-vs-bytecode execution-time histograms on simulation completion (default off) |
| `XEZIM_FALLBACK_SITES=1` | Log each construct handed to the AST interpreter: the reason, source byte span and scope of the compile-fail / plan-decline site (default off) |
| `XEZIM_GROWTH_TRACE=<ticks>` | Every `<ticks>` of simulated time, print to stderr the heap size, live objects, collections, process contexts and waiter-table sizes, to find what grows over a long run (default off) |
| `XEZIM_DEPOSIT_STICKY=1` | A VPI deposit on an `inout` port outlives later driver updates: the bits the design leaves tri-stated keep the deposited level, and a bit it drives to `0`/`1` wins. Off (default) keeps §38.34, where any driver change ends the deposit. A testbench that models a board pin by depositing on a top-level pad (`dut.pad = 0`) needs this to survive the design driving the other bits of the same vector; `vpiReleaseFlag` still ends it |
| `XEZIM_JIT=1` | Compile bytecode blocks to machine code in-process (needs a `--features jit` build). A block compiles once it has run `XEZIM_JIT_HOT` times, at the end of that time slot |
| `XEZIM_JIT_HOT=<n>` | With `XEZIM_JIT=1`: the wakes (or combinational evaluations) a block runs on the bytecode VM before it is compiled (default 64). `0` compiles every eligible block at elaboration, as `XEZIM_JIT_EAGER=1` does |
| `XEZIM_JIT_EAGER=1` | With `XEZIM_JIT=1`: compile every eligible block at elaboration, so each runs native code from its first wake (the behaviour before on-demand compilation; tests and benchmarks of native code use it). The AOT backend (`XEZIM_AOT=1`) always does |
| `XEZIM_AOT=1` | Compile eligible blocks to native code via generated Rust + `rustc` instead of cranelift. **Requires `XEZIM_JIT=1` as well** — on its own it is a no-op. Needs `--features jit`. See the [user guide](user-guide.md#native-compilation) |
| `XEZIM_AOT_OPT=0..3` | `rustc` optimization level for the generated crate (default 2) |
| `XEZIM_PROC_FSM=1` | Compile blocking `always` bodies into bytecode state machines with wait instructions |
| `XEZIM_NO_NATIVE_CACHE=1` | Disable the persistent native-library cache (`~/.cache/xezim/native`) |
| `XEZIM_REGIONS=1` | Fuse dependency-connected compiled combinational entries into region blocks (experimental; currently net-negative on the benchmark set) |
| `XEZIM_STUCK_CLOCK=1` | Flag a process parked on a clock/reset that never changes while the design keeps churning edges (`abort` variant for CI) |
| `XEZIM_INIT_REG=0\|random` | Give registers (the flops of compiled clocked blocks) a defined value at time 0 instead of x: `0`, or `random`, a per-register pattern that changes with the run's seed (`+seed=<n>`, `-sv_seed <n>`; no seed and seed 1 give the same pattern), for reset-bug hunting |
| `XEZIM_INIT_ZERO=1` | Coerce X-initialized signals/arrays to 0 (required for some C910/C906 workloads, e.g. CoreMark) |
| `XEZIM_FST_FLUSH_SECS=N` | `--fst`: write the in-memory value-change block to the file at least every N wall seconds (default 2; fractions allowed; `0` flushes only when the block reaches 64 MB). The first block is written as soon as the run starts. A run that is killed at any moment (`kill -9`, out of memory, a second Ctrl-C) keeps everything up to the last flush, and the file stays readable: each block reaches the file whole or not at all |
| `XEZIM_PROGRESS=N` | Emit a `[PROGRESS]` line every N wall-seconds (sim_time, iters, edges_fired, nba_q) |
| `XEZIM_CACHE_DIR=<dir>` | Override the elaborated-design cache directory |
| `XEZIM_NO_CACHE=1` | Disable the automatic elaborated-design cache |
| `XEZIM_COMPILE_PHASES=1` | Report detailed simulator compilation phase timings |
| `XEZIM_ALLOW_IMPLICIT_STATIC=1` | Same as `--relax-implicit-static` |
| `XEZIM_RELAX_DRIVER_CONFLICTS=1` | Same as `--relax-driver-conflicts` |
| `XEZIM_COMPAT=1` | Same as `--compat` |
| `XEZIM_RELAX_FORMAT_ZERO_PAD=1` | Same as `--relax-format-zero-pad` |
| `XEZIM_RELAX_DUPLICATE_DECLS=1` | Same as `--relax-duplicate-decls` |
| `XEZIM_RELAX_ENUM_NO_BASE=1` | Same as `--relax-enum-no-base` |
| `XEZIM_RELAX_STATIC_CONST=1` | Same as `--relax-static-const` |
| `XEZIM_RELAX_TAGGED_MEMBER=1` | Same as `--relax-tagged-member` |
| `XEZIM_RELAX_EVENT_THIS=1` | Same as `--relax-event-this` |
| `XEZIM_RELAX_CASEX_INSIDE=1` | Same as `--relax-casex-inside` |
| `XEZIM_RELAX_MACRO_SPACE=1` | Same as `--relax-macro-space` |
| `XEZIM_RELAX_NUL_BYTES=1` | Same as `--relax-nul-bytes` |
| `XEZIM_RELAX_CROSS_HIER_ITEM=1` | Same as `--relax-cross-hier-item` |
| `XEZIM_RELAX_USE_BEFORE_DECL=1` | Same as `--relax-use-before-decl` |
| `XEZIM_KEYWORDS=<ver>` | Same as `--keywords <ver>` |
| `XEZIM_NO_CONFIG_KEYWORDS=1` | Same as `--no-config-keywords` |
| `XEZIM_VPI_START_SAMPLED_DEFAULTS=1` | Same as `--vpi-start-sampled-defaults` |
| `XEZIM_SVA_OR_SETTLE_EARLY=1` | Same as `--sva-or-settle-early` |
| `XEZIM_TIME0_ARM_ALL_ROOTS_FIRST=1` | Same as `--time0-arm-all-roots-first` |
| `XEZIM_ALWAYS_RERUN_LATE_INPUTS=1` | Same as `--always-rerun-late-inputs` |
| `XEZIM_LATE_ZERO_DELAYS=1` | Same as `--late-zero-delays` |
| `XEZIM_PROFILE_REPORT=1` | Same as `--profile` |
| `XEZIM_VERBOSE=1` | Same as `--verbose` (for scripts that grep `[PHASE]`/`[PROF]` lines without adding a flag) |
| `XEZIM_CODE_COVERAGE=<kinds>` | Same as `--code-coverage=<kinds>`; the flag wins |
| `XEZIM_COV_DB=<path>` | Write the coverage results somewhere other than `xezim_cov.json` |
| `XEZIM_MAX_INST_DEPTH=N` | Instantiation-depth cap (default 200) — turns unbounded recursive instantiation into a clean error instead of memory exhaustion |
| `XEZIM_MAX_PACKED_WIDTH=N` | Widest live packed declaration, in bits (default 16,777,216, at most 134,217,728), also inside parameterized instances; elaboration reports a live declaration wider than the limit |
| `XEZIM_STALL_LIMIT=N` | Stall guard: the zero-delay activations of one process, and the nested calls of tasks that do not wait, after which the run is stopped as a zero-delay loop. Unset, the activation count trips only after a window that changes no state, and the nesting count at 100,000; `0` turns both off |
| `XEZIM_WAITER_INDEX=0` | On by default: a process parked on an event control over signals, or plain expressions of them, is examined only when one of those signals is written; clocking events, variable-index array cells, memory cells and terms with a function call are examined at every pass. `0` examines every parked waiter at each pass, as before 0.11.7 (results are the same) |
| `XEZIM_STACK_MB=N` | Stack size of the simulation worker thread (default 1024; `0` runs on the main thread); if creation fails, the CLI retries smaller stacks (1024, 512, 256, 128, 64 MiB, below the requested size), then the current thread, and warns with the selected stack and remedy. |
| `XEZIM_UVM_DIR=<dir>` | The UVM library `-uvm` adds: a `src` directory, a release root holding `src/`, or a checkout holding several releases (`1.1d`, `1.2`, `1800.2-2017`, `1800.2-2020`) |
| `XEZIM_UVM_VERSION=<release>` | With a multi-release `XEZIM_UVM_DIR`, the release subdirectory to use (default: the newest present) |
| `XEZIM_VALUE_TRACE=<substr>[,...]` | Print every committed change of signals whose hierarchical name contains a pattern: time, name, old→new value, dispatch phase, writing process origin (file:line). NBA commits are labeled `nba` |
| `XEZIM_VALUE_TRACE_LIMIT=N` | Cap value-trace output lines (default 20000) |

## Command lines from other simulators

One xezim invocation accepts the usual compile and simulate spellings of
commercial simulators, so a flow's existing arguments can be pasted into a
single command. Libraries are not persistent — every run compiles its
sources — so the library options are accepted and ignored:

```bash
xezim -sv +define+UVM_NO_DPI+DEPTH=4 +incdir+tb+rtl -F files.f -work work \
      -c -quiet -lib work hdl_top hvl_top +UVM_TESTNAME=my_test \
      -sv_seed 42 -gDEPTH=8 -l run.log -do "run -all; quit -f"
```

| Spelling | Behaviour in xezim |
|---|---|
| `<top> …`, `work.<top>` | A bare design-unit name that is not an existing file names a top module, same as `-s <top>`. Several give several tops. `<lib>.<top>` works for `work` and libraries named by an earlier `-work`/`-L`/`-lib` |
| `+define+A+B=1`, `+incdir+d1+d2` | Several macros / directories in one flag |
| `-define <A>[=<val>]`, `-incdir <dir>` | Same as `-D`, `-I` |
| `-f <file>`, `-file <file>` | Args file; relative file names resolve as given, else against the args file's directory |
| `-F <file>` | Same as `-f`, except that `+incdir+` directories inside it resolve against the args file's directory first, so `+incdir+.` names the file's own directory |
| `-do "<cmds>"`, `-do <file>` | A subset of the command language: `run -all` (until `$finish` or no events remain), `run <n><unit>` (`fs`…`sec`; several `run`s add up; the run ends at that time, which `final` blocks and the closing line report), `quit`/`exit` (`-f`, `-force`), `do <file>`, separated by `;` or newlines, `#` comments. `log`, `add wave`, `coverage save` and `coverage report` are accepted with one warning each and do nothing. Any other command is an error. A script that quits before any `run` only elaborates. `--max-time` stays a hard cap |
| `-gNAME=VAL` | Sets the default of parameter `NAME` in every module, interface or program that declares it overridable (a `string` parameter takes an unquoted value as text); a value given at an instantiation or by `defparam` still wins. Parameters in generate blocks, and body `parameter`s of a module that has a parameter port list, are local and not reached. `-g/<top>/NAME=VAL` limits it to module `<top>`; deeper paths are ignored with a warning. A name no module declares is warned about and ignored |
| `-GNAME=VAL` | Like `-g`, and it also replaces values given at instantiations and by `defparam` |
| `-sv_seed <n>`, `-sv_seed random` (also `-svseed`, `-seed`, and the `=` forms such as `-sv_seed=<n>`) | Set the same RNG seed as `+seed=<n>` / `+seed=random` without adding an HDL plusarg. Accepted on the command line and in args files |
| `-sv_lib <name>`, `-sv_root <dir>` | Load `<dir>/<name>.so` as a DPI library (`--dpi-lib`) |
| `-CFLAGS "<args>"`, `-LDFLAGS "<args>"` (also `-ccflags`, `-ldflags`) | Extra arguments, split on white space, for compiling and for linking the DPI C/C++ sources named among the files. Repeatable; they come after xezim's own (`-fPIC -O2 -I<headers>`), so `-CFLAGS "-O0 -g"` wins |
| `-timescale <u>/<p>` | Default timescale for design elements without one (`--module-timescale`) |
| `-override_timescale <u>/<p>` (also `--override-timescale`, `=` form) | One timescale for every design element, package and compilation unit: every `` `timescale `` directive, `timeunit`/`timeprecision` declaration and `--module-timescale` is ignored. Bare delays count in `<u>`; literals with a unit (`#3ns`) keep their absolute value |
| `-l <file>`, `-logfile <file>` | xezim's `-l`: all output goes to the file, none to the terminal |
| `-c` | xezim's args-file flag when a file (or a path) follows; otherwise the batch-mode switch, accepted |
| `-v <file>`, `-y <dir>`, `+libext+` | Library file / directory |
| `+notimingchecks` | Disable timing checks |
| `-sv12compat`, `-sv17compat` | Same as `--sv2017`. `-sv05compat`/`-sv09compat` do the same with a warning |
| `-work`, `-L`, `-Lf`, `-lib <lib>` | Ignored, with one warning |
| `+cover`, `+cover=<letters>`, `-coverage` | Code coverage (`--code-coverage`): `s`, `b`, `t`, `c`, `e` and `f` select statement, branch, toggle, condition, expression and FSM coverage; the bare forms select every kind. Other letters (`x`) are ignored with one warning |
| `-coverage <types>` | Code coverage of the types listed: `all` (or `A`), or `B` (block: statement and branch), `T` (toggle), `U` (functional: covergroups and assertions, always collected), `E` (expression) and `F` (FSM state and transition) joined by `:`, in either case. The value is taken only when it is such a list and not a file; a `+cover=<letters>` wins |
| `-covworkdir <dir>`, `-covscope <name>`, `-covtest <name>` | The results file goes in `<dir>/<scope>/<test>/xezim_cov.json` (defaults `cov_work`, `scope`, `test`), created if missing, instead of `./xezim_cov.json`. `XEZIM_COV_DB` still wins |
| `-sv` | Read every file as SystemVerilog, `.v` files included (see `--sv` above; a `.v` file otherwise uses the Verilog-2005 keyword set). `-v2001`/`-vlog01compat` do the reverse |
| `-mfcu`, `-quiet`, `-64`, `-32`, `-batch`, `-nologo`, `+acc[=…]`, `-<step>args=…` (arguments for a separate optimization step), `-suppress <ids>`, `-nowarn <ids>`, `-access <spec>`, `+access+…`, `-licqueue`, `-R`, `-errormax <n>`, `-covoverwrite`, `+fcover`, `-sva`, `-assertdebug` | Accepted, no effect: all files share one compilation unit, every object stays visible, assertions and covergroups are always evaluated, every run compiles its sources and replaces its results file, and no run stops on an error count |
| `-sfcu`, `-t <res>`, `-wlf <file>` | Accepted with a warning: xezim always uses one compilation unit and the finest precision declared in the design, and does not write that waveform file (`--fst` / `--wave` dump waveforms) |

Where a spelling means something else in xezim, xezim's meaning is kept:
`-l` redirects rather than copies the transcript; `-c <file>` reads an args
file. The glued forms `-s<top>`, `-l<file>` and `-f<file>` lose to the
spellings above (`-sv`, `-sv_seed`, `-svseed`, `-seed`, `-suppress`,
`-lib`, `-logfile`, `-file`); use `-s <top>` / `-l <file>` / `-f <file>` with a space for such
names.

### Other simulators' defaults: `--compat`

The spellings above change how a command line is read, not how the design
runs. A few of xezim's defaults are stricter than flows written for other
simulators expect: those simulators run until `$finish`, accept the two
checks below or let the flow suppress them, and such a flow fails a run that
reported an error. `--compat` (or `XEZIM_COMPAT=1`) switches all four, so a
wrapper that stands in for another simulator's command needs one flag:

| xezim default | With `--compat` | Alone |
|---|---|---|
| The run stops at 100 ms of simulated time | No cap: the run goes until `$finish` or no events remain. An explicit `--max-time`, or a `-do` script's `run <time>`, still sets the length | `-do "run -all"` |
| An initializer on an implicitly static variable of a static task or function is an error (§6.21) | A warning | `--relax-implicit-static` |
| A variable with conflicting drivers is an error (§6.5, §9.2.2) | A warning | `--relax-driver-conflicts` |
| The exit status is 0 after `$error` | 1, so a flow that judges a run by its exit status sees the error (the run still carries on, §20.10) | `--error-exit` |
