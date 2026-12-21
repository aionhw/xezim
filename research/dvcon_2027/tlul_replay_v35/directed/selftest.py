"""Independent cycle model for runner tests only. Does not invoke HDL."""

import run


def model(t, v, b):
    start, n, op = run.TESTS[t]
    mode = [0, op, 2, 3][b]
    q = {}
    d = 0
    ds = 0
    issued = retired = 0
    log = []
    for i in range(1, 102):
        on = start <= i < start + n
        if mode and i in (start, start + n):
            phase = "force" if i == start else "release"
            log.append(f"CONTROL|phase={phase}|mode={mode}|cycle={i - 1}")
        throttle = on and mode == 1
        log.append(f"ENV|{i}|{int(throttle)}|{int(on and mode == 2)}")
        a, s, addr, data = run.stimulus(t)[min(1, issued)]
        av = issued < 2
        ar = not throttle and s not in q and (i - 1) % 11 not in (8, 9)
        dr = (t == "free" or i not in (18, 19, 20)) and not (on and mode == 4)
        fields = dict(
            cycle=i,
            av=av,
            ar=ar,
            aop=a,
            asz=2,
            asrc=s,
            addr=addr,
            mask=15,
            adata=data,
            dv=bool(d),
            dr=dr,
            dop=ds == 9,
            dsz=2 if ds else 0,
            dsrc=ds,
            ddata=0,
            derr=0,
        )
        log.append("PIN|" + "|".join(f"{k}={int(x)}" for k, x in fields.items()))
        if (i >= 28 and retired == 2) or i == 101:
            log.append(
                f"SIM_END|issued={issued}|retired={retired}|drained={int(retired == 2)}|cycle={i}"
            )
            return "\n".join(log)
        eligible = [x for x, y in q.items() if y <= i]
        if d:
            if dr or (d == 7 and (v == "clear" or (v == "arb" and 9 in eligible))):
                retired += int(dr)
                del q[d]
                d = 0
        elif eligible:
            ds = d = min(eligible)
        if av and ar:
            issued += 1
            q[s] = i + 13 + (((addr // 4) % 16 * 7 + s * 3) % 23)


for t in run.TESTS:
    for v in run.FAULTS:
        for b in range(4):
            log = model(t, v, b)
            rows, result = run.check(log, t, b)
            assert result["withdrawal"] == run.expected(t, v, b), (t, v, b)
            if b == 0:
                base = rows
            if b in (2, 3):
                assert rows == base
log = model("early", "clean", 1)
for bad in ["phase=release", "addr=80", "cycle=18|", "drained=1", "ENV|2|1", "dsz=2"]:
    assert bad in log
    try:
        run.check(log.replace(bad, bad + "9", 1), "early", 1)
    except Exception:
        continue
    raise AssertionError(bad)
print("60 model cases and 6 corrupt-log checks passed")
