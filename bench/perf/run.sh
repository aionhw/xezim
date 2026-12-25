#!/usr/bin/env bash
# Run the event-driven benchmarks on xezim and on Verilator; see README.md.
#
#   bench/perf/run.sh                                  # this tree's release build + Verilator
#   bench/perf/run.sh -x base=/path/a -x new=/path/b   # several xezim builds, one table
#   bench/perf/run.sh -d e1,e3 -r 5 --verilator none
#   bench/perf/run.sh --profile                        # also save a [PROF] report per design
#
# Writes results.md and results.json under bench/perf/results/ (or -o DIR).
set -euo pipefail
exec python3 "$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)/run.py" "$@"
