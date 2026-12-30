//! Natural real-number-model forms compile as well as their workarounds.
//!
//! Each case runs one design written the natural way and one written in the
//! form generators used to avoid a slow path (bench/rnm_natural), on the same
//! build, and asserts on deterministic work counters rather than time: the
//! natural form takes no more interpreter fallbacks per wake (`[PROF] ...
//! fallbacks=`) and no more AST continuous-assign settles (`contassign_ast`)
//! than the workaround, and both print the same answer.
//!
//! - §6.21: block-local variables of a named block.
//! - §7.2, §13.4, §13.5: functions over unpacked-struct formals and results,
//!   and `inout` real formals.
//! - §7.2, §10.6: a function's struct result assigned whole.
//! - §13.4.1: `return` from inside a loop.
//! - §6.6.7, §11.4.2: `n++` in a nettype resolution function.
//! - §6.6.7, §26.3: a package's struct nettype used with and without import.
//! - §7.5, §7.12, §13.5: an open-array formal bound to a fixed-size array
//!   and passed on, and its `size()`.
//! - §7.2, §10.6, §13.4.1: a struct result returned from another call.
//! - §7.2, §12.7.4, §13.5: a struct formal passed whole from inside a loop.
//! - §7.2, §10.4, §23.3: a struct result assigned whole in a module instance.

fn run(files: &[&str]) -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("bench/rnm_natural");
    let mut args: Vec<String> = vec!["--no-cache".into(), "-GN=2000".into()];
    args.extend(
        files
            .iter()
            .map(|f| dir.join(f).to_string_lossy().into_owned()),
    );
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(&args)
        .env("XEZIM_PROFILE_TIMING", "1")
        .env("XEZIM_PROC_LOOP_STATS", "1")
        .output()
        .expect("run design");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "design failed:\n{text}");
    text
}

/// The design's own result line (`n2 wakes=... acc=...`).
fn answer(text: &str) -> String {
    text.lines()
        .find(|l| {
            l.split_whitespace().next().is_some_and(|w| {
                w.starts_with('n') && w[1..].trim_end_matches('b').parse::<u32>().is_ok()
            })
        })
        .unwrap_or_else(|| panic!("no result line:\n{text}"))
        .to_string()
}

/// `name=<n>` from the first line containing it; 0 when absent.
fn counter(text: &str, name: &str) -> u64 {
    text.lines()
        .flat_map(|l| l.split_whitespace())
        .find_map(|tok| tok.strip_prefix(&format!("{name}=")))
        .map(|n| {
            n.trim_end_matches(|c: char| !c.is_ascii_digit())
                .parse()
                .unwrap_or(0)
        })
        .unwrap_or(0)
}

fn compare(natural: &[&str], workaround: &[&str]) {
    let n = run(natural);
    let w = run(workaround);
    assert_eq!(
        answer(&n),
        answer(&w),
        "natural and workaround forms disagree"
    );
    for c in ["fallbacks", "contassign_ast"] {
        assert!(
            counter(&n, c) <= counter(&w, c),
            "natural form takes more {c} ({}) than the workaround ({}):\n{n}",
            counter(&n, c),
            counter(&w, c)
        );
    }
}

#[test]
fn block_locals_compile_as_module_scope() {
    compare(&["n1_natural.sv"], &["n1_workaround.sv"]);
}

#[test]
fn struct_formal_and_result_compile_as_reals() {
    compare(&["n2_natural.sv"], &["n2_workaround.sv"]);
}

#[test]
fn inout_real_formal_compiles_as_return() {
    compare(&["n2b_natural.sv"], &["n2b_workaround.sv"]);
}

#[test]
fn struct_result_assigned_whole_compiles() {
    compare(&["n3_natural.sv"], &["n3_workaround.sv"]);
}

#[test]
fn return_inside_loop_compiles() {
    compare(&["n4_natural.sv"], &["n4_workaround.sv"]);
}

#[test]
fn resolver_increment_compiles() {
    compare(&["n5_natural.sv"], &["n5_workaround.sv"]);
    assert_eq!(counter(&run(&["n5_natural.sv"]), "contassign_ast"), 0);
}

#[test]
fn package_nettype_without_import_compiles() {
    compare(
        &["n7_pkg.sv", "n7_natural.sv"],
        &["n7_pkg.sv", "n7_workaround.sv"],
    );
}

#[test]
fn open_array_formal_compiles_as_module_array() {
    compare(&["n8_natural.sv"], &["n8_workaround.sv"]);
}

#[test]
fn struct_result_of_another_call_compiles() {
    compare(&["n9_natural.sv"], &["n9_workaround.sv"]);
}

#[test]
fn struct_formal_passed_whole_in_loop_compiles() {
    compare(&["n10_natural.sv"], &["n10_workaround.sv"]);
}

#[test]
fn instance_struct_result_assigned_whole_compiles() {
    compare(&["n11_natural.sv"], &["n11_workaround.sv"]);
}
