use std::path::{Path, PathBuf};
use std::process::Command;

const DEPOSIT_C: &str = r#"
#include <stddef.h>
#include "vpi_user.h"

static void deposit(const char *path, s_vpi_value *value) {
    vpiHandle net = vpi_handle_by_name((PLI_BYTE8 *)path, NULL);
    if (!net) {
        vpi_printf("Could not find %s\n", path);
        return;
    }
    vpi_put_value(net, value, NULL, vpiNoDelay);
    vpi_free_object(net);
}

void deposit_real(const char *path) {
    s_vpi_value value = { .format = vpiRealVal, .value.real = -4.5 };
    deposit(path, &value);
}

void deposit_bits(const char *path) {
    s_vpi_vecval bits = { .aval = 0x4a, .bval = 0 };
    s_vpi_value value = { .format = vpiVectorVal, .value.vector = &bits };
    deposit(path, &value);
}

void deposit_delayed_bits(const char *path) {
    s_vpi_vecval bits = { .aval = 0x4a, .bval = 0 };
    s_vpi_value value = { .format = vpiVectorVal, .value.vector = &bits };
    s_vpi_time delay = { .type = vpiScaledRealTime, .real = 2.0 };
    vpiHandle net = vpi_handle_by_name((PLI_BYTE8 *)path, NULL);
    vpi_put_value(net, &value, &delay, vpiInertialDelay);
    vpi_free_object(net);
}

void force_bits(const char *path) {
    s_vpi_vecval bits = { .aval = 0x33, .bval = 0 };
    s_vpi_value value = { .format = vpiVectorVal, .value.vector = &bits };
    vpiHandle net = vpi_handle_by_name((PLI_BYTE8 *)path, NULL);
    vpi_put_value(net, &value, NULL, vpiForceFlag);
    vpi_free_object(net);
}

static vpiHandle peer;

static PLI_INT32 report(p_cb_data data) {
    s_vpi_value value = { .format = vpiHexStrVal };
    vpi_get_value(peer, &value);
    vpi_printf("T|callback %s %s\n", data->value->value.str, value.value.str);
    return 0;
}

void watch(const char *path, const char *other) {
    static s_vpi_time time = { .type = vpiSuppressTime };
    static s_vpi_value value = { .format = vpiHexStrVal };
    peer = vpi_handle_by_name((PLI_BYTE8 *)other, NULL);
    s_cb_data cb = {
        .reason = cbValueChange,
        .cb_rtn = report,
        .obj = vpi_handle_by_name((PLI_BYTE8 *)path, NULL),
        .time = &time,
        .value = &value,
    };
    vpi_register_cb(&cb);
}
"#;

const CONDITIONAL_REAL: &str = r#"
`timescale 1ns/1ps
module top;
  import "DPI-C" context function void deposit_real(input string path);
  NETTYPE_DECLARATION
  RealNet n;
  bit sel = 1;
  real a = 2.75, b = 9.0;
  assign n = sel ? a : b;

  initial begin
    #1 $display("T|initial %.2f", n);
    deposit_real("top.n");
    #1 $display("T|deposited %.2f", n);
    b = 10.0;
    #1 $display("T|unselected input changed %.2f", n);
    a = -1.25;
    #1 $display("T|driver changed %.2f", n);
    $finish;
  end
endmodule
"#;

const LOCAL_RESOLVER: &str = r#"
  function automatic real first_driver(input real drivers[]);
    return drivers[0];
  endfunction
  nettype real RealNet with first_driver;
"#;

const CONDITIONAL_WIRE: &str = r#"
`timescale 1ns/1ps
module top;
  import "DPI-C" context function void deposit_bits(input string path);
  bit sel = 1;
  logic [7:0] a = 8'h25, b = 8'h99;
  wire [7:0] n;
  assign n = sel ? a : b;

  initial begin
    #1 $display("T|initial %h", n);
    deposit_bits("top.n");
    #1 $display("T|deposited %h", n);
    b = 8'h88;
    #1 $display("T|unselected input changed %h", n);
    a = 8'h17;
    #1 $display("T|driver changed %h", n);
    $finish;
  end
endmodule
"#;

