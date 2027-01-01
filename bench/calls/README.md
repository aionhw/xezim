# Call benchmarks

Designs whose time goes into subroutine calls rather than into the blocks
that make them. Each prints one result line; run it on two builds and
compare wall time and instructions.

| design | shape |
|---|---|
| `c1_module_helper.sv` | a testbench crossing into a model through module-scope helper functions: per sample edge, three helpers of the testbench's instance each call a helper of a child instance (`core.apply(...)`), which records the crossing in its instance's ring buffer, counters and flags; 200000 edges, 600000 crossings |
| `c2_array_args.sv` | a numeric package routine over arrays: an automatic function takes a nested dynamic array by value, an output array and a `ref` nested array, allocates a local matrix with `new[]` and rotates it to diagonal form; a second steps an `inout` vector through the result; 2000 calls of each |

```bash
for i in 1 2 3; do
  /usr/bin/time -l ./target/release/xezim --simulate -s top bench/calls/c1_module_helper.sv --no-cache
done
/usr/bin/time -l ./target/release/xezim --simulate -s top bench/calls/c2_array_args.sv --no-cache
```

On macOS `/usr/bin/time -l` prints "instructions retired"; on Linux use
`perf stat -e instructions`.
