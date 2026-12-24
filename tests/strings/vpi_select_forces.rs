//! IEEE 1800-2023 §10.6.2, §38.34: a force from C of a bit or a range holds
//! those bits only, beside forces of other bits and over a force of the whole
//! signal, on variables, nets, port-joined nets and array elements, and in a
//! checkpoint.

use std::path::{Path, PathBuf};
use std::process::Command;

const C: &str = r#"
#include "vpi_user.h"

static void put(const char *name, int value, int flag) {
    vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
    if (!h) {
        vpi_printf("VPI FAIL: missing %s\n", name);
        return;
    }
    s_vpi_value v = { .format = vpiIntVal, .value.integer = value };
    vpi_put_value(h, &v, NULL, flag);
    vpi_free_object(h);
}

void vf(const char *name, int value) { put(name, value, vpiForceFlag); }

void vr(const char *name) { put(name, 0, vpiReleaseFlag); }
"#;

const SLICES: &str = r#"
`timescale 1ns/1ns
module leaf(output wire [7:0] o, input wire [7:0] d);
  assign o = d;
endmodule
module top;
  import "DPI-C" context function void vf(input string n, input int v);
  import "DPI-C" context function void vr(input string n);
  import "DPI-C" context function int uvm_hdl_force(string path, logic [1023:0] value);
  logic clk = 0;
  logic [7:0] d = 8'h10;
  // A bit from C is `x[3]`; a range is a member of a packed struct:
  // `x.b` (bits 5:4) or `x.c` (bits 3:2).
  typedef struct packed { logic [1:0] a, b, c, e; } s_t;
  s_t v = 8'h10, q;
  wire s_t w = d;
  wire [7:0] r = w;
  wire s_t pw;
  logic [7:0] mem [1:3];
  logic [7:0] dm [3:0];
  int ok;
  leaf u(pw, d);
  always #5 clk = ~clk;
  always_ff @(posedge clk) q <= d;
  task show(string s);
    $display("T| %s v=%h q=%h w=%h r=%h pw=%h", s, v, q, w, r, pw);
  endtask
  task cf(string x, int val);
    vf({"top.v", x}, val); vf({"top.q", x}, val); vf({"top.w", x}, val); vf({"top.pw", x}, val);
  endtask
  task cr(string x);
    vr({"top.v", x}); vr({"top.q", x}); vr({"top.w", x}); vr({"top.pw", x});
  endtask
  task sv_release;
    release v; release q; release w; release u.o; release pw;
  endtask
  initial begin
    // A bit from C beside a part force of another bit.
    #6 force v[0] = 1; force q[0] = 1; force w[0] = 1; force u.o[0] = 1;
    cf("[3]", 1);
    v = 8'h20; d = 8'h20;
    #10 show("bit beside part");
    cr("[3]");
    #1 show("bit released");
    v = 8'h30; d = 8'h30;
    #10 show("stores 30");
    sv_release; v = 8'h00; d = 8'h00;
    // A range from C over part of a part force.
    #10 force v[5:2] = 4'h5; force q[5:2] = 4'h5; force w[5:2] = 4'h5; force pw[5:2] = 4'h5;
    cf(".c", 2'b10);
    v = 8'hc0; d = 8'hc0;
    #10 show("range over part");
    cr(".c");
    v = 8'hfc; d = 8'hfc;
    #10 show("range released");
    sv_release; v = 8'h00; d = 8'h00;
    // A range from C over a whole force from SV, from C and by
    // uvm_hdl_force; the release of the range leaves the rest forced.
    #10 force v = 8'h55; force q = 8'h55; force w = 8'h55; force pw = 8'h55;
    cf(".b", 2'b10);
    v = 8'h00; d = 8'h00;
    #10 show("range over sv whole");
    cr(".b");
    v = 8'hff; d = 8'hff;
    #10 show("range released");
    sv_release; v = 8'h00; d = 8'h00;
    #10 cf("", 8'h55);
    cr(".b");
    v = 8'hff; d = 8'hff;
    #10 show("vpi whole, range released");
    cr(""); v = 8'h00; d = 8'h00;
    #10 ok = uvm_hdl_force("top.v", 8'h55); ok = uvm_hdl_force("top.q", 8'h55);
    ok = uvm_hdl_force("top.w", 8'h55); ok = uvm_hdl_force("top.pw", 8'h55);
    cr(".b");
    v = 8'hff; d = 8'hff;
    #10 show("uvm whole, range released");
    cr(""); v = 8'h00; d = 8'h00;
    // The other name of the port-joined net forced whole, then in part.
    #10 force u.o = 8'h0f; vf("top.pw.b", 2'b11); d = 8'h80;
    #10 show("pw.b over u.o whole");
    vr("top.pw.b"); d = 8'h20;
    #10 show("released, d=20");
    release u.o; d = 8'h00;
    #10 force u.o[1:0] = 2'b11; vf("top.pw[1]", 0); d = 8'h46;
    #10 show("pw[1] over u.o[1:0]");
    vr("top.pw[1]"); d = 8'h02;
    #10 show("released, d=02");
    release u.o; d = 8'h00;
    // Elements of unpacked arrays, ascending from 1 and descending.
    mem[2] = 8'h10; dm[1] = 8'h10;
    force mem[2][0] = 1; force dm[1][7:6] = 2'b11;
    vf("top.mem[2][3]", 1); vf("top.dm[1][4]", 1);
    mem[2] = 8'h20; dm[1] = 8'h01;
    #1 $display("T| elements mem2=%h dm1=%h", mem[2], dm[1]);
    vr("top.mem[2][3]"); vr("top.dm[1][4]");
    mem[2] = 8'h30; dm[1] = 8'h02;
    #1 $display("T| element bits released mem2=%h dm1=%h", mem[2], dm[1]);
    release mem[2]; release dm[1]; mem[2] = 8'h40; dm[1] = 8'h03;
    #1 $display("T| elements released mem2=%h dm1=%h", mem[2], dm[1]);
    $finish;
  end
endmodule
"#;

const HIER: &str = r#"
`timescale 1ns/1ns
module leaf(output wire [7:0] o, input wire [7:0] d);
  assign o = d;
