"""Larger-design follow-up using the trusted v7 Xezim research checkout.

Linux, Python 3.10+, GNU time. In a fresh checkout of aionhw/xezim at
46349eac107c8df89975d25c58a7adede0cb8abc, from the repository root run
  cp research/dvcon_2027/tilelink_ul_v7/repro/locks/xezim-observer.lock Cargo.lock
  cargo build --locked --release
  python3 /path/to/Xezim_DVCon_v42_Scale.py research/dvcon_2027/tilelink_ul_v7/harness ./scale42 --binary target/release/xezim
Use a new, short output path. Omit --binary to generate and check inputs only.
This experiment varies active RTL replication at fixed observation width.
It does not measure agent efficacy, independent traffic or trace-width scaling.
"""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys

PORTS = dict(a_ready=1, d_valid=1, d_opcode=3, d_size=3, d_source=4, d_data=32, d_error=1)
CAMPAIGN_SHA = "222f776f4c8e56e3f1cf588edba5d46409616f31f08f34639f6f1b4cd2512ec8"

def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

def expand(tb, n):
    start = tb.index("  tlul_mem_endpoint dut (")
    stop = tb.index("  );",start)+4
    base = tb[start:stop]
    blocks = [base]
    for i in range(1,n):
        unit = base.replace(" dut (", f" dut_{i} (")
        for name,width in PORTS.items():
            blocks.append(f"  wire [{width-1}:0] tap{i}_{name};")
            unit = unit.replace(f".{name}({name})", f".{name}(tap{i}_{name})")
            if f".{name}(tap{i}_{name})" not in unit:
                raise ValueError("Endpoint port changed")
        blocks.append(unit)
        # Compare each replica with the oracle-checked primary at every active edge.
        rhs = ", ".join(PORTS)
        lhs = ", ".join(f"tap{i}_{name}" for name in PORTS)
        blocks.append(f'''  always @(posedge clk) begin
    if (rst_n && ({{{lhs}}} !== {{{rhs}}}))
      $fatal(1, "Replica {i} diverged");
  end''')
    text = tb[:start] + "\n".join(blocks) + tb[stop:]
    if text.count("tlul_mem_endpoint dut") != n or text.count(" diverged") != n-1:
        raise ValueError("Missing replica or monitor")
    return text

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("harness",type=Path)
    parser.add_argument("output",type=Path)
    parser.add_argument("--binary",type=Path)
    args = parser.parse_args()
    src = args.harness.resolve()
    out = args.output.resolve()
    runner = src/"tools/matched_recorder_campaign.py"
    if sha(runner) != CAMPAIGN_SHA:
        raise SystemExit("Use the pinned matched recorder harness.")
    if args.binary:
        binary = args.binary.resolve(strict=True)
        if not Path("/usr/bin/time").is_file():
            raise SystemExit("Install GNU time first.")
    out.mkdir(parents=True,exist_ok=False)
    previous = None
    summary = {}
    for size in (1,16,64):
        job = out/f"n{size}"
        for name in ("tools","protocol","rtl","results"):
            (job/name).mkdir(parents=True,exist_ok=False)
        for name in ("tools/generate_stimulus.py","tools/check_pins.py",
                     "tools/matched_recorder_campaign.py","protocol/native_recipe_candidate.json",
                     "rtl/tlul_mem_endpoint.sv"):
            shutil.copy2(src/name,job/name)
        tb = job/"rtl/tb_tlul.sv"
        tb.write_text(expand((src/"rtl/tb_tlul.sv").read_text(),size))
        stim = job/"stimulus/seed_123"
        if len(str(stim/"stimulus.hex").encode()) > 128:
            raise SystemExit("Select a shorter output path for the testbench path register.")
        subprocess.run([sys.executable,"tools/generate_stimulus.py","--seed","123",
                        "--count","96","--out",str(stim)],check=True,cwd=job)
        if len((stim/"stimulus.hex").read_text().splitlines()) != 96:
            raise ValueError("Unexpected stimulus length")
        print(f"{size} endpoints prepared, testbench SHA-256 {sha(tb)}",flush=True)
        if not args.binary:
            continue
        target = job/".deps/xezim-observer/target/release/xezim"
        target.parent.mkdir(parents=True)
        target.symlink_to(binary)
        with (job/"campaign.log").open("w") as log:
            subprocess.run([sys.executable,"tools/matched_recorder_campaign.py"],
                           cwd=job,check=True,stdout=log,stderr=subprocess.STDOUT)
        receipt = json.loads((job/"results/matched_recorders_001/receipt.json").read_text())
        runs = receipt["runs"]
        if receipt["status"] != "PASS_MATCHED_SAMPLED_COVERAGE" or len(runs)!=12:
            raise ValueError("Oracle or recorder checks failed")
        if any(r["samples"]<=0 or r["exit_code"] or r["oracle"]!="PASS" for r in runs):
            raise ValueError("Invalid run")
        histories = {r["normalized_sha256"] for r in runs if r["mode"]!="none"}
        if len(histories)!=1 or None in histories or (previous and previous!=histories):
            raise ValueError("Observed field histories differ between modes or sizes")
        previous = histories
        costs = receipt["costs"]
        native, vcd = costs["native"],costs["vcd"]
        if any(len(c["recorder_bytes"])!=1 for c in (native,vcd)):
            raise ValueError("Inspect inconsistent recorder sizes")
        summary[size] = dict(binary_sha256=sha(binary),testbench_sha256=sha(tb),
                             fields_sha256=next(iter(histories)),costs=costs,
                             native_over_vcd_wall=native["wall_median_seconds"]/vcd["wall_median_seconds"],
                             native_over_vcd_bytes=native["recorder_bytes"][0]/vcd["recorder_bytes"][0])
        (out/"summary.json").write_text(json.dumps(summary,indent=2)+"\n")
    print("All 36 runs passed." if args.binary else "Inputs only. No simulator ran.")
if __name__ == "__main__":
    main()
