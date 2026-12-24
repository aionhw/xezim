//! §8.14: a property that hides a base-class property of the same name is a
//! variable of its own when either of them is a queue, an array or an
//! associative array. The base class's methods and a handle of the base type
//! use the base's collection, the derived class's use the derived one, in
//! interpreted and in compiled methods.

use std::process::Command;

/// Every check of `file` passes; `checks` of them are made.
fn all_checks_pass(file: &str, checks: usize) {
    let path = format!("{}/tests/classes/{file}", env!("CARGO_MANIFEST_DIR"));
    // (compiled methods, tier: 0 compiles on the first call)
    for (compile, tier) in [("0", "0"), ("1", "0"), ("1", "1000")] {
        let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .args(["--simulate", "-s", "top", &path, "--no-cache"])
            .env("XEZIM_COMPILE_METHODS", compile)
            .env("XEZIM_METHOD_TIER", tier)
            .env_remove("XEZIM_METHOD_CACHE")
            .output()
            .expect("run xezim");
        let mut text = String::from_utf8_lossy(&out.stdout).to_string();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        let passed = text.lines().filter(|l| l.starts_with("PASS")).count();
        assert!(
            out.status.success() && !text.contains("FAIL") && passed == checks,
            "compile={compile} tier={tier}: {passed} of {checks} passed\n{text}"
        );
    }
}

/// §8.14, §7.4, §7.8, §7.10: each pair of scalar, fixed array, queue and
/// associative array as the hidden and the hiding member.
#[test]
fn each_kind_of_member_has_its_own_storage() {
    all_checks_pass("shadowed_collection_kinds.sv", 12);
}

/// §8.14, §8.15: bare, `this.`, `super.` and handle-qualified references,
/// elements, methods, `foreach`, `ref` arguments, copies and handle chains.
#[test]
fn each_form_of_access_uses_the_declared_view() {
    all_checks_pass("shadowed_collection_access.sv", 57);
}

/// §8.14 with randomization (§18.4), waits (§9.4.3), statics (§8.9), three
/// levels of classes, struct elements and parameterized classes (§8.25).
#[test]
fn hidden_collections_work_with_other_class_features() {
    all_checks_pass("shadowed_collection_more.sv", 35);
}

/// §8.9, §8.14, §8.25: a static collection on either side of the hidden name,
/// in the specialization the derived class extends.
#[test]
fn hidden_static_collections_belong_to_their_class() {
    all_checks_pass("shadowed_collection_static.sv", 60);
}