const SUM_DRIVERS: &str = r#"
`timescale 1ns/1ps
module top;
  import "DPI-C" context function void deposit_real(input string path);
  function automatic real sum(input real drivers[]);
    real total = 0.0;
    foreach (drivers[i]) total += drivers[i];
    return total;
  endfunction

  nettype real SumNet with sum;
  SumNet n;
  bit swap;
  assign n = swap ? 3.0 : 1.5;
  assign n = swap ? 1.0 : 2.5;

  initial begin
    #1 $display("T|initial %.2f", n);
    deposit_real("top.n");
    #1 $display("T|deposited %.2f", n);
    swap = 1;
    #1 $display("T|drivers changed %.2f", n);
    $finish;
  end
endmodule
"#;

const WOR_DRIVERS: &str = r#"
`timescale 1ns/1ps
module top;
  import "DPI-C" context function void deposit_bits(input string path);
  wor [7:0] n;
  logic [7:0] a = 8'h25, b = 8'h03;
  assign n = a;
  assign n = b;

  initial begin
    #1 $display("T|initial %h", n);
    deposit_bits("top.n");
    #1 $display("T|deposited %h", n);
    b = 8'h02;
    #1 $display("T|driver changed %h", n);
    $finish;
  end
endmodule
"#;

const DIRECT_COPY: &str = r#"
`timescale 1ns/1ps
module top;
  import "DPI-C" context function void deposit_bits(input string path);
  logic [7:0] source = 8'h25;
  wire [7:0] n;
  assign n = source;

  initial begin
    #1 $display("T|initial %h", n);
    deposit_bits("top.n");
    #1 $display("T|deposited %h", n);
    source = 8'h17;
    #1 $display("T|source changed %h", n);
    $finish;
  end
endmodule
"#;

const CONTINUOUS_READER: &str = r#"
`timescale 1ns/1ps
module top;
  import "DPI-C" context function void deposit_real(input string path);
  nettype real RealNet;
  RealNet n;
  real source = 2.75, copy;
  assign n = source;
  assign copy = n;

  initial begin
    #1 $display("T|initial %.2f %.2f", n, copy);
    deposit_real("top.n");
    #1 $display("T|deposited %.2f %.2f", n, copy);
    $finish;
  end
endmodule
"#;

fn scratch() -> PathBuf {
    let made = Command::new("mktemp")
        .arg("-d")
        .arg(std::env::temp_dir().join("xezim-vpi-deposit.XXXXXX"))
        .output()
        .expect("failed to launch mktemp");
    assert!(made.status.success(), "{made:?}");
    PathBuf::from(String::from_utf8(made.stdout).unwrap().trim_end())
}

/// How the design reaches the run that loads the library.
#[derive(Clone, Copy)]
enum Route {
    /// Compiled and run by one command, with the library named.
    Direct,
    /// Compiled to an image first, with no library named; `true` adds
    /// `--vpi-net-drivers`. The run of the image names the library.
    Image(bool),
}

fn check_deposit(sv: &str, expected: &[&str]) {
    check_deposit_by(Route::Direct, sv, expected);
}

fn check_deposit_by(path: Route, sv: &str, expected: &[&str]) {
    let dir = scratch();
    std::fs::write(dir.join("deposit.c"), DEPOSIT_C).unwrap();
    std::fs::write(dir.join("top.sv"), sv).unwrap();

    let mut cc = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()));
    cc.args(["-shared", "-fPIC"]);
    if cfg!(target_os = "macos") {
        cc.arg("-Wl,-undefined,dynamic_lookup");
    }
    let built = cc
        .arg("-I")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("include"))
        .args(["deposit.c", "-o", "deposit.so"])
        .current_dir(&dir)
        .output()
        .expect("failed to launch C compiler");
    assert!(built.status.success(), "{built:?}");

    let mut run = Command::new(env!("CARGO_BIN_EXE_xezim"));
    run.args(["--no-cache", "--dpi-lib", "./deposit.so"]);
    match path {
        Route::Direct => {
            run.args(["-s", "top", "top.sv"]);
        }
        Route::Image(keep_drivers) => {
            let mut compile = Command::new(env!("CARGO_BIN_EXE_xezim"));
            compile.args(["--no-cache", "--compile", "-o", "top.xzc", "-s", "top"]);
            if keep_drivers {
                compile.arg("--vpi-net-drivers");
            }
            let compiled = compile
                .arg("top.sv")
                .current_dir(&dir)
                .output()
                .expect("failed to compile the image");
            assert!(compiled.status.success(), "{compiled:?}");
            run.arg("top.xzc");
        }
    }
    let out = run.current_dir(&dir).output().expect("failed to run xezim");
    std::fs::remove_dir_all(dir).unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    let values: Vec<_> = text
        .lines()
        .filter_map(|line| line.strip_prefix("T|"))
        .collect();
    assert_eq!(values, expected, "{text}");
}

