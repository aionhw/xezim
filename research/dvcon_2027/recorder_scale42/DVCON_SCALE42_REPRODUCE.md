# Reproduce Scale42

Use Linux, Python 3.10 or newer, GNU time, Git and a Rust toolchain compatible with the archived lockfile. The recorded build used Rust 1.100.0. The source revision contains the opt-in `$dvcon_observe` implementation.

Set `package` to this directory's absolute path before changing into a separate checkout.

```bash
git clone https://github.com/aionhw/xezim.git xezim-scale42
cd xezim-scale42
git checkout --detach 46349eac107c8df89975d25c58a7adede0cb8abc
cp research/dvcon_2027/tilelink_ul_v7/repro/locks/xezim-observer.lock Cargo.lock
cargo build --release --bin xezim --locked -j 2
./target/release/xezim -V
sha256sum target/release/xezim

scratch=$(mktemp -d /tmp/ds42.XXXXXX)
mkdir "$scratch/report"
cp "$package"/HISTORICAL_*.csv "$scratch/report/"
python3 -B "$package/probe_native.py" "$PWD" "$scratch/report/native-preflight"
python3 -B "$package/Xezim_DVCon_v42_Scale.py" \
  research/dvcon_2027/tilelink_ul_v7/harness \
  "$scratch/measurements" --binary target/release/xezim
python3 -B "$package/qualify_replicas.py" target/release/xezim \
  "$scratch/measurements" "$scratch/report/replica-qualification"
python3 -B "$package/analyze_scale42.py" "$scratch/measurements" "$scratch/report"
python3 -B "$package/check_value_trace.py" "$scratch/measurements" \
  "$scratch/report/VALUE_TRACE_PROVENANCE.csv"
```

The short temporary path keeps the stimulus filename within the testbench's path buffer. Native preflight and replica canaries are excluded from the 36 measured runs. Raw simulator logs and traces are generated under `measurements/`. The published validation and environment files replace local directory strings with placeholders. The published CSVs preserve all individual performance measurements. Absolute paths are part of the raw value-trace format, so its measured byte counts can vary with the output path.

To redraw the captured results, run `python3 -B plot_scale42.py .` from this directory with FFmpeg and its SVG decoder available. Temporary simulation outputs, raw agent sessions and simulator binaries are outside this publication package.
