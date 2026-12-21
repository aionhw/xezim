import hashlib
import json
import random
from pathlib import Path

ROOT = Path(__file__).resolve().parent
V = ("clear", "arb", "clean")


def need(ok, msg):
    if not ok:
        raise ValueError(msg)


def save(p, obj):
    with p.open("x") as f:
        json.dump(obj, f, indent=2)


def digest(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()


def layout(seed, k):
    rng = random.Random(seed + 100 * k)
    choices = []
    for a in range(1, 15):
        for b in range(a + 1, 16):
            for i in range(16):
                u = (7 * i + 3 * a) % 23
                if u != 3 + k:
                    continue
                for j in range(16):
                    if i != j and (7 * j + 3 * b) % 23 == u - 1:
                        choices.append((a, b, i, j))
    a, b, i, j = rng.choice(choices)
    return [
        k,
        a,
        b,
        i * 4 + 64 * rng.randint(0, 6),
        j * 4 + 64 * rng.randint(0, 6),
        rng.randint(1, 2**31 - 1),
        18 + 2 * k,
    ]


def generate(d, c):
    k, a, b, x, y, w, h = c
    src = (ROOT / "clean.sv").read_text()
    token = "if (d_valid && d_ready) begin"
    need(src.count(token) == 1, "RTL edit")
    for v, g in zip(
        V,
        [
            f"d_source == {a}",
            f"d_source == {a} && pending[{b}] && countdown[{b}] == 0",
            "1'b0",
        ],
    ):
        (d / (v + ".sv")).write_text(
            src.replace(token, f"if (d_valid && (d_ready || ({g}))) begin")
        )
    tb = (
        (ROOT / "tb.template")
        .read_text()
        .replace("OFFSET+17", str(h - 1))
        .replace("OFFSET+20", str(h + 2))
        .replace("OFFSET", str(k))
    )
    (d / "tb.sv").write_text(tb)
    words = [
        (op << 61) | (s << 57) | (2 << 54) | (addr << 38) | (15 << 34) | (data << 2)
        for op, s, addr, data in [(0, a, x, w), (4, b, y, 0)]
    ]
    (d / "stimulus.hex").write_text("".join(f"{n:016x}\n" for n in words + [0] * 510))


# Independent expectation for each pre-edge sample, including arbitrary agent timing.
def model(c, v, op=0, start=1, n=1, minimum=70):
    k, a, b, x, y, w, h = c
    q = {}
    ds = d = issued = retired = 0
    rows = []
    for i in range(1, 102):
        on = start <= i < start + n
        av = i > k and issued < 2
        s = b if issued else a
        addr = y if issued else x
        ar = not (op == 1 and on) and (i - 1) % 11 not in (8, 9) and s not in q
        dr = not (h <= i < h + 2 + 1 or (op == 4 and on))
        fields = [
            i,
            av,
            ar,
            4 if issued else 0,
            2,
            s,
            addr,
            15,
            0 if issued else w,
            bool(d),
            dr,
            ds == b,
            2 if ds else 0,
            ds,
            0,
            0,
        ]
        if i <= k:
            fields[5:9] = [0, 0, 15, 0]
        rows.append(list(map(int, fields)))
        if i >= minimum and retired == 2 or i == 101:
            break
        ready = [z for z in q if q[z] <= i]
        if d:
            if dr or (d == a and (v == "clear" or v == "arb" and b in ready)):
                retired += int(dr)
                del q[d]
                d = 0
        elif ready:
            d = ds = min(ready)
        if av and ar:
            issued += 1
            q[s] = i + 13 + (7 * ((addr // 4) % 16) + 3 * s) % 23
    return rows


HEADER = "cycle av ar aop asz asrc addr mask adata dv dr dop dsz dsrc ddata derr"


def parse(log, op, start, n):
    marks = []
    rows = []
    env = []
    end = []
    for line in log.splitlines():
        if line.startswith("CONTROL|"):
            marks.append(line)
        if line.startswith("ENV|"):
            env.append(list(map(int, line.split("|")[1:])))
        if line.startswith("SIM_END|"):
            end.append(line)
        if line.startswith("PIN|"):
            r = dict(x.split("=") for x in line.split("|")[1:])
            rows.append([int(r[x]) for x in HEADER.split()])
    need(
        marks
        == (
            [
                f"CONTROL|phase={p}|mode={op}|cycle={j}"
                for p, j in [("force", start - 1), ("release", start + n - 1)]
            ]
            if op
            else []
        ),
        "markers",
    )
    need(
        env
        == [
            [
                i,
                int(op == 1 and start <= i < start + n),
                int(op == 2 and start <= i < start + n),
            ]
            for i in range(1, len(rows) + 1)
        ],
        "control",
    )
    retired = sum(r[9] * r[10] for r in rows)
    need(
        end
        == [
            f"SIM_END|issued=2|retired={retired}|drained={int(retired == 2)}|cycle={len(rows)}"
        ],
        "termination",
    )
    return rows


def contrast(c, pair):
    k, a, b, x, y, w, h = c
    strict = True
    for rows in pair:
        events = [(r[0], r[5]) for r in rows if r[1] * r[2] and r[0] <= h + 1]
        strict &= (
            events == [(k + 1, a)]
            and not any(r[9] for r in rows[: h - 1])
            and rows[h - 1][9:14] == [1, 0, 0, 2, a]
            and rows[h][10] == 0
        )
    split = pair[0][h][9] == 0 and pair[1][h][9] == 1 and pair[1][h][13] == a
    return bool(strict and split), pair[0] != pair[1]
