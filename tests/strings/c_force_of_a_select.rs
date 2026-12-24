//! IEEE 1800-2023 §10.6.2, §38.34: a force from C of a select
//! (`vpi_put_value` with `vpiForceFlag` on a bit or part handle) names the
//! signal, wherever the call comes from; it publishes one value, holds the
//! bits it names beside the drivers and deposits on the other bits, and its
//! release gives the bits back to the drivers.

use std::path::{Path, PathBuf};
use std::process::Command;

const C: &str = r#"
#include "vpi_user.h"
#include <string.h>

static void put(const char *name, const char *bits, int value, int flag) {
    vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
    if (!h) {
        vpi_printf("VPI FAIL: missing %s\n", name);
        return;
    }
    s_vpi_value v = { .format = vpiIntVal, .value.integer = value };
    if (bits) {
        v.format = vpiBinStrVal;
        v.value.str = (PLI_BYTE8 *)bits;
    }
    vpi_put_value(h, &v, NULL, flag);
    vpi_free_object(h);
}

void vf(const char *name, int value) { put(name, NULL, value, vpiForceFlag); }

void vfb(const char *name, const char *bits) { put(name, bits, 0, vpiForceFlag); }

void vd(const char *name, const char *bits) { put(name, bits, 0, vpiNoDelay); }

void vr(const char *name) { put(name, NULL, 0, vpiReleaseFlag); }

static char names[8][32];
static int watched;

static PLI_INT32 show(p_cb_data data) {
    vpi_printf("T| cb %s = %s\n", (char *)data->user_data, data->value->value.str);
    return 0;
}

/* Prints each value change of `name`. */
void vcp(const char *name) {
    static s_vpi_time t = { .type = vpiSuppressTime };
    static s_vpi_value v = { .format = vpiBinStrVal };
    vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
    if (!h || watched == 8) {
        vpi_printf("VPI FAIL: missing %s\n", name);
        return;
    }
    strncpy(names[watched], name, 31);
    s_cb_data cb = { .reason = cbValueChange, .cb_rtn = show, .obj = h, .time = &t, .value = &v,
                     .user_data = names[watched++] };
    vpi_register_cb(&cb);
}
"#;

/// A VPI library that forces bits of `top.w` and `top.v` at
/// `cbStartOfSimulation`.
const START: &str = r#"
#include "vpi_user.h"

/* Forces bit 3 of top.w and top.v before time 0. */
static PLI_INT32 start(p_cb_data data) {
    (void)data;
    s_vpi_value v = { .format = vpiIntVal, .value.integer = 1 };
    vpi_put_value(vpi_handle_by_name("top.w[3]", NULL), &v, NULL, vpiForceFlag);
    vpi_put_value(vpi_handle_by_name("top.v[3]", NULL), &v, NULL, vpiForceFlag);
    return 0;
}

static void reg(void) {
    s_cb_data cb = { .reason = cbStartOfSimulation, .cb_rtn = start };
    vpi_register_cb(&cb);
}

void (*vlog_startup_routines[])(void) = { reg, 0 };
"#;

/// A force from C of `top.v[3]` and `top.z[3]` made by a task with its own
/// `v`, a task whose formal is `v`, an automatic function with its own `z`
/// and a task of a module with its own `v`, beside a `force` of `v[0]`.
const SCOPE: &str = r#"
module caller;
  import "DPI-C" context function void vf(input string n, input int v);
  import "DPI-C" context function void vr(input string n);
  logic [7:0] v = 8'hee;
  task f(string n, int x);
    vf(n, x);
  endtask
  task r(string n);
    vr(n);
  endtask
