#!/usr/bin/env python3
"""Attribute xezim's run time on one design to engine components.

Runs the design with a larger N under the macOS `sample` profiler (no
instrumentation, so no profile overhead), then assigns each sample to the
innermost frame that names a component:

  delayed queue    delayed NBAs, the timing wheel, delay evaluation
  NBA              nonblocking-assignment apply
  two-state        the two-state executor
  interp fallback  the statement/expression interpreter
  VM four-state    the bytecode VM and the four-state Value operations it calls
  VM in settle     VM work under the combinational settle (continuous
                   assigns, nettype resolution functions)
  settle           the combinational settle loop itself
  scheduler        event loop, edge detection, waiters, process dispatch

Usage:
  bench/perf/attribute.py -x <xezim> -d e2 [-N 3000000] [--secs 2] [--ns 1844]
  bench/perf/attribute.py --file saved.sample.txt

With --ns (the measured ns per unit from run.sh), each share is also given
in ns per unit. macOS only (`/usr/bin/sample`); on Linux use `perf record`
and the same rules on `perf script` stacks.
"""

import argparse
import collections
import os
import re
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))

RULES = [
    ("delayed queue", r"DelayedNba|delayed_nba|TimingWheel|intra_timing|delay_value_to_ticks|eval_delay_ticks"),
    ("NBA", r"apply_nba|exec_nba|nonblocking|_nba"),
    ("two-state", r"^two_state::|ts_store|ts_jit"),
    ("interp fallback", r"^(execution|evaluation|stmt_runner|statement_assignments|aggregate_assignments"
                        r"|aggregate_expressions|lvalue_dispatch|assignments|class_access|system_tasks)::"),
    ("VM four-state", r"exec_insns|exec_bytecode|^value::|jit_runtime|VmRegStack"),
    ("settle", r"^settling::"),
    ("scheduler", r"^(event_loop|edges|process_scopes|event_waiters|scheduled|fsms|setup|signal_commits"
                  r"|contexts|named_events|event_runs|process_bytecode|process_state)::|ProcCont"),
]


def short_name(sym):
    """Last three identifiers of a Rust v0-mangled symbol (module::Type::fn)."""
    if not sym.startswith("_R"):
        return sym
    toks, j = [], 0
    while j < len(sym):
        m = re.match(r"\d+", sym[j:])
        if not m:
            j += 1
            continue
        n, st = int(m.group(0)), j + len(m.group(0))
        if sym[st:st + 1] == "_":
            st += 1
        name = sym[st:st + n]
        if len(name) == n and re.match(r"^[A-Za-z_][A-Za-z0-9_]*$", name):
            toks.append(name)
            j = st + n
        else:
            j += len(m.group(0))
    toks = [t for t in toks if not re.match(r"^Cs[0-9A-Za-z]+$", t)]
    return "::".join(toks[-3:])


def leaf_stacks(text, thread="xezim-main"):
    """Leaf-sample counts per call path for one thread of a `sample` report."""
    leaves = collections.Counter()
    stack, inside = [], False

    def pop():
        col, fn, n, ch = stack.pop()
        if n - ch > 0:
            leaves[tuple(s[1] for s in stack) + (fn,)] += n - ch

    for line in text.split("\n"):
        if line.startswith("Total number"):
            break
        if re.match(r"^    \d+ Thread_", line):
            while stack:
                pop()
            inside = thread in line
            continue
        m = re.match(r"^[\s+!:|]*?(\d+) (\S.*)$", line)
        if not inside or not m:
            continue
        col = m.start(1)
        cnt = int(m.group(1))
        fn = short_name(m.group(2).split("  (in ")[0].split(" + ")[0].strip())
        while stack and stack[-1][0] >= col:
            pop()
        if stack:
            stack[-1][3] += cnt
        stack.append([col, fn, cnt, 0])
    while stack:
        pop()
    return leaves


def category(path):
    for fn in reversed(path):
        for name, rx in RULES:
            if re.search(rx, fn):
                if name == "VM four-state" and any(p.startswith("settling::") for p in path):
                    return "VM in settle"
                return name
    return "other"


def main():
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("-x", "--xezim")
    ap.add_argument("-d", "--design", help="e1 ... e7 or a full design name")
    ap.add_argument("-N", type=int, help="override the design's work count")
    ap.add_argument("--secs", type=int, default=2)
    ap.add_argument("--ns", type=float, help="measured ns per unit, to scale shares")
    ap.add_argument("--file", help="analyse a saved `sample` report instead")
    ap.add_argument("--top", type=int, default=12, help="self-time functions to list")
    a = ap.parse_args()

    if a.file:
        with open(a.file) as fh:
            text = fh.read()
    else:
        if not (a.xezim and a.design):
            ap.error("-x and -d, or --file")
        srcs = [f for f in sorted(os.listdir(HERE))
                if f.endswith(".sv") and (f[:-3] == a.design or f.startswith(a.design + "_"))]
        if not srcs:
            sys.exit("no design %s" % a.design)
        cmd = [a.xezim, "--simulate", "-s", "top", os.path.join(HERE, srcs[0]),
               "--no-cache", "--max-time", "0"]
        if a.N:
            cmd += ["-D", "N=%d" % a.N]
        p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(0.4)  # past parse and elaboration
        with tempfile.NamedTemporaryFile(suffix=".txt", delete=False) as tf:
            out = tf.name
        subprocess.run(["/usr/bin/sample", str(p.pid), str(a.secs), "-mayDie",
                        "-file", out], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if p.poll() is None:
            p.kill()
        p.wait()
        with open(out) as fh:
            text = fh.read()
        os.unlink(out)

    leaves = leaf_stacks(text)
    total = sum(leaves.values())
    if not total:
        sys.exit("no samples (did the run end before sampling? raise -N)")
    cats, selfs = collections.Counter(), collections.Counter()
    for path, n in leaves.items():
        cats[category(path)] += n
        selfs[path[-1]] += n
    print("%d samples" % total)
    for name, n in cats.most_common():
        share = n / total
        ns = " %7.0f ns/unit" % (share * a.ns) if a.ns else ""
        print("  %-16s %5.1f%%%s" % (name, 100 * share, ns))
    print("top self time:")
    for fn, n in selfs.most_common(a.top):
        print("  %5.1f%%  %s" % (100 * n / total, fn))


if __name__ == "__main__":
    main()
