# DVCon Scale42 recorder benchmark

**PASS**. Completed and validated **36/36 measured simulations**.
The instrumented Xezim version is 0.11.3 at commit `46349eac107c8df89975d25c58a7adede0cb8abc`, with core `837725742ba9aaa3b3408f770b288cf85f020ef9`.
The measured binary SHA-256 is `54328157c00678f04aba0cb17dba8dd881d77737f3439144aa0639169196ee95`.

## Measured performance

Each row summarizes three serial invocations with recorder order rotated by repetition. Compile and simulation times come from Xezim's phase timers. Wall time is the Python monotonic interval around GNU time and the simulator process. Peak RSS is GNU time's maximum resident set size for the simulator invocation. Raw size is the full VCD, the matching value-trace stderr lines including their newlines, or the native event stream. The native manifest and stats are retained separately.

| Endpoints | Recorder | Compile ms | Sim ms | Wall ms | Peak RSS KiB | Raw bytes | Wall/VCD |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Off | 3.9 | 7.9 | 18.16 | 34,608 | 0 | 0.98× |
| 1 | VCD | 3.8 | 9.3 | 18.52 | 38,800 | 12,858 | 1.00× |
| 1 | Value trace | 5.7 | 19.7 | 32.07 | 38,692 | 87,124 | 1.73× |
| 1 | Native | 3.8 | 23.6 | 32.86 | 35,080 | 1,490,185 | 1.77× |
| 16 | Off | 12.1 | 36.1 | 55.09 | 49,020 | 0 | 0.93× |
| 16 | VCD | 12.3 | 40.0 | 58.96 | 53,284 | 12,858 | 1.00× |
| 16 | Value trace | 14.0 | 76.9 | 97.19 | 49,268 | 184,188 | 1.65× |
| 16 | Native | 12.2 | 53.7 | 72.15 | 49,196 | 1,490,185 | 1.22× |
| 64 | Off | 39.5 | 137.6 | 188.22 | 71,620 | 0 | 0.96× |
| 64 | VCD | 37.4 | 151.7 | 196.35 | 79,972 | 12,858 | 1.00× |
| 64 | Value trace | 39.2 | 213.9 | 265.97 | 69,500 | 185,291 | 1.35× |
| 64 | Native | 37.3 | 156.9 | 202.96 | 71,860 | 1,490,185 | 1.03× |

| Endpoints | Native/VCD wall | Native/VCD sim | Native/VCD bytes | Native/Off wall | Validation |
| --- | --- | --- | --- | --- | --- |
| 1 | 1.77× | 2.54× | 115.90× | 1.81× | PASS |
| 16 | 1.22× | 1.34× | 115.90× | 1.31× | PASS |
| 64 | 1.03× | 1.03× | 115.90× | 1.08× | PASS |

| Endpoints | Native/VCD RSS | Native RSS minus VCD KiB | Native RSS minus Off KiB | VCD/Off wall | Value/Off wall | VCD overhead | Value overhead | Native overhead |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 0.90× | -3,720 | +472 | 1.02× | 1.77× | 2.0% | 76.6% | 80.9% |
| 16 | 0.92× | -4,088 | +176 | 1.07× | 1.76× | 7.0% | 76.4% | 31.0% |
| 64 | 0.90× | -8,112 | +240 | 1.04× | 1.41× | 4.3% | 41.3% | 7.8% |

Overhead is 100 × (recorder median wall / Off median wall − 1). Endpoint order is 1, 16 and 64 throughout. Native overhead relative to Off fell from 80.9% to 7.8%, with 31.0% at 16 endpoints. The corresponding absolute differences were 14.70, 17.06, 14.74 ms. Native/VCD invocation ratios decreased at each measured size (1.77×, 1.22×, 1.03×). The corresponding simulation-only ratios were 2.54×, 1.34×, 1.03×. Native JSONL remained exactly 1,490,185 bytes at all three sizes. The format records ten primary-endpoint fields under a fixed observation width.

Value trace emitted the same 1,103 value-change records in every run. Its raw size rose because one-endpoint records carried a `?` source location, while the replicated fixtures emitted a full file path and source line. The difference in location text accounts for the entire byte difference. See `VALUE_TRACE_PROVENANCE.csv`.

## Time split and run-to-run variation

| Endpoints | Recorder | Min wall ms | Max wall ms | Wall SD ms | Compile/Wall | Sim/Wall |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | Off | 16.66 | 65.00 | 27.49 | 21.5% | 43.5% |
| 1 | VCD | 18.00 | 24.02 | 3.33 | 20.5% | 50.2% |
| 1 | Value trace | 29.10 | 33.27 | 2.14 | 17.8% | 61.4% |
| 1 | Native | 32.76 | 33.24 | 0.25 | 11.6% | 71.8% |
| 16 | Off | 53.62 | 55.56 | 1.02 | 22.0% | 65.5% |
| 16 | VCD | 56.97 | 60.89 | 1.96 | 20.9% | 67.8% |
| 16 | Value trace | 95.96 | 104.10 | 4.39 | 14.4% | 79.1% |
| 16 | Native | 70.50 | 72.99 | 1.26 | 16.9% | 74.4% |
| 64 | Off | 183.24 | 191.01 | 3.94 | 21.0% | 73.1% |
| 64 | VCD | 194.63 | 199.42 | 2.42 | 19.0% | 77.3% |
| 64 | Value trace | 259.11 | 266.21 | 4.03 | 14.7% | 80.4% |
| 64 | Native | 201.12 | 204.86 | 1.87 | 18.4% | 77.3% |

