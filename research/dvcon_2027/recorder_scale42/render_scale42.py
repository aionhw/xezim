"""Render the measured Scale42 results with the historical comparison kept separate."""
import csv
import json
from pathlib import Path
import sys

root = Path(sys.argv[1])


def csv_rows(name):
    with (root / name).open() as stream:
        return list(csv.DictReader(stream))


def table(headers, rows):
    return "\n".join(["| " + " | ".join(headers) + " |",
                      "| " + " | ".join("---" for _ in headers) + " |",
                      *("| " + " | ".join(map(str, row)) + " |" for row in rows)])


def number(row, field):
    return float(row[field])


def display(row, field, digits=2):
    return f"{number(row, field):,.{digits}f}"


validation = json.loads((root / "DVCON_SCALE42_VALIDATION.json").read_text())
summary = csv_rows("DVCON_SCALE42_SUMMARY.csv")
ratios = csv_rows("DVCON_SCALE42_RATIOS.csv")
sizes = (1, 16, 64)
labels = {"none": "Off", "vcd": "VCD", "value": "Value trace", "native": "Native"}
entries = {(int(r["endpoints"]), r["recorder"]): r for r in summary}
main_table = table(
    ("Endpoints", "Recorder", "Compile ms", "Sim ms", "Wall ms", "Peak RSS KiB", "Raw bytes", "Wall/VCD"),
    [(r["endpoints"], labels[r["recorder"]], display(r, "median_compile_ms", 1),
      display(r, "median_sim_ms", 1), display(r, "median_wall_ms"),
      display(r, "median_peak_rss_kib", 0), display(r, "raw_bytes", 0),
      display(r, "wall_over_vcd") + "×") for r in summary],
)
comparison = table(
    ("Endpoints", "Native/VCD wall", "Native/VCD sim", "Native/VCD bytes", "Native/Off wall", "Validation"),
    [(r["endpoints"], *(display(r, field) + "×" for field in (
        "native_over_vcd_wall", "native_over_vcd_sim", "native_over_vcd_bytes", "native_over_off_wall")),
      r["validation"]) for r in ratios],
)
overheads = table(
    ("Endpoints", "Native/VCD RSS", "Native RSS minus VCD KiB", "Native RSS minus Off KiB",
     "VCD/Off wall", "Value/Off wall", "VCD overhead", "Value overhead", "Native overhead"),
    [(size, display(r, "native_over_vcd_peak_rss") + "×",
      *(f'{number(entries[size, "native"], "median_peak_rss_kib") - number(entries[size, mode], "median_peak_rss_kib"):+,.0f}'
        for mode in ("vcd", "none")),
      *(display(r, field) + "×" for field in ("vcd_over_off_wall", "value_over_off_wall")),
      *(display(entries[size, mode], "recording_overhead_percent", 1) + "%"
        for mode in ("vcd", "value", "native"))) for size, r in zip(sizes, ratios)],
)
variability = table(
    ("Endpoints", "Recorder", "Min wall ms", "Max wall ms", "Wall SD ms", "Compile/Wall", "Sim/Wall"),
    [(r["endpoints"], labels[r["recorder"]], display(r, "min_wall_ms"), display(r, "max_wall_ms"),
      display(r, "wall_stdev_ms"),
      f'{100 * number(r, "median_compile_ms") / number(r, "median_wall_ms"):.1f}%',
      f'{100 * number(r, "median_sim_ms") / number(r, "median_wall_ms"):.1f}%') for r in summary],
)
archive = {r["mode"]: r for r in csv_rows("HISTORICAL_RECORDER_MEDIANS.csv")}
historical_table = table(
    ("Mode", "Historical wall ms", "Current wall ms", "Wall change", "Historical raw bytes", "Current raw bytes"),
    [(labels[mode], f'{number(archive[mode], "wall_seconds") * 1000:.3f}',
      display(entries[1, mode], "median_wall_ms", 3),
      f'{100 * (number(entries[1, mode], "median_wall_ms") / (number(archive[mode], "wall_seconds") * 1000) - 1):+.1f}%',
      display(archive[mode], "bytes", 0), display(entries[1, mode], "raw_bytes", 0))
     for mode in ("vcd", "native")],
)
historical = table(
    ("Study mode", "Sessions", "Tool-response bytes", "Mean decimal kB/session"),
    [(r["mode"], r["sessions"], display(r, "tool_response_bytes", 0), r["mean_decimal_kB_per_session"])
     for r in csv_rows("HISTORICAL_AGENT_VOLUMES.csv")],
)
names = ["native_over_vcd_wall", "native_over_vcd_sim"]
wall_ratios, sim_ratios = [", ".join(display(r, name) + "×" for r in ratios) for name in names]
native_overheads = ", ".join(display(entries[s, "native"], "recording_overhead_percent", 1) + "%" for s in sizes)
absolute = ", ".join(f'{number(entries[s, "native"], "median_wall_ms") - number(entries[s, "none"], "median_wall_ms"):.2f}'
                     for s in sizes)
