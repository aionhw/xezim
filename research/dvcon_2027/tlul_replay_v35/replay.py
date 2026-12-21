"""Replay the Xezim TL-UL study. No network or model required."""

import sys

sys.dont_write_bytecode = True
import argparse
import csv
import hashlib
import json
import os
import shutil
import statistics
import subprocess
import tempfile
from collections import Counter, defaultdict
from itertools import zip_longest
from pathlib import Path

from ladder import fixture as ft
from ladder.fixture import need
from v7 import check_pins, generate_stimulus

ROOT = Path(__file__).resolve().parent
DATA = ROOT / "data"


def records(name):
    with (DATA / name).open(newline="") as f:
        return list(csv.DictReader(f))


def compare_samples(actual, expected, context, start=1):
    for sample, (observed, reference) in enumerate(zip_longest(actual, expected), start):
        if observed != reference:
            raise ValueError(
                f"{context}: first divergent sample {sample}: "
                f"observed={observed!r}, expected={reference!r}"
            )


def simulate(engine, work, dut, tb, args):
    files = [str(dut), str(tb)]
    env = {k: v for k, v in os.environ.items() if not k.startswith("XEZIM_")}
    env["XEZIM_NO_NATIVE_CACHE"] = "1"
    if engine == "icarus":
        binary = work / (dut.stem + ".vvp")
        if not binary.is_file():
            subprocess.run(
                ["iverilog", "-g2012", "-s", "tb_tlul", "-o", str(binary), *files],
                cwd=work,
                env=env,
                check=True,
                timeout=120,
            )
        cmd = ["vvp", str(binary)]
    else:
        cmd = [
            "xezim",
            "--simulate",
            "--no-cache",
            "--error-exit",
            "--max-time",
            "40000ns",
            "-s",
            "tb_tlul",
            *files,
        ]
    proc = subprocess.run(
        cmd + args,
        cwd=work,
        env=env,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        timeout=120,
    )
    need(proc.returncode == 0, proc.stdout[-1200:])
    return proc.stdout


def historical(work, engines):
    window = defaultdict(list)
    for r in records("window.csv"):
        window[r.pop("branch")].append({k: int(v) for k, v in r.items()})
    b = window["baseline"]
    need(b == window["unrelated"] == window["idempotent"], "historical controls")
    need(
        b[4]["dsrc"] == 7
        and b[4]["dv"] == 1
        and b[4]["dr"] == 0
        and b[5]["dv"] == 0
        and b[6]["dsrc"] == 9
        and b[6]["dv"] == b[6]["dr"] == 1,
        "Table III",
    )
    need(
        all(
            r["dsrc"] == 7 and r["dv"] == 1 and r["dr"] == int(r["cycle"] == 32)
            for r in window["repair"][4:14]
        ),
        "repair window",
    )
    print("III–IV  Source 7 stalls at 23, withdraws at 24. Repaired transfer at 32.")
    m = generate_stimulus.write(123, 96, work)
    source = (ROOT / "ladder/clean.sv").read_text()
    bad = work / "withdraw.sv"
    bad.write_text(
        source.replace("if (d_valid && d_ready) begin", "if (d_valid) begin")
    )
    histories = {}
    for e in engines:
        for faulty in [False, True]:
            logs = {}
            for mode, branch in [
                (0, "baseline"),
                (4, "experiment"),
                (2, "unrelated"),
                (3, "idempotent"),
            ]:
                log = simulate(
                    e,
                    work,
                    bad if faulty else ROOT / "ladder/clean.sv",
                    ROOT / "v7/tb.sv",
                    [
                        "+STIM=stimulus.hex",
                        "+NREQ=96",
                        f"+CTRL_OP={mode}",
                        "+CTRL_AT=23",
                        "+CTRL_LEN=8",
                    ],
                )
                rows, _ = check_pins.parse(log)
                logs[mode] = rows
                key = (faulty, mode)
                markers = [
                    line for line in log.splitlines()
                    if line.startswith(("CONTROL|", "ENV|", "SIM_END|"))
                ]
                if key in histories:
                    previous_rows, previous_markers = histories[key]
                    compare_samples(rows, previous_rows, f"{e} v7 {key}")
                    need(markers == previous_markers, f"{e} v7 marker mismatch {key}")
                else:
                    histories[key] = (rows, markers)
                if faulty or mode == 4:
                    compare_samples(
                        rows[18:34], window[branch if faulty else "repair"],
                        e + " v7 sampled window " + branch,
                        start=19,
                    )
                score = check_pins.evaluate(log, m)
                if faulty:
                    need(
                        rows[5]["asrc"] == 7
                        and rows[5]["addr"] == 80
                        and rows[5]["av"] == rows[5]["ar"] == 1,
                        "request at 6",
                    )
                    need(
                        score["issues"][0]
                        == dict(cycle=24, kind="d_stall_payload_instability"),
                        "first stall issue",
                    )
                    need(
                        next(r["cycle"] for r in rows if r["dv"] and r["dr"])
                        == (32 if mode == 4 else 25),
                        "first accepted D",
                    )
                    if mode == 4:
                        changed = next(
                            r["cycle"]
                            for r, b0 in zip(rows, logs[0])
                            if any(r[k] != b0[k] for k in r if k != "dr")
                        )
                        need(changed == 28, "first non-target difference")
                expected = (11 if mode == 4 else 12) if faulty else 0
                need(
                    score["total_issue_count"] == expected, e + " oracle " + str(score)
                )
                if not faulty and mode == 0:
                    fields = "a_accepted d_accepted max_outstanding distinct_reused_source_ids partial_writes zero_data_writes d_stall_samples cross_source_completion_inversions"
                    actual = [score[k] for k in fields.split()]
                    need(
                        actual == [96, 96, 16, 16, 25, 3, 132, 202],
                        "Table I " + str(actual),
                    )
                    print("I", e, fields, actual)
            for mode in (2, 3):
                compare_samples(logs[mode], logs[0], f"{e} v7 full control {mode}")
        print("IV", e, "faulty issues 12/11/12/12, repair 0/0/0/0")
    print("V   mode repairs clean median_s input output cached")
    for r in records("original.csv"):
        print(
            "   ",
            r["mode"],
            r["runtime_verified_repairs"],
            r["runtime_verified_clean"],
            format(float(r["median_trial_wall_seconds"]), ".2f"),
            *list(r.values())[-3:],
        )
    print("VI  mode compile_ms sim_ms invocation_ms peak_KiB bytes")
    for name in ["none", "vcd", "value", "native"]:
        rep = [r for r in records("recorder.csv") if r["mode"] == name]
        need(len(rep) == 3, "recorder repeats")
        vals = [
            statistics.median(float(r[k]) for r in rep)
            for k in ["compile_ms", "sim_ms", "wall_seconds", "peak_kib", "bytes"]
        ]
        print(
            "   ", name, *vals[:2], format(vals[2] * 1000, ".3f"), *map(int, vals[3:])
        )


