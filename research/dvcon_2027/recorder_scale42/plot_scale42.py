"""Generate dependency-free SVG charts and render matching PNGs with FFmpeg."""
import csv
import math
from pathlib import Path
import subprocess
import sys

root = Path(sys.argv[1])
with (root / "DVCON_SCALE42_SUMMARY.csv").open() as stream:
    data = list(csv.DictReader(stream))
MODES = {
    "none": ("Off", "#445161", ""),
    "vcd": ("VCD", "#1D62A8", "9 5"),
    "value": ("Value trace", "#8C4D9E", "4 4"),
    "native": ("Native", "#AD511D", ""),
}
SIZES = (1, 16, 64)


def chart(filename, title, label, key, modes, wall=False):
    values = [float(row[key]) for row in data if row["recorder"] in modes]
    if wall:
        values.extend(float(row["max_wall_ms"]) for row in data)
    value_range = max(values + [0]) - min(values + [0])
    power = 10 ** math.floor(math.log10(max(value_range / 5, 0.0001)))
    step = min(amount * power for amount in (1, 2, 5, 10) if amount * power >= value_range / 5)
    low = step * math.floor(min(values + [0]) / step)
    high = max(step, step * math.ceil(max(values + [0]) / step))
    left, right, top, bottom = 104, 721, 85, 364
    xs = dict(zip(SIZES, (left + 42, (left + right) / 2, right - 42)))

    def y(value):
        return bottom - (value - low) * (bottom - top) / (high - low)

    lines = [
        '<svg xmlns="http://www.w3.org/2000/svg" width="780" height="515" viewBox="0 0 780 515">',
        f"<title>{title}</title>",
        '<rect width="780" height="515" fill="white"/>',
        '<g font-family="DejaVu Sans, sans-serif" font-size="14" fill="#132336">',
        f'<text x="42" y="44" font-size="23" font-weight="bold">{title}</text>',
        f'<text transform="translate(26 225) rotate(-90)" text-anchor="middle">{label}</text>',
    ]
    for index in range(round((high - low) / step) + 1):
        tick = low + index * step
        height = y(tick)
        color = "#93A0AC" if tick == 0 else "#DDE3E8"
        lines += [
            f'<line x1="{left}" x2="{right}" y1="{height:.2f}" y2="{height:.2f}" stroke="{color}"/>',
            f'<text x="{left - 12}" y="{height + 5:.2f}" text-anchor="end">{tick:g}</text>',
        ]
    for size, x in xs.items():
        lines.append(f'<text x="{x}" y="{bottom + 25}" text-anchor="middle">{size}</text>')
    lines.append(f'<text x="{(left+right)/2}" y="{bottom + 52}" text-anchor="middle">Active endpoints</text>')
    for index, mode in enumerate(modes):
        name, color, dash = MODES[mode]
        rows = [row for row in data if row["recorder"] == mode]
        points = [(xs[int(row["endpoints"])], y(float(row[key]))) for row in rows]
        coords = " ".join(f"{x:.2f},{height:.2f}" for x, height in points)
        lines.append(f'<polyline points="{coords}" stroke="{color}" stroke-width="2.5" '
                     f'stroke-dasharray="{dash or "none"}" fill="none"/>')
        for (x, height), row in zip(points, rows):
            if wall:
                lower, upper = (y(float(row[k])) for k in ("min_wall_ms", "max_wall_ms"))
                lines.append(f'<path d="M{x},{lower:.2f} V{upper:.2f} M{x-5},{lower:.2f} h10 '
                             f'M{x-5},{upper:.2f} h10" stroke="{color}" fill="none"/>')
            lines.append(f'<circle cx="{x}" cy="{height:.2f}" r="4" fill="white" '
                         f'stroke="{color}" stroke-width="2"/>')
        legend = 139 + index * 146
        lines.append(f'<line x1="{legend}" x2="{legend+26}" y1="449" y2="449" '
                     f'stroke="{color}" stroke-width="2.5" stroke-dasharray="{dash or "none"}"/>')
        lines.append(f'<text x="{legend+34}" y="454">{name}</text>')
    note = "Markers show medians. Whiskers show the observed range." if wall else (
        "Each marker uses three runs per mode and the corresponding Off median."
    )
    lines.append(f'<text x="42" y="493" font-size="12" fill="#445161">{note}</text></g></svg>')
    svg = root / f"{filename}.svg"
    svg.write_text("\n".join(lines) + "\n")
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", str(svg), "-frames:v", "1",
                    "-c:v", "png", str(root / f"{filename}.png")], check=True)


chart("DVCON_SCALE42_WALL_TIME", "Invocation wall time by endpoint count", "Wall time (ms)",
      "median_wall_ms", tuple(MODES), wall=True)
chart("DVCON_SCALE42_RECORDING_OVERHEAD", "Recording overhead by endpoint count",
      "Wall time above Off (%)", "recording_overhead_percent", tuple(MODES)[1:])