pointestimates = [number(r, "native_over_vcd_wall") for r in ratios]
direction = (
    "decreased at each measured size" if pointestimates[0] > pointestimates[1] > pointestimates[2]
    else "increased at each measured size" if pointestimates[0] < pointestimates[1] < pointestimates[2]
    else "varied non-monotonically"
)
spread = max(summary, key=lambda r: (number(r, "max_wall_ms") - number(r, "min_wall_ms")) / number(r, "median_wall_ms"))
spread_pct = 100 * (number(spread, "max_wall_ms") - number(spread, "min_wall_ms")) / number(spread, "median_wall_ms")
native_bytes = [int(entries[s, "native"]["raw_bytes"]) for s in sizes]
size_sentence = (
    f"Native JSONL remained exactly {native_bytes[0]:,} bytes at all three sizes."
    if len(set(native_bytes)) == 1 else
    "Native JSONL measured " + ", ".join(f"{x:,}" for x in native_bytes) + " bytes across the three sizes."
)
historical_wall_ratio = number(archive["native"], "wall_seconds") / number(archive["vcd"], "wall_seconds")
historical_byte_ratio = number(archive["native"], "bytes") / number(archive["vcd"], "bytes")
paragraph = (
    "We repeated the recorder comparison with 1, 16 and 64 active TileLink-UL endpoints driven in lockstep. "
    f"Each configuration used three fresh simulations and a fixed {len(validation['field_widths'])}-field "
    f"capture of {validation['samples_per_run']} samples. All 36 simulations "
    "completed 96 transactions, and VCD, value trace and native observation reconstructed identical sampled histories. "
    f"Median native-to-VCD invocation-time ratios were {wall_ratios}, respectively. "
    f"{size_sentence} "
    "These measurements characterize recorder costs under fixed observation width on one host. "
    "Archived agent tool-response volumes come from a separate 56-session study. "
    "The replicated workload and three repetitions limit generalization."
)
report = f"""# DVCon Scale42 recorder benchmark

**{validation['status']}**. Completed and validated **{validation['validated_simulations']}/36 measured simulations**.
The instrumented Xezim version is 0.11.3 at commit `46349eac107c8df89975d25c58a7adede0cb8abc`, with core `837725742ba9aaa3b3408f770b288cf85f020ef9`.
The measured binary SHA-256 is `{validation['binary_sha256']}`.

## Measured performance

Each row summarizes three serial invocations with recorder order rotated by repetition. Compile and simulation times come from Xezim's phase timers. Wall time is the Python monotonic interval around GNU time and the simulator process. Peak RSS is GNU time's maximum resident set size for the simulator invocation. Raw size is the full VCD, the matching value-trace stderr lines including their newlines, or the native event stream. The native manifest and stats are retained separately.

{main_table}

{comparison}

{overheads}

Overhead is 100 × (recorder median wall / Off median wall − 1). Endpoint order is 1, 16 and 64 throughout. Native overhead relative to Off fell from {native_overheads.split(", ")[0]} to {native_overheads.split(", ")[-1]}, with {native_overheads.split(", ")[1]} at 16 endpoints. The corresponding absolute differences were {absolute} ms. Native/VCD invocation ratios {direction} ({wall_ratios}). The corresponding simulation-only ratios were {sim_ratios}. {size_sentence} The format records ten primary-endpoint fields under a fixed observation width.

Value trace emitted the same 1,103 value-change records in every run. Its raw size rose because one-endpoint records carried a `?` source location, while the replicated fixtures emitted a full file path and source line. The difference in location text accounts for the entire byte difference. See `VALUE_TRACE_PROVENANCE.csv`.

## Time split and run-to-run variation

{variability}

The compile phase includes parsing, elaboration, simulator construction and compilation. The simulation phase times the simulator loop. The table divides each median phase time by the median invocation wall time. Profiler output, process startup and teardown, and the GNU time wrapper also contribute to wall time. The largest observed wall range relative to its median was {spread_pct:.1f}% ({spread["endpoints"]} endpoints, {labels[spread["recorder"]]}), with one invocation at {display(spread, "max_wall_ms")} ms. All three observations contribute to the summaries. Three repetitions on a shared WSL2 host support descriptive medians and ranges. Native median peak RSS rose by 176–472 KiB over Off and was lower than VCD at every size. These are whole-process RSS measurements, and this design provides limited evidence about recorder-specific allocations.

## Validation

- All 36 runs exited successfully. The pin oracle independently passed in every run, with 96 requests accepted, 96 responses accepted and an explicit drained termination at sample {validation['samples_per_run']}.
- The elaboration trace enumerated all 1, 16 and 64 endpoint instances, and the expanded testbenches compared all seven connected output ports at every active positive edge for every replica. Two unmeasured canary runs deliberately drove a last-replica comparison input unknown and reached that replica's fatal check.
- All 36 complete sampled PIN histories and terminal records matched across modes and sizes. All 27 recorded cases produced identical normalized histories with {validation['samples_per_run']} samples and ten fields ({validation['observation_width_bits']} bits) per sample. Eight fields were also checked against the independent sampled PIN log. Off was excluded from recorder-history comparison.
- Native completion was reported in all nine native runs, with zero truncation, drops or schema failures. The separate native qualification smoke test preserved both X and Z values.
- Shared normalized history SHA-256 `{validation['normalized_history_sha256']}`.

These qualification runs are separate from the 36 performance measurements.

## Comparison with the historical one-endpoint experiment

{historical_table}

The historical native/VCD ratios were {historical_wall_ratio:.2f}× wall and {historical_byte_ratio:.2f}× bytes. The matched recorder runner and the archived source pair were verified. Raw byte counts are measured independently in each experiment. Current timing comes from a Rust 1.100.0 rebuild on this WSL2 host. The original binary had a different SHA-256. Differences in the build, runtime environment and short-invocation noise cannot be isolated from this comparison. The scaling ratios above use current timings only.

## Agent-visible evidence

The 56 archived sessions independently reproduce the stated means from anonymized per-mode byte totals.

{historical}

These totals refer to actual tool responses in the historical study. The new benchmark measures generated recorder streams and sampled evidence equivalence. No new agent interactions were performed. Recorder bytes cannot predict a session's response volume without its retrieval and presentation workflow.

## Interpretation for publication

The one-endpoint experiment's large raw native/VCD size gap persisted at all measured sizes. Its invocation-time gap narrowed substantially as the active design grew, qualifying any reading of 1.66× as a general slowdown. State the pinned research implementation, matched capture width and lockstep workload. The replica comparisons establish activity under common stimulus. The common clock, shared timing and identical traffic leave independent traffic, different offered load, larger capture widths and production designs untested. Include observed ranges if using timings in the paper. A dedicated host and more repetitions would be necessary for stronger timing or memory claims.

### Proposed paragraph

{paragraph}
"""
(root / "DVCON_SCALE42_RESULTS.md").write_text(report)
(root / "DVCON_SCALE42_PUBLICATION_PARAGRAPH.md").write_text(paragraph + "\n")
print(main_table)
print()
print(comparison)