def layout(phase, i):
    return ft.layout(739183 if phase == "main" else 12897, i)


def replay(work, engines):
    traces = {}
    for sha, runs in json.loads((DATA / "pins.json").read_text()).items():
        rows = []
        for count, *pins in runs:
            need(len(pins) == 15 and 0 < count <= 101, "trace framing")
            for _ in range(count):
                rows.append([len(rows) + 1, *pins])
        need(
            hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
            == sha,
            "trace digest",
        )
        traces[sha] = rows
    allrows = {}
    samples = 0
    for spec in records("conditions.csv"):
        phase, i, v, m, s, n, count, x, y = spec.values()
        i, m, s, n = map(int, [i, m, s, n])
        k = (phase, i, v, m, s, n)
        need(k not in allrows and x == y and v in ft.V, "condition " + str(k))
        c = layout(phase, i)
        rows = traces[x]
        need(len(rows) == int(count), "archived sample count " + str(k))
        compare_samples(rows, ft.model(c, v, m, s, n), f"reference {k}")
        if engines:
            d = work / (phase + str(i))
            if not d.exists():
                d.mkdir()
                ft.generate(d, c)
            for e in engines:
                log = simulate(
                    e,
                    d,
                    d / (v + ".sv"),
                    d / "tb.sv",
                    [
                        "+STIM=stimulus.hex",
                        "+NREQ=2",
                        f"+CTRL_OP={m}",
                        f"+CTRL_AT={s}",
                        f"+CTRL_LEN={n}",
                    ],
                )
                compare_samples(ft.parse(log, m, s, n), rows, f"{e} ladder {k}")
        allrows[k] = rows
        samples += len(rows)
    need((len(allrows), samples) == (451, 41955), "incorrect coverage")
    for (phase, i, v, m, s, n), rows in allrows.items():
        if m in (2, 3):
            compare_samples(rows, allrows[phase, i, v, 0, 1, 1], f"negative control {(phase, i, v, m, s, n)}")
        if m == 0 and v == "clear":
            need(
                rows
                == allrows[phase, i, "arb", 0, 1, 1]
                != allrows[phase, i, "clean", 0, 1, 1],
                "baseline",
            )
            need(
                ft.contrast(
                    layout(phase, i),
                    [allrows[phase, i, z, 1, i + 2, 24] for z in ft.V[:2]],
                )[0],
                "positive control",
            )
    print(
        "Matched",
        len(allrows),
        "conditions,",
        samples,
        "samples. Live engines:",
        engines or "none (archived pins + model)",
    )
    return allrows