endmodule
module top;
  import "DPI-C" context function void vf(input string n, input int v);
  import "DPI-C" context function void vr(input string n);
  logic [7:0] v = 0, z = 0, lk, lk2;
  int got;
  caller k();
  task lf();
    logic [7:0] v;
    v = 8'haa;
    vf("top.v[3]", 1);
    lk = v;
    vr("top.v[3]");
    lk2 = v;
  endtask
  task fm(logic [7:0] v);
    vf("top.v[2]", 1);
    lk = v;
    vr("top.v[2]");
    lk2 = v;
  endtask
  function automatic int au();
    logic [7:0] z = 8'h11;
    vf("top.z[3]", 1);
    return z;
  endfunction
  initial begin
    force v[0] = 1;
    v = 8'h10;
    #1 lf();
    $display("T| local %h %h, top.v %h", lk, lk2, v);
    v = 8'h20;
    #1 $display("T| store 20, top.v %h", v);
    fm(8'hc0);
    $display("T| formal %h %h, top.v %h", lk, lk2, v);
    got = au();
    $display("T| automatic %h, top.z %h", got, z);
    vr("top.z[3]");
    k.f("top.v[4]", 1);
    $display("T| from a module with its own v: top.v %h k.v %h", v, k.v);
    v = 8'h40;
    #1 $display("T| store 40, top.v %h", v);
    k.r("top.v[4]");
    v = 8'h40;
    #1 $display("T| released, store 40, top.v %h k.v %h", v, k.v);
    $finish;
  end
endmodule
"#;

/// Forces of `w[5]` and `x[5]` made while `always_comb` blocks settle, from
/// C and by `force`.
const SETTLE: &str = r#"
module top;
  import "DPI-C" context function void vf(input string n, input int v);
  import "DPI-C" context function void vr(input string n);
  logic [7:0] d = 8'h08;
  wire [7:0] w = d, x = d;
  logic t = 0, s = 0;
  int ew = 0, ex = 0;
  always @(posedge w[3]) ew++;
  always @(posedge x[3]) ex++;
  // Forces made while the processes settle: from C and by `force`.
  always_comb if (t) vf("top.w[5]", 1);
  always_comb if (s) force x[5] = 1;
  initial begin
    #1 $display("T| start w=%b x=%b ew=%0d ex=%0d", w, x, ew, ex);
    t = 1; s = 1;
    #1 $display("T| forced in a settle w=%b x=%b ew=%0d ex=%0d", w, x, ew, ex);
    t = 0; s = 0; vr("top.w[5]"); release x[5];
    #1 $display("T| released w=%b x=%b ew=%0d ex=%0d", w, x, ew, ex);
    $finish;
  end
endmodule
"#;

/// Value-change callbacks on a net and a variable whose bits C forces, and
/// forces from C of bits of 2-state variables.
const CHANGE: &str = r#"
module top;
  import "DPI-C" context function void vfb(input string n, input string b);
  import "DPI-C" context function void vr(input string n);
  import "DPI-C" context function void vcp(input string n);
  logic [7:0] d = 8'h00, v = 0;
  wire [7:0] w = d;
  bit [7:0] b2 = 0;
  int ii = 0;
  task st(string s);
    #1 $display("T| %s w=%b v=%b b2=%b ii=%h", s, w, v, b2, ii);
  endtask
  initial begin
    #1 vcp("top.w"); vcp("top.v");
    st("start");
    vfb("top.w[3]", "1"); st("w3=1");
    vfb("top.w[3]", "1"); st("w3=1 again");
    vfb("top.w[3]", "x"); st("w3=x");
    vfb("top.w[3]", "0"); st("w3=0");
    vr("top.w[3]"); st("released");
    vfb("top.v[3]", "1"); st("v3=1");
    vfb("top.v[2]", "1"); st("v2=1");
    vfb("top.v[3]", "1"); st("v3=1 again");
    vr("top.v[3]"); vr("top.v[2]"); st("released v");
    // A 2-state variable holds no x or z.
    vfb("top.b2[3]", "x"); vfb("top.ii[4]", "z"); b2 = 8'h30; ii = 32'h30; st("2-state");
    $finish;
  end
endmodule
"#;

/// Deposits from C on driven nets, on a net nothing drives and on a net a
/// tri-state drives, then forces and releases from C of their bits.
const DEPOSIT: &str = r#"
module nul(inout wire [7:0] p);
endmodule
module drv(inout wire [7:0] p, input logic en, input logic [7:0] x);
  assign p = en ? x : 8'bz;
endmodule
module leaf(output wire [7:0] o, input wire [7:0] d);
  assign o = d;
endmodule
module top;
  import "DPI-C" context function void vf(input string n, input int v);
  import "DPI-C" context function void vd(input string n, input string b);
  import "DPI-C" context function void vr(input string n);
  logic [7:0] d = 8'h10;
  logic en = 0;
  wire [7:0] w = d, pw, un, pp;
  leaf u(pw, d);
  nul n1(un);
  drv n2(pp, en, d);
  task st(string s);
    #1 $display("T| %s w=%b pw=%b un=%b pp=%b", s, w, pw, un, pp);
  endtask
  initial begin
    // A deposit on a bit of a driven net, under one name and two: its
    // release from C gives the bit back to the driver.
    vd("top.w[0]", "1"); vd("top.pw[0]", "1"); vd("top.u.o[1]", "1");
    st("deposits");
    vr("top.w[0]"); vr("top.pw[0]"); vr("top.u.o[1]");
    st("released");
    // Deposits on nets nothing or a tri-state drives.
    vd("top.n1.p", "10101010"); vd("top.n2.p", "10101010");
    st("deposit ports");
    vr("top.n1.p[7]"); vr("top.n2.p[7]");
    st("release bit 7");
    vr("top.n1.p"); vr("top.n2.p");
    vd("top.un", "11001100"); vd("top.pp", "11001100");
    st("deposit");
    vf("top.un[0]", 1); vf("top.pp[0]", 1);
    st("force bit 0");
    vr("top.un[0]"); vr("top.pp[0]");
    st("release bit 0");
    $finish;
  end
endmodule
"#;

/// `$past` of a net and a variable whose bit 3 C forced at
/// `cbStartOfSimulation`.
const PAST: &str = r#"
module top;
  logic clk = 0;
  logic [7:0] d = 8'h11;
  wire [7:0] w = d;
  logic [7:0] v = 8'h21;
  logic [7:0] pw, pv;
  always @(posedge clk) begin
    pw <= $past(w);
    pv <= $past(v);
  end
  initial begin
    $display("T| t0 w=%b v=%b", w, v);
    clk = 1;
    #1 $display("T| past w=%b v=%b", pw, pv);
    clk = 0;
    #1 clk = 1;
    #1 $display("T| past w=%b v=%b", pw, pv);
    $finish;
  end
endmodule
"#;

/// Releases of nets nothing drives, run while the processes settle: by an
/// `always` block, and by a function a continuous assignment calls.
const UNDRIVEN: &str = r#"
module top;
  wire [3:0] n, un;
  tri1 t;
  tri0 [3:0] t0;
  logic r = 0, b = 0;
  logic [3:0] seen;
  logic [1:0] y;
  int runs = 0;
  always @* begin
    seen = n;
    runs++;
  end
  always @* if (r) begin release n; release t; end
  function automatic logic rel(input logic en);
    if (en) begin release un; release t0; end
    return en;
  endfunction
  assign y[1] = rel(b);
  initial begin
    #1 force n = 4'h3; force t = 0; force un = 4'h5; force t0 = 4'h6;
    #1 $display("T| forced n=%b t=%b seen=%b un=%b t0=%b", n, t, seen, un, t0);
    runs = 0; r = 1;
    #1 $display("T| always n=%b t=%b seen=%b runs=%0d", n, t, seen, runs);
    b = 1;
    #1 $display("T| function un=%b t0=%b", un, t0);
    $finish;
  end
endmodule
"#;

/// Forces and releases of high bits made while the processes settle, from
/// C and by `force`, beside a `force` of bit 0, on driven nets under one
/// name and two, each with a reader.
const BESIDE: &str = r#"
module pass(inout wire [7:0] p);
endmodule
module top;
  import "DPI-C" context function void vf(input string n, input int v);
  import "DPI-C" context function void vr(input string n);
  logic [7:0] d = 8'h08;
  wire [7:0] w = d, s = d, pn;
  assign pn = d;
  pass pp(pn);
  wire [7:0] wy = w, sy = s, py = pn;
  logic a = 0, b = 0, c = 0, e = 0, f = 0, g = 0;
  always_comb if (a) vf("top.w[5]", 1);
  always_comb if (b) vr("top.w[5]");
  always @* if (c) force s[5] = 1'b1;
  always @* if (e) release s[5];
  always_comb if (f) vf("top.pp.p[6]", 1);
  always_comb if (g) vr("top.pn[6]");
  task show(string t);
    $display("T| %s w=%b %b s=%b %b pn=%b %b %b", t, w, wy, s, sy, pn, pp.p, py);
  endtask
  initial begin
    force w[0] = 1'b1; force s[0] = 1'b1; force pn[0] = 1'b1;
    #1 show("bit 0");
    a = 1; c = 1; f = 1;
    #1 show("high bits");
    a = 0; c = 0; f = 0; b = 1; e = 1; g = 1;
    #1 show("rel high");
    $finish;
  end
endmodule
"#;

/// Forces from C of bits made right after a store to the drivers' operand:
/// of a net it drives, under one name and two, of a net it drives through
/// another, of a net that adds 1 to a forced one and of a net with a second
/// driver; then forces of a watched net with nothing left to settle, and a
/// force made twice with one more store after it.
const STEP: &str = r#"
module pass(inout wire [7:0] p);
endmodule
module top;
  import "DPI-C" context function void vf(input string n, input int v);
  import "DPI-C" context function void vcp(input string n);
  logic [7:0] d = 8'h08, e = 8'h00, dc = 8'h08;
  wire [7:0] w = d, pn, x = d, w2 = x, m, wc = dc;
  assign pn = d;
  pass pp(pn);
  assign m[3:0] = d[3:0];
  assign m[7:4] = e[7:4];
  wire [7:0] ch = w + 8'd1;
  task show(string t);
    $display("T| %s w=%b pn=%b %b ch=%b w2=%b m=%b wc=%b", t, w, pn, pp.p, ch, w2, m, wc);
  endtask
  initial begin
    #1 d = 8'h11; dc = 8'h11;
    vf("top.w[5]", 1); vf("top.pp.p[6]", 1); vf("top.ch[7]", 1); vf("top.w2[6]", 1);
    vf("top.m[0]", 0); vf("top.wc[5]", 1);
    #1 show("d=11 + force");
    d = 8'h12;
    #1 show("d=12");
    vcp("top.wc");
    vf("top.wc[6]", 1);
    #1 show("wc[6]");
    vf("top.wc[5]", 1); vf("top.wc[6]", 1);
    #1 show("again");
    d = 8'h41; vf("top.w[4]", 1); vf("top.w[4]", 1); d = 8'h42;
    #1 show("store after");
    $finish;
  end
endmodule
"#;

/// A `release` of a bit while the processes settle and a force from C of a
/// bit after a store, both in a task whose locals have the nets' names; then
/// forces of bits in a task from its formal and from its local.
const SCOPED: &str = r#"
module top;
  import "DPI-C" context function void vf(input string n, input int v);
  logic [7:0] d = 8'h08, e = 8'h08;
  wire [7:0] w = d, v = e;
  logic r = 0;
  always @* if (r) release w[5];
  task automatic go(int k);
    logic [7:0] w, v;
    w = k; v = k;
    r = 1;
    e = 8'h11; vf("top.v[5]", 1);
    w = w + 1; v = v + 1;
    #0 $display("T| locals w=%0d v=%0d nets w=%b v=%b", w, v, top.w, top.v);
  endtask
  wire [7:0] x = d;
  task st(input logic b);
    logic [7:0] loc;
    loc = d;
    force x[5] = b; force x[6] = loc[3];
    #1 b = ~b;
    #1 $display("T| formal b=%b loc=%b x=%b", b, loc, x);
    loc = 0;
    #1 $display("T| local x=%b", x);
  endtask
  initial begin
    force w[0] = 1'b1; force w[5] = 1'b1;
    #1 go(3);
    st(1);
    $finish;
  end
endmodule
"#;

/// Releases of a bit, by `release` and from C, in `always_comb` blocks that
/// read the nets' driver, counting their runs; then a release of a bit
/// replaced by a whole force at a clock edge.
const RERUN: &str = r#"
module top;
  import "DPI-C" context function void vr(input string n);
  logic [7:0] d = 8'h08, y, z;
  wire [7:0] w = d, s = d;
  logic r = 0, clk = 0;
  int n = 0, m = 0;
  wire [7:0] f = d;
  always @(posedge clk) begin release f[5]; force f = 8'hff; end
  always_comb begin y = d; if (r) release w[5]; n++; end
  always_comb begin z = d; if (r) vr("top.s[5]"); m++; end
  initial begin
    force w[0] = 1'b1; force w[5] = 1'b1; force s[0] = 1'b1; force s[5] = 1'b1;
    #1 $display("T| start w=%b s=%b n=%0d m=%0d", w, s, n, m);
    r = 1;
    #1 $display("T| released w=%b s=%b n=%0d m=%0d", w, s, n, m);
    d = 8'h18;
    #1 $display("T| d=18 w=%b s=%b n=%0d m=%0d", w, s, n, m);
    force f[0] = 1'b1; force f[5] = 1'b1;
    #1 clk = 1;
    #1 $display("T| edge f=%b n=%0d m=%0d", f, n, m);
    $finish;
  end
endmodule
"#;

/// Releases of a bit, from C and by `release`, at a clock edge after the
/// block's nonblocking assignments and before it triggers an event, also of an element of a 2-D array of
/// nets and of a member of an element of an array of packed structs that a
/// continuous assignment drives from another variable, shown at the end of
/// that time step and of the next edge's.
const CLOCKED: &str = r#"
module top;
  import "DPI-C" context function void vr(input string n);
  logic clk = 0, r = 0;
  logic [7:0] d = 8'h08, e = 8'h08, q, q2, pq;
  wire [7:0] w = d, s = d;
  wire [7:0] m [0:1][0:2];
  assign m[1][2] = e;
  typedef struct packed { logic [7:0] h, l; } ps;
  ps pa [0:1];
  assign pa[1] = {e, e};
  event ev;
  int k = 0;
  always @(ev) k++;
  always @(posedge clk) begin
    q <= w; q2 <= s; pq <= $past(w);
    if (r) begin vr("top.w[5]"); release s[5]; release m[1][2][5]; release pa[1].l[5]; ->ev; end
  end
  initial begin
    force w[0] = 1'b1; force w[5] = 1'b1; force s[0] = 1'b1; force s[5] = 1'b1;
    force m[1][2][0] = 1'b1; force m[1][2][5] = 1'b1;
    force pa[1].l[0] = 1'b1; force pa[1].l[5] = 1'b1;
    #1 clk = 1;
    #1 clk = 0; r = 1;
    #1 clk = 1;
    $strobe("T| release w=%b s=%b q=%b q2=%b pq=%b m=%b pa=%b", w, s, q, q2, pq, m[1][2], pa[1].l);
    #1 clk = 0; r = 0;
    #1 clk = 1;
    $strobe("T| next w=%b s=%b q=%b q2=%b pq=%b m=%b pa=%b", w, s, q, q2, pq, m[1][2], pa[1].l);
    #1 $finish;
  end
endmodule
"#;

/// Forces of a bit and of a range, by `force` and from C, and releases of
/// part of a net a whole force holds, made while the processes settle by
/// `always_comb` blocks and by a function a continuous assignment calls,
/// after a store to the drivers' operand in the same time step; on nets an
/// assignment, an adder, gates and a packed struct drive. Then forces in
/// blocks that read the net they force. The blocks count their runs.
const FOLLOW: &str = r#"
module top;
  import "DPI-C" context function void vf(input string n, input int v);
  import "DPI-C" context function void vr(input string n);
  typedef struct packed { logic [3:0] a, b; } st;
  logic [7:0] d = 8'h08, e = 8'h01;
  logic go = 0, g2 = 0;
  wire [7:0] w = d, x = d, y = d, ad = d + e, cw = d, cx = d, fw = d, fy = d, fc = d;
  wire [7:0] gb, r = w, sw = d, sv = d;
  wire st s = d;
  buf b[7:0] (gb, d);
  int nw = 0, nx = 0, ny = 0, nc = 0, ns = 0, nv = 0;
  always_comb if (go) begin force w[5] = 1; force ad[5] = 1; force gb[5] = 1; force s.b[1] = 1; nw++; end
  always_comb if (go) begin force x[6:5] = 2'b11; nx++; end
  always_comb if (go) begin release y[7:4]; ny++; end
  always_comb if (go) begin vf("top.cw[5]", 1); vr("top.cx[0]"); nc++; end
  function automatic logic f(input logic g);
    if (g) begin force fw[5] = 1; release fy[7:4]; vf("top.fc[5]", 1); end
    return g;
  endfunction
  wire q = f(g2);
  always_comb if (sw[0]) begin force sw[5] = 1; ns++; end
  always_comb begin force sv[5] = ~sv[4]; nv++; end
  task show(string t);
    $display("T| %s w=%h x=%h y=%h ad=%h gb=%h s=%h r=%h cw=%h cx=%h fw=%h fy=%h fc=%h", t, w, x, y, ad, gb,
             s, r, cw, cx, fw, fy, fc);
    $display("T| %s sw=%h sv=%h runs %0d %0d %0d %0d %0d %0d", t, sw, sv, nw, nx, ny, nc, ns, nv);
  endtask
  initial begin
    force y = 8'hff; force fy = 8'hff; force cx = 8'hff;
    #1 d = 8'h09; go = 1; g2 = 1;
    #1 show("forced");
    d = 8'hc2;
    #1 show("d=c2");
    d = 8'h15;
    #1 show("d=15");
    e = 8'h03;
    #1 show("e=03");
    $finish;
  end
endmodule
"#;

fn scratch(tag: &str) -> PathBuf {
    let made = Command::new("mktemp")
        .arg("-d")
        .arg(std::env::temp_dir().join(format!("xezim-c-force-select-{tag}.XXXXXX")))
        .output()
        .expect("failed to launch mktemp");
    assert!(made.status.success(), "{made:?}");
    PathBuf::from(String::from_utf8(made.stdout).unwrap().trim_end())
}

/// Builds the C source `src` in `dir` as the shared library `lib`.
fn build(dir: &Path, src: &str, lib: &str) {
    let c = format!("{lib}.c");
    std::fs::write(dir.join(&c), src).unwrap();
    let mut cc = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()));
    cc.args(["-shared", "-fPIC"]);
    if cfg!(target_os = "macos") {
        cc.arg("-Wl,-undefined,dynamic_lookup");
    }
    let built = cc
        .arg("-I")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("include"))
        .arg(&c)
        .arg("-o")
        .arg(lib)
        .current_dir(dir)
        .output()
        .expect("failed to launch C compiler");
    assert!(built.status.success(), "{built:?}");
}