endmodule
module mid(output wire [7:0] m, input wire [7:0] d);
  leaf l(m, d);
endmodule
module holder;
  logic [7:0] r = 8'h10;
endmodule
module top;
  import "DPI-C" context function void vf(input string n, input int v);
  import "DPI-C" context function void vr(input string n);
  logic [7:0] d = 8'h10;
  wire [7:0] pw, x;
  logic [7:0] mm [0:1][0:2];
  leaf u(pw, d);
  mid m(x, d);
  holder h();
  task show(string s);
    $display("T| %s pw=%h x=%h h.r=%h mm12=%h", s, pw, x, h.r, mm[1][2]);
  endtask
  initial begin
    mm[1][2] = 8'h10;
    // A bit from C under a name inside an instance, beside a part force of
    // another bit; an element of a two-dimensional unpacked array.
    #1 force pw[0] = 1; force x[0] = 1; force h.r[0] = 1; force mm[1][2][0] = 1;
    vf("top.u.o[3]", 1); vf("top.m.l.o[3]", 1); vf("top.h.r[3]", 1); vf("top.mm[1][2][3]", 1);
    d = 8'h20; h.r = 8'h20; mm[1][2] = 8'h20;
    #1 show("bit beside part");
    vr("top.u.o[3]"); vr("top.m.l.o[3]"); vr("top.h.r[3]"); vr("top.mm[1][2][3]");
    #1 show("bit released");
    d = 8'h30; h.r = 8'h30; mm[1][2] = 8'h30;
    #1 show("30");
    release pw; release x; release h.r; release mm[1][2];
    d = 8'h40; h.r = 8'h40; mm[1][2] = 8'h40;
    #1 show("all released");
    $finish;
  end
endmodule
"#;

