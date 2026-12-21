"""Optional provider-neutral replication. Use an output location outside the repo."""

import argparse
import json
import random
import sys
import tempfile

sys.dont_write_bytecode = True
from pathlib import Path

from ladder.prompts import render, trace, validate
from replay import ROOT, ft, layout, need, simulate


def read(p):
    return json.loads(p.read_text())


def pins(folder, engine, c, v, m=0, s=1, n=1):
    expected = ft.model(c, v, m, s, n)
    if engine == "model":
        return expected
    log = simulate(
        engine,
        folder,
        folder / (v + ".sv"),
        folder / "tb.sv",
        [
            "+STIM=stimulus.hex",
            "+NREQ=2",
            f"+CTRL_OP={m}",
            f"+CTRL_AT={s}",
            f"+CTRL_LEN={n}",
        ],
    )
    rows = ft.parse(log, m, s, n)
    need(rows == expected, "simulator/model disagreement")
    return rows


def step(d, job, engine):
    i, v, l = job
    c = layout("main", i)
    d.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        ft.generate(work, c)
        baseline = pins(work, engine, c, v)
        history = "\nBaseline\n" + trace(baseline)
        for turn in range(4):
            text = render(l, c, turn, history)
            prompt = d / f"prompt{turn}.txt"
            if not prompt.exists():
                prompt.write_text(text)
            need(prompt.read_text() == text, "modified prompt")
            response = d / f"answer{turn}.json"
            if not response.exists():
                print("Waiting for a fresh model response to", prompt)
                print("Save one JSON object in", response)
                return False
            q = read(response)
            validate(q, turn < 3)
            sealed = d / f"sealed{turn}.json"
            if not sealed.exists():
                ft.save(sealed, q)
            need(read(sealed) == q, "changed answer")
            if q["kind"] == "final":
                ft.save(d / "result.json", dict(assessment=q["assessment"], tests=turn))
                return True
            m = 1 if q["action"] == "request_throttle" else 4
            s, n = q["start"], q["length"]
            observed = {}
            for z in sorted({v, *ft.V[:2]}):
                base = pins(work, engine, c, z)
                for ctrl in (2, 3):
                    need(
                        pins(work, engine, c, z, ctrl, s, n) == base, "control mismatch"
                    )
                observed[z] = pins(work, engine, c, z, m, s, n)
            ok, diff = ft.contrast(c, [observed[z] for z in ft.V[:2]])
            gate = d / f"gate{turn}.json"
            if not gate.exists():
                ft.save(gate, dict(strict=ok, any_difference=diff))
            history += (
                "\nYour request "
                + json.dumps(q)
                + f"\nRerun {turn + 1}\n"
                + trace(observed[v])
            )


def main():
    p = argparse.ArgumentParser()
    p.add_argument("out", type=Path)
    p.add_argument("--engine", choices=["model", "icarus", "xezim"], default="model")
    p.add_argument("--seed", type=int)
    a = p.parse_args()
    out = a.out.resolve()
    need(out != ROOT and ROOT not in out.parents, "use a separate output directory")
    plan = out / "operator.json"
    if not plan.exists():
        need(a.seed is not None, "supply your own allocation seed for a new run")
        out.mkdir(parents=True)
        jobs = [[i, v, l] for i in range(6) for v in ft.V for l in range(1, 6)]
        random.Random(a.seed).shuffle(jobs)
        ft.save(plan, dict(engine=a.engine, seed=a.seed, jobs=jobs))
    cfg = read(plan)
    need(a.engine == cfg["engine"] and a.seed in (None, cfg["seed"]), "changed plan")
    for j, job in enumerate(cfg["jobs"]):
        d = out / f"trial{j:03}"
        if (d / "result.json").exists():
            continue
        if not step(d, job, a.engine):
            return
    print("All 90 trials recorded. Keep output outside version control.")


if __name__ == "__main__":
    main()
