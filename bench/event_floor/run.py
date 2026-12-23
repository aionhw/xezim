#!/usr/bin/env python3
"""Event-floor micro-benchmarks: the fixed cost of one process wake.

Each bench runs N time units of a tiny design and reports the cost per
process wake ("event"), with the setup cost (the same run stopped at time
0, `-GN=0`) subtracted. Wall time and instructions retired are medians of
`--reps` runs; instructions are the stable metric on a busy machine.

    ./run.py                         # xezim from target/release
    ./run.py -x path/to/xezim        # another build
    ./run.py --verilator             # also Verilator (--binary --timing -O3)
    ./run.py --only e1,e3 --reps 5

The first output line of each run (the `eN ...` line) must be identical
between builds; it is printed in the table as the check column.
"""

import argparse
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))

# name: (file, top, N, wakes per N, verilator analog file or None)
BENCHES = {
    # one wake of the always block per time unit
    "e1": ("e1_nba_rearm.sv", "e1_nba_rearm", 2_000_000, 1, "e1_nba_rearm.sv"),
    # the `#1` loop and the reader each wake once per time unit
    "e2": ("e2_block_loop.sv", "e2_block_loop", 2_000_000, 2, "e2_block_loop.sv"),
    # per N: two clock-loop wakes, one producer wake, eight reader wakes
    "e3": ("e3_fanout8.sv", "e3_fanout8", 1_000_000, 11, "e3_fanout8.sv"),
    # one wake per time unit, ~1000 updates pending
    "e4": ("e4_queue1k.sv", "e4_queue1k", 2_000_000, 1, "e4_queue1k.sv"),
    # the driver loop and the reader each wake once per time unit
    "e5": ("e5_nettype_sum.sv", "e5_nettype_sum", 1_000_000, 2, "e5v_real_sum.sv"),
}


def measure(cmd, cwd=None):
    """Return (wall seconds, instructions retired, first eN output line)."""
    p = subprocess.run(
        ["/usr/bin/time", "-l"] + cmd, cwd=cwd, capture_output=True, text=True
    )
    err = p.stderr
    m = re.search(r"([\d.]+) real", err)
    wall = float(m.group(1)) if m else float("nan")
    m = re.search(r"(\d+)\s+instructions retired", err)
    insns = int(m.group(1)) if m else 0
    line = next(
        (l for l in p.stdout.splitlines() if re.match(r"e\d ", l)), "<no output>"
    )
    return wall, insns, line


def median_run(cmd, reps, cwd=None):
    runs = [measure(cmd, cwd) for _ in range(reps)]
    return (
        statistics.median(r[0] for r in runs),
        statistics.median(r[1] for r in runs),
        runs[0][2],
    )


def build_verilator(src, top, workdir):
    obj = os.path.join(workdir, "obj_" + top)
    subprocess.run(
        ["verilator", "--binary", "--timing", "-O3", "-Wno-fatal",
         "--top-module", top, "-Mdir", obj, src, "-o", top],
        check=True, capture_output=True,
    )
    return os.path.join(obj, top)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("-x", "--xezim", default=os.path.join(REPO, "target", "release", "xezim"))
    ap.add_argument("--reps", type=int, default=3)
    ap.add_argument("--only", default="")
    ap.add_argument("--verilator", action="store_true")
    args = ap.parse_args()
    names = [n for n in BENCHES if not args.only or n in args.only.split(",")]

    print(f"{'bench':6} {'tool':9} {'wakes':>9} {'sim_s':>7} {'ns/wake':>8} {'insn/wake':>9}  check")
    tmp = tempfile.mkdtemp(prefix="evfloor-")
    try:
        for n in names:
            f, top, N, per, vfile = BENCHES[n]
            wakes = N * per
            src = os.path.join(HERE, f)
            w, i, line = median_run([args.xezim, "--no-cache", src], args.reps)
            w0, i0, _ = median_run([args.xezim, "--no-cache", "-GN=0", src], args.reps)
            sim_w, sim_i = max(w - w0, 0.0), max(i - i0, 0)
            print(f"{n:6} {'xezim':9} {wakes:9d} {sim_w:7.3f} {sim_w / wakes * 1e9:8.1f} "
                  f"{sim_i / wakes:9.0f}  {line}", flush=True)
            if args.verilator and vfile and shutil.which("verilator"):
                vsrc = os.path.join(HERE, vfile)
                vtop = os.path.splitext(vfile)[0]
                exe = build_verilator(vsrc, vtop, tmp)
                w, i, line = median_run([exe], args.reps, cwd=tmp)
                print(f"{n:6} {'verilator':9} {wakes:9d} {w:7.3f} {w / wakes * 1e9:8.1f} "
                      f"{i / wakes:9.0f}  {line}", flush=True)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
