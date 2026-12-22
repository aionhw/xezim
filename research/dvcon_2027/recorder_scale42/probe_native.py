"""Smoke-test the pinned native observer without collecting performance data."""

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys


root = Path(sys.argv[1]).resolve(strict=True)
binary = (root / "target/release/xezim").resolve(strict=True)
out = Path(sys.argv[2]).resolve()
out.mkdir()
study = root / "research/dvcon_2027/tilelink_ul_v7"
pair = json.loads((study / "IMPLEMENTATION_PAIR.json").read_text())
for name, expected in pair["simulator_source_sha256"].items():
    assert hashlib.sha256((root / name).read_bytes()).hexdigest() == expected, name
rule = json.loads((study / "harness/protocol/native_recipe_candidate.json").read_text())
rule["name"] = "scale42_native_preflight"
rule["trigger"]["type"] = "always"
rule["watch"] = ["state"]
rule["capture"].update(max_events=64, max_bytes=8192)
(out / "rule.json").write_text(json.dumps(rule, indent=2) + "\n")
(out / "probe.sv").write_text(chr(96) + """timescale 1ns/1ps
module native_fixture;
  reg [3:0] state;
  initial begin
    state = 4'b10xz; #1; $dvcon_observe("sample", "fixture");
    state = 4'bzx01; #1; $dvcon_observe("sample", "fixture");
    state = 4'b0101; #1; $dvcon_observe("sample", "fixture");
    $dvcon_observe("finish", "fixture");
    $finish;
  end
endmodule
""")
env = {k: v for k, v in os.environ.items() if not k.startswith(("DVCON_", "XEZIM_"))}
env.update(
    DVCON_OBS_RULE=str(out / "rule.json"), DVCON_OBS_OUT=str(out / "events.jsonl"),
    DVCON_OBS_MANIFEST=str(out / "manifest.json"), DVCON_OBS_STATS=str(out / "stats.json"),
    DVCON_RUN_ID="scale42_native_preflight",
)
cmd = [str(binary), "--simulate", "--no-cache", "--error-exit", "-s", "native_fixture", "probe.sv"]
with (out / "stdout.log").open("w") as stdout, (out / "stderr.log").open("w") as stderr:
    result = subprocess.run(cmd, cwd=out, env=env, stdout=stdout, stderr=stderr, timeout=120)
events = out / "events.jsonl"
values = [e.get("new") for e in map(json.loads, events.read_text().splitlines())
          if e.get("event") == "sample"] if events.exists() else []
stats = json.loads((out / "stats.json").read_text()) if (out / "stats.json").exists() else {}
passed = result.returncode == 0 and values == ["10xz", "zx01", "0101"] and stats.get("truncation_count") == 0
receipt = {"argv": cmd, "exit_status": result.returncode, "sample_values": values,
           "truncation_count": stats.get("truncation_count"), "passed": passed,
           "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest()}
(out / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n")
print(json.dumps(receipt, indent=2))
sys.exit(0 if passed else 1)
