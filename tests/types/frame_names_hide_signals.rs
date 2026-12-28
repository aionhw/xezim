//! IEEE 1800-2023 §6.21, §13.4: a formal or local of a subroutine names that
//! variable even where a design signal spelt the same way is visible: a
//! module variable, net or port, a package or compilation-unit variable, or
//! the signals of an instance or generate block spelt as the local's members
//! (`v.R` for a local `v` and an instance `v`). Compiled code resolved such a
//! chain by its flattened name and read or wrote the design signal instead.
//! Code that would touch a hidden signal keeps the interpreter
//! (`frame_name_hides_signal`). the reference simulator prints the expected lines.

use std::process::Command;

/// Run `src` (top module `top`) and return the lines that start with `T `,
/// and what xezim wrote to stderr.
fn run(tag: &str, src: &str, env: &[(&str, &str)]) -> (Vec<String>, String) {
    let dir = std::env::temp_dir().join(format!("xezim_framehide_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join("top.sv");
    std::fs::write(&sv, src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd
        .args(["--no-cache", "-s", "top"])
        .arg(&sv)
        .current_dir(&dir)
        .output()
        .expect("failed to run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{text}{err}");
    let lines = text
        .lines()
        .filter_map(|l| l.strip_prefix("T "))
        .map(str::to_string)
        .collect();
    (lines, err)
}

/// The three ways methods run: by default, compiled on the first call, and
/// interpreted.
const MODES: [(&str, &[(&str, &str)]); 3] = [
    ("default", &[]),
    ("t0", &[("XEZIM_METHOD_TIER", "0")]),
    ("interp", &[("XEZIM_COMPILE_METHODS", "0")]),
];

/// Each mode prints `want`, and reports a statement that keeps the
/// interpreter for `reason`.
fn check_bails(tag: &str, src: &str, want: Option<&[&str]>, reason: &str) {
    for (mode, env) in MODES {
        let mut env = env.to_vec();
        env.extend([
            ("XEZIM_COMPILE_FAIL_STATS", "1"),
            ("XEZIM_FALLBACK_SITES", "1"),
        ]);
        let (got, err) = run(&format!("{tag}_{mode}"), src, &env);
        if let Some(want) = want {
            assert_eq!(got, want, "{tag} ({mode})");
        }
        assert!(err.contains(reason), "{tag} ({mode}): no {reason}\n{err}");
    }
}

/// A local, a formal and a local stored through, each named `v`, in a module
/// where `v` is a variable, a net, a port, a package variable, a
/// compilation-unit variable, an instance, or a generate block. The last
/// column is the design's own `v`, which no store may change.
#[test]
fn subroutine_names_hide_design_names() {
    let src = r#"
package tp;
  typedef struct packed { logic [3:0] b; logic [3:0] c; } i_t;
  typedef struct packed { logic [3:0] d; logic [3:0] f; } e_t;
  typedef struct packed { i_t a; e_t [1:0] R; } o_t;
endpackage
import tp::*;
`define FRAME_FUNCS \
  function automatic logic [22:0] F(input logic [23:0] x); \
    o_t v; \
    v = ~x; \
    return {v.R[1], v.a.b, v.R[x[0]].d[x[2:1]], v.R[1].f[2:1], v.a}; \
  endfunction \
  function automatic logic [22:0] P(input o_t v, input logic [23:0] x); \
    return {v.R[1], v.a.b, v.R[x[0]].d[x[2:1]], v.R[1].f[2:1], v.a}; \
  endfunction \
  function automatic o_t S(input logic [23:0] x); \
    o_t v; \
    v = ~x; \
    v.R[1] = 8'h5a; v.a.b = 4'h3; v.R[x[0]].d[3] = ~v.R[x[0]].d[3]; v.R[0] += 8'h11; \
    return v; \
  endfunction \
  logic [22:0] rf, rp; o_t rs; logic [23:0] seen; \
  always_comb rf = F(in); \
  always_comb rp = P(~in, in); \
  always_comb rs = S(in);
package p; import tp::*; o_t v; endpackage
o_t v;
module sub(input logic [23:0] in); e_t [1:0] R; i_t a;
  assign R = in[15:0] ^ 16'h1234; assign a = in[23:16] ^ 8'h56; endmodule
module h_var(input logic [23:0] in);
  o_t v; initial v = 24'ha5c3e1;
  `FRAME_FUNCS
  assign seen = v;
endmodule
module h_net(input logic [23:0] in);
  wire o_t v = in ^ 24'h3c3c3c;
  `FRAME_FUNCS
  assign seen = v;
endmodule
module h_port(input logic [23:0] in, input o_t v);
  `FRAME_FUNCS
  assign seen = v;
endmodule
module h_pkg(input logic [23:0] in);
  import p::*;
  `FRAME_FUNCS
  assign seen = p::v;
endmodule
module h_unit(input logic [23:0] in);
  `FRAME_FUNCS
  assign seen = $unit::v;
endmodule
module h_inst(input logic [23:0] in);
  sub v(.in(in));
  `FRAME_FUNCS
  assign seen = {v.a, v.R};
endmodule
module h_gen(input logic [23:0] in);
  if (1) begin : v e_t [1:0] R; i_t a;
    assign R = in[15:0] ^ 16'h1234; assign a = in[23:16] ^ 8'h56; end
  `FRAME_FUNCS
  assign seen = {v.a, v.R};
endmodule
module top;
  logic [23:0] in;
  h_var u_var(.in(in));
  h_net u_net(.in(in));
  h_port u_port(.in(in), .v(in ^ 24'h55aa55));
  h_pkg u_pkg(.in(in));
  h_unit u_unit(.in(in));
  h_inst u_inst(.in(in));
  h_gen u_gen(.in(in));
  initial begin
    p::v = 24'h96c3a5; $unit::v = 24'ha5c3e1;
    for (int t = 0; t < 2; t++) begin
      in = 24'h3a5c71 * (t + 3) ^ (24'hc5a38e >> t);
      #1;
      $display("T var %0d %h %h %h %h", t, u_var.rf, u_var.rp, u_var.rs, u_var.seen);
      $display("T net %0d %h %h %h %h", t, u_net.rf, u_net.rp, u_net.rs, u_net.seen);
      $display("T port %0d %h %h %h %h", t, u_port.rf, u_port.rp, u_port.rs, u_port.seen);
      $display("T pkg %0d %h %h %h %h", t, u_pkg.rf, u_pkg.rp, u_pkg.rs, u_pkg.seen);
      $display("T unit %0d %h %h %h %h", t, u_unit.rf, u_unit.rp, u_unit.rs, u_unit.seen);
      $display("T inst %0d %h %h %h %h", t, u_inst.rf, u_inst.rp, u_inst.rs, u_inst.seen);
      $display("T gen %0d %h %h %h %h", t, u_gen.rf, u_gen.rp, u_gen.rs, u_gen.seen);
    end
  end
endmodule
"#;
    check_bails(
        "kinds",
        src,
        Some(&[
            "var 0 24cc95 24cc95 35da33 a5c3e1",
            "net 0 24cc95 24cc95 35da33 568ae1",
            "port 0 24cc95 24cc95 35da33 3f1c88",
            "pkg 0 24cc95 24cc95 35da33 96c3a5",
            "unit 0 24cc95 24cc95 35da33 a5c3e1",
            "inst 0 24cc95 24cc95 35da33 3ca4e9",
            "gen 0 24cc95 24cc95 35da33 3ca4e9",
            "var 1 2fbb74 2fbb74 34da0d a5c3e1",
            "net 1 2fbb74 2fbb74 34da0d b79c3f",
            "port 1 2fbb74 2fbb74 34da0d de0a56",
            "pkg 1 2fbb74 2fbb74 34da0d 96c3a5",
            "unit 1 2fbb74 2fbb74 34da0d a5c3e1",
            "inst 1 2fbb74 2fbb74 34da0d ddb237",
            "gen 1 2fbb74 2fbb74 34da0d ddb237",
        ]),
        "frame_name_hides_signal",
    );
}

/// §13.5.1: an input formal named like the design variable passed to it. When
/// the body writes the formal, a read of the formal must not read the
/// variable: the statement keeps the interpreter. When the body only reads
/// it, the formal holds the variable's value for the whole call, so the code
/// stays compiled.
#[test]
fn formal_named_like_its_actual() {
    let written = r#"
package tp;
  typedef struct packed { logic [3:0] b; logic [3:0] c; } i_t;
  typedef struct packed { logic [3:0] d; logic [3:0] f; } e_t;
  typedef struct packed { i_t a; e_t [1:0] R; } o_t;
endpackage
import tp::*;
module m(input logic clk, input logic s, input logic [23:0] in);
  logic [95:0] rc, rp; int step = 0;
  o_t v = '0; always @(posedge clk) v <= in ^ 24'h3c3c3c;

  function automatic logic [22:0] F(input o_t v, input logic [23:0] x);
    v.R[1] = 8'h5a; v.a.b = x[3:0]; v.R[x[0]].d[3] = ~v.R[x[0]].d[3];
    return {v.R[1], v.a.b, v.R[x[0]].d[x[2:1]], v.R[1].f[2:1], v.a};
  endfunction
  function automatic logic [22:0] G(input o_t v, input logic [23:0] x);
    v = ~x;
    return {v.R[1], v.a.b, v.R[x[0]].d[x[2:1]], v.R[1].f[2:1], v.a};
  endfunction
  always_comb rc = {F(v, in), G(v, in)};
  always @(posedge clk) rp <= {F(v, in), G(v, in)};
  always @(posedge s) begin $display("T %0d %h %h %h", step, rc, rp, v); step <= step + 1; end
endmodule
module top;
  logic clk = 0; logic s; logic [23:0] in;
  m u(.clk(clk), .s(s), .in(in));
  initial begin
    in = 24'h3a5c71; #1 clk = 1; #1 clk = 0; s = 1; #1 s = 0;
    in = 24'hc5a38e; #1 clk = 1; #1 clk = 0; s = 1; #1 s = 0;
    in = 24'h0ff0a5; #1 clk = 1; #1 clk = 0; s = 1; #1 s = 0;
    in = 24'he1d2c3; #1 clk = 1; #1 clk = 0; s = 1; #1 s = 0;
    in = 24'h5b6c7d; #1 clk = 1; #1 clk = 0; s = 1; #1 s = 0;
    $finish;
  end
endmodule
"#;
    check_bails(
        "written",
        written,
        Some(&[
            "0 00000000000036868b51e1c5 00000000000036868851e1c5 06604d",
            "1 00000000000016b8f4ae1a3a 00000000000016baf32e1a3a f99fb2",
            "2 0000000000003696a987fbf0 0000000000003696ac87fbf0 33cc99",
            "3 000000000000368c9e968e1e 000000000000368c99968e1e ddeeff",
            "4 00000000000036b6ebc9d1a4 00000000000036b6eec9d1a4 675041",
        ]),
        "frame_name_hides_signal",
    );
    let read = r#"
package tp;
  typedef struct packed { logic [3:0] b; logic [3:0] c; } i_t;
  typedef struct packed { logic [3:0] d; logic [3:0] f; } e_t;
  typedef struct packed { i_t a; e_t [1:0] R; } o_t;
endpackage
import tp::*;
module m(input logic clk, input logic s, input logic [23:0] in);
  logic [95:0] rc, rp; int step = 0;
  o_t v = '0; always @(posedge clk) v <= in ^ 24'h3c3c3c;

  function automatic logic [22:0] F(input o_t v, input logic [23:0] x);
    return {v.R[1], v.a.b, v.R[x[0]].d[x[2:1]], v.R[1].f[2:1], v.a};
  endfunction
  always_comb rc = 96'(F(v, in));
  always @(posedge clk) rp <= 96'(F(v, in));
  always @(posedge s) begin $display("T %0d %h %h %h", step, rc, rp, v); step <= step + 1; end
endmodule
module top;
  logic clk = 0; logic s; logic [23:0] in;
  m u(.clk(clk), .s(s), .in(in));
  initial begin
    in = 24'h3a5c71; #1 clk = 1; #1 clk = 0; s = 1; #1 s = 0;
    in = 24'hc5a38e; #1 clk = 1; #1 clk = 0; s = 1; #1 s = 0;
    in = 24'h0ff0a5; #1 clk = 1; #1 clk = 0; s = 1; #1 s = 0;
    in = 24'he1d2c3; #1 clk = 1; #1 clk = 0; s = 1; #1 s = 0;
    in = 24'h5b6c7d; #1 clk = 1; #1 clk = 0; s = 1; #1 s = 0;
    $finish;
  end
endmodule
"#;
    let want = [
        "0 000000000000000000300006 000000000000000000000000 06604d",
        "1 0000000000000000004ffff9 000000000000000000300006 f99fb2",
        "2 000000000000000000661e33 0000000000000000004ffbf9 33cc99",
        "3 000000000000000000776fdd 000000000000000000661a33 ddeeff",
        "4 000000000000000000283467 000000000000000000776fdd 675041",
    ];
    for (mode, env) in MODES {
        let mut env = env.to_vec();
        env.extend([
            ("XEZIM_COMPILE_FAIL_STATS", "1"),
            ("XEZIM_FALLBACK_SITES", "1"),
        ]);
        let (got, err) = run(&format!("read_{mode}"), read, &env);
        assert_eq!(got, want, "read ({mode})");
        assert!(
            !err.contains("frame_name_hides_signal"),
            "read ({mode})\n{err}"
        );
    }
}

/// §13.5.2: an unpacked structure passed to a compiled method stays in the
/// call frame. Its members are the formal's, not those of the module's
/// structure of the same name.
#[test]
fn frame_kept_struct_formals_hide_design_names() {
    let src = r#"
module top;
  typedef struct { logic [7:0] a; logic [2:9] b; int n; } st_t;
  typedef struct packed { logic [9:2] d; logic [0:7] u; } el_t;
  typedef struct { el_t e; el_t [1:0] R; } up_t;
  st_t s;
  up_t p;
  class worker;
    function int leaf(input st_t s);
      return s.a + s.n;
    endfunction
    function int loop(input st_t s, int k);
      loop = 0;
      for (int i = 0; i < k; i++) loop += s.a + s.b[2:5] + s.n;
    endfunction
    function int pass(input st_t s);
      return leaf(s) * 2 + s.n;
    endfunction
    function int packs(input up_t p, int k);
      packs = 0;
      for (int i = 0; i < k; i++) packs += p.e.d[9:6] * 16 + p.R[1].u[0:3];
    endfunction
    function int store(input st_t s);
      s.a = 8'd9;
      s.n = 100;
      return s.a + s.n;
    endfunction
  endclass
  worker w = new;
  st_t x;
  up_t y;
  initial begin
    s.a = 1; s.b = 8'h10; s.n = 1000;
    p.e = 16'h1122; p.R = 32'h33445566;
    x.a = 20; x.b = 8'h75; x.n = 3;
    y.e = 16'hA1B2; y.R = 32'hC3D4E5F6;
    $display("T leaf %0d loop %0d pass %0d", w.leaf(x), w.loop(x, 3), w.pass(x));
    $display("T packs %0d", w.packs(y, 2));
    $display("T store %0d", w.store(x));
    $display("T signals %0d %h %0d %h %h", s.a, s.b, s.n, p.e, p.R);
    $display("T actuals %0d %h %0d", x.a, x.b, x.n);
    $finish;
  end
endmodule
"#;
    let want = [
        "leaf 23 loop 90 pass 49",
        "packs 346",
        "store 109",
        "signals 1 10 1000 1122 33445566",
        "actuals 20 75 3",
    ];
    for (mode, env) in MODES {
        let (got, _) = run(&format!("frame_{mode}"), src, env);
        assert_eq!(got, want, "frame ({mode})");
    }
}
