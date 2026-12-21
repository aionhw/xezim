# Xezim • Reproducing intervention experiments on TileLink-UL

A write acknowledgement disappears under backpressure. Is it retired whenever it appears, or only when another response competes? Both implementations agree on every baseline pin sample. Delay the next request while preserving the write and its stall, then check the next response sample. This directory reproduces that experiment and the numerical analysis in the v35 study.

## Quick start

Run from this directory on Linux with Python 3.10 or later. Only the Python standard library is required for offline analysis. No accounts, network, model calls or files outside this directory are needed.

```bash
sha256sum -c SHA256SUMS
python3 -B replay.py
python3 -B directed/selftest.py
```

The default replay expands the archived signal histories, checks each digest against the two recorded engines, compares all samples to an independent cycle model, checks controls and reconstructs Tables VII and VIII. It also checks the public v7 waveform excerpt and summarizes historical measurements. Expect 451 conditions, 41,955 corresponding samples and PASS. Compare with expected.txt. The self-test separately exercises 60 directed model cases and six corrupt logs.

From the repository root, use `make -C research/dvcon_2027/tlul_replay_v35 test` for the checksum, replay and self-test checks, or `make -C research/dvcon_2027/tlul_replay_v35 paired` for both simulators. See [verification results](VERIFICATION.md) for the tested revisions and coverage.

## Rebuild the RTL and run the simulations

Put the appropriate executables on PATH. Select one command. A missing tool or mismatch stops the run. No fallback silently switches to offline results.

```bash
python3 -B replay.py --engine icarus
python3 -B replay.py --engine xezim
python3 -B replay.py --engine both
```

Each selected engine runs eight historical branches and 451 ladder conditions. The runner generates SystemVerilog variants and stimulus in temporary directories. It checks the expected failures as well as clean runs. The two engines must each match the same archived pins. No waveform viewer or native observer is required. Use iverilog and vvp together. The ladder originally used Icarus 14.0 development revision 7786fb67c. This public replay was also checked with Icarus 12.0. Xezim was recorded at 0.11.8, revision 5b13f04931ea09dcaa96a9fd874efb6f00e908f8. For a pinned build from a Git checkout of Xezim, use a separate worktree and the repository's Rust build prerequisites.

```bash
repo=$(git rev-parse --show-toplevel)
build=$(mktemp -d)
git -C "$repo" worktree add --detach "$build/src" 5b13f04931ea09dcaa96a9fd874efb6f00e908f8
(cd "$build/src" && CARGO_TARGET_DIR="$build/target" cargo build --release --bin xezim)
export PATH="$build/target/release:$PATH"
xezim --version
python3 -B replay.py --engine both
```

The pinned revision must be available locally. The build may fetch dependencies. Record tool versions, revision and compiler options when comparing other versions. The archive contains source and measurements, no simulator binaries.

### Separate directed calibration

```bash
out=$(mktemp -d)
python3 -B directed/run.py "$out/reference" --reference-only
python3 -B directed/run.py "$out/paired" --xezim "$(command -v xezim)"
```

The first command after creating the directory runs 60 Icarus cases. The paired run executes 120 cases on two engines. Each command needs a fresh output directory. Inspect summary.json for exceptions. This optional calibration varies early and late throttling, prolonged backpressure, delayed eligibility and a no-stall control. Do not commit local outputs because generated commands can contain host paths.

## What can be reproduced

| Manuscript material | Evidence and test |
|---|---|
| I | Live replay of the original 96-request schedule using seed 123. Check 96 responses, 16 maximum outstanding, 16 reused IDs, 25 partial writes, three zero-data writes, 132 stalled samples and 202 inversions. |
| II | The original cumulative configurations were waveform baseline, value trace, native sampling and controlled intervention. This table defines the configurations. |
| III–IV and Figure 1 | The public pin window covers samples 19–34. Live replay reconstructs the published retirement guard and repair and checks those pins against all five archived windows. Expect 12, 11, 12, 12 oracle issues for baseline, extended backpressure, inert and zero-throttle controls, respectively. The four repaired branches have zero. |
| V | Published aggregate telemetry from the 56 original sessions. The script displays the reported mode medians and counts. It cannot regenerate those agent sessions. |
| VI | Recalculate the medians of 12 archived recorder measurements. The original native observer and timings belong to the earlier research build. |
| VII | Reapply the isolation rule to recorded action sequences. Count an attempt only when the same test separated both faults and both reviewers accepted its prior forecast. Compare to blinded final classification counts. |
| VIII | Compute unweighted Cohen’s kappa and raw agreement from paired grade frequencies. The workflow uses pre-adjudication decisions. |

The two-request study and the historical source-7 example have separate schedules. The original walkthrough's counter 23 follows sample 23. The ladder action start is the first affected sample. The historical testbench delays reset release by 1 ns after the fifth falling edge to remove scheduling ambiguity. This replay checks sampled behavior, not the historical native time stamps. The clean v7 endpoint and the two-request endpoint share the same source. The faulty v7 guard is reconstructed from Listing 2 by changing the retirement condition from valid and ready to valid alone.

## Reading the results

Each level includes six layouts and two faults, plus six clean sessions. The historical optional-test baseline L0 had zero intervention requests on twelve faulty sessions. L1 emphasized cause, L2 added rival explanations, L3 required a test, L4 supplied candidate causes and L5 prescribed the first action. Only L1–L3 measure test choice without supplied causes or timing. Their first-attempt count is 17/36 and eventual count is 34/36. Correct final fault family is also 34/36. The aggregate public data do not link individual reviewers or final answers back to a subject. Equal totals alone cannot establish per-subject overlap. These six layouts share one fault family.

See DATA.md for file formats and privacy boundaries. See REPLICATION.md for a fresh, separately randomized study. The recorded model outputs and private mappings are deliberately excluded. Independent reruns with live models may differ.

## Source and attribution

The v7 harness originates in the Xezim repository at commit 46349eac107c8df89975d25c58a7adede0cb8abc under research/dvcon_2027/tilelink_ul_v7/harness. See LICENSE.v7 for the standard Apache 2.0 license text and the [upstream notice](https://github.com/aionhw/xezim/blob/46349eac107c8df89975d25c58a7adede0cb8abc/LICENSE) for repository attribution. The public showcase ZIP at that revision has SHA-256 a5c847da75f18f00d95f49a966614b2959e87d974c7bb98618e2732188490e54. The public package extracts numeric fields and the clean replay components, adapts the testbench, and adds independent analysis and replay scripts. For repository integration, keep this directory separate from the historical release, for example under research/dvcon_2027/tlul_replay_v35/.