fn check_conditional_real(nettype: &str) {
    check_deposit(
        &CONDITIONAL_REAL.replace("NETTYPE_DECLARATION", nettype),
        &[
            "initial 2.75",
            "deposited -4.50",
            "unselected input changed -4.50",
            "driver changed -1.25",
        ],
    );
}

/// IEEE 1800-2023 §6.6.7, §11.4.11 and §38.34.
#[test]
fn resolved_real_deposit_survives_unselected_input_change() {
    check_conditional_real(LOCAL_RESOLVER);
}

/// IEEE 1800-2023 §6.6.7, §11.4.11 and §38.34.
#[test]
fn unresolved_real_deposit_survives_unselected_input_change() {
    check_conditional_real("nettype real RealNet;");
}

/// IEEE 1800-2023 §6.6.1, §11.4.11 and §38.34.
#[test]
fn wire_deposit_survives_unselected_input_change() {
    check_deposit(
        CONDITIONAL_WIRE,
        &[
            "initial 25",
            "deposited 4a",
            "unselected input changed 4a",
            "driver changed 17",
        ],
    );
}

/// IEEE 1800-2023 §6.6.7 and §38.34. The contributions change and the sum stays 4.00.
#[test]
fn real_sum_deposit_releases_when_driver_values_change() {
    check_deposit(
        SUM_DRIVERS,
        &["initial 4.00", "deposited -4.50", "drivers changed 4.00"],
    );
}

/// IEEE 1800-2023 §6.6.3 and §38.34. One contribution changes and the OR stays 27.
#[test]
fn wor_deposit_releases_when_a_driver_value_changes() {
    check_deposit(
        WOR_DRIVERS,
        &["initial 27", "deposited 4a", "driver changed 27"],
    );
}

/// IEEE 1800-2023 §6.6.1 and §38.34.
#[test]
fn direct_copy_wire_deposit_releases_when_source_changes() {
    check_deposit(
        DIRECT_COPY,
        &["initial 25", "deposited 4a", "source changed 17"],
    );
}

/// IEEE 1800-2023 §10.3 and §38.34.
#[test]
fn continuous_reader_sees_the_deposit() {
    check_deposit(
        CONTINUOUS_READER,
        &["initial 2.75 2.75", "deposited -4.50 -4.50"],
    );
}

/// IEEE 1800-2023 §38.34. An image compiled with no library named keeps each
/// driver's own value on request, and the deposit then holds as it does in a
/// direct run.
#[test]
fn image_compiled_with_net_drivers_holds_a_deposit() {
    check_deposit_by(
        Route::Image(true),
        CONDITIONAL_WIRE,
        &[
            "initial 25",
            "deposited 4a",
            "unselected input changed 4a",
            "driver changed 17",
        ],
    );
}

/// Without the request the image has one assignment per driver and no
/// staging signal (#721): the driver is evaluated again when any of its
/// inputs changes, and its value replaces the deposit.
#[test]
fn image_compiled_without_net_drivers_reevaluates_the_driver() {
    check_deposit_by(
        Route::Image(false),
        CONDITIONAL_WIRE,
        &[
            "initial 25",
            "deposited 4a",
            "unselected input changed 25",
            "driver changed 17",
        ],
    );
}

const PORT_NETS: &str = r#"
`timescale 1ns/1ps
module child(input logic clk, output wire [7:0] o);
  logic [7:0] r;
  assign o = r;
  always @(posedge clk) r <= 8'h11;
endmodule
module implicit(input logic clk, output [7:0] o);
  logic [7:0] r;
  assign o = r;
  always @(posedge clk) r <= 8'h11;
endmodule
module mid(input logic clk, output wire [7:0] o);
  child c(.clk(clk), .o(o));
endmodule
module top;
  import "DPI-C" context function void deposit_bits(input string path);
  logic clk = 0;
  wire [7:0] n, m, k, j;
  logic [7:0] v;
  child u(.clk(clk), .o(n));
  child w(.clk(clk), .o(v));
  mid q(.clk(clk), .o(m));
  child z(.clk(clk), .o(k));
  implicit y(.clk(clk), .o(j));
  initial begin
    #1 deposit_bits("top.n");
    deposit_bits("top.v");
    deposit_bits("top.m");
    deposit_bits("top.z.o");
    deposit_bits("top.j");
    #1 $display("T|deposited %h %h %h %h %h %h %h %h %h %h", n, u.o, v, w.o, m, q.o, q.c.o, k, j, y.o);
    clk = 1;
    #1 $display("T|driver changed %h %h %h %h %h %h %h %h %h %h", n, u.o, v, w.o, m, q.o, q.c.o, k, j, y.o);
    $finish;
  end
endmodule
"#;

/// IEEE 1800-2023 §23.3.3.7, §38.34: an output port that connects two nets
/// joins them into one, so a deposit on the parent's net (`n`, and `m`
/// through two levels) is seen on the port's net too, until the driver
/// behind the port changes, whether the port's net is declared (`wire`) or
/// implicit (`j`). A variable (`v`) is assigned from the port and takes the
/// deposit alone.
#[test]
fn deposit_on_a_port_connected_net_reaches_the_port() {
    check_deposit(
        PORT_NETS,
        &[
            "deposited 4a 4a 4a xx 4a 4a 4a 4a 4a 4a",
            "driver changed 11 11 11 11 11 11 11 11 11 11",
        ],
    );
}

const PORT_NET_EVENTS: &str = r#"
`timescale 1ns/1ps
module child(input logic clk, output wire [7:0] o);
  logic [7:0] r;
  assign o = r;
  always @(posedge clk) r <= 8'h11;
