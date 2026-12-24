//! IEEE 1800-2023 §10.6.2, §23.3.3.7, §38.34: a release from C of a net that
//! ports join, by `uvm_hdl_release` or `vpi_put_value`, gives every name of
//! the net the driven value at once, or its undriven value when nothing
//! drives it (§6.6.1).

use std::path::{Path, PathBuf};
use std::process::Command;

const C: &str = r#"
#include "vpi_user.h"

/* Forces `name` to `value`. */
void vf(const char *name, int value) {
    vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
    if (!h) {
        vpi_printf("VPI FAIL: missing %s\n", name);
        return;
    }
    s_vpi_value v = { .format = vpiIntVal, .value.integer = value };
    vpi_put_value(h, &v, NULL, vpiForceFlag);
    vpi_free_object(h);
}

/* Releases `name` and gives its value read in the same call. */
int vrr(const char *name) {
    vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
    if (!h) {
        vpi_printf("VPI FAIL: missing %s\n", name);
        return -1;
    }
    s_vpi_value v = { .format = vpiIntVal };
    vpi_put_value(h, &v, NULL, vpiReleaseFlag);
    vpi_get_value(h, &v);
    vpi_free_object(h);
    return v.value.integer;
}
"#;

const REL_READ: &str = r#"
module leaf(output wire [7:0] o, input wire [7:0] d);
  assign o = d;
endmodule
module mid(output wire [7:0] m, input wire [7:0] d);
  leaf l(m, d);
endmodule
module nd(output wire [7:0] o);
endmodule
module top;
  import "DPI-C" context function int uvm_hdl_force(string path, logic [1023:0] value);
  import "DPI-C" context function int uvm_hdl_release(string path);
  import "DPI-C" context function int uvm_hdl_release_and_read(string path, inout logic [1023:0] value);
  import "DPI-C" context function int uvm_hdl_read(string path, output logic [1023:0] value);
  logic [7:0] d = 8'h10;
  wire [7:0] w, x, y = w, un;
  logic [1023:0] r, q;
  int ok, n = 0;
  leaf u(w, d);
  mid m(x, d);
  nd nx(un);
  always @(w) n++;
  initial begin
    #1 force u.o = 8'hff;
    #1 ok = uvm_hdl_force("top.w", 8'h88);
    #1 n = 0; r = 0; ok = uvm_hdl_release_and_read("top.w", r);
    $display("T| release_and_read w r=%h w=%h", r[7:0], w);
    #1 $display("T| later w=%h y=%h n=%0d", w, y, n);
    force u.o[0] = 1;
    #1 ok = uvm_hdl_force("top.w", 8'h88);
    #1 n = 0; ok = uvm_hdl_release("top.w"); ok = uvm_hdl_read("top.w", q);
    $display("T| part, release then read r=%h", q[7:0]);
    #1 $display("T| later w=%h y=%h n=%0d", w, y, n);
    force w = 8'hee;
    #1 ok = uvm_hdl_force("top.u.o", 8'h77);
    #1 r = 0; ok = uvm_hdl_release_and_read("top.u.o", r); ok = uvm_hdl_read("top.w", q);
    $display("T| other order r=%h w=%h", r[7:0], q[7:0]);
    #1 $display("T| later w=%h y=%h", w, y);
    force m.l.o = 8'hf1;
    #1 ok = uvm_hdl_force("top.x", 8'h66);
    #1 r = 0; ok = uvm_hdl_release_and_read("top.x", r);
    $display("T| two levels r=%h", r[7:0]);
    #1 $display("T| later x=%h m=%h", x, m.l.o);
    // Nothing drives the net: its release leaves it z (§6.6.1).
    force nx.o = 8'h33;
    #1 ok = uvm_hdl_force("top.un", 8'h44);
    #1 r = 0; ok = uvm_hdl_release_and_read("top.un", r);
    $display("T| undriven r=%h", r[7:0]);
    #1 $display("T| later un=%h o=%h", un, nx.o);
    $finish;
  end
endmodule
"#;

/// Releases, by `uvm_hdl_release_and_read` and from C, of a name of a
/// port-joined net when only another name of it holds the force: an output
/// port's net, through one and two levels of ports, and the force on the
/// outer name with the release of the inner one.
const REL_PEER: &str = r#"
module cn(input logic [7:0] d, output wire [7:0] o);
  assign o = d;
endmodule
module cw(input logic [7:0] d, output wire [7:0] o);
  cn u(d, o);
