//! IEEE 1800-2023 §3.14.3, §38.13 and §38.34: delayed deposits, their
//! simulation-time event handles, and replay across a checkpoint.

use std::path::{Path, PathBuf};
use std::process::Command;

fn build_lib(nested: bool) -> (PathBuf, PathBuf) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let made = Command::new("mktemp")
        .arg("-d")
        .arg(std::env::temp_dir().join("xezim-vpi-put-delay.XXXXXX"))
        .output()
        .expect("mktemp");
    assert!(made.status.success(), "{made:?}");
    let dir = PathBuf::from(String::from_utf8(made.stdout).unwrap().trim_end());
    let mut cc = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()));
    cc.args(["-shared", "-fPIC"]);
    if nested {
        cc.arg("-DTEST_NESTED_PUTS");
    }
    if cfg!(target_os = "macos") {
        cc.args(["-Wl,-undefined,dynamic_lookup"]);
    }
    let built = cc
        .arg("-I")
        .arg(root.join("include"))
        .arg(root.join("tests/dpi/vpi_put_value_delay.c"))
        .args(["-o", "put_delay.so"])
        .current_dir(&dir)
        .output()
        .expect("C compiler");
    assert!(built.status.success(), "{built:?}");
    (dir, root.join("tests/dpi/vpi_put_value_delay.sv"))
}

fn run(dir: &Path, sv: &Path, top: &str, args: &[&str], dpi_fibers: Option<&str>) -> String {
    let mut simulator = Command::new(env!("CARGO_BIN_EXE_xezim"));
    if let Some(fibers) = dpi_fibers {
        simulator.env("XEZIM_DPI_FIBERS", fibers);
    }
    let out = simulator
        .args(["--no-cache", "--dpi-lib", "./put_delay.so", "-s", top])
        .args(args)
        .env("XEZIM_LARGE_ARRAY_NAME_THRESHOLD", "4")
        .env("XEZIM_PACKED_MEM", "1")
        .env("XEZIM_MEM_CENSUS", "1")
        .arg(sv)
        .current_dir(dir)
        .output()
        .expect("run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    assert!(!text.contains("VPI FAIL:"), "{text}");
    text
}

fn samples(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|line| line.strip_prefix("T|"))
        .collect()
}

#[test]
fn vpi_delayed_puts_fire_and_cancel_in_time_order() {
    let (dir, sv) = build_lib(false);
    let text = run(&dir, &sv, "top", &["--max-time", "4294968400"], None);
    std::fs::remove_dir_all(dir).unwrap();
    assert!(text.contains("[PACKED-MEM] arrays=1 cells=16"), "{text}");
    assert_eq!(
        samples(&text),
        [
            "return 0 0 0 88",
            "inactive 9 0",
            "fine scale 61 0",
            "early 0 21 31 b0",
            "maturity 0 24 34 0 42 1010x01z a5 16777216.00 16777216.25 25 25",
            "unchanged driver 25 88",
            "released 88 18 61 23",
            "final 14 24 33 15 0 92",
            "idle 4294968.301 99",
        ],
        "{text}"
    );
}

#[test]
fn vpi_pending_puts_survive_checkpoint_restore() {
    let (dir, sv) = build_lib(false);
    let saved = run(
        &dir,
        &sv,
        "replay",
        &["--save-at", "2ns,pending.ckpt"],
        None,
    );
    let restored = run(&dir, &sv, "replay", &["--restore", "pending.ckpt"], None);
    std::fs::remove_dir_all(dir).unwrap();
    assert!(saved.contains("at time 2000"), "{saved}");
    assert!(restored.contains("restored"), "{restored}");
    assert_eq!(
        samples(&saved),
        ["replay change 5.000 c3", "replay final c3"],
        "{saved}"
    );
    assert_eq!(samples(&restored), samples(&saved), "{restored}");
}

/// §4.4.2.3, §9.4.3, §10.3, §15.5.3 and §38.34: a zero-delay put made after a
/// level-sensitive wait matures in Active before the process resumes in Inactive.
#[test]
fn vpi_wait_resumptions_mature_puts_before_inactive() {
    let (dir, sv) = build_lib(false);
    let text = run(&dir, &sv, "wait_puts", &[], None);
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(
        samples(&text),
        [
            "continuous 5",
            "vpi 5",
            "event 5",
            "nba 5",
            "clobber 5 7",
            "serve 2 0",
        ],
        "{text}"
    );
}