endmodule
module top;
  import "DPI-C" context function void deposit_bits(input string path);
  import "DPI-C" context function void force_bits(input string path);
  import "DPI-C" context function void watch(input string path, input string other);
  logic clk = 0;
  wire [7:0] n, f, peer_forced;
  logic [31:0] before_deposit;
  child u(.clk(clk), .o(n));
  child v(.clk(clk), .o(f));
  child w(.clk(clk), .o(peer_forced));
  initial begin
    watch("top.u.o", "top.n");
    #1 deposit_bits("top.n");
    force_bits("top.f");
    force_bits("top.w.o");
    #1 before_deposit = {f, v.o, peer_forced, w.o};
    deposit_bits("top.f");
    deposit_bits("top.v.o");
    deposit_bits("top.peer_forced");
    deposit_bits("top.w.o");
    #1 $display("T|forced %b %b %b", f === 8'h33, w.o === 8'h33,
               {f, v.o, peer_forced, w.o} === before_deposit);
    $finish;
  end
endmodule
"#;

/// IEEE 1800-2023 §38.36.1, §10.6.2: a value-change callback on one name of a
/// port-joined net (`u.o`) sees the deposit on every name (`n`), and a forced
/// net (`f`) ignores a deposit on all of its names (`v.o`).
#[test]
fn deposit_on_a_port_connected_net_is_one_event() {
    check_deposit(PORT_NET_EVENTS, &["callback 4a 4a", "forced 1 1 1"]);
}

/// §38.34: apply a scheduled deposit to both names when its delay expires.
#[test]
fn delayed_deposit_reaches_the_port_connected_net() {
    check_deposit(
        r#"
`timescale 1ns/1ps
module child(input logic clk, output wire [7:0] o);
  logic [7:0] r;
  assign o = r;
  always @(posedge clk) r <= 8'h11;
endmodule
module top;
  import "DPI-C" context function void deposit_delayed_bits(input string path);
  logic clk = 0;
  wire [7:0] n;
  child u(.clk(clk), .o(n));
  initial begin
    #1 deposit_delayed_bits("top.n");
    #1 $display("T|queued %h %h", n, u.o);
    #2 $display("T|landed %h %h", n, u.o);
    clk = 1;
    #1 $display("T|driver changed %h %h", n, u.o);
    $finish;
  end
endmodule
"#,
        &["queued xx xx", "landed 4a 4a", "driver changed 11 11"],
    );
}

const INPUT_PORT: &str = r#"
`timescale 1ns/1ps
module child(input logic [7:0] i, output logic [7:0] o);
  assign o = i + 1;
endmodule
module top;
  import "DPI-C" context function void deposit_bits(input string path);
  wire [7:0] n;
  wire [7:0] out;
  child u(.i(n), .o(out));
  initial begin
    #1 $display("T|initial %h", out);
    deposit_bits("top.n");
    #1 $display("T|deposited %h %h", out, u.i);
    $finish;
  end
endmodule
"#;

/// IEEE 1800-2023 §38.36.1 in the input direction: a deposit on the net that
/// feeds a port (`top.n`) is the value the design reads through the port's
/// `input` (`u.i`), so the output follows (`4b` = `0x4a + 1`). The output-port
/// tests above cover an internal driver reaching out; this is the mirror where
/// the deposited value flows in.
#[test]
fn deposit_on_a_port_input_reaches_the_design() {
    check_deposit(INPUT_PORT, &["initial xx", "deposited 4b 4a"]);
}
