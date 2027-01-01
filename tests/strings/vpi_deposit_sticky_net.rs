//! §38.34 with `XEZIM_DEPOSIT_STICKY=1`: a deposit on an `inout` port keeps
//! the bits its drivers leave tri-stated.
//!
//! §38.34 says a deposit holds only until some driver of the net changes
//! value, and that is the default. A testbench that models a board pin by
//! depositing on a top-level `inout` pad (`dut.pad = 0`) relies on the older,
//! more forgiving reading: the level it deposited survives while the design
//! drives the other bits of the same vector. Without it, a driver update
//! takes every bit the design leaves at `z` with it, and the design then
//! reads `z` where the testbench drove `0` — the failure mode that stopped a
//! JTAG TAP test from reading IDCODE, because the TAP's control inputs are
//! pads the design holds low while the testbench drives them.
//!
//! The design here has a 4-bit `inout` pad driven by one continuous
//! assignment, so a driver update writes the whole vector: bits 3:2 carry the
//! design's `drive`, bits 1:0 are always `z`. Deposit 4'b0000, then raise the
//! enable, and the pad is driven `11zz`:
//!
//! * default — `zzzz`, `0000`, `11zz`, `11zz`;
//! * sticky  — `zzzz`, `0000`, `1100`, `11zz`.
//!
//! `vpiReleaseFlag` drops the sticky entry, which is why the last phase is
//! the same in both. Only `inout` ports are sticky: a deposit on an internal
//! net or a one-way port is a value the design owns, and stays a plain
//! overlapping write.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Deposits 4'b0000 on the named net; releases it on request.
const PAD_C: &str = r#"
#include "vpi_user.h"

static vpiHandle pad_handle(const char *path) {
    return vpi_handle_by_name((PLI_BYTE8 *)path, NULL);
}

void deposit_pad_zero(const char *path) {
    s_vpi_vecval bits = { .aval = 0x0, .bval = 0x0 };
    s_vpi_value value = { .format = vpiVectorVal, .value.vector = &bits };
    vpiHandle pad = pad_handle(path);
    if (!pad) {
        vpi_printf("Could not find %s\n", path);
        return;
    }
    vpi_put_value(pad, &value, NULL, vpiNoDelay);
    vpi_free_object(pad);
}

void deposit_pad_bit(const char *path, int index) {
    s_vpi_vecval bits = { .aval = 0, .bval = 0 };
    s_vpi_value value = { .format = vpiVectorVal, .value.vector = &bits };
    vpiHandle pad = pad_handle(path);
    if (!pad) return;
    vpiHandle bit = vpi_handle_by_index(pad, index);
    if (bit) {
        vpi_put_value(bit, &value, NULL, vpiNoDelay);
        vpi_free_object(bit);
    } else {
        vpi_printf("Could not find bit %d of %s\n", index, path);
    }
    vpi_free_object(pad);
}

void release_pad(const char *path) {
    vpiHandle pad = pad_handle(path);
    if (!pad) {
        vpi_printf("Could not find %s\n", path);
        return;
    }
    vpi_put_value(pad, NULL, NULL, vpiReleaseFlag);
    vpi_free_object(pad);
}
"#;

