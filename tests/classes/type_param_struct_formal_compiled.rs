//! IEEE 1800-2023 §8.25, §7.2, §13.5.1, §13.5.2: a method whose formal is a
//! class TYPE parameter bound to an unpacked struct (`write(T t)` of an
//! analysis-port shape) compiles when its body only hands the formal whole
//! to method calls, and every subscriber still receives the struct's values.
//!
//! An unpacked struct formal is stored member-wise in the activation frame by
//! the interpreter's binder; its register holds none of it. The compiled call
//! binds such an actual by name from that frame, as the interpreted call
//! does, so each callee gets its own copy (pass by value), and an `inout` or
//! `ref` callee writes back into the forwarding method's frame.
//!
//! For the 32 inputs 241..=272, the sum is 8208 before truncation
//! and 3856 after byte truncation. Each port has two subscribers.
//! The unpacked port writes twice. Each nested delivery adds 4*i+8,
//! and the inout/ref pair adds 2*i+37 per iteration.

use std::path::Path;
use std::process::Command;

fn run(envs: &[(&str, &std::ffi::OsStr)]) -> String {
    let test_file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/classes/type_param_struct_formal_compiled.sv");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let output = cmd
        .arg("--simulate")
        .arg("-s")
        .arg("top")
        .arg(test_file.to_str().unwrap())
        .output()
        .expect("Failed to execute xezim");
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// The forwarding methods compile (no `formal_type_param_struct` decline)
/// and deliver every member.
#[test]
fn struct_type_param_formal_forwarders_compile() {
    let out = run(&[
        ("XEZIM_FALLBACK_SITES", "1".as_ref()),
        ("XEZIM_METHOD_TIER", "4".as_ref()),
    ]);
    for m in ["port.write", "port.write_twice", "imp.write", "fwd.go"] {
        assert!(
            !out.contains(&format!("reason=formal_type_param_struct scope={m}\n")),
            "{m} declined:\n{out}"
        );
        assert!(
            out.contains(&format!("runs-compiled scope={m}\n")),
            "{m} did not report runs-compiled:\n{out}"
        );
    }
    // §13.5.2: a body that reads a member of the formal compiles too, its
    // leaves seeded from the frame (`struct_formal_member_reads`).
    assert!(out.contains("runs-compiled scope=bumper.see\n"), "{out}");
    assert!(!out.contains("TAG_FAIL"), "{out}");
    assert!(out.contains("TAG_PASS"), "no TAG_PASS:\n{out}");
}

/// The interpreter gives the same values.
#[test]
fn struct_type_param_formal_forwarders_interpreted() {
    let out = run(&[("XEZIM_COMPILE_METHODS", "0".as_ref())]);
    assert!(!out.contains("TAG_FAIL"), "{out}");
    assert!(out.contains("TAG_PASS"), "no TAG_PASS:\n{out}");
}

/// Compiled on the first call, and from the persisted method cache: a cold
/// run stores the blocks with their by-name actuals, a warm run reuses them.
#[test]
fn cached_struct_type_param_formal_forwarders() {
    let cache = std::env::temp_dir().join(format!(
        "xezim-tp-struct-cache-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    for run_kind in ["cold", "warm"] {
        let out = run(&[
            ("XEZIM_COMPILE_METHODS", "1".as_ref()),
            ("XEZIM_METHOD_TIER", "0".as_ref()),
            ("XEZIM_METHOD_CACHE", cache.as_os_str()),
        ]);
        assert!(!out.contains("TAG_FAIL"), "{run_kind}: {out}");
        assert!(out.contains("TAG_PASS"), "{run_kind}: no TAG_PASS:\n{out}");
    }
    let entries = std::fs::read_dir(&cache).map(|d| d.count()).unwrap_or(0);
    let _ = std::fs::remove_dir_all(&cache);
    assert!(entries > 0, "the cold run stored no compiled method");
}
