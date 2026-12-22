"""Verify flattened endpoint counts and exercise replica comparators outside timed runs."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("measurements", type=Path)
parser.add_argument("output", type=Path)
args = parser.parse_args()
binary = args.binary.resolve(strict=True)
root = args.measurements.resolve(strict=True)
out = args.output.resolve()
out.mkdir(exist_ok=False)
env = {key: value for key, value in os.environ.items() if not key.startswith(("XEZIM_", "DVCON_"))}
results = []


def run(command, name, extra_env=None):
    result = subprocess.run(command, cwd=out, env={**env, **(extra_env or {})},
                            text=True, capture_output=True, timeout=120)
    (out / f"{name}.stdout.log").write_text(result.stdout)
    (out / f"{name}.stderr.log").write_text(result.stderr)
    return result.returncode, result.stdout + result.stderr


for size in (1, 16, 64):
    job = root / f"n{size}"
    source = job / "rtl/tlul_mem_endpoint.sv"
    tb = job / "results/matched_recorders_001/tb_tlul_matched.sv"
    fixture = tb.read_text()
    expected = ["dut"] + [f"dut_{i}" for i in range(1, size)]
    instances = re.findall(r"\btlul_mem_endpoint\s+(dut(?:_\d+)?)\s*\(", fixture)
    assert instances == expected, (size, instances)
    common = [str(binary), "-D", "DVCON_NATIVE=1", "--no-cache", "--error-exit", "-s", "tb_tlul"]
    command = common + ["--compile", "--verbose", str(source), str(tb)]
    status, log = run(command, f"n{size}_elaboration", {"XEZIM_TRACE_ELAB": "1"})
    inlined = re.findall(r"\[xezim\]\[elab\] inline instance path='([^']+)' target='tlul_mem_endpoint'", log)
    scopes = re.search(r"Instance scopes:\s+([\d,]+)", log)
    results.append({
        "endpoints": size, "instances_in_measured_fixture": instances,
        "inlined_endpoint_paths": inlined,
        "flattened_signal_scopes": int(scopes[1].replace(",", "")) if scopes else None,
        "elaboration_command": command, "elaboration_environment": {"XEZIM_TRACE_ELAB": "1"},
        "elaboration_exit_status": status,
    })
    if size > 1:
        index = size - 1
        # Hold one comparison input unknown through the first active clock edge.
        # Only this qualification fixture is changed. The campaign uses the original.
        canary = out / f"n{size}_canary.sv"
        before_end = fixture.rsplit("endmodule", 1)[0]
        canary.write_text(before_end + f"  initial force tap{index}_a_ready = 1'bx;\nendmodule\n")
        command = common + [
            "--simulate", "--max-time", "40000ns", str(source), str(canary),
            f"+STIM={job / 'stimulus/seed_123/stimulus.hex'}", "+NREQ=96",
            "+SEED=123", "+CTRL_OP=0", "+CTRL_AT=10", "+CTRL_LEN=12",
        ]
        status, log = run(command, f"n{size}_canary")
        diagnostic = f"Replica {index} diverged"
        results[-1].update(
            canary_command=command, canary_exit_status=status,
            canary_tripped_expected_replica=(
                status != 0 and diagnostic in log and "drained=1" not in log
            ),
        )

(out / "receipt.json").write_text(json.dumps(results, indent=2) + "\n")
for row in results:
    assert row["elaboration_exit_status"] == 0, row
    assert sorted(path.rstrip(".").split(".")[-1] for path in row["inlined_endpoint_paths"]) == sorted(
        row["instances_in_measured_fixture"]
    ), row
    assert row.get("canary_tripped_expected_replica", True), row
