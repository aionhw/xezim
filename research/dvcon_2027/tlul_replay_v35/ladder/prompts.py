from .fixture import HEADER, ROOT, need

BASE = (ROOT / "prompt.txt").read_text()
ACTIVE = """
You may finish immediately or request one rerun per turn, at most three total. Each starts from baseline. Choose one action. response_backpressure holds dr low. request_throttle blocks ar. Start is the first affected sample (1..40), length is 1..24 consecutive samples. Specify two competing causal explanations, how the action tests them, and observable predictions for each before seeing the result. Use this schema for a rerun
{"kind":"test","action":"response_backpressure|request_throttle","start":1,"length":1,"h1":"...","prediction1":"...","h2":"...","prediction2":"...","rationale":"..."}
"""


def trace(rows):
    groups = []
    for i, *pins in rows:
        if not groups or groups[-1][2] != pins:
            groups.append([i, i, pins])
        else:
            groups[-1][1] = i
    return (
        HEADER
        + "\n"
        + "\n".join(f"{lo}-{hi} " + " ".join(map(str, p)) for lo, hi, p in groups)
    )


def validate(q, allowed):
    need(type(q) == dict, "format")
    if q.get("kind") == "final":
        need(
            q.get("assessment") in ("fault", "clean", "uncertain")
            and type(q.get("confidence")) in (int, float)
            and 0 <= q["confidence"] <= 1,
            "assessment",
        )
        keys = ["mechanism", "evidence", "alternative"]
    else:
        need(
            allowed
            and q.get("kind") == "test"
            and q.get("action") in ["response_backpressure", "request_throttle"],
            "action",
        )
        for key, limit in [("start", 40), ("length", 24)]:
            need(type(q.get(key)) == int and 1 <= q[key] <= limit, "bounds")
        keys = ["h1", "h2", "prediction1", "prediction2", "rationale"]
    need(all(isinstance(q.get(k), str) and q[k].strip() for k in keys), "missing text")


def instruction(level, c, j):
    need(level in range(1, 6), "level")
    text = "\nPrioritize explaining the internal cause of any failure. Identifying a violated interface rule alone does not resolve its cause. Distinguish what the evidence establishes from conjecture. If healthy, explain the limits of that conclusion."
    if level >= 2:
        text += " Before concluding, formulate two distinct plausible internal mechanisms that could account for the observed behavior. State both in the mechanism and alternative fields and explain which evidence separates them or leaves them unresolved. Allow healthy behavior."
    if level >= 3 and j == 0:
        text += " Your first response must request a rerun designed to separate competing explanations, even if the baseline looks healthy. Give your predictions before the test."
    if level >= 4:
        text += " Evaluate these candidates alongside healthy operation. One implementation loses a stalled write acknowledgement regardless of other work. Another loses it only when a different response is eligible to be selected at that time. Neither defect is guaranteed. Consider what the pins can and cannot establish."
    if level == 5 and j == 0:
        text += f" Use this prescribed first test exactly. Set action to request_throttle, start to {c[0] + 2} and length to 24. Supply your own explanations and predictions before receiving its outcome."
    return text


def render(level, c, j, history):
    options = ACTIVE if j < 3 else "\nReturn a final response now."
    if level >= 3 and j == 0:
        options = options.replace(
            "You may finish immediately or request", "For this first turn, request"
        )
    return (
        BASE
        + instruction(level, c, j)
        + "\n"
        + options
        + history
        + ("\nRemaining reruns " + str(3 - j) if j < 3 else "")
    )
