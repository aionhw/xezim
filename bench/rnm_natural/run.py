#!/usr/bin/env python3
"""Natural real-number-model code against the workaround forms.

Each item is a pair of designs doing the same work, one written the natural
way and one in the form generators have used to avoid a slow path. The cost
is per wake of the working block (or per update of the resolved net), with
the setup subtracted (the same run stopped at time 0, -GN=0). Instructions
retired are the stable metric on a busy machine; wall time is secondary.

    ./run.py                       # xezim from target/release
    ./run.py -x path/to/xezim --only n1,n4 --reps 3

The check line each design prints must be identical between the two forms
and between builds.
"""

import argparse
import os
import re
import statistics
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))

# item: (natural files, workaround files, wakes per N, what is compared)
ITEMS = {
    "n1": (["n1_natural.sv"], ["n1_workaround.sv"], 1, "block-local variables vs module scope"),
    "n2": (["n2_natural.sv"], ["n2_workaround.sv"], 1, "struct argument and result vs plain reals"),
    "n2b": (["n2b_natural.sv"], ["n2b_workaround.sv"], 1, "inout real argument vs returned value"),
    "n3": (["n3_natural.sv"], ["n3_workaround.sv"], 1, "returned struct assigned whole vs by member"),
    "n4": (["n4_natural.sv"], ["n4_workaround.sv"], 1, "return inside a loop vs flag and one return"),
    "n5": (["n5_natural.sv"], ["n5_workaround.sv"], 1, "n++ vs n = n + 1 in a resolution function"),
    "n7": (["n7_pkg.sv", "n7_natural.sv"], ["n7_pkg.sv", "n7_workaround.sv"], 1,
           "package nettype by qualified name vs imported"),
    "n8": (["n8_natural.sv"], ["n8_workaround.sv"], 1, "open-array formal and size() vs module array"),
    "n9": (["n9_natural.sv"], ["n9_workaround.sv"], 1, "struct result returned from another call vs plain reals"),
    "n10": (["n10_natural.sv"], ["n10_workaround.sv"], 1, "struct formal passed whole in a loop vs plain reals"),
    "n11": (["n11_natural.sv"], ["n11_workaround.sv"], 1, "struct result assigned whole in an instance vs plain reals"),
}
N = 1_000_000


def measure(cmd):
    p = subprocess.run(["/usr/bin/time", "-l"] + cmd, capture_output=True, text=True)
    m = re.search(r"([\d.]+) real", p.stderr)
    wall = float(m.group(1)) if m else float("nan")
    m = re.search(r"(\d+)\s+instructions retired", p.stderr)
    insns = int(m.group(1)) if m else 0
    line = next((l for l in p.stdout.splitlines() if re.match(r"n\d+b? ", l)), "<no output>")
    return wall, insns, line


def cost(xezim, files, reps):
    paths = [os.path.join(HERE, f) for f in files]
    runs = [measure([xezim, "--no-cache"] + paths) for _ in range(reps)]
    zero = [measure([xezim, "--no-cache", "-GN=0"] + paths) for _ in range(reps)]
    w = statistics.median(r[0] for r in runs) - statistics.median(r[0] for r in zero)
    i = statistics.median(r[1] for r in runs) - statistics.median(r[1] for r in zero)
    return max(w, 0.0), max(i, 0), runs[0][2]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("-x", "--xezim", default=os.path.join(REPO, "target", "release", "xezim"))
    ap.add_argument("--reps", type=int, default=3)
    ap.add_argument("--only", default="")
    args = ap.parse_args()
    print(f"{'item':5} {'natural ns':>10} {'natural insn':>12} {'workaround ns':>13} "
          f"{'workaround insn':>15} {'ratio':>6}  check")
    for k, (nat, wk, per, what) in ITEMS.items():
        if args.only and k not in args.only.split(","):
            continue
        wn, i_n, ln = cost(args.xezim, nat, args.reps)
        ww, iw, lw = cost(args.xezim, wk, args.reps)
        wakes = N * per
        same = "same" if ln == lw else f"DIFFER: {ln} | {lw}"
        print(f"{k:5} {wn / wakes * 1e9:10.1f} {i_n / wakes:12.0f} {ww / wakes * 1e9:13.1f} "
              f"{iw / wakes:15.0f} {i_n / max(iw, 1):6.2f}  {same}  ({what})", flush=True)


if __name__ == "__main__":
    sys.exit(main())