/// Runs `sv` with the library loaded by `lib_flag`, `XEZIM_DEPOSIT_STICKY`
/// set to `sticky`, and returns its `T| ` lines.
fn run(tag: &str, sv: &str, lib_flag: &str, sticky: &str) -> Vec<String> {
    let dir = scratch(tag);
    let (src, lib) = match lib_flag {
        "--vpi-lib" => (START, "start.so"),
        _ => (C, "force.so"),
    };
    build(&dir, src, lib);
    std::fs::write(dir.join("top.sv"), sv).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--no-cache",
            lib_flag,
            &format!("./{lib}"),
            "-s",
            "top",
            "top.sv",
        ])
        // The starting value of a sampled signal takes a write from C at
        // `cbStartOfSimulation` (§16.5.1).
        .args((lib_flag == "--vpi-lib").then_some("--vpi-start-sampled-defaults"))
        .env("XEZIM_DEPOSIT_STICKY", sticky)
        .current_dir(&dir)
        .output()
        .expect("failed to run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(out.status.success(), "{text}");
    assert!(!text.contains("VPI FAIL:"), "{text}");
    assert!(!text.contains("settle limit hit"), "{text}");
    text.lines()
        .filter(|l| l.starts_with("T| "))
        .map(str::to_string)
        .collect()
}

