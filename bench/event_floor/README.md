# Event-floor micro-benchmarks

Five tiny designs that isolate the fixed cost of one process wake: the
scheduler, the delayed queue, the NBA region, sensitivity dispatch and the
process resume, with almost no work in the woken process itself.

| design | what wakes | wakes per N |
|---|---|---|
| `e1_nba_rearm` | an `always @(t)` re-armed by `t <= #1 ~t` | 1 |
| `e2_block_loop` | the same block, toggled by an `initial forever #1 t = ~t` loop | 2 |
| `e3_fanout8` | one clocked process writing `q` by NBA, eight `always @(q)` readers, a `#1` clock loop | 11 per two time units |
| `e4_queue1k` | 1000 blocks each re-armed by `t <= #1000 ~t` at its own phase (~1000 delayed NBAs pending) | 1 |
| `e5_nettype_sum` | a driver loop on one input of a real nettype resolved by summing two drivers, and one reader of the net | 2 |

`e5v_real_sum.sv` is the analog of `e5` for simulators without nettypes (a
plain `assign n = a + b`).

```bash
bench/event_floor/run.py                    # target/release/xezim
bench/event_floor/run.py -x <xezim> --only e1,e3 --reps 5
bench/event_floor/run.py --verilator        # also a Verilator build of each
```

`run.py` reports ns and instructions retired per wake, the median of
`--reps` runs, with the setup (the same run stopped at time 0, `-GN=0`)
subtracted. Instructions are the stable metric on a loaded machine. The
`eN ...` line each design prints must be identical between builds.
