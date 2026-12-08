//! Batch 22 regression tests covering:
//! - #1849: `-I` directories searched before including file's directory (§22.4)
//! - #1863: `-y` speculative library scan ignores `include` fragments cleanly
//! - core #341: packed-struct localparam initialized by constant function under part/member select
//! - #1868: SVA property `not b` holds when boolean `b` is `x` (§16.12.3)
//! - #1866: `inside` with `x` bits in left operand gives `x` (§11.4.13)
//! - #1881: `$past` under `inside` in concurrent assertions has history from tick 2 (§16.9.3)
//! - #1877: single-item level-sensitive `always @ clk` fires only on `clk`, not data reads or t=0
//! - #1861: unpacked-struct `?:` in continuous assignments, resolved nettypes, and port actuals
//! - #1864: assignment pattern leaving a struct member uncovered is rejected in strict mode
//! - #1879: 2-state array read at x/z or OOB index returns 0 in procedural code (§7.4.5)
//! - #1880: top-level 2-state output ports drop x/z bits assigned to them (§6.11.2, §23.2.2.3)
//! - #1882: 4-state array read at x index in parameterized instance returns full element width
//! - #1867: `ref` formals of functions and class methods alias the actual (§13.5.2)

use std::path::PathBuf;
use std::process::Command;
use xezim::simulate;

