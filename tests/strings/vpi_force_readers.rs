//! IEEE 1800-2023 §10.6.2, §38.34: a force made with `vpi_put_value` and
//! vpiForceFlag reaches what reads the signal, as a `force` statement does.
//! The forced signal changed, and its readers kept the old value. The
//! expected values are those of Icarus Verilog.

use std::path::{Path, PathBuf};
use std::process::Command;

const C: &str = r#"#include "vpi_user.h"
#include <string.h>

/* $vf(name, value) forces a signal through vpi_put_value; $vr(name) releases it. */
static void put(int flag) {
    vpiHandle args = vpi_iterate(vpiArgument, vpi_handle(vpiSysTfCall, NULL));
    s_vpi_value name = { .format = vpiStringVal };
    s_vpi_value value = { .format = vpiIntVal };
    char path[64] = "";
    vpi_get_value(vpi_scan(args), &name);
    strncpy(path, name.value.str, sizeof path - 1);
    if (flag == vpiForceFlag) vpi_get_value(vpi_scan(args), &value);
    vpi_free_object(args);
    vpiHandle signal = vpi_handle_by_name(path, NULL);
    vpi_put_value(signal, &value, NULL, flag);
    vpi_free_object(signal);
}

static PLI_INT32 force(PLI_BYTE8 *data) { (void)data; put(vpiForceFlag); return 0; }
static PLI_INT32 release(PLI_BYTE8 *data) { (void)data; put(vpiReleaseFlag); return 0; }

static void register_tasks(void) {
    s_vpi_systf_data task = { .type = vpiSysTask, .tfname = "$vf", .calltf = force };
    vpi_register_systf(&task);
    task.tfname = "$vr";
    task.calltf = release;
    vpi_register_systf(&task);
}

void (*vlog_startup_routines[])(void) = { register_tasks, 0 };
"#;

fn check(sv: &str, expected: &[&str]) {
    let scratch = Command::new("mktemp")
        .arg("-d")
        .arg(std::env::temp_dir().join("xezim-vpi-force-readers.XXXXXX"))
        .output()
        .expect("failed to launch mktemp");
    assert!(scratch.status.success(), "{scratch:?}");
    let dir = PathBuf::from(String::from_utf8(scratch.stdout).unwrap().trim_end());
    std::fs::write(dir.join("force.c"), C).unwrap();
    std::fs::write(dir.join("top.sv"), sv).unwrap();

    let mut cc = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()));
    cc.args(["-shared", "-fPIC"]);
    if cfg!(target_os = "macos") {
        cc.arg("-Wl,-undefined,dynamic_lookup");
    }
    let built = cc
        .arg("-I")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("include"))
        .args(["force.c", "-o", "force.so"])
        .current_dir(&dir)
        .output()
        .expect("failed to launch C compiler");
    assert!(built.status.success(), "{built:?}");

    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--vpi-lib", "./force.so", "-s", "top", "top.sv"])
        .current_dir(&dir)
        .output()
        .expect("failed to run xezim");
    std::fs::remove_dir_all(dir).unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix("T|"))
        .collect();
    assert_eq!(lines, expected, "{text}");
}