const SLICES_SAVED: &str = r#"
`timescale 1ns/1ns
module leaf(output wire [7:0] o, input wire [7:0] d);
  assign o = d;
endmodule
module top;
  import "DPI-C" context function void vf(input string n, input int v);
  import "DPI-C" context function void vr(input string n);
  logic clk = 0;
  logic [7:0] d = 8'h10;
  typedef struct packed { logic [1:0] a, b, c, e; } s_t;
  s_t v = 8'h10, q;
  wire s_t w = d;
  wire s_t pw;
  leaf u(pw, d);
  always #5 clk = ~clk;
  always_ff @(posedge clk) q <= d;
  initial begin
    #1 force v[0] = 1; vf("top.v[3]", 1);
    force q = 8'h55; vf("top.q.b", 2'b10);
    vf("top.w", 8'h55); force w.e = 2'b10;
    force u.o[0] = 1; vf("top.pw.c", 2'b11);
    #9 v = 8'h20; d = 8'h20;
    #10 $display("T| t20 v=%h q=%h w=%h pw=%h", v, q, w, pw);
    vr("top.v[3]"); vr("top.q.b"); release w.e; vr("top.pw.c");
    #10 $display("T| t30 v=%h q=%h w=%h pw=%h", v, q, w, pw);
    v = 8'hf0; d = 8'hf0;
    #10 $display("T| t40 v=%h q=%h w=%h pw=%h", v, q, w, pw);
    release v; release q; vr("top.w"); release u.o; v = 8'h13; d = 8'h13;
    #10 $display("T| t50 v=%h q=%h w=%h pw=%h", v, q, w, pw);
    $finish;
  end
endmodule
"#;

fn scratch(tag: &str) -> PathBuf {
    let made = Command::new("mktemp")
        .arg("-d")
        .arg(std::env::temp_dir().join(format!("xezim-whole-force-{tag}.XXXXXX")))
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

fn xezim(dir: &Path, extra: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--dpi-lib", "./force.so", "-s", "top"])
        .args(extra)
        .arg("top.sv")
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
    let text = xezim(&dir, &[]);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(lines(&text), expected, "{text}");
}

/// §10.6.2, §38.34: a force from C through a handle to a bit (`x[3]`) or
/// a range (`x.b`, a packed struct member) holds those bits only, on a
/// variable, a flop's output, a net and a port-joined net: beside a part
/// force of other bits, over part of a part force, and over a whole force
/// from SV, from C or by `uvm_hdl_force`, whose other bits stay forced when
/// the range is released. On a port-joined net it replaces a force of
/// those bits under the other name and leaves the rest of that force. An
/// element of an unpacked array, ascending from 1 or descending, takes it
/// the same way.
#[test]
fn a_force_from_c_of_a_select_holds_those_bits_only() {
    let expected = [
        "T| bit beside part v=29 q=29 w=29 r=29 pw=29",
        "T| bit released v=29 q=29 w=21 r=21 pw=21",
        "T| stores 30 v=31 q=31 w=31 r=31 pw=31",
        "T| range over part v=d8 q=d8 w=d8 r=d8 pw=d8",
        "T| range released v=dc q=dc w=dc r=dc pw=dc",
        "T| range over sv whole v=65 q=65 w=65 r=65 pw=65",
        "T| range released v=75 q=75 w=75 r=75 pw=75",
        "T| vpi whole, range released v=75 q=75 w=75 r=75 pw=75",
        "T| uvm whole, range released v=75 q=75 w=75 r=75 pw=75",
        "T| pw.b over u.o whole v=00 q=80 w=80 r=80 pw=3f",
        "T| released, d=20 v=00 q=20 w=20 r=20 pw=2f",
        "T| pw[1] over u.o[1:0] v=00 q=46 w=46 r=46 pw=45",
        "T| released, d=02 v=00 q=02 w=02 r=02 pw=03",
        "T| elements mem2=29 dm1=d1",
        "T| element bits released mem2=31 dm1=c2",
        "T| elements released mem2=40 dm1=03",
    ];
    check("slices", SLICES, &expected);
}

/// §10.6.2, §38.34: a force from C of a bit holds that bit only under a
/// name inside an instance, of a net through one and two levels of output
/// ports and of a variable, and in an element of a two-dimensional unpacked
/// array, beside a `force` of another bit.
#[test]
fn a_force_from_c_of_a_select_reaches_names_in_instances_and_arrays() {
    let expected = [
        "T| bit beside part pw=29 x=29 h.r=29 mm12=29",
        "T| bit released pw=21 x=21 h.r=29 mm12=29",
        "T| 30 pw=31 x=31 h.r=31 mm12=31",
        "T| all released pw=40 x=40 h.r=40 mm12=40",
    ];
    check("hier", HIER, &expected);
}

/// Runs `sv` uninterrupted, then saved at 15 ns and restored, and checks
/// that each run prints `expected`.
fn check_checkpoint(tag: &str, sv: &str, expected: &[&str]) {
    let dir = setup(tag, sv);
    let full = xezim(&dir, &[]);
    assert_eq!(lines(&full), expected, "{full}");
    let ck = dir.join("ck");
    let spec = format!("15ns,{}", ck.display());
    let saved = xezim(&dir, &["--save-at", &spec]);
    assert!(saved.contains("at time 15"), "{saved}");
    assert_eq!(lines(&saved), expected, "{saved}");
    let restored = xezim(&dir, &["--restore", ck.to_str().unwrap()]);
    assert!(restored.contains("restored"), "{restored}");
    assert_eq!(lines(&restored), expected, "{restored}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// §10.6.2: the same for forces from C of a bit and of ranges beside part
/// forces from SV, over a whole force and on a port-joined net.
#[test]
fn a_checkpoint_keeps_forces_from_c_of_selects() {
    let expected = [
        "T| t20 v=29 q=65 w=56 pw=2d",
        "T| t30 v=29 q=65 w=54 pw=21",
        "T| t40 v=f1 q=75 w=54 pw=f1",
        "T| t50 v=13 q=13 w=13 pw=13",
    ];
    check_checkpoint("slices-saved", SLICES_SAVED, &expected);
}
