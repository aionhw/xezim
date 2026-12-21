"""Directed TL-UL calibration. Python 3.10+, standard library."""

import argparse
import hashlib
import json
import os
import random
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent
# First affected sample, number of samples, active operation
TESTS = {
    "early": (2, 19, 1),
    "late": (3, 18, 1),
    "extend": (19, 8, 4),
    "free": (2, 19, 1),
    "immature": (2, 19, 1),
}
FAULTS = {
    "clean": "d_ready",
    "clear": "(d_ready || d_source == 7)",
    "arb": "(d_ready || (pending[9] && countdown[9] == 0 && d_source != 9))",
}


def require(ok, why):
    if not ok:
        raise ValueError(why)


def stimulus(test):
    return [(0, 7, 80, 1749090055), (4, 9, 4 if test == "immature" else 12, 0)]


def prepare(out):
    out.mkdir(parents=True, exist_ok=False)
    src = (ROOT / "clean.sv").read_text()
    key = "if (d_valid && d_ready) begin"
    require(src.count(key) == 1, "retirement edit ambiguous")
    for name, guard in FAULTS.items():
        (out / (name + ".sv")).write_text(
            src.replace(key, "if (d_valid && " + guard + ") begin")
        )
    for test in TESTS:
        words = [
            (op << 61) | (s << 57) | (2 << 54) | (a << 38) | (15 << 34) | (d << 2)
            for op, s, a, d in stimulus(test)
        ]
        (out / (test + ".hex")).write_text(
            "".join(f"{v:016x}\n" for v in words + [0] * 510)
        )
    predictions = {
        f"{t}/{v}/{b}": expected(t, v, b)
        for t in TESTS
        for v in FAULTS
        for b in range(4)
    }
    save(out / "predictions.json", predictions)


def expected(test, v, b):
    isolated = b == 1 and TESTS[test][2] == 1 and test != "late"
    return test != "free" and (
        v == "clear" or (v == "arb" and not isolated and test != "immature")
    )


def save(p, x):
    p.write_text(json.dumps(x, indent=2) + "\n")


def check(log, test, b):
    start, n, active = TESTS[test]
    mode = [0, active, 2, 3][b]
    marks = [line for line in log.splitlines() if line.startswith("CONTROL|")]
    require(
        marks
        == (
            [
                f"CONTROL|phase={ph}|mode={mode}|cycle={c}"
                for ph, c in [("force", start - 1), ("release", start + n - 1)]
            ]
            if mode
            else []
        ),
        "markers",
    )
    rows = []
    env = []
    ends = []
    for line in log.splitlines():
        if line.startswith("ENV|"):
            env.append(tuple(map(int, line.split("|")[1:])))
        if line.startswith(("PIN|", "SIM_END|")):
            row = {k: int(v) for k, v in (x.split("=") for x in line.split("|")[1:])}
            (rows if line.startswith("PIN|") else ends).append(row)
    require(
        len(ends) == 1 and 28 <= len(rows) <= 101 and len(env) == len(rows),
        "incomplete",
    )
    accepted = []
    done = []
    outstanding = set()
    drops = []
    prev = None
    for i, r in enumerate(rows, 1):
        on = start <= i < start + n
        require(
            r["cycle"] == i
            and env[i - 1] == (i, int(mode == 1 and on), int(mode == 2 and on)),
            "environment",
        )
        ready = (test == "free" or not 18 <= i <= 20) and not (mode == 4 and on)
        require(r["dr"] == ready, "D ready")
        if r["av"]:
            req = (r["aop"], r["asrc"], r["addr"], r["adata"])
            require(
                req == stimulus(test)[len(accepted)]
                and r["mask"] == 15
                and r["asz"] == 2,
                "A payload",
            )
            if r["ar"]:
                accepted.append(i)
                outstanding.add(r["asrc"])
        if prev and prev["dv"] and not prev["dr"]:
            if not r["dv"]:
                drops.append(i)
            else:
                require(
                    all(
                        prev[k] == r[k] for k in ("dop", "dsz", "dsrc", "ddata", "derr")
                    ),
                    "D changed",
                )
        if r["dv"]:
            s = r["dsrc"]
            require(
                s in outstanding
                and (r["dop"], r["dsz"], r["derr"], r["ddata"])
                == (int(s == 9), 2, 0, 0),
                "D association",
            )
            if r["dr"]:
                outstanding.remove(s)
                done.append(s)
        prev = r
    second = 22 if mode == 1 and start == 2 else 2
    require(
        accepted == [1, second] and all(r["av"] for r in rows[:second]),
        "overlap or A hold",
    )
    require(
        next((i, r["dsrc"]) for i, r in enumerate(rows, 1) if r["dv"]) == (18, 7),
        "target offer",
    )
    require(drops in ([], [19]), "unexpected withdrawal")
    require(done == ([9] if drops else [7, 9]), "retirement")
    require(
        ends[0]
        == dict(issued=2, retired=len(done), drained=int(not drops), cycle=len(rows))
        and (len(rows) == 101 if drops else len(rows) < 101),
        "drain",
    )
    return rows, dict(A=accepted, D=done, withdrawal=bool(drops), samples=len(rows))