fn check(tag: &str, sv: &str, expected: &[&str]) {
    assert_eq!(run(tag, sv, "--dpi-lib", "0"), expected);
}

/// §23.8, §38.34: the name `top.v[3]` given to C names the bit of `top.v`,
/// not a `v` of the task, function or module that calls C. The force holds
/// that bit only, beside the `force` of `v[0]`, and leaves the caller's
/// variables alone.
#[test]
fn a_force_from_c_of_a_select_names_the_signal_not_the_callers_variable() {
    let expected = [
        "T| local aa aa, top.v 19",
        "T| store 20, top.v 21",
        "T| formal c0 c0, top.v 25",
        "T| automatic 00000011, top.z 08",
        "T| from a module with its own v: top.v 35 k.v ee",
        "T| store 40, top.v 51",
        "T| released, store 40, top.v 41 k.v ee",
    ];
    check("scope", SCOPE, &expected);
}

/// §10.6.2: a force of a bit of a net made while the processes settle, from
/// C or by `force`, holds that bit and leaves the driven value on the other
/// bits; its release adds no edge.
#[test]
fn a_force_of_a_bit_made_while_processes_settle_keeps_the_driven_bits() {
    let expected = [
        "T| start w=00001000 x=00001000 ew=1 ex=1",
        "T| forced in a settle w=00101000 x=00101000 ew=1 ex=1",
        "T| released w=00001000 x=00001000 ew=1 ex=1",
    ];
    check("settle", SETTLE, &expected);
}