endmodule
module top;
  import "DPI-C" context function int uvm_hdl_release_and_read(string path, inout logic [1023:0] value);
  import "DPI-C" context function int uvm_hdl_read(string path, output logic [1023:0] value);
  import "DPI-C" context function int vrr(input string n);
  logic [7:0] d = 8'h11;
  wire [7:0] x, p;
  logic [1023:0] r, q1, q2;
  int ok, c, nx = 0, np = 0;
  cn v(d, x);
  cw m(d, p);
  always @(x) nx++;
  always @(p) np++;
  initial begin
    #1 force v.o = 8'hff;
    #1 nx = 0; r = 0; ok = uvm_hdl_release_and_read("top.x", r); ok = uvm_hdl_read("top.v.o", q1);
    $display("T| uvm x r=%h v.o=%h x=%h", r[7:0], q1[7:0], x);
    #1 $display("T| later x=%h nx=%0d", x, nx);
    force m.u.o = 8'hff;
    #1 np = 0; r = 0; ok = uvm_hdl_release_and_read("top.p", r);
    ok = uvm_hdl_read("top.m.o", q1); ok = uvm_hdl_read("top.m.u.o", q2);
    $display("T| uvm p r=%h m.o=%h m.u.o=%h p=%h", r[7:0], q1[7:0], q2[7:0], p);
    #1 $display("T| later p=%h np=%0d", p, np);
    force p = 8'hee;
    #1 np = 0; r = 0; ok = uvm_hdl_release_and_read("top.m.u.o", r);
    ok = uvm_hdl_read("top.p", q1); ok = uvm_hdl_read("top.m.o", q2);
    $display("T| uvm up r=%h p=%h m.o=%h", r[7:0], q1[7:0], q2[7:0]);
    #1 $display("T| later p=%h np=%0d", p, np);
    force v.o = 8'hff;
    #1 nx = 0; c = vrr("top.x");
    $display("T| vpi x c=%h x=%h v.o=%h", c[7:0], x, v.o);
    #1 $display("T| later x=%h nx=%0d", x, nx);
    force m.u.o = 8'hff;
    #1 np = 0; c = vrr("top.p");
    $display("T| vpi p c=%h p=%h m.o=%h m.u.o=%h", c[7:0], p, m.o, m.u.o);
    #1 $display("T| later p=%h np=%0d", p, np);
    $finish;
  end
endmodule
"#;

/// Releases from C of nets that nothing drives: alone, read by a port and an
/// assignment, forced under the port's name, `tri1`, forced by a statement,
/// and deposited without a force. A variable keeps the forced value.
const UNDRIVEN: &str = r#"
module rd(input wire [7:0] i, output wire [7:0] y);
  assign y = i;