const PAD: &str = r#"
`timescale 1ns/1ps
module top (inout wire [3:0] pad);
  import "DPI-C" context function void deposit_pad_zero(input string path);
  import "DPI-C" context function void release_pad(input string path);

  logic [3:0] seen;
  logic       oe;
  logic [1:0] drive;

  assign seen = pad; // Observe Z directly, without a primitive buffer converting it to X.
  // One driver for the whole vector: bits 3:2 the design's, bits 1:0 tri-stated.
  assign pad = oe ? {drive, 2'bzz} : 4'bzzzz;

  initial begin
    oe = 1'b0;
    drive = 2'b11;
    #1 $display("T|undriven %b", seen);
    deposit_pad_zero("top.pad");
    #1 $display("T|deposited %b", seen);
    oe = 1'b1;
    #1 $display("T|driven %b", seen);
    release_pad("top.pad");
    #1 $display("T|released %b", seen);
    $finish;
  end
endmodule
"#;

/// Same as `PAD` but the `inout` pad is routed through a submodule, so the
/// net the testbench deposits on (`top.pad`) and the pin the design actually
/// drives (`child c`'s internal driver) are two names of a port-joined net.
/// The tri-state bits are left by the design inside `c`, so the sticky entry
/// must hold when that driver changes, not one at `top`'s level.
const PAD_SUB: &str = r#"
`timescale 1ns/1ps
module child(inout wire [3:0] pad);
  logic [1:0] drive;
  assign pad = {drive, 2'bzz};
endmodule
module top (inout wire [3:0] pad);
  import "DPI-C" context function void deposit_pad_zero(input string path);
  import "DPI-C" context function void release_pad(input string path);

  logic [3:0] seen;
  assign seen = pad; // Observe Z directly, without a primitive buffer converting it to X.
  child c(.pad(pad));

  initial begin
    #1 $display("T|undriven %b", seen);
    deposit_pad_zero("top.pad");
    #1 $display("T|deposited %b", seen);
    c.drive = 2'b11;
    #1 $display("T|driven %b", seen);
    release_pad("top.pad");
    #1 $display("T|released %b", seen);
    $finish;
  end
endmodule
"#;

fn scratch() -> PathBuf {
    let made = Command::new("mktemp")
        .arg("-d")
        .arg(std::env::temp_dir().join("xezim-vpi-sticky.XXXXXX"))
        .output()
        .expect("failed to launch mktemp");
    assert!(made.status.success(), "{made:?}");
    PathBuf::from(String::from_utf8(made.stdout).unwrap().trim_end())
}

/// Run `sv` (a module named `top`) with `deposit_sticky` set or unset,
/// returning its `T|` lines.
fn run(sv: &str, deposit_sticky: bool) -> Vec<String> {
    let dir = scratch();
    std::fs::write(dir.join("pad.c"), PAD_C).unwrap();
    std::fs::write(dir.join("top.sv"), sv).unwrap();

    let mut cc = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()));
    cc.args(["-shared", "-fPIC"]);
    if cfg!(target_os = "macos") {
        cc.arg("-Wl,-undefined,dynamic_lookup");
    }
    let built = cc
        .arg("-I")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("include"))
        .args(["pad.c", "-o", "pad.so"])
        .current_dir(&dir)
        .output()
        .expect("failed to launch C compiler");
    assert!(built.status.success(), "{built:?}");

    let mut run = Command::new(env!("CARGO_BIN_EXE_xezim"));
    run.args(["--no-cache", "--dpi-lib", "./pad.so", "-s", "top", "top.sv"])
        .current_dir(&dir)
        .env_remove("XEZIM_DEPOSIT_STICKY");
    if deposit_sticky {
        run.env("XEZIM_DEPOSIT_STICKY", "1");
    }
    let ran = run.output().expect("failed to run xezim");
    let stdout = String::from_utf8_lossy(&ran.stdout);
    assert!(
        ran.status.success(),
        "xezim failed: {}\n{stdout}",
        String::from_utf8_lossy(&ran.stderr)
    );
    stdout
        .lines()
        .filter_map(|line| line.strip_prefix("T|").map(str::to_string))
        .collect()
}

/// Compare each printed phase with what it is expected to say.
fn check(actual: &[String], expected: [&str; 4]) {
    assert_eq!(actual, expected, "T| lines");
}

/// Default: §38.34, the deposit ends with the driver update.
#[test]
fn deposit_ends_when_a_driver_changes_the_net() {
    check(
        &run(PAD, false),
        ["undriven zzzz", "deposited 0000", "driven 11zz", "released 11zz"],
    );
}

/// `XEZIM_DEPOSIT_STICKY=1`: the bits the design tri-states keep the
/// deposited level, and the bits it drives win.
#[test]
fn sticky_deposit_keeps_the_bits_the_design_tri_states() {
    check(
        &run(PAD, true),
        ["undriven zzzz", "deposited 0000", "driven 1100", "released 11zz"],
    );
}

/// Default: a deposit routed through a submodule's `inout` also ends with a
/// driver update, wherever that driver lives.
#[test]
fn deposit_through_a_submodule_inout_ends_at_the_driver_update() {
    check(
        &run(PAD_SUB, false),
        ["undriven xxzz", "deposited 0000", "driven 11zz", "released 11zz"],
    );
}

/// Sticky across a port-joined net: the driver is inside the submodule, but
/// the sticky entry (recorded when the testbench deposited on `top.pad`)
/// holds the tri-stated bits the design leaves, through that driver's update.
#[test]
fn sticky_deposit_holds_through_a_submodule_inout_driver() {
    check(
        &run(PAD_SUB, true),
        ["undriven xxzz", "deposited 0000", "driven 1100", "released 11zz"],
    );
}

#[test]
fn sticky_port_bit_does_not_capture_other_bits() {
    let src = r#"
module top (inout wire [3:0] pad);
  import "DPI-C" context function void deposit_pad_bit(input string path, input int index);
  import "DPI-C" context function void release_pad(input string path);
  bit enable = 1'b1;
  assign pad = enable ? 4'b1zzz : 4'bzzzz;
  initial begin
    #1 deposit_pad_bit("top.pad", 0);
    #1 $display("T|first %b", pad);
    deposit_pad_bit("top.pad", 1);
    #1 $display("T|second %b", pad);
    enable = 0;
    #1 $display("T|driver_off %b", pad);
    release_pad("top.pad");
    #1 $display("T|released %b", pad);
    $finish;
  end
endmodule
"#;
    check(
        &run(src, true),
        ["first 1zz0", "second 1z00", "driver_off zz00", "released zzzz"],
    );
}