/// §38.36.1: a force from C of a bit calls `cbValueChange` once when the
/// value changes and not at all when it does not, with the forced value
/// only. §6.11: a bit of a 2-state variable forced to `x` or `z` holds 0.
#[test]
fn a_force_from_c_of_a_bit_reports_each_change_once() {
    let expected = [
        "T| start w=00000000 v=00000000 b2=00000000 ii=00000000",
        "T| cb top.w = 00001000",
        "T| w3=1 w=00001000 v=00000000 b2=00000000 ii=00000000",
        "T| w3=1 again w=00001000 v=00000000 b2=00000000 ii=00000000",
        "T| cb top.w = 0000x000",
        "T| w3=x w=0000x000 v=00000000 b2=00000000 ii=00000000",
        "T| cb top.w = 00000000",
        "T| w3=0 w=00000000 v=00000000 b2=00000000 ii=00000000",
        "T| released w=00000000 v=00000000 b2=00000000 ii=00000000",
        "T| cb top.v = 00001000",
        "T| v3=1 w=00000000 v=00001000 b2=00000000 ii=00000000",
        "T| cb top.v = 00001100",
        "T| v2=1 w=00000000 v=00001100 b2=00000000 ii=00000000",
        "T| v3=1 again w=00000000 v=00001100 b2=00000000 ii=00000000",
        "T| released v w=00000000 v=00001100 b2=00000000 ii=00000000",
        "T| 2-state w=00000000 v=00001100 b2=00110000 ii=00000020",
    ];
    check("change", CHANGE, &expected);
}

