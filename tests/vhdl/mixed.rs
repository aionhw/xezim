//! Mixed-language designs: SystemVerilog and VHDL in one simulation. Each
//! `mixed/<name>.sv` + `mixed/<name>.vhd` runs through `xezim` and its output
//! must equal `mixed/<name>.golden`, produced by Questa 2021.2
//! (`mixed/regen.sh`; GHDL does not simulate SystemVerilog). A design whose
//! ports Questa cannot connect (a VHDL record or array of vectors at the
//! boundary) has a golden of the layout xezim defines instead, and a
//! `mixed/<name>.lrm` saying why. The designs print only through SV
//! `$display` and VHDL TEXTIO, whose text is the same in every simulator,
//! and keep clear of races between the languages.

use std::path::PathBuf;
use std::process::Command;

/// Runs the design twice: with the default settings, and with every function
/// compiled on its first call instead of after 32.
fn check(name: &str) {
    check_in(name, &[]);
    check_in(name, &[("XEZIM_METHOD_TIER", "0")]);
}

fn check_in(name: &str, env: &[(&str, &str)]) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/vhdl/mixed");
    let sv = dir.join(format!("{}.sv", name));
    let vhd = dir.join(format!("{}.vhd", name));
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .envs(env.iter().copied())
        .arg("--ena-vhd")
        .arg("--no-cache")
        .arg(&sv)
        .arg(&vhd)
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let actual: Vec<&str> = stdout
        .lines()
        .filter(|l| {
            !(l.starts_with("=== xezim")
                || l.starts_with("git ")
                || l.starts_with("Simulation finished at time")
                || l.starts_with("[xezim]")
                || l.starts_with("[warn]"))
        })
        .collect();
    let golden = std::fs::read_to_string(dir.join(format!("{}.golden", name))).expect("golden");
    assert_eq!(
        actual.join("\n").trim_end(),
        golden.trim_end(),
        "{} {:?} differs from its golden\nstderr:\n{}",
        name,
        env,
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(0), "{} exit status", name);
}

/// A VHDL entity instantiated from SystemVerilog: generics from parameter
/// expressions, ports of std_logic, std_logic_vector (descending and
/// ascending), unsigned, bit, boolean, integer and real, the nine
/// std_ulogic values leaving for 4-state logic and x/z entering, and an
/// internal signal read by a hierarchical name.
#[test]
fn mixed_sv_top() {
    check("mixed_sv_top");
}

/// SystemVerilog modules bound to the components of a VHDL testbench:
/// generics to parameters (integer, string, real), parts of signals and a
/// literal as actuals, open outputs.
#[test]
fn mixed_vhdl_top() {
    check("mixed_vhdl_top");
}

/// SystemVerilog around VHDL around SystemVerilog.
#[test]
fn mixed_sandwich() {
    check("mixed_sandwich");
}

/// VHDL and SV registers on one clock edge sample each other's old values.
#[test]
fn mixed_clocked() {
    check("mixed_clocked");
}

/// A record port in both directions, and three-dimensional arrays of
/// records in both directions. Each crosses as one packed logic vector: the
/// left index and the first field are the most significant bits, and each
/// std_logic is one bit. Every field and element is read on its own; the
/// golden is that layout (`mixed_record.lrm`).
#[test]
fn mixed_record() {
    check("mixed_record");
}

/// A record signal whose field is an array, instantiated from
/// SystemVerilog and initialised from a constant: its initial value, then
/// the values written on a clock edge.
#[test]
fn mixed_record_field() {
    check("mixed_record_field");
}

/// A signal of a record subtype constraining an array field, in an entity
/// instantiated from SystemVerilog: the field written whole and by a slice.
#[test]
fn mixed_record_subtype() {
    check("mixed_record_subtype");
}

/// A slice of an array of vectors as the actual of a SystemVerilog
/// component's port: only its elements cross (`mixed_slice_actual.lrm`).
#[test]
fn mixed_slice_actual() {
    check("mixed_slice_actual");
}

/// An array of arrays of vectors in both directions: one packed vector,
/// the left index of each level first (`mixed_array_of_arrays.lrm`); input
/// elements read one by one.
#[test]
fn mixed_array_of_arrays() {
    check("mixed_array_of_arrays");
}

/// A three-dimensional array of records leaving VHDL as one packed vector
/// (`mixed_nested_record_port.lrm`), copied out of a record field; an
/// element read by a concurrent assignment, whose sensitivity test needs a
/// temporary of its own (xezim-core #147).
#[test]
fn mixed_nested_record_port() {
    check("mixed_nested_record_port");
}

/// IEEE 1800-2017 §6.20.2, §26.3: a VHDL generic takes its value from a
/// package parameter, imported by wildcard or by name, as `pkg::name`,
/// through a local parameter and in an expression (xezim #1097).
#[test]
fn mixed_generic_package_param() {
    check("mixed_generic_package_param");
}

/// IEEE 1800-2017 §23.3.3.2, IEEE 1076-2008 §14.7.3.3: `inout` ports of a
/// VHDL entity instantiated from SystemVerilog are nets both sides drive;
/// they may be left unconnected or out of the port list (xezim #1100).
#[test]
fn mixed_inout_port() {
    check("mixed_inout_port");
}

#[test]
fn mixed_wide_logic() {
    check("mixed_wide_logic");
}

/// A static array of records stored as one packed vector (one driving
/// process, zero-delay field assignments), read from SystemVerilog by a
/// hierarchical name: the record-array layout of `mixed_record`, not X
/// (`mixed_packed_record_array.lrm`).
#[test]
fn mixed_packed_record_array() {
    check("mixed_packed_record_array");
}

/// Registers of record type between record ports. The update that copies
/// their values is a function the simulator calls for each change; compiled,
/// it lost the copy of a whole struct (`mixed_record_register.lrm`).
#[test]
fn mixed_record_register() {
    check("mixed_record_register");
}

/// The same two SystemVerilog instances down and twice, with different
/// inputs: each instance's functions update its own signals
/// (`mixed_record_levels.lrm`).
#[test]
fn mixed_record_levels() {
    check("mixed_record_levels");
}

/// IEEE 1076-2008 §14.7.5.3. Simultaneous input changes propagate through
/// delta cycles and queued transport updates mature while inputs are idle.
#[test]
fn mixed_wake() {
    check("mixed_wake");
}
