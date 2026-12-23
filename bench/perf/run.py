#!/usr/bin/env python3
"""Event-driven benchmark runner: xezim builds against a native reference.

Runs every design in this directory on one or more xezim binaries and on
Verilator, and writes a markdown table and a JSON file. See README.md.

Method, per design and simulator:
  * a warm-up run (discarded), then `--reps` pairs of runs: the full design,
    and the same design stopped at time 0 (`+bench_setup`), which measures
    parse, elaboration and start-up;
  * medians of each; sim = total - setup, for wall time and for
    instructions retired;
  * divided by the event or cycle count the design prints on its CHECKSUM
    line, which must be identical across simulators.
"""

import argparse
import json
import os
import platform
import re
import shutil
import statistics
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))


def designs(selected):
    out = []
    for f in sorted(os.listdir(HERE)):
        m = re.match(r"(e\d+)_\w+\.sv$", f)
        if not m:
            continue
        name = f[:-3]
        if selected and m.group(1) not in selected and name not in selected:
            continue
        src = os.path.join(HERE, f)
        with open(src) as fh:
            text = fh.read()
        out.append({"name": name, "src": src,
                    "xezim_only": "bench: xezim-only" in text})
    return out


def counter_cmd():
    """Wrap a command so its instructions retired can be read back."""
    if sys.platform == "darwin" and os.path.exists("/usr/bin/time"):
        return ["/usr/bin/time", "-l"], r"(\d+)\s+instructions retired"
    if shutil.which("perf"):
        return (["perf", "stat", "-x,", "-e", "instructions:u"],
                r"^(\d+),[^,]*,instructions")
    return [], None


