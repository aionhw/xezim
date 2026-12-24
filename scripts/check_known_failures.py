#!/usr/bin/env python3
"""Compare the failing tests of a `cargo test --no-fail-fast` log with a list
of known failures.

    check_known_failures.py LOG KNOWN

LOG is the combined output of `cargo test`. KNOWN lists one failure per line
as `<suite> <test path>` (for example `lrm ch16_assertions::c16_3_x`); blank
lines and `#` comments are ignored. The suite is the integration test binary
(`tests/<suite>.rs`), or `lib`/`bin` for unit tests.

Prints the failures that are new, the known ones that still fail, and the
known ones that now pass, and writes the same summary to
`$GITHUB_STEP_SUMMARY` when set. Exits 1 if any failure is new, or if the log
has no test results at all (a build failure); 0 otherwise.
"""

import os
import re
import sys

RUNNING = re.compile(r"^\s*Running (?:unittests )?(\S+) \(")
FAILED = re.compile(r"^test (\S+) \.\.\. FAILED")
RESULT = re.compile(r"^test result: ")
# Cargo colours its status words (`Running`) when it thinks it has a
# terminal, as on CI runners.
ANSI = re.compile(r"\x1b\[[0-9;]*m")


def suite_of(target):
    """`tests/lrm.rs` -> `lrm`; `src/lib.rs` -> `lib`; `src/main.rs` -> `bin`."""
    if target.startswith("tests/"):
        return os.path.splitext(os.path.basename(target))[0]
    if target.endswith("main.rs"):
        return "bin"
    return "lib"


def failures(log_lines):
    suite = "?"
    failed = set()
    results = 0
    for line in log_lines:
        line = ANSI.sub("", line)
        m = RUNNING.match(line)
        if m:
            suite = suite_of(m.group(1))
            continue
        m = FAILED.match(line)
        if m:
            failed.add(f"{suite} {m.group(1)}")
            continue
        if RESULT.match(line):
            results += 1
    return failed, results


def known(lines):
    out = set()
    for line in lines:
        line = line.split("#", 1)[0].strip()
        if line:
            out.add(" ".join(line.split()))
    return out


def main(argv):
    if len(argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    with open(argv[1], encoding="utf-8", errors="replace") as f:
        failed, results = failures(f)
    with open(argv[2], encoding="utf-8") as f:
        allowed = known(f)
    new = sorted(failed - allowed)
    still = sorted(failed & allowed)
    fixed = sorted(allowed - failed)
    report = [f"{results} test binaries ran; {len(failed)} failures."]
    for title, names in (
        ("New failures", new),
        ("Known failures", still),
        ("Known failures that now pass (remove them from the list)", fixed),
    ):
        report.append(f"\n{title}: {len(names)}")
        report.extend(f"  {n}" for n in names)
    text = "\n".join(report)
    print(text)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as f:
            f.write("```\n" + text + "\n```\n")
    if results == 0:
        print("no test results in the log: the build failed?", file=sys.stderr)
        return 1
    return 1 if new else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
