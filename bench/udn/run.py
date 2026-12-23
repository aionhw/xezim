#!/usr/bin/env python3
"""Run every bench/udn case RUNS times and print the median wall time, the
cost above b_none, and each case's final line.

Wall time is start to finish of `xezim CASE.sv --no-cache`, so parsing and
elaboration are in it; they are a few milliseconds here against seconds of
simulation. Cases run in turn inside each round, so a busy machine slows all
of them alike.

--instructions also counts the instructions each run retires: with
`perf stat -e instructions` on Linux, and with `/usr/bin/time -l` on macOS
(its "instructions retired" line). The count includes parsing and
elaboration, like the wall time.

usage: python3 run.py [--xezim PATH] [--runs 3] [--instructions] [--json OUT] [CASE ...]
"""
import argparse
import json
import re
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ALL = ["b_none", "b_wreal", "b_pair", "b_struct", "b_structwhole", "b_struct6"]

ap = argparse.ArgumentParser()
ap.add_argument("--xezim", default=str(HERE.parents[1] / "target/release/xezim"))
ap.add_argument("--runs", type=int, default=3)
ap.add_argument("--json")
ap.add_argument("--args", default="", help="extra xezim arguments, space separated")
ap.add_argument("--instructions", action="store_true",
                help="also count retired instructions (perf on Linux, time -l on macOS)")
ap.add_argument("cases", nargs="*")
a = ap.parse_args()
cases = a.cases or ALL
if "b_none" not in cases:
    cases = ["b_none"] + cases

if a.instructions and sys.platform == "darwin":
    COUNT = ["/usr/bin/time", "-l"]
    COUNT_RE = r"(\d+)\s+instructions retired"
elif a.instructions:
    COUNT = ["perf", "stat", "-x", ",", "-e", "instructions"]
    COUNT_RE = r"^(\d+),[^,]*,instructions"
else:
    COUNT = []

times = {c: [] for c in cases}
insns = {c: [] for c in cases}
final = {}
for _ in range(a.runs):
    for c in cases:
        cmd = [a.xezim, str(HERE / (c + ".sv")), "--no-cache"] + a.args.split()
        t0 = time.perf_counter()
        p = subprocess.run(COUNT + cmd, capture_output=True, text=True, cwd=HERE)
        dt = time.perf_counter() - t0
        if COUNT:
            n = re.search(COUNT_RE, p.stderr, re.M)
            if not n:
                sys.exit("%s: no instruction count in:\n%s" % (c, p.stderr[-2000:]))
            insns[c].append(int(n.group(1)))
        m = re.search(r"FINAL (.*)", p.stdout)
        if p.returncode != 0 or not m:
            sys.exit("%s failed (exit %d):\n%s\n%s" % (c, p.returncode, p.stdout[-2000:], p.stderr[-2000:]))
        final.setdefault(c, m.group(1).strip())
        if final[c] != m.group(1).strip():
            sys.exit("%s printed %r, then %r" % (c, final[c], m.group(1)))
        times[c].append(dt)

base = statistics.median(times["b_none"])
ver = subprocess.run([a.xezim, "--version"], capture_output=True, text=True).stdout.strip().splitlines()
print("xezim: %s" % (ver[0] if ver else a.xezim))
print("%-14s %9s %9s %9s  %-22s %s" % ("case", "median s", "above", "x b_pair", "spread s", "final"))
rows = {}
pair = statistics.median(times["b_pair"]) - base if "b_pair" in times else None
for c in cases:
    med = statistics.median(times[c])
    above = med - base
    rows[c] = {"median_s": med, "above_s": above, "runs_s": times[c], "final": final[c]}
    if COUNT:
        rows[c]["instructions"] = statistics.median(insns[c])
    print("%-14s %9.3f %9.3f %9s  %-22s %s" % (
        c, med, above,
        ("%.2f" % (above / pair)) if pair and c != "b_none" else "-",
        "%.3f-%.3f" % (min(times[c]), max(times[c])), final[c]))
if COUNT:
    ibase = statistics.median(insns["b_none"])
    print("%-14s %14s %14s" % ("case", "instructions", "above b_none"))
    for c in cases:
        n = statistics.median(insns[c])
        print("%-14s %14.0f %14.0f" % (c, n, n - ibase))
if a.json:
    Path(a.json).write_text(json.dumps({"xezim": ver, "args": a.args, "rows": rows}, indent=1))