/// §38.34: a release from C of a bit deposited on a driven net, under one
/// name or two, gives the bit back to the driver. A force from C of a bit
/// of a net nothing drives keeps the deposit on the other bits, and so does
/// its release; a release of a bit nothing forced keeps a net nothing drives
/// as it is, and re-drives a net a tri-state drives, which keeps the
/// deposit only with `XEZIM_DEPOSIT_STICKY=1`.
#[test]
fn a_force_and_release_from_c_of_a_bit_keep_the_deposits_beside_it() {
    for sticky in ["0", "1"] {
        let bit7 = if sticky == "1" {
            "z0101010"
        } else {
            "zzzzzzzz"
        };
        let expected = [
            "T| deposits w=00010001 pw=00010011 un=zzzzzzzz pp=zzzzzzzz".to_string(),
            "T| released w=00010000 pw=00010000 un=zzzzzzzz pp=zzzzzzzz".to_string(),
            "T| deposit ports w=00010000 pw=00010000 un=10101010 pp=10101010".to_string(),
            format!("T| release bit 7 w=00010000 pw=00010000 un=10101010 pp={bit7}"),
            "T| deposit w=00010000 pw=00010000 un=11001100 pp=zzzzzzzz".to_string(),
            "T| force bit 0 w=00010000 pw=00010000 un=11001101 pp=zzzzzzz1".to_string(),
            "T| release bit 0 w=00010000 pw=00010000 un=1100110z pp=zzzzzzzz".to_string(),
        ];
        assert_eq!(
            run("deposit", DEPOSIT, "--dpi-lib", sticky),
            expected,
            "sticky={sticky}"
        );
    }
}

