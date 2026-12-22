"""Check whether value-trace size differences come from source locations."""
import csv
from pathlib import Path
import re
import sys

root, output = map(Path, sys.argv[1:])
rows = []
baseline = None
for endpoints in (1, 16, 64):
    for repetition in range(3):
        log = root / f"n{endpoints}/results/matched_recorders_001/r{repetition}_value/stderr.log"
        lines = [line for line in log.read_bytes().splitlines(keepends=True)
                 if re.match(rb"^\[value-trace\] t=\d+ capture_", line)]
        values, locations = zip(*(line.rstrip(b")\n").rsplit(b" at ", 1) for line in lines))
        if baseline is None:
            baseline = values
        assert values == baseline
        rows.append((endpoints, repetition + 1, len(lines), sum(len(line) for line in lines),
                     sum(map(len, locations)), sum(location != b"?" for location in locations)))
with output.open("w", newline="") as stream:
    writer = csv.writer(stream)
    writer.writerow(("endpoints", "repetition", "trace_records", "raw_bytes", "location_bytes",
                     "records_with_source_location"))
    writer.writerows(rows)