def measure(cmd, timeout):
    wrap, pat = counter_cmd()
    t0 = time.perf_counter()
    try:
        p = subprocess.run(wrap + cmd, stdin=subprocess.DEVNULL,
                           capture_output=True, text=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        return {"ok": False, "error": "timeout after %ds" % timeout}
    wall = time.perf_counter() - t0
    insns = None
    if pat:
        m = re.search(pat, p.stderr, re.M)
        if m:
            insns = int(m.group(1))
    out = p.stdout + p.stderr
    cks = [l.strip() for l in out.splitlines() if l.startswith("CHECKSUM ")]
    r = {"ok": p.returncode == 0, "wall": wall, "insns": insns,
         "checksum": cks[0] if cks else None, "rc": p.returncode}
    if not r["ok"]:
        r["error"] = "exit %d: %s" % (p.returncode, out.strip()[-400:])
    return r


def units(checksum):
    m = re.search(r"\b(events|cycles)=(\d+)", checksum or "")
    return (m.group(1)[:-1], int(m.group(2))) if m else (None, None)


def bench_one(cmd, setup_cmd, reps, timeout):
    """Median-of-reps total and setup runs, after one warm-up."""
    warm = measure(setup_cmd, timeout)
    if not warm["ok"]:
        return {"status": "fail", "error": warm.get("error")}
    full, setup = [], []
    for _ in range(reps):
        s = measure(setup_cmd, timeout)
        f = measure(cmd, timeout)
        for r in (s, f):
            if not r["ok"]:
                return {"status": "fail", "error": r.get("error")}
        if f["checksum"] is None:
            return {"status": "fail", "error": "no CHECKSUM line"}
        setup.append(s)
        full.append(f)
    cks = {f["checksum"] for f in full}
    if len(cks) != 1:
        return {"status": "fail", "error": "checksum differs between reps"}
    med = lambda rs, k: statistics.median(r[k] for r in rs) \
        if all(r[k] is not None for r in rs) else None
    res = {"status": "ok", "checksum": full[0]["checksum"],
           "total_s": med(full, "wall"), "setup_s": med(setup, "wall"),
           "total_insns": med(full, "insns"), "setup_insns": med(setup, "insns"),
           "walls_s": [f["wall"] for f in full]}
    unit, n = units(res["checksum"])
    res["unit"], res["count"] = unit, n
    res["sim_s"] = max(res["total_s"] - res["setup_s"], 0.0)
    if res["total_insns"] is not None and res["setup_insns"] is not None:
        res["sim_insns"] = res["total_insns"] - res["setup_insns"]
    else:
        res["sim_insns"] = None
    if n:
        res["ns_per_unit"] = res["sim_s"] * 1e9 / n
        res["insns_per_unit"] = (res["sim_insns"] / n
                                 if res["sim_insns"] is not None else None)
    return res


def xezim_cmds(binary, src, extra):
    base = [binary, "--simulate", "-s", "top", src, "--no-cache",
            "--max-time", "0"] + extra
    return base, base + ["+bench_setup"]


def verilator_build(vl, src, build_dir, flags, timeout):
    os.makedirs(build_dir, exist_ok=True)
    cmd = [vl, "--binary", "--timing", "-O3", "-Wno-fatal",
           "--top-module", "top", "-Mdir", build_dir, "-o", "vsim"] \
        + flags + [src]
    t0 = time.perf_counter()
    try:
        p = subprocess.run(cmd, stdin=subprocess.DEVNULL, capture_output=True,
                           text=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        return None, None, "compile timeout"
    dt = time.perf_counter() - t0
    exe = os.path.join(build_dir, "vsim")
    if p.returncode != 0 or not os.path.exists(exe):
        return None, dt, "compile failed: " + (p.stdout + p.stderr).strip()[-400:]
    return exe, dt, None


def version(cmd):
    try:
        p = subprocess.run(cmd, capture_output=True, text=True, timeout=30)
        lines = [l for l in (p.stdout + p.stderr).splitlines() if l.strip()]
        return " ".join(lines[:2])
    except Exception:
        return None


def cpu_name():
    if sys.platform == "darwin":
        v = version(["sysctl", "-n", "machdep.cpu.brand_string"])
        if v:
            return v
    try:
        with open("/proc/cpuinfo") as fh:
            for l in fh:
                if l.startswith("model name"):
                    return l.split(":", 1)[1].strip()
    except OSError:
        pass
    return platform.processor() or platform.machine()


def fmt(v, spec):
    return format(v, spec) if v is not None else "-"


def report_md(meta, rows, sims, ref):
    L = []
    L.append("Machine: %s, %s. Median of %d; sim = total - setup (setup = the "
             "same design stopped at time 0)." % (meta["cpu"], meta["os"], meta["reps"]))
    L.append("")
    for s in sims:
        L.append("- `%s`: %s" % (s["label"], s.get("version") or "?"))
    L.append("")
    hdr = ["design", "unit"]
    for s in sims:
        hdr += ["%s ns/unit" % s["label"], "%s insns/unit" % s["label"]]
    xl = [s for s in sims if s["kind"] == "xezim"]
    if ref:
        hdr += ["gap %s" % s["label"] for s in xl]
        hdr += ["insn gap %s" % s["label"] for s in xl]
    hdr += ["checksums"]
    L.append("| " + " | ".join(hdr) + " |")
    L.append("|" + "---|" * len(hdr))
    for r in rows:
        line = [r["design"], r.get("unit") or "-"]
        for s in sims:
            c = r["sims"].get(s["label"], {})
            if c.get("status") == "n/a":
                line += ["n/a", "n/a"]
            elif c.get("status") != "ok":
                line += ["FAIL", "FAIL"]
            else:
                line += [fmt(c.get("ns_per_unit"), ",.0f"),
                         fmt(c.get("insns_per_unit"), ",.0f")]
        if ref:
            for s in xl:
                g = r["gaps"].get(s["label"])
                line.append(("%.1fx" % g["ns"]) if g else "n/a")
            for s in xl:
                g = r["gaps"].get(s["label"])
                line.append(("%.1fx" % g["insns"]) if g and "insns" in g else "n/a")
        line.append(r["checksum_status"])
        L.append("| " + " | ".join(line) + " |")
    if ref:
        L.append("")
        L.append("gap = xezim ns/unit / %s ns/unit; insn gap = the same ratio for "
                 "instructions retired per unit." % ref)
    vc = [(r["design"], r["sims"][ref]["compile_s"]) for r in rows
          if ref and r["sims"].get(ref, {}).get("compile_s") is not None]
    if vc:
        L.append("")
        L.append("%s compile time (not in the table): " % ref
                 + ", ".join("%s %.1f s" % (d, t) for d, t in vc) + ".")
    return "\n".join(L) + "\n"


def main():
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("-x", "--xezim", action="append", metavar="LABEL=PATH",
                    help="xezim binary to measure (repeatable); default "
                         "xezim=<repo>/target/release/xezim")
    ap.add_argument("--verilator", default="verilator",
                    help="Verilator executable, or 'none' to skip")
    ap.add_argument("--vl-flags", default="-CFLAGS -ffp-contract=off",
                    help="extra Verilator flags (default keeps the C++ "
                         "compiler from fusing a*b+c, so real results match)")
    ap.add_argument("-d", "--designs", default="",
                    help="comma list of designs (e1,e3 or full names)")
    ap.add_argument("-r", "--reps", type=int, default=3)
    ap.add_argument("-o", "--out", default=os.path.join(HERE, "results"))
    ap.add_argument("--timeout", type=int, default=300)
    ap.add_argument("--xezim-args", default="",
                    help="extra arguments for every xezim run")
    ap.add_argument("--profile", action="store_true",
                    help="also run each design once per xezim with --profile "
                         "and save the [PROF] report next to the results")
    a = ap.parse_args()

    sims = []
    for spec in a.xezim or ["xezim=" + os.path.join(REPO, "target/release/xezim")]:
        label, _, path = spec.partition("=")
        if not path:
            label, path = os.path.basename(spec), spec
        path = os.path.expanduser(path)
        if not os.path.exists(path):
            sys.exit("xezim binary not found: %s" % path)
        sims.append({"label": label, "kind": "xezim", "path": path,
                     "version": version([path, "-V"])})
    ref = None
    if a.verilator != "none":
        vl = shutil.which(a.verilator) or a.verilator
        if not os.path.exists(vl):
            sys.exit("verilator not found: %s (use --verilator none)" % a.verilator)
        ref = "verilator"
        sims.append({"label": ref, "kind": "verilator", "path": vl,
                     "version": version([vl, "--version"])})

    os.makedirs(a.out, exist_ok=True)
    build_root = os.path.join(a.out, "vl_build")
    xargs = a.xezim_args.split()
    sel = [s for s in a.designs.split(",") if s]
    rows = []
    for d in designs(sel):
        row = {"design": d["name"], "sims": {}, "gaps": {}}
        for s in sims:
            print("[bench] %-18s %-12s ..." % (d["name"], s["label"]),
                  end="", flush=True)
            if s["kind"] == "verilator":
                if d["xezim_only"]:
                    row["sims"][s["label"]] = {"status": "n/a"}
                    print(" n/a")
                    continue
                exe, ct, err = verilator_build(
                    s["path"], d["src"], os.path.join(build_root, d["name"]),
                    a.vl_flags.split(), a.timeout)
                if err:
                    row["sims"][s["label"]] = {"status": "fail", "error": err,
                                               "compile_s": ct}
                    print(" " + err.splitlines()[0])
                    continue
                res = bench_one([exe], [exe, "+bench_setup"], a.reps, a.timeout)
                res["compile_s"] = ct
            else:
                full, setup = xezim_cmds(s["path"], d["src"], xargs)
                res = bench_one(full, setup, a.reps, a.timeout)
                if a.profile and res.get("status") == "ok":
                    p = subprocess.run(full + ["--profile"], capture_output=True,
                                       text=True, stdin=subprocess.DEVNULL,
                                       timeout=a.timeout * 5)
                    pf = os.path.join(a.out, "%s.%s.prof.txt" % (d["name"], s["label"]))
                    with open(pf, "w") as fh:
                        fh.write(p.stdout + p.stderr)
            row["sims"][s["label"]] = res
            if res.get("status") == "ok":
                print(" %8.3f s total, %8.0f ns/%s, %s insns/%s" % (
                    res["total_s"], res.get("ns_per_unit", 0), res["unit"],
                    fmt(res.get("insns_per_unit"), ",.0f"), res["unit"]))
            else:
                print(" FAIL: %s" % (res.get("error") or "")[:200])
        oks = {k: v for k, v in row["sims"].items() if v.get("status") == "ok"}
        row["unit"] = next((v["unit"] for v in oks.values()), None)
        cks = {v["checksum"] for v in oks.values()}
        if len(oks) < len([v for v in row["sims"].values() if v.get("status") != "n/a"]):
            row["checksum_status"] = "FAIL"
        elif len(cks) > 1:
            row["checksum_status"] = "MISMATCH"
        else:
            row["checksum_status"] = "match" if len(oks) > 1 else "single"
        r = oks.get(ref) if ref else None
        if r and r.get("ns_per_unit"):
            for s in sims:
                c = oks.get(s["label"])
                if s["kind"] == "xezim" and c and c.get("ns_per_unit") is not None:
                    g = {"ns": c["ns_per_unit"] / r["ns_per_unit"]}
                    if c.get("insns_per_unit") and r.get("insns_per_unit"):
                        g["insns"] = c["insns_per_unit"] / r["insns_per_unit"]
                    row["gaps"][s["label"]] = g
        rows.append(row)

    meta = {"cpu": cpu_name(), "os": "%s %s" % (platform.system(), platform.machine()),
            "reps": a.reps, "date": time.strftime("%Y-%m-%d"),
            "verilator_flags": "--binary --timing -O3 " + a.vl_flags,
            "sims": [{k: s[k] for k in ("label", "kind", "version")} for s in sims]}
    md = report_md(meta, rows, sims, ref)
    with open(os.path.join(a.out, "results.md"), "w") as fh:
        fh.write(md)
    with open(os.path.join(a.out, "results.json"), "w") as fh:
        json.dump({"meta": meta, "rows": rows}, fh, indent=1)
    print()
    print(md)
    bad = [r["design"] for r in rows if r["checksum_status"] in ("FAIL", "MISMATCH")]
    if bad:
        print("checksum problems: " + ", ".join(bad), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
