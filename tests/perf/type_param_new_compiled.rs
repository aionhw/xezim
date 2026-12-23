//! §8.25, §8.8: `obj = new(..)` where `obj` is declared with a type parameter,
//! and `m[key] = new(..)` into an associative member whose element type is
//! one, construct the class the specialization binds. In a compiled class
//! method both used to leave compiled code (`Expr_Call_new`) and run the whole
//! constructor chain on the AST interpreter: every UVM `type_id::create`
//! (`uvm_object_registry::create_object`) and, in UVM 1.1d, the two events of
//! every transaction (`uvm_object_string_pool::get`) (aionhw/xezim#2460).

use std::process::Command;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/type_param_new_compiled.sv"
);

fn run(compile: &str, extra: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--simulate", "--error-exit", FIXTURE])
        .args(extra)
        .env("XEZIM_COMPILE_METHODS", compile)
        .env("XEZIM_METHOD_TIER", "0")
        .env("XEZIM_PROFILE_REPORT", "1")
        .output()
        .expect("run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "XEZIM_COMPILE_METHODS={compile}: {text}");
    text
}

#[test]
fn type_param_new_constructs_bound_class() {
    for compile in ["0", "1"] {
        let text = run(compile, &[]);
        assert!(
            text.contains("PASS") && !text.contains("FAIL"),
            "XEZIM_COMPILE_METHODS={compile}: {text}"
        );
    }
}

#[test]
fn type_param_new_stays_compiled() {
    let text = run("1", &["+COUNT"]);
    assert!(text.contains("PASS") && !text.contains("FAIL"), "{text}");
    let fallbacks: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("[PROF] fallback_reason") && l.contains("Expr_Call_new"))
        .collect();
    assert!(fallbacks.is_empty(), "new left compiled code:\n{}", fallbacks.join("\n"));
}