def agreement(pairs):
    n = len(pairs)
    same = sum(a == b for a, b in pairs)
    x = Counter(a for a, b in pairs)
    y = Counter(b for a, b in pairs)
    products = sum(x[k] * y[k] for k in x)
    kappa = (same * n - products) / (n * n - products) if products != n * n else None
    return same, n, kappa


def results(rows):
    stats = defaultdict(list)
    truth = Counter()
    joint = Counter()
    counts = Counter()
    for name, items in [
        ("forecast_counts.csv", "CTPW"),
        ("diagnosis_counts.csv", "FEB"),
    ]:
        for r in records(name):
            a, b = r["claude"], r["gemini"]
            n = int(r["count"])
            l = int(r["level"])
            for j, k in enumerate(items):
                stats[k] += [(a[j], b[j])] * n
            if "attempt" in r:
                counts[int(r["attempt"])] += n
                stats["pass"] += [(a == "1111", b == "1111")] * n
                if a == b == "1111":
                    joint[l] += n
            elif a[0] == b[0] == r["family"]:
                truth[l, r["family"]] += n
    need(counts == {1: 87, 2: 41, 3: 5}, "attempt totals")
    print("VII  level tested first by_second exact_family (faulty only)")
    l0 = [r for r in records("historical_L0.csv") if r["clean"] == "0"]
    print("     L0", sum(int(r["sessions"]) for r in l0 if int(r["tests"])), "ungraded")
    tests = defaultdict(list)
    for l, i, seq in json.loads((DATA / "actions.json").read_text()):
        first = 0
        for j, (m, s, n, credited) in enumerate(seq, 1):
            need(
                m in (1, 4) and 1 <= s <= 40 and 1 <= n <= 24 and j <= 3,
                "invalid action",
            )
            pair = [rows["main", i, z, m, s, n] for z in ft.V[:2]]
            for z in ft.V[:2]:
                for ctrl in (2, 3):
                    need(("main", i, z, ctrl, s, n) in rows, "missing control")
            separated, _ = ft.contrast(layout("main", i), pair)
            if separated and credited and not first:
                first = j
        tests[l].append((i, bool(seq), first))
    for l in range(1, 6):
        cases = tests[l]
        need(
            Counter(i for i, _, _ in cases) == Counter({i: 2 for i in range(6)}),
            "layout coverage",
        )
        vals = [
            sum(t for _, t, _ in cases),
            sum(a == 1 for _, _, a in cases),
            sum(a in (1, 2) for _, _, a in cases),
            truth[l, "U"] + truth[l, "D"],
        ]
        print("     L" + str(l), *vals)
        need(
            vals
            == [
                12,
                [6, 5, 6, 12, 12][l - 1],
                [12, 11, 11, 12, 12][l - 1],
                [12, 11, 11, 12, 12][l - 1],
            ]
            and truth[l, "H"] == 6,
            "Table VII",
        )
    print("VIII criterion agreement kappa")
    for k in ["C", "T", "P", "W", "pass", "F", "E", "B"]:
        match, n, kap = agreement(stats[k])
        print(
            "    ",
            k,
            f"{match}/{n}",
            format(kap, ".3f") if kap is not None else "undefined",
        )
        need(
            (match, n)
            == dict(
                C=(133, 133),
                T=(129, 133),
                P=(116, 133),
                W=(133, 133),
                **{"pass": (131, 133)},
                F=(90, 90),
                E=(90, 90),
                B=(87, 90),
            )[k],
            "Table VIII",
        )
    accepted = (
        sum(a for a, b in stats["pass"]),
        sum(b for a, b in stats["pass"]),
        sum(joint.values()),
    )
    need(accepted == (67, 65, 65), "forecast totals")
    print("Forecast acceptance, Claude / Gemini / both:", *accepted)
    for limit in (3, 5):
        eligible = [x for l, seq in tests.items() if l <= limit for x in seq]
        correct = sum(
            n for (l, v), n in truth.items() if v in ("U", "D") and l <= limit
        )
        print(
            f"L1–L{limit} | first {sum(x[2] == 1 for x in eligible)} | eventual {sum(x[2] > 0 for x in eligible)} | exact {correct}/{len(eligible)} ({100 * correct / len(eligible):.1f}%)"
        )


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument(
        "--engine", choices=["offline", "icarus", "xezim", "both"], default="offline"
    )
    a = p.parse_args()
    engines = {"offline": [], "both": ["icarus", "xezim"]}.get(a.engine, [a.engine])
    for e in engines:
        for t in ["iverilog", "vvp"] if e == "icarus" else ["xezim"]:
            need(shutil.which(t), t + " not on PATH")
    with tempfile.TemporaryDirectory() as folder:
        base = Path(folder)
        historical(base, engines)
        results(replay(base, engines))
    print("PASS")
