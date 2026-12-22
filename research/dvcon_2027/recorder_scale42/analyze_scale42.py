"""Check end-to-end receipts and derive Scale42 tables from individual measurements."""
import argparse
import csv
import hashlib
import importlib.util
import json
import re
import statistics
from pathlib import Path

SIZES = (1, 16, 64)
MODES = ("none", "vcd", "value", "native")
WIDTH = {
    "cycle_count": 32, "next_pick": 4, "a_valid": 1, "a_ready": 1,
    "a_source": 4, "a_address": 16, "d_valid": 1, "d_ready": 1,
    "d_source": 4, "d_data": 32,
}
PORTS = ("a_ready", "d_valid", "d_opcode", "d_size", "d_source", "d_data", "d_error")


def read(path):
    return json.loads(path.read_text())


def write_csv(path, rows):
    with path.open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=list(rows[0]))
        writer.writeheader()
        writer.writerows(rows)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def phases(records):
    parsed = {}
    for line in records:
        match = re.fullmatch(r"\[PHASE\]\s+(compilation|simulation|total):\s+([0-9.]+)ms", line)
        assert match and match[1] not in parsed, records
        parsed[match[1]] = float(match[2])
    assert set(parsed) == {"compilation", "simulation", "total"}, records
    return parsed


def normalize(path, pins):
    normalized = path.read_bytes()
    rows = json.loads(normalized)
    assert len(rows) == len(pins)
    pin_fields = dict(a_valid="av", a_ready="ar", a_source="asrc", a_address="addr",
                      d_valid="dv", d_ready="dr", d_source="dsrc", d_data="ddata")
    for row, pin in zip(rows, pins):
        values = dict(field.split("=") for field in pin.split("|")[1:])
        assert row["time_ticks"] == 55000 + 10000 * (int(values["cycle"]) - 1)
        assert row["fields"].keys() == {"capture_" + key for key in WIDTH}
        for field, width in WIDTH.items():
            value = row["fields"]["capture_" + field]
            assert value is not None and re.fullmatch(f"[01xz]{{{width}}}", value), (field, value)
            if field in pin_fields:
                assert int(value, 2) == int(values[pin_fields[field]]), (row, pin, field)
    return digest(normalized)


def validate(root, out, binary_sha):
    raw, size_checks = [], []
    pin_hashes, field_hashes, stimulus_hashes = set(), set(), set()
    native_checks = []
    for size in SIZES:
        job = root / f"n{size}"
        campaign = job / "results/matched_recorders_001"
        receipt = read(campaign / "receipt.json")
        assert receipt["binary_sha256"] == binary_sha
        assert receipt["status"] == "PASS_MATCHED_SAMPLED_COVERAGE"
        assert receipt["tb_sha256"] == digest((campaign / "tb_tlul_matched.sv").read_bytes())
        assert receipt["rule_sha256"] == digest((campaign / "rule.json").read_bytes())
        fixture = (campaign / "tb_tlul_matched.sv").read_text()
        assert fixture.count("tlul_mem_endpoint dut") == size
        assert fixture.count(" diverged") == size - 1
        for i in range(1, size):
            taps = ", ".join(f"tap{i}_{name}" for name in PORTS)
            assert (
                f"always @(posedge clk) begin\n    if (rst_n && "
                f"({{{taps}}} !== {{{', '.join(PORTS)}}}))\n"
                f'      $fatal(1, "Replica {i} diverged");'
            ) in fixture
            assert all(f".{name}(tap{i}_{name})" in fixture for name in PORTS)
        stim = job / "stimulus/seed_123"
        stimulus = (stim / "stimulus.hex").read_bytes()
        assert len(stimulus.splitlines()) == 96
        stimulus_hashes.add(digest(stimulus))
        stimulus_meta = read(stim / "stimulus.json")
        spec = importlib.util.spec_from_file_location("check_pins", job / "tools/check_pins.py")
        oracle_module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(oracle_module)
        expected_order = [(i, mode) for i in range(3) for mode in MODES[i:] + MODES[:i]]
        assert [(row["repetition"], row["mode"]) for row in receipt["runs"]] == expected_order
        for row in receipt["runs"]:
            repetition = row["repetition"]
            mode = row["mode"]
            run = campaign / f"r{repetition}_{mode}"
            assert row == read(run / "receipt.json"), run
            assert row["exit_code"] == 0 and row["oracle"] == "PASS", run
            assert row["normalized_missing_fields"] == 0 and row["peak_rss_kib"] > 0, run
            stdout = (run / "stdout.log").read_text()
            pins = [line for line in stdout.splitlines() if line.startswith("PIN|")]
            ends = [line for line in stdout.splitlines() if line.startswith("SIM_END|")]
            assert len(pins) == row["samples"] and pins, run
            assert ends == [f"SIM_END|issued=96|retired=96|drained=1|cycle={len(pins)}"], run
            assert " diverged" not in stdout and "[dvcon-observation]" not in stdout, run
            pin_hash = digest(("\n".join(pins + ends) + "\n").encode())
            pin_hashes.add(pin_hash)
            oracle = read(run / "oracle.json")
            assert oracle == oracle_module.evaluate(stdout, stimulus_meta), run
            assert oracle["status"] == "PASS" and oracle["total_issue_count"] == 0, run
            assert oracle["a_accepted"] == oracle["d_accepted"] == 96, run
            assert oracle["sample_count"] == len(pins), run
            normalized = run / "normalized_samples.json"
            stderr = (run / "stderr.log").read_text()
            assert " diverged" not in stderr, run
            if mode == "none":
                assert row["normalized_sha256"] is None and not normalized.exists()
                size_bytes = 0
            else:
                field_hash = normalize(normalized, pins)
                assert field_hash == row["normalized_sha256"], run
                field_hashes.add(field_hash)
                if mode == "native":
                    events = run / "events.jsonl"
                    size_bytes = events.stat().st_size
                    stats = read(run / "stats.json")
                    for key in ("truncation_count", "schema_failures", "dropped_events"):
                        assert stats[key] == 0, (run, key)
                    assert stats["completed"] and stats["output_bytes"] == size_bytes, stats
                    samples = [event for event in map(json.loads, events.read_text().splitlines())
                               if event["event"] == "sample"]
                    assert len(samples) == len(pins) * len(WIDTH)
                    assert len({(event["time_ticks"], event["object"]) for event in samples}) == len(samples)
                    native_checks.append(dict(endpoints=size, repetition=repetition, **stats))
                elif mode == "vcd":
                    size_bytes = (run / "wave.vcd").stat().st_size
                else:
                    size_bytes = sum(len(line.encode()) + 1 for line in stderr.splitlines()
                                     if re.match(r"^\[value-trace\] t=\d+ capture_", line))
            assert size_bytes == row["raw_recorder_bytes"], run
            times = phases(row["phase_records"])
            raw.append({
                "endpoints": size, "recorder": mode, "repetition": repetition + 1,
                "compile_ms": times["compilation"], "sim_ms": times["simulation"],
                "simulator_total_ms": times["total"],
                "wall_ms": round(row["wall_seconds"] * 1000, 6),
                "peak_rss_kib": row["peak_rss_kib"], "raw_bytes": size_bytes,
                "sample_count": len(pins), "transactions": oracle["d_accepted"],
                "requests_accepted": oracle["a_accepted"], "oracle": oracle["status"],
                "replica_comparison": "PASS" if size > 1 else "N/A",
                "normalized_history_sha256": row["normalized_sha256"],
                "pin_history_sha256": pin_hash, "exit_status": row["exit_code"],
            })
        size_checks.append(dict(endpoints=size, measured_simulations=12, validated_simulations=12,
                                replica_comparators=size - 1))
    assert len(raw) == 36 and len(stimulus_hashes) == len(pin_hashes) == len(field_hashes) == 1
    return raw, {
        "status": "PASS", "measured_simulations": len(raw), "validated_simulations": len(raw),
        "binary_sha256": binary_sha, "per_size": size_checks, "recorded_runs": 27,
        "samples_per_run": raw[0]["sample_count"], "transactions_per_run": raw[0]["transactions"],
        "field_widths": WIDTH, "observation_width_bits": sum(WIDTH.values()),
        "stimulus_sha256": stimulus_hashes.pop(), "pin_history_sha256": pin_hashes.pop(),
        "normalized_history_sha256": field_hashes.pop(), "native_recorder": native_checks,
        "unmeasured_elaboration_and_canaries": read(out / "replica-qualification/receipt.json"),
    }