endmodule
module top;
  import "DPI-C" context function void vf(input string n, input int v);
  import "DPI-C" context function int vrr(input string n);
  wire [7:0] w, un, uy, a = w;
  tri1 [7:0] t;
  logic [7:0] v = 8'h01;
  int c;
  rd r(un, uy);
  initial begin
    vf("top.w", 8'h44);
    #1 $display("T| forced w=%h a=%h", w, a);
    c = vrr("top.w");
    #1 $display("T| released w=%h a=%h", w, a);
    vf("top.un", 8'h55);
    #1 $display("T| forced un=%h i=%h uy=%h", un, r.i, uy);
    c = vrr("top.un");
    #1 $display("T| released un=%h i=%h uy=%h", un, r.i, uy);
    vf("top.r.i", 8'h66);
    #1 c = vrr("top.r.i");
    #1 $display("T| released port un=%h i=%h uy=%h", un, r.i, uy);
    vf("top.t", 8'h12);
    #1 c = vrr("top.t");
    #1 $display("T| released t=%h", t);
    force w = 8'h77;
    #1 c = vrr("top.w");
    #1 $display("T| statement force w=%h a=%h", w, a);
    $deposit(w, 8'h5e);
    #1 c = vrr("top.w");
    #1 $display("T| deposit w=%h", w);
    vf("top.v", 8'h33);
    #1 c = vrr("top.v");
    #1 $display("T| variable v=%h", v);
    $finish;
  end
endmodule
"#;

/// Releases of driven nets that `always_comb` makes, so while the design
/// settles: from C, by `uvm_hdl_release` and by a statement.
const SETTLE: &str = r#"
module top;
  import "DPI-C" context function void vf(input string n, input int v);
  import "DPI-C" context function int vrr(input string n);
  import "DPI-C" context function int uvm_hdl_release(string path);
  logic [7:0] d = 8'h11;
  wire [7:0] w = d, u = d, x = d;
  logic go = 0;
  int c = 0, ok = 0, z = 0;
  always_comb if (go) c = vrr("top.w");
  always_comb if (go) ok = uvm_hdl_release("top.u");
  always_comb if (go) release x;
  always @(w) if (^w === 1'bx) z++;
  initial begin
    #1 z = 0; vf("top.w", 8'hff); vf("top.u", 8'hff); force x = 8'hff;
    #1 go = 1;
    #1 $display("T| w=%h z=%0d read_z=%b u=%h x=%h", w, z, c == 0, u, x);
    $finish;
  end
endmodule
"#;

fn scratch(tag: &str) -> PathBuf {
    let made = Command::new("mktemp")
        .arg("-d")
        .arg(std::env::temp_dir().join(format!("xezim-port-release-{tag}.XXXXXX")))
        .output()
        .expect("failed to launch mktemp");
    assert!(made.status.success(), "{made:?}");
    PathBuf::from(String::from_utf8(made.stdout).unwrap().trim_end())
}

/// A scratch directory holding `top.sv` and the C library built as
/// `force.so`.
fn setup(tag: &str, sv: &str) -> PathBuf {
    let dir = scratch(tag);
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
    dir
}

fn xezim(dir: &Path) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--dpi-lib", "./force.so", "-s", "top", "top.sv"])
        .current_dir(dir)
        .output()
        .expect("failed to run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    assert!(!text.contains("VPI FAIL:"), "{text}");
    text
}

fn lines(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("T| ")).collect()
}

fn check(tag: &str, sv: &str, expected: &[&str]) {
    let dir = setup(tag, sv);
    let text = xezim(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(lines(&text), expected, "{text}");
}

/// §10.6.2, §23.3.3.7: `uvm_hdl_release_and_read` and `uvm_hdl_read` after
/// `uvm_hdl_release` give the driven value at once when the older force was
/// made under another name of the port-joined net, whole or in part, in
/// either order, and through two levels of output ports; `z` when nothing
/// drives the net (§6.6.1).
#[test]
fn a_release_by_uvm_gives_the_driven_value_at_once() {
    let expected = [
        "T| release_and_read w r=10 w=10",
        "T| later w=10 y=10 n=1",
        "T| part, release then read r=10",
        "T| later w=10 y=10 n=1",
        "T| other order r=10 w=10",
        "T| later w=10 y=10",
        "T| two levels r=10",
        "T| later x=10 m=10",
        "T| undriven r=zz",
        "T| later un=zz o=zz",
    ];
    check("rel-read", REL_READ, &expected);
}

/// §10.6.2, §23.3.3.7: the release of a port-joined net under one name,
/// by `uvm_hdl_release_and_read` or from C (§38.34), when another name
/// holds the force, gives every name the driven value at once: the value
/// read back, `uvm_hdl_read` and the design's reads of the other names, in
/// either direction and through two levels of ports. Each release is one
/// change of each name.
#[test]
fn a_release_of_one_name_of_a_port_net_gives_every_name_the_driven_value() {
    let expected = [
        "T| uvm x r=11 v.o=11 x=11",
        "T| later x=11 nx=1",
        "T| uvm p r=11 m.o=11 m.u.o=11 p=11",
        "T| later p=11 np=1",
        "T| uvm up r=11 p=11 m.o=11",
        "T| later p=11 np=1",
        "T| vpi x c=11 x=11 v.o=11",
        "T| later x=11 nx=1",
        "T| vpi p c=11 p=11 m.o=11 m.u.o=11",
        "T| later p=11 np=1",
    ];
    check("rel-peer", REL_PEER, &expected);
}

/// §6.6.1, §10.6.2, §38.34: the release from C of a net that nothing drives
/// gives it `z`, or the pull of a `tri1`, as a `release` statement does, and
/// its readers follow. A deposit that no force holds stays, and a variable
/// keeps its value.
#[test]
fn a_release_from_c_of_a_net_nothing_drives_leaves_it_undriven() {
    let expected = [
        "T| forced w=44 a=44",
        "T| released w=zz a=zz",
        "T| forced un=55 i=55 uy=55",
        "T| released un=zz i=zz uy=zz",
        "T| released port un=zz i=zz uy=zz",
        "T| released t=ff",
        "T| statement force w=zz a=zz",
        "T| deposit w=5e",
        "T| variable v=33",
    ];
    check("undriven", UNDRIVEN, &expected);
}

/// §10.6.2, §38.34: a release made while the design settles gives a driven
/// net its drivers' value in that time step, and one from C does not take
/// the net through `z`.
#[test]
fn a_release_in_a_settle_gives_a_driven_net_its_drivers_value() {
    check("settle", SETTLE, &["T| w=11 z=0 read_z=0 u=11 x=11"]);
}
