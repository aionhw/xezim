//! IEEE 1800-2023 §7.4.1, §7.4.5, §6.19: an element of a multidimensional
//! packed array of an enum (`f_t [3:0][1:0] wall`) is the whole enum. With an
//! enum element `wall[i][j]` read and wrote one bit of the element, while the
//! same arrays of a vector typedef or a packed struct were right (follow-up on
//! aionhw/xezim#1775). Reads, writes, bit and part selects of an element,
//! `$bits`, three dimensions, row writes, an enum method on an element, and the
//! array as a class property and method local, in a function and in an
//! `always` block. Every check passes on the reference simulator.

use std::process::Command;

const SOURCE: &str = include_str!("packed_enum_array_2d.sv");

fn check(mode: &[(&str, &str)]) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_packed_enum_2d_{}_{}",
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
    assert_eq!(passes, 50, "{text}");
    assert!(text.contains("T|SUMMARY|0"), "{text}");
}

#[test]
fn packed_enum_array_2d_elements() {
    check(&[]);
}

#[test]
fn packed_enum_array_2d_elements_compiled_eagerly() {
    check(&[("XEZIM_METHOD_TIER", "0")]);
}

#[test]
fn packed_enum_array_2d_elements_interpreted() {
    check(&[("XEZIM_COMPILE_METHODS", "0")]);
}