/// §4.4.2.9, §21.2.2, §21.2.3 and §38.34: Postponed sees all current-slot
/// deposits, with one monitor report for each time step that changed.
#[test]
fn vpi_post_nba_puts_mature_before_postponed() {
    let (dir, sv) = build_lib(false);
    let text = run(&dir, &sv, "post_nba", &[], None);
    std::fs::remove_dir_all(dir).unwrap();
    let mut lines = samples(&text);
    lines.sort_unstable();
    assert_eq!(
        lines,
        [
            "monitor 0 0 0 0 0 0 0 0 0 0 0",
            "monitor 15 2 2 2 2 2 2 2 2 8 2",
            "monitor 5 1 1 1 1 1 1 1 1 7 1",
            "readonly 15000 2",
            "readonly 5000 1",
            "strobe 15 2 2 2 2 2 2 2 2 8 2",
            "strobe 5 1 1 1 1 1 1 1 1 7 1",
        ],
        "{text}"
    );
}

/// §4.4.2.3, §4.4.3.2 and §35.8: while a DPI task waits, Active puts
/// mature before Inactive, and Pre-Active timers can cancel due puts.
#[test]
fn vpi_nested_scheduler_runs_delayed_puts_and_preactive_callbacks() {
    let (dir, sv) = build_lib(true);
    for fibers in [None, Some("0")] {
        let text = run(&dir, &sv, "nested", &[], fibers);
        let mut lines = samples(&text);
        lines.sort_unstable();
        assert_eq!(
            lines,
            [
                "nested 5 7 0",
                "nested inactive 5 7",
                "nested strobe 1 1",
                "pre-active 5000",
                "readonly 2000 1",
            ],
            "{text}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Lines of the time steps before 15000. At 15000 the reference simulator
/// ends the run from the resumed waiter before the Postponed region, while
/// xezim resumes the waiter after it; these tests check that a delayed put
/// does not change xezim's output there, not which of the two is right.
fn before_finish<'a>(lines: &[&'a str]) -> Vec<&'a str> {
    lines
        .iter()
        .copied()
        .filter(|line| !line.contains(" 15000"))
        .collect()
}

/// Loading a DPI/VPI library without scheduling delayed VPI puts must not
/// disturb the Postponed output of a late-wait `$finish` (§21.2.2, §21.2.3).
#[test]
fn vpi_loaded_library_without_puts_keeps_postponed_output() {
    let (dir, sv) = build_lib(false);
    let with_lib = run(&dir, &sv, "no_put_finish", &[], None);
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "no_put_finish"])
        .arg(&sv)
        .current_dir(&dir)
        .output()
        .expect("run xezim");
    let no_lib = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{no_lib}");
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(
        before_finish(&samples(&no_lib)),
        ["monitor 0 0", "monitor 5000 1", "strobe 5000 1"],
        "{no_lib}"
    );
    assert!(
        samples(&no_lib).contains(&"waiter finish 15000"),
        "{no_lib}"
    );
    assert_eq!(samples(&with_lib), samples(&no_lib), "{with_lib}");
}

/// An earlier delayed VPI put must not change the Postponed `$monitor` and
/// `$strobe` output of a later late-wait `$finish`.
#[test]
fn vpi_earlier_delayed_put_keeps_late_wait_finish_postponed_output() {
    let (dir, sv) = build_lib(false);
    let text = run(&dir, &sv, "put_then_late_wait_finish", &[], None);
    let no_put = run(&dir, &sv, "no_put_finish", &[], None);
    std::fs::remove_dir_all(dir).unwrap();
    let lines = samples(&text);
    assert_eq!(
        before_finish(&lines),
        [
            "monitor 0 0 0",
            "monitor 1000 0 4",
            "monitor 5000 1 4",
            "strobe 5000 1 4",
        ],
        "{text}"
    );
    // The last time step, without the `r` column, as the run without a put.
    let last = |lines: &[&str]| -> Vec<String> {
        lines
            .iter()
            .filter(|line| line.contains(" 15000"))
            .map(|line| line.trim_end_matches(" 4").to_string())
            .collect()
    };
    assert_eq!(last(&lines), last(&samples(&no_put)), "{text}");
}

#[test]
fn vpi_zero_delay_inertial_puts_land_before_clock_watchers() {
    let (dir, sv) = build_lib(false);
    let text = run(&dir, &sv, "batched_clocks", &[], None);
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(
        samples(&text),
        ["first clock 1000 1", "second clock 2000 0"],
        "{text}"
    );
}
