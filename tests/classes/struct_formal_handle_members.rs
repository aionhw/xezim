//! IEEE 1800-2023 §8.4, §11.4.5, §13.5.1, §13.5.2: a class method that
//! compares a class-handle member of an unpacked-struct input formal
//! (`p.h != null`, `p.h == req`) compiles, whether the formal is declared as
//! the struct or as a type parameter bound to it, and gives the
//! interpreter's values.
//!
//! The binder stores such a formal member by member in the activation frame
//! (`p.h`, `p.nm`, nested `x.in1.h`). A handle member that the body only
//! compares, with `==`, `!=`, `===` or `!==`, is a register seeded from that
//! frame entry, like a scalar member. A handle member read any other way
//! (a member access through it, a write, a call argument) keeps the method
//! on the interpreter.
//!
//! Expected values (`struct_formal_handle_members.sv`), with i = 0..199,
//! objs[k] of id k, h = objs[i % 4] (null when i % 4 == 3),
//! req = objs[(i / 2) % 4], nm = "A", "" or "<unknown>" for i % 3 = 0, 1, 2,
//! n = i, b = i mod 16 (x when i % 10 == 9):
//!   * h == req only when i % 8 == 0 (25 values): hits = 25.
//!   * match = 25 + |{i : i % 15 == 0, i % 8 != 0}| = 25 + 12 = 37.
//!   * cmp4 = (h === req) + 2 (h !== null) + 4 (null == h) + 8 (h != req):
//!     1 + 2 = 3 for the 25 matches, 2 + 8 = 10 for the 125 other
//!     non-null, 4 + 8 = 12 for the 50 null, so 75 + 1250 + 600 = 1925.
//!   * with_x: the 20 x samples give 100 + (h == null), 10 of them null
//!     (i % 20 == 19): 2010; the other 180 give b + 16 (h == null): the
//!     sum of i mod 16 over them, 1308, plus 16 * 40 nulls: 1948; 3958 in
//!     all.
//!   * local_write = 100000 * 25 + sum (i + 1000) = 2500000 + 19900 +
//!     200000 = 2719900, and the caller's n stays i.
//!   * late (a never-assigned handle of a forward-declared class is null)
//!     = |{odd i}| = 100.
//!   * nest = 25 + 2 * 150, since o2 == in1.h for even i (o2 = h) and for
//!     odd i exactly when h is null (i % 4 == 3, 50 values): 325.
//!   * two = sum of (h == objs[(i + 1) % 4]) + 2 (h == h) = 0 + 400.
//!   * deref and pass (still declined) = sum of id, or -1 for null =
//!     50 * (0 + 1 + 2) - 50 = 100; assign (still declined; the caller's
//!     handle is unchanged) = 200.
//!   * zero: a struct whose handle was never assigned compares as null:
//!     12 per call, 2400.

use std::path::Path;
use std::process::Command;

fn run(envs: &[(&str, &std::ffi::OsStr)]) -> String {
    let test_file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/classes/struct_formal_handle_members.sv");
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

/// The comparing methods compile and run compiled (every call's frame
/// entries fit the leaf registers, a null handle included), the declined
/// shapes still decline, and every value matches.
#[test]
fn struct_formal_handle_comparisons_compile() {
    let out = run(&[("XEZIM_FALLBACK_SITES", "1".as_ref())]);
    for m in [
        "sb.match_pair",
        "sb.cmp4",
        "sb.with_x",
        "sb.local_write",
        "sb.late_null",
        "sb.nest",
        "sb.two",
        "tsb.see",
    ] {
        assert!(
            out.contains(&format!("runs-compiled scope={m}\n")),
            "{m} did not run compiled:\n{out}"
        );
        assert!(
            !out.lines()
                .any(|l| l.starts_with("[FALLBACK] plan-decline")
                    && l.ends_with(&format!("scope={m}"))),
            "{m} declined:\n{out}"
        );
    }
    assert!(!out.contains("leaf-seed-mismatch"), "{out}");
    for m in ["sb.deref", "sb.assign_h", "sb.pass_h"] {
        assert!(
            out.contains(&format!(
                "plan-decline reason=formal_struct_use scope={m}\n"
            )),
            "{m} did not decline:\n{out}"
        );
    }
    assert!(!out.contains("TAG_FAIL"), "{out}");
    assert!(out.contains("TAG_PASS"), "no TAG_PASS:\n{out}");
}

/// Compiled from the first call: no interpreted warm-up hides a compiled
/// value.
#[test]
fn struct_formal_handle_comparisons_compiled_first_call() {
    let out = run(&[("XEZIM_METHOD_TIER", "0".as_ref())]);
    assert!(!out.contains("TAG_FAIL"), "{out}");
    assert!(out.contains("TAG_PASS"), "no TAG_PASS:\n{out}");
}

/// The interpreter gives the same values.
#[test]
fn struct_formal_handle_comparisons_interpreted() {
    let out = run(&[("XEZIM_COMPILE_METHODS", "0".as_ref())]);
    assert!(!out.contains("TAG_FAIL"), "{out}");
    assert!(out.contains("TAG_PASS"), "no TAG_PASS:\n{out}");
}

/// A cold run stores the compiled blocks; a warm run reuses them with the
/// leaf layout of the plan it builds afresh.
#[test]
fn cached_struct_formal_handle_comparisons() {
    let cache = std::env::temp_dir().join(format!(
        "xezim-struct-handle-leaf-cache-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    for run_kind in ["cold", "warm"] {
        let out = run(&[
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
