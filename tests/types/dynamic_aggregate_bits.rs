//! IEEE 1800-2023 §20.6.2: `$bits` of a dynamically sized operand is the size
//! of what it holds when it is called, 0 when it is empty. An associative
//! array counts its entries (`int aa[int]` with three entries is 96 bits) and
//! a collection of collections the elements of every row (`int qa[2][$]`,
//! `byte da[2][]`), whether a design variable, a class property, read in a
//! method or in an `always` block. An associative array read one element and
//! a collection of collections its declared outer size. The reference
//! simulator answers the element width for an associative array and 0 for a
//! collection of collections; the expected values follow the LRM. The rows,
//! elements and the one-entry string-keyed array agree with it.

use std::process::Command;

const SOURCE: &str = include_str!("dynamic_aggregate_bits.sv");

fn check(mode: &[(&str, &str)]) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_dynamic_aggregate_bits_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("top.sv");
    std::fs::write(&path, SOURCE).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "top"])
        .arg(&path)
        .env_remove("XEZIM_METHOD_TIER")
        .env_remove("XEZIM_COMPILE_METHODS")
        .env_remove("XEZIM_METHOD_CACHE")
        .envs(mode.iter().copied())
        .output()
        .expect("run simulator");
    std::fs::remove_dir_all(&dir).unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    assert!(!text.contains("T|FAIL|"), "{text}");
    let passes = text.lines().filter(|l| l.starts_with("T|PASS|")).count();
    assert_eq!(passes, 27, "{text}");
    assert!(text.contains("T|SUMMARY|0"), "{text}");
}

#[test]
fn dynamic_aggregate_bits_current_contents() {
    check(&[]);
}

#[test]
fn dynamic_aggregate_bits_compiled_eagerly() {
    check(&[("XEZIM_METHOD_TIER", "0")]);
}

#[test]
fn dynamic_aggregate_bits_interpreted() {
    check(&[("XEZIM_COMPILE_METHODS", "0")]);
}