/// A continuous assignment, an `always @*` and a clocked block read a forced
/// variable. A second force with the same value wakes nothing.
#[test]
fn readers_of_a_forced_variable_take_the_forced_value() {
    check(
        r#"
module top;
  reg [7:0] v = 8'h10, q, c; reg clk = 0; wire [7:0] n; integer runs = 0;
  assign n = v;
  always @* c = ~v;
  always @(posedge clk) q <= v;
  always @(v) runs = runs + 1;
  initial begin
    #1 runs = 0;
    $vf("top.v", 8'h55); #1 clk = 1;
    #1 $display("T|force n=%h c=%h q=%h runs=%0d", n, c, q, runs);
    $vf("top.v", 8'h55); #1 $display("T|again runs=%0d", runs);
    v = 8'h20; #1 $display("T|store v=%h n=%h c=%h", v, n, c);
    $vr("top.v"); #1 $display("T|release v=%h n=%h c=%h", v, n, c);
    v = 8'h30; #1 $display("T|store v=%h n=%h c=%h", v, n, c);
    $finish;
  end
endmodule
"#,
        &[
            "force n=55 c=aa q=55 runs=1",
            "again runs=1",
            "store v=55 n=55 c=aa",
            "release v=55 n=55 c=aa",
            "store v=30 n=30 c=cf",
        ],
    );
}

/// A force from C replaces a `force` statement on the same net, and the
/// other way round; the release gives the net back to its driver.
#[test]
fn a_forced_net_drives_its_readers_until_the_release() {
    check(
        r#"
module top;
  reg [7:0] d = 8'h10; wire [7:0] w, z;
  assign w = d; assign z = ~w;
  initial begin
    #1 $vf("top.w", 8'h55); #1 $display("T|force w=%h z=%h", w, z);
    d = 8'h20; #1 $display("T|drive w=%h z=%h", w, z);
    $vr("top.w"); #1 $display("T|release w=%h z=%h", w, z);
    force w = 8'h66; #1 $vf("top.w", 8'h77); #1 $display("T|C over sv w=%h z=%h", w, z);
    $vr("top.w"); #1 $display("T|C release w=%h z=%h", w, z);
    d = 8'h30; #1 $display("T|drive w=%h z=%h", w, z);
    $vf("top.w", 8'h88); #1 release w; #1 $display("T|sv release w=%h z=%h", w, z);
    $finish;
  end
endmodule
"#,
        &[
            "force w=55 z=aa",
            "drive w=55 z=aa",
            "release w=20 z=df",
            "C over sv w=77 z=88",
            "C release w=20 z=df",
            "drive w=30 z=cf",
            "sv release w=30 z=cf",
        ],
    );
}

/// §23.3.3.7: a port joins the nets on its two sides into one, so a force
/// from C through one name replaces a `force` made through the other. The
/// second run makes the same forces with `uvm_hdl_force`.
#[test]
fn a_force_through_a_port_replaces_one_on_its_other_side() {
    let sv = r#"
module leaf(output wire [7:0] o, input wire [7:0] d); assign o = d; endmodule
module rd(input wire [7:0] i, output wire [7:0] y); assign y = i; endmodule
module top;
  reg [7:0] d = 8'h10; wire [7:0] w, y;
  leaf u(w, d); rd r(w, y);
  initial begin
    #1 $vf("top.w", 8'h55); #1 $display("T|w w=%h y=%h", w, y);
    $vr("top.w"); #1 $display("T|w released w=%h y=%h", w, y);
    $vf("top.u.o", 8'h66); #1 $display("T|u.o w=%h y=%h", w, y);
    $vr("top.u.o"); #1 $display("T|u.o released w=%h y=%h", w, y);
    $vf("top.r.i", 8'h77); #1 $display("T|r.i w=%h y=%h", w, y);
    $vr("top.r.i"); #1 $display("T|r.i released w=%h y=%h", w, y);
    force u.o[0] = 1'b1; #1 $vf("top.w", 8'h88); d = 8'h20;
    #1 $display("T|over u.o[0] w=%h y=%h", w, y);
    $vr("top.w"); #1 $display("T|released w=%h y=%h", w, y);
    force w[0] = 1'b1; #1 $vf("top.u.o", 8'h98); d = 8'h30;
    #1 $display("T|over w[0] w=%h y=%h", w, y);
    $vr("top.u.o"); #1 $display("T|released w=%h y=%h", w, y);
    d = 8'h40; #1 $display("T|drive w=%h y=%h", w, y);
    $finish;
  end
endmodule
"#;
    let expected = [
        "w w=55 y=55",
        "w released w=10 y=10",
        "u.o w=66 y=66",
        "u.o released w=10 y=10",
        "r.i w=77 y=77",
        "r.i released w=10 y=10",
        "over u.o[0] w=88 y=88",
        "released w=20 y=20",
        "over w[0] w=98 y=98",
        "released w=30 y=30",
        "drive w=40 y=40",
    ];
    check(sv, &expected);
    let uvm = format!("module top;{UVM_HDL}");
    check(&sv.replace("$v", "v").replace("module top;", &uvm), &expected);
}

/// A force and a release of one bit from C keep a `force` of another bit.
/// Icarus Verilog has no handle for one bit; the values are §10.6.2's.
#[test]
fn a_force_of_one_bit_keeps_a_force_of_another() {
    check(
        r#"
module top;
  reg [7:0] d = 8'h10; wire [7:0] w, z;
  assign w = d; assign z = ~w;
  initial begin
    force w[0] = 1'b1; #1 $vf("top.w[3]", 1); #1 $display("T|force w=%h z=%h", w, z);
    $vr("top.w[3]"); d = 8'h30; #1 $display("T|release w=%h z=%h", w, z);
    release w; #1 $display("T|done w=%h z=%h", w, z);
    $finish;
  end
endmodule
"#,
        &["force w=19 z=e6", "release w=31 z=ce", "done w=30 z=cf"],
    );
}

const UVM_HDL: &str = r#"
  import "DPI-C" context function int uvm_hdl_force(string path, logic [1023:0] value);
  import "DPI-C" context function int uvm_hdl_release(string path);
  import "DPI-C" context function int uvm_hdl_release_and_read(string path, inout logic [1023:0] value);
  function void vf(string path, logic [7:0] value); void'(uvm_hdl_force(path, value)); endfunction
  function void vr(string path); void'(uvm_hdl_release(path)); endfunction
"#;

/// `uvm_hdl_release_and_read` returns the driver's value, not that of the
/// older force on the other side of the port.
#[test]
fn a_uvm_release_reads_the_driven_value_at_once() {
    let sv = r#"
  reg [7:0] d = 8'h10; wire [7:0] w; logic [1023:0] value; leaf u(w, d);
  initial begin
    #1 force u.o = 8'hff; #1 vf("top.w", 8'h88); #1 $display("T|force w=%h", w);
    void'(uvm_hdl_release_and_read("top.w", value));
    $display("T|release w=%h value=%h", w, value[7:0]);
    $finish;
  end
endmodule
module leaf(output wire [7:0] o, input wire [7:0] d); assign o = d; endmodule
"#;
    check(
        &format!("module top;{UVM_HDL}{sv}"),
        &["force w=88", "release w=10 value=10"],
    );
}