fn sim_lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100_000).expect("simulate failed");
    sim.output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn batch22_1849_include_search_order_incdir_first() {
    let dir = scratch("batch22_1849");
    let a = dir.join("a");
    let b = dir.join("b");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    std::fs::write(a.join("pkg.svh"), "`include \"inc.svh\"\n").unwrap();
    std::fs::write(
        a.join("inc.svh"),
        "localparam string WHO = \"a (next to the includer)\";\n",
    )
    .unwrap();
    std::fs::write(
        b.join("inc.svh"),
        "localparam string WHO = \"b (from -I)\";\n",
    )
    .unwrap();
    let top = dir.join("top.sv");
    std::fs::write(
        &top,
        "module top;\n`include \"pkg.svh\"\ninitial $display(\"inc.svh came from %s\", WHO);\nendmodule\n",
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--simulate", "-s", "top"])
        .arg(format!("-I{}", b.display()))
        .arg(format!("-I{}", a.display()))
        .arg(&top)
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr={stderr}\nstdout={stdout}");
    assert!(
        stdout.contains("inc.svh came from b (from -I)"),
        "stdout={stdout}\nstderr={stderr}"
    );
}

#[test]
fn batch22_1863_library_y_include_fragments_silent() {
    let dir = scratch("batch22_1863");
    let lib = dir.join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(
        lib.join("frag_case.sv"),
        "P_SYNC:\nbegin\n  nxt_state = reset_sync_i ? P_INIT0 : P_SYNC;\nend\n",
    )
    .unwrap();
    std::fs::write(
        lib.join("frag_params.sv"),
        "parameter CTRL_PACTIVE_WIDTH = 11,\nparameter CTRL_PSTATE_WIDTH = 4\n",
    )
    .unwrap();
    std::fs::write(
        lib.join("real_mod.sv"),
        "module real_mod (input logic a_i, output logic b_o);\n  assign b_o = ~a_i;\nendmodule\n",
    )
    .unwrap();
    let top = dir.join("top.sv");
    std::fs::write(
        &top,
        r#"module top;
  if (0) begin : g_never
    missing_mod u_m (.a_i(1'b0), .b_o());
  end
  initial begin
    $display("TOP_OK");
    $finish;
  end
endmodule
"#,
    )
    .unwrap();
    let flist = dir.join("files.f");
    std::fs::write(
        &flist,
        format!(
            "{}\n+libext+.sv\n-y {}\n",
            top.display(),
            lib.display()
        ),
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--simulate", "-s", "top", "-f"])
        .arg(&flist)
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr={stderr}\nstdout={stdout}");
    assert!(stdout.contains("TOP_OK"), "stdout={stdout}\nstderr={stderr}");
    assert!(
        !stderr.contains("frag_case.sv")
            && !stderr.contains("frag_params.sv")
            && !stderr.contains("definitions may be incomplete"),
        "unexpected fragment diagnostics in stderr:\n{stderr}"
    );
}

#[test]
fn batch22_core_341_packed_struct_localparam_const_fn_select() {
    let l = sim_lines(
        r#"
package p341;
  typedef logic [2:0] node_id_t;
  typedef struct packed { node_id_t node_id; logic [3:0] sub_node_id; } xpt_dest_t;
endpackage
module top;
  import p341::*;
  function automatic xpt_dest_t f();
    f = xpt_dest_t'(0);
    f = {3'b000, 4'd11};
  endfunction
  localparam xpt_dest_t D = f();
  localparam logic [3:0] S = D[3:0];
  function automatic logic [15:0] oh_dest();
    oh_dest = 16'h0000;
    for (integer i = 0; i < 16; i++)
      if (D.sub_node_id == i[3:0])
        oh_dest[i] = 1'b1;
  endfunction
  localparam logic [15:0] OH = oh_dest();
  initial begin
    #1;
    $display("S=%b OH=%h D=%b", S, OH, D);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(l, vec!["S=1011 OH=0800 D=0001011"]);
}

#[test]
fn batch22_1868_sva_property_not_on_x() {
    let l = sim_lines(
        r#"
module t;
  logic clk = 0;
  logic [7:0] d;
  always #5 clk = ~clk;
  a_not : assert property (@(posedge clk) not (d != 0)) else $display("%0t a_not failed", $time);
  a_bang: assert property (@(posedge clk) !(d != 0)) else $display("%0t a_bang failed", $time);
  initial begin
    #12 d = 0;
    #10 d = 1;
    #10 $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        l,
        vec!["5 a_bang failed", "25 a_not failed", "25 a_bang failed"]
    );
}

#[test]
fn batch22_1866_inside_lhs_x_returns_x() {
    let l = sim_lines(
        r#"
module t;
  logic [3:0] a;
  logic b, c, r_ok, r_x;
  initial begin
    a = 4'bxxxx;
    b = a inside {4'd3};
    c = !(a inside {4'd3});
    r_x = a inside {[4'd1:4'd5]};
    $display("b=%b c=%b inside=%b rx=%b", b, c, (a inside {4'd3, 4'd5}), r_x);
    a = 4'b1x01;
    r_ok = a inside {4'b1x01};
    $display("partial=%b wild=%b self=%b mismatch=%b",
      (a inside {4'd13}), (4'd13 inside {4'b1x01}), r_ok, (a inside {4'd0}));
  end
endmodule
"#,
    );
    assert_eq!(
        l,
        vec![
            "b=x c=x inside=x rx=x",
            "partial=x wild=1 self=1 mismatch=0"
        ]
    );
}

#[test]
fn batch22_1881_past_under_inside_in_assertion() {
    let l = sim_lines(
        r#"
module pin;
  logic clk = 0;
  logic [7:0] a = 8'd3, b = 8'd3;
  int n = 0;
  always @(posedge clk) n <= n + 1;
  eq:  assert property (@(posedge clk) n >= 1 |-> ($past(a) == b)) else $display("FAIL eq t=%0t", $time);
  in1: assert property (@(posedge clk) n >= 1 |-> ($past(a) inside {b})) else $display("FAIL in1 t=%0t", $time);
  in2: assert property (@(posedge clk) n >= 1 |-> (b inside {[$past(a):$past(a)]})) else $display("FAIL in2 t=%0t", $time);
  in3: assert property (@(posedge clk) n >= 1 |-> (b inside {$past(a)})) else $display("FAIL in3 t=%0t", $time);
  initial begin
    repeat (5) begin #5 clk = 1; #5 clk = 0; end
    $display("done");
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(l, vec!["done"]);
}

#[test]
fn batch22_1877_single_item_level_always_fires_only_on_listed_signal() {
    let l = sim_lines(
        r#"
module a1 (input wire clk, input wire check);
  reg q = 1'b0;
  always @ clk q = check;
endmodule
module a2 (input wire clk, input wire check);
  always @ clk $display("A2-DISPLAY t=%0t check=%b", $time, check);
endmodule
module a3 (input wire clk, input wire check);
  always @ clk $display("A3-CONST t=%0t", $time);
endmodule
module a4 (input wire clk, input wire check, input wire y);
  reg q = 1'b0;
  always @(clk or y) q = check;
endmodule

module top;
  reg clk = 0, chk = 1, y = 0;
  always @ clk $display("TOP-DISPLAY t=%0t check=%b", $time, chk);
  a1 u1 (.clk(clk), .check(chk));
  a2 u2 (.clk(clk), .check(chk));
  a3 u3 (.clk(clk), .check(chk));
  a4 u4 (.clk(clk), .check(chk), .y(y));
  initial begin
    #1 chk = 1'b0;
    #1 y   = 1'b1;
    #1 $display("BEFORE_CLK u1.q=%b u4.q=%b", u1.q, u4.q);
    #1 clk = 1'b1;
    #1 $display("AFTER_CLK u1.q=%b", u1.q);
    $finish;
  end
endmodule
"#,
    );
    // Top-level `always @ clk` must never fire at t=0 or on `chk` change;
    // child `a2` must NOT fire at t=1 when `chk` changes, and `a3` MUST fire
    // when `clk` changes at t=4 (not stuck in comb_entries with empty reads).
    assert!(
        !l.iter().any(|s| s.starts_with("TOP-DISPLAY t=0") || s.starts_with("TOP-DISPLAY t=1")),
        "top-level always @ clk fired spuriously: {l:?}"
    );
    assert!(
        !l.iter().any(|s| s.contains("A2-DISPLAY t=1")),
        "a2 fired on unlisted signal chk at t=1: {l:?}"
    );
    assert!(
        l.iter().any(|s| s == "TOP-DISPLAY t=4 check=0")
            && l.iter().any(|s| s == "A2-DISPLAY t=4 check=0")
            && l.iter().any(|s| s == "A3-CONST t=4")
            && l.iter().any(|s| s == "BEFORE_CLK u1.q=1 u4.q=0")
            && l.iter().any(|s| s == "AFTER_CLK u1.q=0"),
        "missing expected clk-edge fires: {l:?}"
    );
}

#[test]
fn batch22_1861_unpacked_struct_conditional_ca_nettype_and_port() {
    let l = sim_lines(
        r#"
package p1861;
  typedef struct { real v; logic [3:0] tag; } s_t;
  function automatic s_t res(input s_t d[]);
    s_t r = '{0.0, 4'h0};
    foreach (d[i]) begin r.v += d[i].v; r.tag |= d[i].tag; end
    return r;
  endfunction
  nettype s_t sn_t with res;
endpackage
module sink import p1861::*; (input s_t in_s, output real ov, output logic [3:0] ot);
  assign ov = in_s.v;
  assign ot = in_s.tag;
endmodule
module top;
  import p1861::*;
  logic sel = 0, xsel = 1'bx;
  s_t a = '{1.5, 4'h5}, b = '{2.5, 4'hA}, a2 = '{1.5, 4'h7}, ca_v, proc_v, proc_x, ca_x;
  sn_t ca_n; real port_v; logic [3:0] port_t;
  assign ca_v = (sel ? a : b);
  assign ca_n = sel ? '{3.5, 4'h3} : b;
  assign ca_x = xsel ? a : a2;
  sink u(.in_s(sel ? a : b), .ov(port_v), .ot(port_t));
  always_comb begin proc_v = sel ? a : b; proc_x = xsel ? a : a2; end
  task automatic chk(string name, real gv, logic [3:0] gt, real ev, logic [3:0] et);
    if (gv == ev && gt === et) $display("PASS %s: %.1f/%h", name, gv, gt);
    else $display("FAIL %s: got=%.1f/%h exp=%.1f/%h", name, gv, gt, ev, et);
  endtask
  initial begin
    #1;
    chk("s0.ca_v", ca_v.v, ca_v.tag, 2.5, 4'hA);
    chk("s0.ca_n", ca_n.v, ca_n.tag, 2.5, 4'hA);
    chk("s0.port", port_v, port_t,   2.5, 4'hA);
    chk("s0.ctrl", proc_v.v, proc_v.tag, 2.5, 4'hA);
    sel = 1;
    #1;
    chk("s1.ca_v", ca_v.v, ca_v.tag, 1.5, 4'h5);
    chk("s1.ca_n", ca_n.v, ca_n.tag, 3.5, 4'h3);
    chk("s1.port", port_v, port_t,   1.5, 4'h5);
    chk("s1.ctrl", proc_v.v, proc_v.tag, 1.5, 4'h5);
    chk("x.ca_x",  ca_x.v, ca_x.tag, 0.0, 4'hx);
    chk("x.proc",  proc_x.v, proc_x.tag, 0.0, 4'hx);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(l.len(), 10, "{l:?}");
    for line in &l {
        assert!(line.starts_with("PASS "), "unexpected line: {line}");
    }
}

#[test]
fn batch22_1864_uncovered_struct_member_rejected_in_strict_mode() {
    let dir = scratch("batch22_1864");
    let sv = dir.join("repro_pat2.sv");
    std::fs::write(
        &sv,
        r#"module tb_pat2;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } s_t;
  s_t s;
  initial begin
    s = '{a: 4'hA};
    #1;
    $display("B3 s=%h", s);
    $finish;
  end
endmodule
"#,
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--simulate", "-s", "tb_pat2"])
        .arg(&sv)
        .output()
        .expect("run xezim");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !out.status.success() && combined.contains("uncovered"),
        "expected compile error for uncovered struct member, got:\n{combined}"
    );

    // Unions with a single covered member must still be accepted (§7.3.1).
    let l = sim_lines(
        r#"
module tb_u;
  typedef union packed { logic [7:0] a; logic [7:0] b; } u_t;
  u_t u;
  initial begin
    u = '{a: 8'h5A};
    $display("u=%h", u.a);
  end
endmodule
"#,
    );
    assert_eq!(l, vec!["u=5a"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn batch22_1879_two_state_array_read_xz_and_oob_returns_zero() {
    let l = sim_lines(
        r#"
module t;
  bit [31:0] bm [0:3];
  int        im [0:3];
  logic [3:0] i;
  logic clk = 0;
  logic [31:0] q, f, c, qi4;
  int qi;
  always @(posedge clk) begin
    q   = bm[i];
    f  <= bm[i];
    qi  = im[i];
    qi4 = im[i];
  end
  always_comb c = bm[i];
  initial begin
    i = 4'bx; #1 clk = 1; #1 $display("x index:      %h %h %h %h %h", q, f, c, qi, qi4);
    i = 9;    #1 clk = 0; #1 clk = 1; #1 $display("out of range: %h %h %h %h %h", q, f, c, qi, qi4);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        l,
        vec![
            "x index:      00000000 00000000 00000000 00000000 00000000",
            "out of range: 00000000 00000000 00000000 00000000 00000000",
        ]
    );
}

#[test]
fn batch22_1880_top_level_two_state_output_ports_convert_xz_to_zero() {
    let l = sim_lines(
        r#"
typedef bit [7:0] u8_t;
module c(output bit [7:0] o, output bit [7:0] p, output int i, output u8_t td);
  logic [7:0] xv;
  initial begin
    $display("init %h %h %h %h", o, p, i, td);
    o  <= xv;
    p   = xv;
    i   = 32'bx;
    td  = 8'hxz;
    #1 $display("nba %h blocking %h int %h td %h", o, p, i, td);
  end
endmodule
"#,
    );
    assert_eq!(
        l,
        vec![
            "init 00 00 00000000 00",
            "nba 00 blocking 00 int 00000000 td 00",
        ]
    );
}

#[test]
fn batch22_1882_four_state_array_x_index_width_in_parameterized_instance() {
    let l = sim_lines(
        r#"
module sub #(parameter W = 32) ();
  logic [W-1:0] mem [0:3];
  logic [1:0] i;
  logic [W+3:0] c;
  initial begin
    for (int k = 0; k < 4; k++) mem[k] = '1;
    i = 2'bx;
    c = {mem[i], 4'h5};
    $display("read %h concat %h eq=%b", mem[i], c, (mem[i] === {W{1'bx}}));
  end
endmodule
module top;
  sub u();
endmodule
"#,
    );
    assert_eq!(l, vec!["read xxxxxxxx concat xxxxxxxx5 eq=1"]);
}

#[test]
fn batch22_1867_ref_formals_of_functions_and_methods_alias_actual() {
    const SRC: &str = r#"
package pkg1867;
  int pv;
  class box;
    function int m_both(ref int a, ref int b);
      a = a + 1;
      b = b + 10;
      return a;
    endfunction
  endclass
endpackage

module leaf;
  int v;
endmodule

module top;
  import pkg1867::*;
  int n, m, k, got;
  int mem [0:3];
  real rl;
  string st;
  typedef struct { int lo; int hi; } pair_t;
  pair_t pr;
  leaf u_leaf();

  class holder;
    int prop;
    static int sprop;
    function int bump_both(ref int a, ref int b);
      a = a + 1;
      b = b + 10;
      return a;
    endfunction
    function int bump_peek_prop(ref int a);
      a = a + 5;
      return prop;
    endfunction
  endclass

  function automatic int add_both(ref int a, ref int b);
    a = a + 1;
    b = b + 10;
    return a;
  endfunction

  function automatic int bump_peek(ref int q);
    q = q + 1;
    return m;
  endfunction

  function automatic void out_and_ref(output int o, ref int r);
    o = 5;
    r = 1;
  endfunction

  function automatic void freeze_elem(ref int idx_ref, ref int elem_ref);
    idx_ref = 2;
    elem_ref = 99;
  endfunction

  function automatic int inner_fn();
    int a;
    a = 55;
    return a;
  endfunction

  task automatic outer_task(ref int a);
    a = 110;
    got = inner_fn();
  endtask

  function automatic void add_real(ref real a, ref real b);
    a = a + 1.5;
    b = b + 2.5;
  endfunction

  function automatic void add_str(ref string a, ref string b);
    a = {a, "A"};
    b = {b, "B"};
  endfunction

  initial begin
    holder h = new;
    box bx = new;
    n = 0;
    void'(add_both(n, n));
    if (n == 11) $display("PASS fn_same_var"); else $display("FAIL fn_same_var %0d", n);

    m = 0;
    if (bump_peek(m) == 1) $display("PASS fn_peek_actual"); else $display("FAIL fn_peek_actual");

    pv = 0;
    void'(add_both(pv, pv));
    if (pv == 11) $display("PASS pkg_var"); else $display("FAIL pkg_var %0d", pv);

    u_leaf.v = 0;
    void'(add_both(u_leaf.v, u_leaf.v));
    if (u_leaf.v == 11) $display("PASS child_var"); else $display("FAIL child_var %0d", u_leaf.v);

    pr = '{0, 0};
    void'(add_both(pr.lo, pr.lo));
    if (pr.lo == 11) $display("PASS struct_mem"); else $display("FAIL struct_mem %0d", pr.lo);

    mem[0] = 0; mem[1] = 10; mem[2] = 20;
    k = 1;
    freeze_elem(k, mem[k]);
    if (k == 2 && mem[1] == 99 && mem[2] == 20) $display("PASS freeze_elem");
    else $display("FAIL freeze_elem k=%0d m1=%0d m2=%0d", k, mem[1], mem[2]);

    n = 0;
    out_and_ref(n, n);
    if (n == 5) $display("PASS out_after_ref"); else $display("FAIL out_after_ref %0d", n);

    n = 0;
    outer_task(n);
    if (n == 110 && got == 55) $display("PASS fn_no_task_capture");
    else $display("FAIL fn_no_task_capture n=%0d got=%0d", n, got);

    h.prop = 0;
    void'(h.bump_both(h.prop, h.prop));
    if (h.prop == 11) $display("PASS method_prop"); else $display("FAIL method_prop %0d", h.prop);

    h.prop = 0;
    if (h.bump_peek_prop(h.prop) == 5) $display("PASS method_peek_prop");
    else $display("FAIL method_peek_prop");

    holder::sprop = 0;
    void'(bx.m_both(holder::sprop, holder::sprop));
    if (holder::sprop == 11) $display("PASS pkg_method_sprop");
    else $display("FAIL pkg_method_sprop %0d", holder::sprop);

    rl = 0.0;
    add_real(rl, rl);
    if (rl == 4.0) $display("PASS ref_real"); else $display("FAIL ref_real %g", rl);

    st = "";
    add_str(st, st);
    if (st == "AB") $display("PASS ref_string"); else $display("FAIL ref_string %s", st);

    $finish;
  end
endmodule
"#;
    let l = sim_lines(SRC);
    assert_eq!(l.len(), 13, "{l:?}");
    for line in &l {
        assert!(line.starts_with("PASS "), "unexpected line: {line}");
    }
}