The compile phase includes parsing, elaboration, simulator construction and compilation. The simulation phase times the simulator loop. The table divides each median phase time by the median invocation wall time. Profiler output, process startup and teardown, and the GNU time wrapper also contribute to wall time. The largest observed wall range relative to its median was 266.2% (1 endpoints, Off), with one invocation at 65.00 ms. All three observations contribute to the summaries. Three repetitions on a shared WSL2 host support descriptive medians and ranges. Native median peak RSS rose by 176–472 KiB over Off and was lower than VCD at every size. These are whole-process RSS measurements, and this design provides limited evidence about recorder-specific allocations.

## Validation

- All 36 runs exited successfully. The pin oracle independently passed in every run, with 96 requests accepted, 96 responses accepted and an explicit drained termination at sample 351.
- The elaboration trace enumerated all 1, 16 and 64 endpoint instances, and the expanded testbenches compared all seven connected output ports at every active positive edge for every replica. Two unmeasured canary runs deliberately drove a last-replica comparison input unknown and reached that replica's fatal check.
- All 36 complete sampled PIN histories and terminal records matched across modes and sizes. All 27 recorded cases produced identical normalized histories with 351 samples and ten fields (96 bits) per sample. Eight fields were also checked against the independent sampled PIN log. Off was excluded from recorder-history comparison.
- Native completion was reported in all nine native runs, with zero truncation, drops or schema failures. The separate native qualification smoke test preserved both X and Z values.
- Shared normalized history SHA-256 `0a01d3c22ffa7fed11ec7a4416b15059c868d0b40350762b2433d12a45deffbe`.

These qualification runs are separate from the 36 performance measurements.

## Comparison with the historical one-endpoint experiment

| Mode | Historical wall ms | Current wall ms | Wall change | Historical raw bytes | Current raw bytes |
| --- | --- | --- | --- | --- | --- |
| VCD | 12.096 | 18.518 | +53.1% | 12,858 | 12,858 |
| Native | 20.061 | 32.855 | +63.8% | 1,490,185 | 1,490,185 |

The historical native/VCD ratios were 1.66× wall and 115.90× bytes. The matched recorder runner and the archived source pair were verified. Raw byte counts are measured independently in each experiment. Current timing comes from a Rust 1.100.0 rebuild on this WSL2 host. The original binary had a different SHA-256. Differences in the build, runtime environment and short-invocation noise cannot be isolated from this comparison. The scaling ratios above use current timings only.

## Agent-visible evidence

The 56 archived sessions independently reproduce the stated means from anonymized per-mode byte totals.

| Study mode | Sessions | Tool-response bytes | Mean decimal kB/session |
| --- | --- | --- | --- |
| WB | 14 | 558,183 | 39.9 |
| VT | 14 | 573,035 | 40.9 |
| NS | 14 | 846,139 | 60.4 |
| CI | 14 | 770,669 | 55.0 |

These totals refer to actual tool responses in the historical study. The new benchmark measures generated recorder streams and sampled evidence equivalence. No new agent interactions were performed. Recorder bytes cannot predict a session's response volume without its retrieval and presentation workflow.

## Interpretation for publication

The one-endpoint experiment's large raw native/VCD size gap persisted at all measured sizes. Its invocation-time gap narrowed substantially as the active design grew, qualifying any reading of 1.66× as a general slowdown. State the pinned research implementation, matched capture width and lockstep workload. The replica comparisons establish activity under common stimulus. The common clock, shared timing and identical traffic leave independent traffic, different offered load, larger capture widths and production designs untested. Include observed ranges if using timings in the paper. A dedicated host and more repetitions would be necessary for stronger timing or memory claims.

### Proposed paragraph

We repeated the recorder comparison with 1, 16 and 64 active TileLink-UL endpoints driven in lockstep. Each configuration used three fresh simulations and a fixed 10-field capture of 351 samples. All 36 simulations completed 96 transactions, and VCD, value trace and native observation reconstructed identical sampled histories. Median native-to-VCD invocation-time ratios were 1.77×, 1.22×, 1.03×, respectively. Native JSONL remained exactly 1,490,185 bytes at all three sizes. These measurements characterize recorder costs under fixed observation width on one host. Archived agent tool-response volumes come from a separate 56-session study. The replicated workload and three repetitions limit generalization.
