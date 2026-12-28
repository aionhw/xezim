//! §7.6: a whole copy between two fixed-size unpacked arrays (`a_nxt = a_pf;`,
//! `a_pf <= a_nxt;`) compiles to one element copy per position, leftmost to
//! leftmost. The whole-array read had no compiled form, so the statement ran
//! on the interpreter on every evaluation (aionhw/xezim#2461).

use std::process::Command;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/unpacked_array_copy_compiled.sv"
);

fn run(extra: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--simulate", "--error-exit", FIXTURE])
        .args(extra)
        .env("XEZIM_PROFILE_REPORT", "1")
        .output()
        .expect("run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    text
}

#[test]
fn whole_unpacked_array_copy_values() {
    let text = run(&[]);
    assert!(text.contains("PASS") && !text.contains("FAIL"), "{text}");
}

#[test]
fn whole_unpacked_array_copy_stays_compiled() {
    let text = run(&["+COUNT"]);
    assert!(text.contains("PASS") && !text.contains("FAIL"), "{text}");
    // The clocked always_comb / always_ff copies run 20,000 clocks; one of
    // them leaving compiled code costs a fallback per clock. The typed
    // copies in `kinds` also stay compiled (§7.2.2, §7.6).
    let fallbacks = text
        .lines()
        .find(|l| l.starts_with("[PROF] edge_detect="))
        .and_then(|l| l.split_whitespace().find_map(|w| w.strip_prefix("fallbacks=")))
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or_else(|| panic!("no edge profile line:\n{text}"));
    assert!(
        fallbacks == 0,
        "{fallbacks} fallbacks: whole-array copy left compiled code:\n{text}"
    );
}
