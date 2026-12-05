//! IEEE 1800-2023 §11.4.14.1, §11.4.14.3, §11.4.14.4: an associative array in
//! a streaming concatenation streams its entries in index order and a
//! collection of collections (`int qa[2][$]`, `byte da[2][]`) its elements row
//! by row; unpacking writes an associative array's present entries in index
//! order and resizes the first queue or dynamic-array row to take the stream,
//! leaving the later dynamic rows empty. Both streamed as all zeros and unpacking
//! changed nothing. Expected values are the reference simulator's, except that
//! it keeps the later rows' old elements, where §11.4.14.4 leaves them empty.

use std::process::Command;

const SOURCE: &str = include_str!("collection_stream.sv");

fn check(mode: &[(&str, &str)]) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_collection_stream_{}_{}",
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
    assert_eq!(passes, 14, "{text}");
    assert!(text.contains("T|SUMMARY|0"), "{text}");
}

#[test]
fn collection_stream_pack_and_unpack() {
    check(&[]);
}

#[test]
fn collection_stream_compiled_eagerly() {
    check(&[("XEZIM_METHOD_TIER", "0")]);
}

#[test]
fn collection_stream_interpreted() {
    check(&[("XEZIM_COMPILE_METHODS", "0")]);
}
