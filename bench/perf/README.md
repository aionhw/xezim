# Event-driven benchmarks with a native reference

Seven small designs that each isolate one cost of an event-driven simulator,
from the bare cost of waking a process to a clocked RTL pipeline. Each prints
one `CHECKSUM` line with its event or cycle count, so results from different
simulators can be checked against each other and normalized per event.

| design | what one unit is | what it measures |
|---|---|---|
| `e1_empty_wake` | event | an `always @(t)` block whose only statement is the delayed NBA that re-arms it (`t <= #1 t + 1`): the per-event floor (wake, NBA, delayed queue) |
| `e2_int_block` | event | the same shape with about 200 integer operations per wake (add, multiply, shift, logic, compare, branch) on six `int` variables |
| `e3_real_block` | event | the real-valued counterpart: an exact update of a 3-state linear network, `$realtime`, `$exp` per mode, `$sqrt` for the next wake, re-armed by `wake <= #(h) gen` with a real `h` |
| `e4_delay_loop` | event | a free-running `always begin #(d); ... end` loop with a real delay, `$realtime` and `$exp` |
| `e5_nba_fanout` | cycle | one clocked process writing an NBA each cycle, read by eight `always @(v)` processes |
| `e6_clocked_rtl` | cycle | a plain digital pipeline (counters, an LFSR, an FSM with a combinational next-state block) on a non-overlapping two-phase clock, 1M cycles, four-state `logic` |
| `e7_resolved_net` | event | two continuous drivers on a real user-defined nettype with a summing resolution function (§6.6.7), swept; xezim only (Verilator has no nettypes) |

The work is fixed per design (override with `-DN=...` / `+define+N=...`);
each run is a fraction of a second to about two seconds on a current xezim
release build.

## Running

```bash
bench/perf/run.sh                                   # target/release/xezim and Verilator
bench/perf/run.sh -x base=<xezim A> -x new=<xezim B>  # several builds in one table
bench/perf/run.sh -d e1,e3 -r 5                     # pick designs, repetitions
bench/perf/run.sh --verilator none                  # xezim only
bench/perf/run.sh --profile                         # also save a --profile report per design
```

Results go to `bench/perf/results/results.md` and `results.json` (`-o DIR`
to change). The exit status is nonzero when a checksum fails or mismatches.

## Method

- **Setup is subtracted.** Every design honours `+bench_setup` by calling
  `$finish` at time 0. That run measures parse, elaboration and start-up;
  `sim = total - setup`, for wall time and for instructions retired.
- **Median of 3** (`-r`), after one discarded warm-up run per design and
  simulator, with the setup and full runs interleaved.
- **Per unit.** `sim` is divided by the `events=` or `cycles=` count from the
  CHECKSUM line, giving ns and instructions per event or per cycle.
- **Instructions retired** come from `/usr/bin/time -l` on macOS or
  `perf stat -e instructions:u` on Linux. They are the stable metric on a
  loaded machine; wall time is the one that matters.
- **Correctness.** The CHECKSUM line must be byte-identical across
  simulators. Real values are printed both in decimal and as
  `$realtobits` hex.
- **Verilator** is built with `--binary --timing -O3 -CFLAGS
  -ffp-contract=off`. The last flag stops the C++ compiler from fusing
  `a * b + c` into one rounding, which IEEE 1800 real arithmetic (and xezim)
  does not do; without it `e4_delay_loop` differs in the last bit. Its compile
  time is recorded separately and is not part of the timings.
- **Gap** = xezim ns per unit / Verilator ns per unit, and the same ratio for
  instructions.

## Attributing the time

`run.sh --profile` saves xezim's own `--profile` report (`[PROF]` counters,
the edge-block VM instruction count, `two_state_evals`, fallbacks) per design.
Those timers add a lot of overhead, so use them for counts and proportions.

`attribute.py` samples an uninstrumented run with the macOS `sample` profiler
and assigns each sample to an engine component (VM, two-state executor,
interpreter fallback, scheduler, NBA, delayed queue, combinational settle and
resolution):

```bash
bench/perf/attribute.py -x target/release/xezim -d e2 -N 3000000 --ns 1844
```

Pick `-N` so the run lasts longer than `--secs` (2 s) plus start-up.