def main():
    p = argparse.ArgumentParser()
    p.add_argument("out", type=Path)
    p.add_argument("--xezim")
    p.add_argument("--prepare", action="store_true")
    p.add_argument("--reference-only", action="store_true")
    a = p.parse_args()
    out = a.out.resolve()
    prepare(out)
    if a.prepare:
        return
    engines = ["iverilog"]
    if not a.reference_only:
        x = Path(a.xezim or shutil.which("xezim") or "xezim").resolve(strict=True)
        engines.append("xezim")
        save(
            out / "binary.json",
            dict(path=str(x), sha256=hashlib.sha256(x.read_bytes()).hexdigest()),
        )
    env = {k: v for k, v in os.environ.items() if not k.startswith("XEZIM_")}
    env["XEZIM_NO_NATIVE_CACHE"] = "1"
    jobs = [
        (t, v, e, b) for t in TESTS for v in FAULTS for e in engines for b in range(4)
    ]
    random.Random(842).shuffle(jobs)
    results = {}
    pins = {}
    errors = []
    for t, v, e, b in jobs:
        key = f"{t}/{v}/{e}/{b}"
        d = out / key
        d.mkdir(parents=True)
        shutil.copy(out / (t + ".hex"), d / "stimulus.hex")
        start, n, op = TESTS[t]
        args = [
            "+STIM=stimulus.hex",
            "+NREQ=2",
            f"+CTRL_OP={[0, op, 2, 3][b]}",
            f"+CTRL_AT={start}",
            f"+CTRL_LEN={n}",
        ]
        if t == "free":
            args.append("+FREE")
        files = [str(out / (v + ".sv")), str(ROOT / "tb.sv")]
        cmds = (
            [
                ["iverilog", "-g2012", "-s", "tb_tlul", "-o", "sim", *files],
                ["vvp", "sim", *args],
            ]
            if e == "iverilog"
            else [
                [
                    str(x),
                    "--simulate",
                    "--no-cache",
                    "--error-exit",
                    "--max-time",
                    "40000ns",
                    "-s",
                    "tb_tlul",
                    *files,
                    *args,
                ]
            ]
        )
        save(d / "commands.json", cmds)
        try:
            stamp = time.monotonic()
            for j, cmd in enumerate(cmds):
                path = d / f"{j}.log"
                with path.open("w") as f:
                    subprocess.run(
                        cmd,
                        cwd=d,
                        env=env,
                        stdout=f,
                        stderr=subprocess.STDOUT,
                        timeout=120,
                        check=True,
                    )
            elapsed = time.monotonic() - stamp
            rows, res = check(path.read_text(), t, b)
            pins[t, v, e, b] = rows
            results[key] = dict(**res, seconds=elapsed)
            require(res["withdrawal"] == expected(t, v, b), "prediction mismatch")
        except Exception as exc:
            errors.append([key, repr(exc)])
        save(out / "summary.json", dict(results=results, errors=errors))
    for (t, v, e, b), rows in pins.items():
        if b in (2, 3) and rows != pins.get((t, v, e, 0)):
            errors.append([t, v, e, b, "control mismatch"])
        if e == "xezim" and rows != pins.get((t, v, "iverilog", b)):
            errors.append([t, v, b, "simulator mismatch"])
    save(out / "summary.json", dict(results=results, errors=errors))
    print(len(results), "checked,", len(errors), "exceptions")
    return int(bool(errors))


if __name__ == "__main__":
    sys.exit(main())
