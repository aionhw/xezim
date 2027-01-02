//! §11.5.1: a store to a constant part-select of a local or a return variable
//! (`out[92:1] = in[91:0];`) is compiled at any width. A field of more than 64
//! bits left the whole statement that calls the function to the interpreter.
//! The fixture compares each store with the same one written bit by bit: 64
//! and 65 bits, a field across a word boundary and the whole local, ranges
//! partly outside the local, x and z in the value and in the kept bits, 2-state
//! and signed locals, narrower and wider sources, and overlapping stores. The
//! second one has the stores in a recursive function, in elements and members
//! with neighbours, on a signed local and at run-time starts, x and z included.

use std::process::Command;

fn run(source: &str, env: &[(&str, &str)]) -> (String, String) {
    let fixture = format!("{}/tests/types/{source}", env!("CARGO_MANIFEST_DIR"));
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .env_remove("XEZIM_METHOD_CACHE")
        .envs(env.iter().copied())
        .args(["--no-cache", "-s", "top", &fixture])
        .output()
        .expect("run simulator");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{env:?}:\n{stdout}\n{stderr}");
    (stdout, stderr)
}

fn run_in_each_mode(source: &str, expected: &str) {
    for env in [
        &[][..],
        &[("XEZIM_COMPILE_METHODS", "0")][..],
        &[("XEZIM_METHOD_TIER", "0")][..],
        &[("XEZIM_TWO_STATE", "0")][..],
    ] {
        let (stdout, _) = run(source, env);
        assert!(stdout.contains(expected), "{env:?}:\n{stdout}");
    }
}

#[test]
fn wide_local_slices_keep_and_replace_the_right_bits() {
    run_in_each_mode("wide_local_slice_store.sv", "DONE: 864 checks, 0 errors");
}

#[test]
fn wide_local_slices_in_recursion_beside_neighbours_and_at_run_time_starts() {
    run_in_each_mode("wide_local_slice_frames.sv", "DONE: 240 checks, 0 errors");
}

/// §11.5.1, §11.4.10: in a recursive function, which the interpreter ran
/// because of such a store, known bits beside x bits of the source became x
/// (`XEZIM_METHOD_TIER=0`).
#[test]
fn wide_local_slices_keep_known_bits_beside_x_in_recursion() {
    run_in_each_mode("wide_local_slice_x_bits.sv", "DONE: 12 checks, 0 errors");
}

/// §13.5.3, §10.7: an output argument is converted to the whole select's type
/// before the bits outside the local are dropped, its sign and a real included.
#[test]
fn wide_local_slices_partly_outside_take_outputs() {
    run_in_each_mode("wide_local_slice_outputs.sv", "DONE: 64 checks, 0 errors");
}

#[test]
fn wide_local_slices_compile() {
    let (stdout, stderr) = run(
        "wide_local_slice_store.sv",
        &[("XEZIM_FALLBACK_SITES", "1")],
    );
    assert!(stdout.contains(", 0 errors"), "{stdout}");
    assert!(stderr.contains("[FALLBACK]"), "no report:\n{stderr}");
    assert!(!stderr.contains("blocking_frame_target"), "{stderr}");
}