/// §38.34, §16.9.3: a force from C of a bit at `cbStartOfSimulation` is in
/// place before time 0, so `$past` samples it.
#[test]
fn a_force_from_c_of_a_bit_at_start_of_simulation_is_sampled() {
    let expected = [
        "T| t0 w=00011001 v=00101001",
        "T| past w=xxxx1xxx v=00101001",
        "T| past w=xxxx1xxx v=00101001",
    ];
    assert_eq!(run("start", PAST, "--vpi-lib", "0"), expected);
}

/// §10.6.2: a `release` of a net nothing drives, run while the processes
/// settle, by an `always` block or by a function a continuous assignment
/// calls, leaves the net undriven: `z`, or the pull value of a `tri1` or
/// `tri0` net. The block that reads the net sees it.
#[test]
fn a_release_in_a_settle_of_a_net_nothing_drives_leaves_it_undriven() {
    let expected = [
        "T| forced n=0011 t=0 seen=0011 un=0101 t0=0110",
        "T| always n=zzzz t=1 seen=zzzz runs=1",
        "T| function un=zzzz t0=0000",
    ];
    check("undriven", UNDRIVEN, &expected);
}

/// §10.6.2: a release of a bit made while the processes settle, from C or
/// by `release`, gives the bit back to the driver while a `force` holds bit
/// 0, under one name or two, and the readers see it.
#[test]
fn a_release_of_a_bit_in_a_settle_beside_a_force_gives_the_bit_back() {
    let expected = [
        "T| bit 0 w=00001001 00001001 s=00001001 00001001 pn=00001001 00001001 00001001",
        "T| high bits w=00101001 00101001 s=00101001 00101001 pn=01001001 01001001 01001001",
        "T| rel high w=00001001 00001001 s=00001001 00001001 pn=00001001 00001001 00001001",
    ];
    check("beside", BESIDE, &expected);
}

/// §10.6.2, §38.34: a force from C of a bit made after a store to the
/// driver's operand in the same time step keeps the new driven value on the
/// other bits, under one name or two, through a chain of assignments and
/// beside a second driver of the net, also when the force is made twice and
/// one more store follows it. §38.36.1: a force of a watched net reports one
/// change, and a force that changes nothing reports none.
#[test]
fn a_force_from_c_of_a_bit_after_a_store_to_its_driver_keeps_the_new_value() {
    let expected = [
        "T| d=11 + force w=00110001 pn=01010001 01010001 ch=10110010 w2=01010001 m=00000000 \
         wc=00110001",
        "T| d=12 w=00110010 pn=01010010 01010010 ch=10110011 w2=01010010 m=00000010 wc=00110001",
        "T| cb top.wc = 01110001",
        "T| wc[6] w=00110010 pn=01010010 01010010 ch=10110011 w2=01010010 m=00000010 wc=01110001",
        "T| again w=00110010 pn=01010010 01010010 ch=10110011 w2=01010010 m=00000010 wc=01110001",
        "T| store after w=01110010 pn=01000010 01000010 ch=11110011 w2=01000010 m=00000010 \
         wc=01110001",
    ];
    check("step", STEP, &expected);
}

/// §10.6.2, §38.34: a part force refreshed while the processes settle,
/// after a `release` of another bit or a force from C after a store, writes
/// the net and not a local of the task that runs, which has the net's name;
/// a forcing expression that reads the task's formal or local follows it.
#[test]
fn a_part_force_refreshed_while_a_task_runs_writes_the_net_not_its_local() {
    let expected = [
        "T| locals w=4 v=4 nets w=00001001 v=00110001",
        "T| formal b=0 loc=00001000 x=01001000",
        "T| local x=00001000",
    ];
    check("scoped", SCOPED, &expected);
}