def summarize(raw):
    rows, ratios = [], []
    for size in SIZES:
        group = {}
        for mode in MODES:
            cohort = [row for row in raw if row["endpoints"] == size and row["recorder"] == mode]
            walls = [row["wall_ms"] for row in cohort]
            recorder_sizes = sorted({row["raw_bytes"] for row in cohort})
            assert len(cohort) == 3
            group[mode] = {
                "endpoints": size, "recorder": mode, "n": len(cohort),
                **{f"median_{key}": statistics.median(row[key] for row in cohort)
                   for key in ("compile_ms", "sim_ms", "simulator_total_ms", "wall_ms", "peak_rss_kib")},
                "min_wall_ms": min(walls), "max_wall_ms": max(walls),
                "wall_stdev_ms": round(statistics.stdev(walls), 6),
                "raw_bytes": statistics.median(row["raw_bytes"] for row in cohort),
                "raw_bytes_min": recorder_sizes[0], "raw_bytes_max": recorder_sizes[-1],
            }
        off = group["none"]["median_wall_ms"]
        vcd = group["vcd"]
        for row in group.values():
            row["wall_over_vcd"] = row["median_wall_ms"] / vcd["median_wall_ms"]
            row["wall_over_off"] = row["median_wall_ms"] / off
            row["recording_overhead_percent"] = 100 * (row["wall_over_off"] - 1)
            rows.append(row)
        native = group["native"]
        ratios.append(dict(
            endpoints=size, native_over_vcd_wall=native["wall_over_vcd"],
            native_over_vcd_sim=native["median_sim_ms"] / vcd["median_sim_ms"],
            native_over_vcd_bytes=native["raw_bytes"] / vcd["raw_bytes"],
            native_over_vcd_peak_rss=native["median_peak_rss_kib"] / vcd["median_peak_rss_kib"],
            native_over_off_wall=native["wall_over_off"],
            vcd_over_off_wall=vcd["wall_over_off"],
            value_over_off_wall=group["value"]["wall_over_off"], validation="PASS",
        ))
    return rows, ratios


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("measurements", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    probe = read(args.output / "native-preflight/receipt.json")
    assert probe["passed"]
    raw, validation = validate(args.measurements, args.output, probe["binary_sha256"])
    summary, ratios = summarize(raw)
    write_csv(args.output / "DVCON_SCALE42_RAW.csv", raw)
    write_csv(args.output / "DVCON_SCALE42_SUMMARY.csv", summary)
    write_csv(args.output / "DVCON_SCALE42_RATIOS.csv", ratios)
    (args.output / "DVCON_SCALE42_VALIDATION.json").write_text(json.dumps(validation, indent=2) + "\n")
    print("Validated 36 measured runs, including 27 recorded histories and nine native streams.")


if __name__ == "__main__":
    main()
