# Timed-process benchmarks

Two single-process designs for compiled time reads, real math functions and
delayed nonblocking assignments (§20.3, §20.8.2, §9.4.5). Each prints one
result line; run them on two builds and compare wall time and instructions.

| design | shape |
|---|---|
| `t1_delay_loop.sv` | a free-running `always begin #(d); ... end` loop with a real delay, a `$realtime` read and `$exp`, 200000 passes |
| `t2_exact_update.sv` | an edge-triggered exact update of a 3-state linear network: `$realtime` guard and elapsed time, `$exp` per mode, `$sqrt` for the next wake, re-armed by `wake <= #(h) gen`, about 200000 wakes |

```bash
for f in bench/timed/t1_delay_loop.sv bench/timed/t2_exact_update.sv; do
  for i in 1 2 3; do /usr/bin/time -l ./target/release/xezim --simulate -s top "$f" --no-cache; done
done
```

On macOS `/usr/bin/time -l` prints "instructions retired"; on Linux use
`perf stat -e instructions`.