/// §10.6.2, §9.2.2.2: a release of a bit in an `always_comb` block beside a
/// force of another bit gives the bit back to the driver, and the block
/// runs once at the release and once for each change of what it reads, and
/// not for a release of a bit of another net that a whole force replaces.
#[test]
fn a_release_of_a_bit_in_always_comb_runs_the_block_once_per_change() {
    let expected = [
        "T| start w=00101001 s=00101001 n=1 m=1",
        "T| released w=00001001 s=00001001 n=2 m=2",
        "T| d=18 w=00011001 s=00011001 n=3 m=3",
        "T| edge f=11111111 n=3 m=3",
    ];
    check("rerun", RERUN, &expected);
}

/// §10.6.2, §38.34: a release of a bit in a clocked block beside a force of
/// another bit gives the bit back to the driver in that time step, also of
/// an element of a 2-D array of nets and of a variable a continuous
/// assignment drives. The block's nonblocking assignments and `$past`
/// (§16.9.3) take the values from before the release.
#[test]
fn a_release_of_a_bit_in_a_clocked_block_gives_the_bit_back_in_that_step() {
    let expected = [
        "T| release w=00001001 s=00001001 q=00101001 q2=00101001 pq=00101001 m=00001001 \
         pa=00001001",
        "T| next w=00001001 s=00001001 q=00001001 q2=00001001 pq=00101001 m=00001001 \
         pa=00001001",
    ];
    check("clocked", CLOCKED, &expected);
}

/// §10.6.2: a part force or a part release made while the processes settle
/// leaves the other bits to the drivers: they take each new value of the
/// drivers' operands, the one stored in the same time step before the force
/// included, from C too (§38.34). A block that forces runs once for each
/// change of what it reads, also one that reads the net it forces.
#[test]
fn a_part_force_or_release_in_a_settle_leaves_the_other_bits_to_the_drivers() {
    let expected = [
        "T| forced w=29 x=69 y=0f ad=2a gb=29 s=0b r=29 cw=29 cx=ff fw=29 fy=0f fc=29",
        "T| forced sw=29 sv=29 runs 1 1 1 1 2 4",
        "T| d=c2 w=e2 x=e2 y=cf ad=e3 gb=e2 s=c2 r=e2 cw=e2 cx=fe fw=e2 fy=cf fc=e2",
        "T| d=c2 sw=e2 sv=e2 runs 1 1 1 1 2 5",
        "T| d=15 w=35 x=75 y=1f ad=36 gb=35 s=17 r=35 cw=35 cx=ff fw=35 fy=1f fc=35",
        "T| d=15 sw=35 sv=15 runs 1 1 1 1 3 6",
        "T| e=03 w=35 x=75 y=1f ad=38 gb=35 s=17 r=35 cw=35 cx=ff fw=35 fy=1f fc=35",
        "T| e=03 sw=35 sv=15 runs 1 1 1 1 3 6",
    ];
    check("follow", FOLLOW, &expected);
}

/// §6.6.1, §38.34. Releasing the last selected force restores the net's
/// high impedance or pull value, just as releasing a whole net does.
#[test]
fn selected_release_restores_undriven_defaults() {
    let sv = r#"
module top;
 import "DPI-C" context function void vf(input string n, input int v);
 import "DPI-C" context function void vr(input string n);
 wire [3:0] w,x;
 tri0 [3:0] p;
 tri1 [3:0] q;
 initial begin
   #1 $display("T| initial w=%b p=%b q=%b x=%b",w,p,q,x);
   vf("top.w[1]",1); vf("top.p[1]",1); vf("top.q[1]",0); vf("top.x",15);
   vf("top.w[3]",1); vf("top.q[3]",0);
   #1 $display("T| forced w=%b p=%b q=%b x=%b",w,p,q,x);
   vr("top.w[1]"); vr("top.p[1]"); vr("top.q[1]"); vr("top.x");
   #1 $display("T| partial w=%b q=%b",w,q);
   vr("top.w[3]"); vr("top.q[3]");
   #1 $display("T| released w=%b p=%b q=%b x=%b",w,p,q,x);
   $finish;
 end
endmodule
"#;
    check("selected_defaults", sv, &[
        "T| initial w=zzzz p=0000 q=1111 x=zzzz",
        "T| forced w=1z1z p=0010 q=0101 x=1111",
        "T| partial w=1zzz q=0111",
        "T| released w=zzzz p=0000 q=1111 x=zzzz",
    ]);
}
