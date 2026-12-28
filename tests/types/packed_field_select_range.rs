//! IEEE 1800-2023 §7.2.1, §7.4.1, §11.5.1: a bit-select or part-select of a
//! struct member takes its labels from the member's declared range. Compiled
//! code read a member reached through an element select (`a.R[1].d[2]` on
//! `logic [9:2] d`) as if it were declared `[N-1:0]`: `d[2]` read bit 2,
//! `d[9]` read x, and a `[0:7]` member read reversed. An index into a member
//! with two packed dimensions (`m[k]` on `logic [2:1][0:3] m`) selects an
//! element at that label. Bounds are read with the parameters of the scope
//! the type is written in (§23.10, §26.3). A select of a class property read
//! through a handle takes the range the class declares (§8.5). A select whose
//! range the declared types do not give keeps the interpreter. the reference simulator
//! prints the expected lines; it reads labels outside the declared range as
//! bits of the vector, where the LRM gives x (§11.5.1).

use std::process::Command;

/// Run `src` (top module `top`) and return the lines that start with `T `,
/// and what xezim wrote to stderr.
fn run(tag: &str, src: &str, env: &[(&str, &str)]) -> (Vec<String>, String) {
    let dir = std::env::temp_dir().join(format!("xezim_fieldrange_{tag}_{}", std::process::id()));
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

/// Each mode prints `want`.
fn check(tag: &str, src: &str, want: &[&str]) {
    for (mode, env) in MODES {
        let (got, _) = run(&format!("{tag}_{mode}"), src, env);
        assert_eq!(got, want, "{tag} ({mode})");
    }
}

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

/// Each mode prints `want`, and the two modes that compile methods report a
/// statement that keeps the interpreter for `reason` (interpreted methods
/// are never compiled).
fn check_method_bails(tag: &str, src: &str, want: &[&str], reason: &str) {
    for (mode, env) in MODES {
        let mut env = env.to_vec();
        env.extend([
            ("XEZIM_COMPILE_FAIL_STATS", "1"),
            ("XEZIM_FALLBACK_SITES", "1"),
        ]);
        let (got, err) = run(&format!("{tag}_{mode}"), src, &env);
        assert_eq!(got, want, "{tag} ({mode})");
        if mode != "interp" {
            assert!(err.contains(reason), "{tag} ({mode}): no {reason}\n{err}");
        }
    }
}

/// Each mode prints `want`, and no statement keeps the interpreter for
/// any of `reasons`.
fn check_compiles(tag: &str, src: &str, want: &[&str], reasons: &[&str]) {
    for (mode, env) in MODES {
        let mut env = env.to_vec();
        env.extend([
            ("XEZIM_COMPILE_FAIL_STATS", "1"),
            ("XEZIM_FALLBACK_SITES", "1"),
        ]);
        let (got, err) = run(&format!("{tag}_{mode}"), src, &env);
        assert_eq!(got, want, "{tag} ({mode})");
        for reason in reasons {
            assert!(!err.contains(reason), "{tag} ({mode}): {reason}\n{err}");
        }
    }
}

/// Bits, run-time labels, part-selects, labels outside the range, and the
/// contexts that compile such a read: a continuous assignment, a condition,
/// a concatenation and an edge block. The members are `[9:2]`, `[0:7]`, a
/// signed `[9:2]`, a nested struct's `[4:1]` and `[0:2]`, and a
/// `[2:1][0:3]` array, of the elements of a packed array of structs, and of
/// a struct in an unpacked array.
#[test]
fn element_select_member_ranges() {
    let src = r#"
typedef struct packed { logic [4:1] f; logic [0:2] g; } n_t;
typedef struct packed {
  logic [9:2] d; logic [0:7] u; logic signed [9:2] sd; logic [2:1][0:3] m; n_t n; logic [7:0] z;
} el_t;
typedef struct packed { el_t [1:0] R; logic [5:3] t; } one_t;
module top;
  one_t a; one_t oa [3]; int k, j; logic clk = 0;
  // single bits, constant index
  logic b0, b1, b2, b3, b4, b5, b6, b7, b8, b9;
  assign b0 = a.R[1].d[2];
  assign b1 = a.R[1].d[9];
  assign b2 = a.R[0].u[0];
  assign b3 = a.R[0].u[7];
  assign b4 = a.R[1].sd[3];
  assign b5 = a.R[1].n.f[1];
  assign b6 = a.R[0].n.g[2];
  assign b7 = a.R[1].m[2][0];
  assign b8 = a.R[0].m[1][3];
  assign b9 = oa[2].R[1].u[6];
  // run-time element and bit indices
  logic r0, r1, r2, r3, r4;
  assign r0 = a.R[k].d[2];
  assign r1 = a.R[1].d[j];
  assign r2 = a.R[k].u[j - 2];
  assign r3 = oa[1].R[k].d[j];
  assign r4 = a.R[k].m[1][j % 4];
  // part-selects
  logic [2:0] p0, p1, p4; logic [3:0] p2; logic [1:0] p3, p5;
  assign p0 = a.R[1].d[5:3];
  assign p1 = a.R[0].u[2:4];
  assign p2 = a.R[1].d[3 +: 4];
  assign p3 = a.R[0].u[j - 2 -: 2];
  assign p4 = oa[2].R[k].d[9 -: 3];
  assign p5 = a.R[1].n.g[1:2];
  // labels outside the declared range read x
  logic o0, o1, o2; logic [1:0] o3;
  assign o0 = a.R[1].d[1];
  assign o1 = a.R[0].u[8];
  assign o2 = a.R[1].d[j + 8];
  assign o3 = a.R[1].d[10:9];
  // other contexts
  logic [7:0] c1, c2, c3; logic [3:0] q;
  always_comb begin c1 = 0; if (k < 2) c1 = {7'd0, a.R[1].d[2]}; end
  always_comb c2 = {{5{1'b0}}, a.R[0].u[0], a.R[1].u[1:2]};
  always_comb c3 = a.R[1].d[3] ? 8'h5a : 8'hee;
  always_ff @(posedge clk) q <= {a.R[1].d[2], a.R[0].u[0], a.R[k].d[9 -: 2]};
  initial begin
    a = 'h3a51_c60f_97e4_1d3c_5a96_e1f0_7b28_c3d4_96a5_1e2f_3c4b_5a69_7;
    for (int i = 0; i < 3; i++) oa[i] = a ^ {i[3:0], 2'b0, a[$bits(a)-1:6]};
    k = 1; j = 4;
    for (int n = 0; n < 3; n++) begin
      #1 clk = 1; #1;
      $display("T %0d b=%b%b%b%b%b%b%b%b%b%b r=%b%b%b%b%b p=%b %b %b %b %b %b o=%b%b%b%b c=%h %h %h q=%b",
               n, b0, b1, b2, b3, b4, b5, b6, b7, b8, b9, r0, r1, r2, r3, r4, p0, p1, p2, p3, p4, p5,
               o0, o1, o2, o3, c1, c2, c3, q);
      clk = 0; a = {a[$bits(a)-12:0], a[$bits(a)-1:$bits(a)-11]};
      for (int i = 0; i < 3; i++) oa[i] = {oa[i][$bits(a)-6:0], oa[i][$bits(a)-1:$bits(a)-5]};
      k = 1 - k; j = (j == 4) ? 7 : 6;
    end
  end
endmodule
"#;
    check(
        "ranges",
        src,
        &[
            "0 b=1110110111 r=10000 p=100 111 1100 01 111 10 o=xxxx1 c=01 06 ee q=1111",
            "1 b=0011001110 r=11011 p=000 001 1000 10 001 11 o=xxxx0 c=00 07 ee q=0111",
            "2 b=1100110011 r=10100 p=100 011 0100 11 100 11 o=xxxx1 c=01 01 ee q=1010",
        ],
    );
}

/// A member read as an expression port actual, which the parent compiles
/// under the writer's absolute (`$root`-marked) name, and by an assignment
/// in the same module (the reduced form of the random check that found the
/// bug).
#[test]
fn port_actual_and_local_reads_agree() {
    let src = r#"
typedef struct packed { logic [2:0] h; struct packed { logic [4:1] a; struct packed { logic [7:0] v; logic signed [9:2] d; logic [0:7] u; logic e; logic [7:0] z; } [3:2] q; } [1:0] R; logic t; } s_t;
module rd1(input logic i, output logic y); assign y = i; endmodule
module rd3(input logic [2:0] i, output logic [2:0] y); assign y = i; endmodule
module mid(input logic [255:0] x);
  s_t s; assign s = x;
  logic [7:0] p, l; logic [2:0] p3, l3;
  rd1 r0(s.R[0].q[3].d[2], p[0]);  assign l[0] = s.R[0].q[3].d[2];
  rd1 r1(s.R[0].q[3].d[9], p[1]);  assign l[1] = s.R[0].q[3].d[9];
  rd1 r2(s.R[1].q[2].u[0], p[2]);  assign l[2] = s.R[1].q[2].u[0];
  rd1 r3(s.R[1].q[3].u[7], p[3]);  assign l[3] = s.R[1].q[3].u[7];
  rd1 r4(s.R[0].q[2].d[5], p[4]);  assign l[4] = s.R[0].q[2].d[5];
  rd1 r5(s.R[1].a[1], p[5]);       assign l[5] = s.R[1].a[1];
  rd1 r6(s.R[0].q[2].z[5], p[6]);  assign l[6] = s.R[0].q[2].z[5];
  rd1 r7(s.h[1], p[7]);            assign l[7] = s.h[1];
  rd3 e0(s.R[1].q[3].u[2:4], p3);  assign l3 = s.R[1].q[3].u[2:4];
endmodule
module top; logic [255:0] x; mid m(x);
 initial begin
   x = 256'h0123456789abcdef_fedcba9876543210_5a5af00f3cc3a55a_9e3779b97f4a7c15;
   for (int n = 0; n < 4; n++) begin
     #1 $display("T %0d port=%b %b local=%b %b", n, m.p, m.p3, m.l, m.l3);
     x = {x[232:0], x[255:233]};
   end
 end
endmodule
"#;
    check(
        "ports",
        src,
        &[
            "0 port=00101110 101 local=00101110 101",
            "1 port=00001011 001 local=00001011 001",
            "2 port=11101010 101 local=11101010 101",
            "3 port=01111011 110 local=01111011 110",
        ],
    );
}

/// Reads in a function of a struct formal, of a module variable and of a
/// local copy, and in a class method of a property.
#[test]
fn subroutine_member_reads() {
    let src = r#"
typedef struct packed { logic [9:2] d; logic [0:7] u; logic [2:1][0:3] m; logic [7:0] z; } el_t;
typedef struct packed { el_t [1:0] R; logic [5:3] t; } one_t;
class C;
  one_t v;
  function logic [5:0] get(int i);
    return {v.R[1].d[2], v.R[0].u[0], v.R[i].d[9], v.R[1].m[2][1], v.R[i].u[1:2]};
  endfunction
endclass
module top;
  one_t a; int k; C o;
  function automatic logic [5:0] ff(one_t x, int i);
    return {x.R[1].d[2], x.R[0].u[0], x.R[i].d[9], x.R[1].m[2][1], x.R[i].u[1:2]};
  endfunction
  function automatic logic [5:0] fm(int i);
    return {a.R[1].d[2], a.R[0].u[0], a.R[i].d[9], a.R[1].m[2][1], a.R[i].u[1:2]};
  endfunction
  function automatic logic [5:0] fl(int i);
    one_t y;
    y = a;
    return {y.R[1].d[2], y.R[0].u[0], y.R[i].d[9], y.R[1].m[2][1], y.R[i].u[1:2]};
  endfunction
  logic [5:0] rf, rm, rl, rc;
  always_comb begin rf = ff(a, k); rm = fm(k); rl = fl(k); end
  initial begin
    o = new;
    a = 'h1d3c_5a96_e1f0_7b28_c3d4_96a5_1;
    k = 1;
    for (int n = 0; n < 3; n++) begin
      o.v = a; rc = o.get(k);
      #1 $display("T %0d f=%b m=%b l=%b c=%b", n, rf, rm, rl, rc);
      a = {a[$bits(a)-8:0], a[$bits(a)-1:$bits(a)-7]}; k = 1 - k;
    end
  end
endmodule
"#;
    check(
        "subs",
        src,
        &[
            "0 f=111111 m=111111 l=111111 c=111111",
            "1 f=011000 m=011000 l=011000 c=011000",
            "2 f=100100 m=100100 l=100100 c=100100",
        ],
    );
}

/// §13.4: a function's local or formal names that variable, not a module
/// variable of the same name, so a select inside its member is placed by
/// the local's own type: a `[7:0]` local where the module variable is
/// `[9:2]`, the reverse, an unpacked array of structs, and formals of both
/// types, called from `always_comb` and from a continuous assignment. The
/// last column reads the module variables themselves.
#[test]
fn subroutine_locals_named_like_module_variables() {
    let src = r#"
package p; typedef struct packed { logic [9:2] d; logic [7:0] z; } s_t; typedef struct packed { s_t [1:0] R; logic [2:0] k; } o_t; endpackage
package q; typedef struct packed { logic [7:0] d; logic [7:0] z; } s_t; typedef struct packed { s_t [1:0] R; logic [2:0] k; } o_t; endpackage
module sub(input logic [63:0] in, input logic x);
  p::o_t v; q::o_t w; p::s_t ia [2];
  assign v = in[34:0]; assign w = in[34:0];
  always_comb begin ia[0] = in[15:0]; ia[1] = in[31:16]; end
  // Locals and formals named like a module variable of another layout.
  function automatic logic [15:0] f_loc(logic i); q::o_t v; v = in[34:0]; return {v.R[i].d[5:3], v.R[1].d[4], v.R[0].d[2 +: 3], v.R[i].d[7]}; endfunction
  function automatic logic [15:0] f_rev(logic i); p::o_t w; w = in[34:0]; return {w.R[i].d[5:3], w.R[1].d[4], w.R[0].d[2 +: 3], w.R[i].d[9]}; endfunction
  function automatic logic [15:0] f_arr(logic i); q::s_t ia [2]; ia[0] = in[15:0]; ia[1] = in[31:16]; return {ia[i].d[5:3], ia[1].d[4], ia[0].d[2 +: 3]}; endfunction
  function automatic logic [15:0] f_formal(q::o_t v, p::o_t w); return {v.R[1].d[5:3], w.R[0].d[4], w.R[1].d[2 +: 3], v.R[0].d[0]}; endfunction
  logic [15:0] c1, c2, c3, c4, a1, a2, m1;
  always_comb c1 = f_loc(x);
  always_comb c2 = f_rev(x);
  always_comb c3 = f_arr(x);
  always_comb c4 = f_formal(in[34:0], in[34:0]);
  assign a1 = f_loc(x);
  assign a2 = f_rev(x);
  assign m1 = {v.R[x].d[5:3], w.R[1].d[4], ia[x].d[2 +: 3], ia[0].d[9]};
endmodule
module top;
  logic [63:0] in = 64'h9a5c_3e17_b2d4_6f81;
  logic x = 1;
  sub u(.*);
  initial for (int t = 0; t < 4; t++) begin
    #1 $display("T %0d %h %h %h %h %h %h %h", t, u.c1, u.c2, u.c3, u.c4, u.a1, u.a2, u.m1);
    in = in * 64'h5851f42d4c957f2d + 77;
    x = in[9];
  end
endmodule
"#;
    check(
        "shadow",
        src,
        &[
            "0 00d7 007b 006b 00dd 00d7 007b 0074",
            "1 00c9 0027 0036 0001 00c9 0027 0021",
            "2 008f 005b 0042 0099 008f 005b 004b",
            "3 00f6 00da 0043 00f9 00f6 00da 00de",
        ],
    );
}

/// §23.10, §26.3: a member's bounds name the parameters of the scope its type
/// is written in: a package typedef's (`logic [W+3:4] d` of `pk::e_t`), a
/// type parameter's in the child that receives it, and a typedef local to a
/// module instantiated with another `K`.
#[test]
fn bounds_read_in_the_declaring_scope() {
    let src = r#"
package pk;
  parameter int W = 6;
  typedef struct packed { logic [W+3:4] d; logic [0:W-1] u; } e_t;
endpackage
module sub #(parameter type T = logic, parameter int N = 2) (input T [N-1:0] x, output logic [7:0] o);
  assign o = {x[1].d[4], x[1].d[9], x[0].u[0], x[0].u[5], x[1].d[7:5], x[0].u[1]};
endmodule
module sub2 #(parameter int K = 3) (input logic [31:0] in, output logic [7:0] o);
  typedef struct packed { logic [K+1:2] f; logic [0:K] g; } l_t;
  l_t [1:0] q;
  assign q = in[2*(2*K+1)-1:0];
  assign o = {q[1].f[2], q[1].f[K+1], q[0].g[0], q[0].g[K], q[1].f[4:2], q[0].g[1]};
endmodule
module top;
  localparam int M = 3;
  pk::e_t [M-1:0] a;
  logic [31:0] in;
  logic [7:0] r0, r1, r2, r3;
  int k;
  assign a = {in, in[29:0] ^ 30'h2aaa_aaaa};
  assign r0 = {a[2].d[4], a[2].d[9], a[0].u[0], a[0].u[5], a[1].d[8:6], a[1].u[2]};
  always_comb begin
    r3 = 0;
    for (k = 0; k < M; k++) r3 = r3 ^ {a[k].d[k+4 +: 3], a[k].u[k], 4'(a[k].d[9 -: 4])};
  end
  sub #(.T(pk::e_t), .N(2)) s (.x(a[1:0]), .o(r1));
  sub2 #(.K(4)) s2 (.in(in), .o(r2));
  initial begin
    in = 32'h3a5c_71e2; #1 $display("T %h %h %h %h", r0, r1, r2, r3);
    in = 32'hc5a3_8e1d; #1 $display("T %h %h %h %h", r0, r1, r2, r3);
    in = 32'h0ff0_a5c3; #1 $display("T %h %h %h %h", r0, r1, r2, r3);
  end
endmodule
"#;
    check(
        "scopes",
        src,
        &["4f cc 82 6c", "b0 33 7d 93", "ba 36 14 da"],
    );
}

/// §23.10, §26.3: parameters spelt alike in other scopes (`AW`, `NUM`, a
/// struct parameter `pt`) lend their values to no member: the package's
/// typedefs see the package's, a module-local typedef the instance's, with
/// two instances of other values, in continuous assignments, loops,
/// functions, a task with an `inout` formal, and nonblocking stores.
#[test]
fn parameters_named_alike_elsewhere() {
    let src = r#"
package pk;
  parameter int AW = 5;
  parameter int NUM = 3;
  typedef struct packed { logic [2:0] tag; logic [4:0] rd; logic v; } cam_t;
  typedef struct packed { logic [AW-1:0] addr; logic [1:0] op; } mem_t;
  typedef struct packed { int NT; int W; } pt_t;
  typedef struct packed { logic [1:0] op; logic [AW-1:0] addr; } m2_t;
endpackage
module other;
  localparam int AW = 9;
  localparam int NUM = 6;
  localparam int NBM = 1;
  parameter pk::pt_t pt = pk::pt_t'{NT:1, W:8};
  logic [7:0] dummy = 0;
endmodule
module u #(parameter pk::pt_t pt = pk::pt_t'{NT:2, W:6}, parameter int SEED = 0, parameter int NB = 4)
  (input logic [31:0] in, input logic clk, input logic rst, output logic [31:0] o);
  import pk::*;
  localparam int NBM = NB - 1;
  typedef struct packed { logic [pt.W-1:0] d; logic [1:0] h; } tr_t;
  cam_t [NBM:0] cam;
  mem_t [NUM-1:0] mem;
  tr_t [pt.NT-1:0] tr;
  logic [127:0] wide;
  logic [2:0] r;
  int cnt;
  cam_t [NBM:0] cs;
  mem_t [NUM-1:0] ms, mt, tmpm;
  tr_t [pt.NT-1:0] ts;
  function automatic logic [7:0] fc(input cam_t [NBM:0] c, input int i);
    return {c[i].tag[1:0], c[i].rd[4:0], c[i].v};
  endfunction
  function automatic logic [3:0] fm(input mem_t [NUM-1:0] m, input int i);
    return {m[i].addr[AW-1 -: 2], m[i].op};
  endfunction
  function automatic logic [3:0] ft(input tr_t [pt.NT-1:0] t, input int i);
    return {t[i].d[pt.W-1], t[i].d[0], t[i].h};
  endfunction
  function automatic logic [3:0] fq(input m2_t m);
    return {m.op, m.addr[AW-1], m.addr[0]};
  endfunction
  task automatic sq(inout m2_t m, input logic [1:0] v);
    m.op = v;
    m.addr[AW-1] = ~m.addr[AW-1];
  endtask
  m2_t q2, qs, tq;
  assign q2 = m2_t'(in[11:5]);
  always @(posedge clk) begin
    if (rst) qs <= '0;
    else begin
      tq = qs;
      sq(tq, in[1:0]);
      qs <= tq;
    end
  end
  task automatic st(inout mem_t [NUM-1:0] m, input int i, input logic [1:0] v);
    m[i].op[1:0] = v;
    m[i].addr[1] = ~m[i].addr[1];
  endtask
  assign wide = {in, ~in, in ^ 32'h5a5a_a5a5, in[15:0], in[31:16]} >> SEED;
  assign cam = wide[$bits(cam)-1:0];
  assign mem = wide[$bits(mem)+40-1:40];
  assign tr = wide[$bits(tr)+70-1:70];
  assign o[0] = cam[1].tag[2];
  assign o[3:1] = cam[NBM].rd[3:1];
  assign o[4] = mem[NUM-1].addr[AW-1];
  assign o[6:5] = mem[1].op;
  assign o[9:7] = tr[pt.NT-1].d[2:0];
  assign o[10] = tr[0].h[1];
  always_comb begin
    r = 0;
    for (int k = 0; k <= NBM; k++) r = r ^ {cam[k].tag[k % 3], cam[k].rd[k % 4 +: 2]};
    for (int k = 0; k < NUM; k++) r = r ^ {1'b0, mem[k].addr[k +: 2]};
    for (int k = 0; k < pt.NT; k++) r = r ^ {tr[k].d[k], tr[k].h};
  end
  assign o[13:11] = r;
  assign o[21:14] = fc(cam, 1);
  assign o[25:22] = fm(mem, NUM - 1);
  assign o[29:26] = ft(tr, pt.NT - 1);
  assign o[31:30] = fq(q2) [3:2] ^ fq(q2) [1:0] ^ qs[6:5] ^ {qs[4], qs[0]};
  always @(posedge clk) begin
    if (rst) begin
      cs <= '0; ms <= '0; ts <= '0; cnt <= 0;
    end else begin
      cnt <= cnt + 1;
      cs[cnt % (NBM + 1)].tag[1] <= in[cnt % 32];
      cs[0].rd[3:1] <= in[5:3] ^ 3'(cnt);
      cs[NBM].v <= ~cs[NBM].v;
      ms[NUM-1].addr[AW-1] <= in[7];
      ms[cnt % NUM].op[1:0] <= in[9:8];
      ts[pt.NT-1].d[1:0] <= in[11:10];
      ts[cnt % pt.NT].h[0] <= in[2];
    end
  end
  always @(posedge clk) begin
    if (rst) mt <= '0;
    else begin
      tmpm = mt;
      st(tmpm, cnt % NUM, in[13:12]);
      mt <= tmpm;
    end
  end
endmodule
module top;
  localparam int AW = 3, NUM = 2, NBM = 5;
  localparam pk::pt_t pt = pk::pt_t'{NT:4, W:3};
  logic clk = 0, rst = 1;
  logic [31:0] in = 0;
  logic [31:0] oa, ob;
  u #(.pt(pk::pt_t'{NT:3, W:4}), .SEED(1), .NB(2)) a (.in(in), .clk(clk), .rst(rst), .o(oa));
  u #(.SEED(2)) b (.in(in), .clk(clk), .rst(rst), .o(ob));
  other oth ();
  initial begin
    #1 clk = 1;
    #1 clk = 0;
    rst = 0;
    for (int i = 0; i < 6; i++) begin
      in = 32'h3a5c_71e2 * (i + 1) ^ (32'hc5a3_8e1d >> i);
      #1 clk = 1;
      #1 clk = 0;
      #1;
      $display("T %0d %h %h | %h %h %h %h | %h %h %h %h", i, oa, ob, a.cs, a.ms, a.ts, a.mt, b.cs, b.ms, b.ts, b.mt);
    end
  end
endmodule
"#;
    check(
        "alike",
        src,
        &[
            "0 42ffd83f 417fd84b | 0029c 100003 0c001 00000b | 00800009c 100003 0c01 00000b",
            "1 e8217662 fa10aebd | 10080 100003 04001 00050b | 000010080 100003 0401 00050b",
            "2 6019ee62 6a0ce872 | 10218 008003 04001 02c50b | 008010098 008003 0400 02c50b",
            "3 1eff04fe 09df8b6b | 10008 008002 04000 02c503 | 400010088 008002 0400 02c503",
            "4 57f2d1d4 4f595d79 | 10214 108082 00000 02c003 | 408010014 108082 0000 02c003",
            "5 bc05abab a0a2c347 | 10008 00c082 05000 00c003 | 400010008 00c082 0500 00c003",
        ],
    );
}

/// §7.4.1: a select below a member whose range the declared types do not
/// give here (an element of a three-dimensional unpacked array of structs)
/// keeps the interpreter rather than counting the labels from bit 0, in a
/// continuous assignment and in `always_comb`.
#[test]
fn unresolved_member_ranges_bail() {
    let src = r#"
typedef struct packed { logic [4:1] f; logic [0:2] g; } n_t;
typedef struct packed { logic [9:2] d; n_t [2:1] w; logic [3:0] z; } el_t;
typedef struct packed { el_t [1:0] R; logic [2:0] t; } one_t;
module top;
  one_t a; el_t m3 [2][2][2]; int k, j;
  logic b0, b1, b2; logic [2:0] p0;
  assign b0 = m3[1][0][1].d[3];
  assign b1 = m3[k][j][1].d[9];
  assign p0 = m3[k][1][j].d[4:2];
  always_comb b2 = m3[j][k][0].d[2];
  initial begin
    a = 'h3a51_c60f_97e4_1d3c_5a96;
    for (int i = 0; i < 2; i++) for (int q = 0; q < 2; q++) for (int r = 0; r < 2; r++)
      m3[i][q][r] = a.R[q] ^ {i[3:0], q[3:0], r[1:0], 16'h2a5a};
    k = 1; j = 0;
    for (int n = 0; n < 3; n++) begin
      #1 $display("T %0d %b%b%b %b", n, b0, b1, b2, p0);
      for (int i = 0; i < 2; i++) for (int q = 0; q < 2; q++) for (int r = 0; r < 2; r++)
        m3[i][q][r] = {m3[i][q][r][24:0], m3[i][q][r][25]};
      k = 1 - k; j = 1 - j;
    end
  end
endmodule
"#;
    check_bails(
        "unresolved",
        src,
        Some(&["0 010 110", "1 101 100", "2 110 000"]),
        "member_range_unknown",
    );
}

/// §7.4.1: a select below a member of an element of a two-dimensional
/// unpacked array of structs (`m2[k][j].d[9]`) takes its labels from the
/// member's declared range in compiled code, in a continuous assignment and
/// in `always_comb`.
#[test]
fn two_dimensional_root_member_ranges_compile() {
    let src = r#"
typedef struct packed { logic [4:1] f; logic [0:2] g; } n_t;
typedef struct packed { logic [9:2] d; n_t [2:1] w; logic [3:0] z; } el_t;
typedef struct packed { el_t [1:0] R; logic [2:0] t; } one_t;
module top;
  one_t a; el_t m2 [2][2]; int k, j;
  logic b0, b1, b2; logic [2:0] p0;
  assign b0 = m2[1][0].d[3];
  assign b1 = m2[k][j].d[9];
  assign p0 = m2[k][1].d[4:2];
  always_comb b2 = m2[j][k].d[2];
  initial begin
    a = 'h3a51_c60f_97e4_1d3c_5a96;
    for (int i = 0; i < 2; i++) for (int q = 0; q < 2; q++) m2[i][q] = a.R[q] ^ {i[3:0], q[3:0], 18'h2a5a5};
    k = 1; j = 0;
    for (int n = 0; n < 3; n++) begin
      #1 $display("T %0d %b%b%b %b", n, b0, b1, b2, p0);
      for (int i = 0; i < 2; i++) for (int q = 0; q < 2; q++) m2[i][q] = {m2[i][q][24:0], m2[i][q][25]};
      k = 1 - k; j = 1 - j;
    end
  end
endmodule
"#;
    for (mode, env) in MODES {
        let mut env = env.to_vec();
        env.extend([
            ("XEZIM_COMPILE_FAIL_STATS", "1"),
            ("XEZIM_FALLBACK_SITES", "1"),
        ]);
        let (got, err) = run(&format!("two_dim_{mode}"), src, &env);
        assert_eq!(
            got,
            ["0 010 110", "1 100 101", "2 010 010"],
            "two_dim ({mode})"
        );
        assert!(
            !err.contains("member_range_unknown"),
            "two_dim ({mode})\n{err}"
        );
    }
}

/// §13.4: a member select of a local whose declared type is not on file
/// (`var type(a) w`) keeps the interpreter; a design variable of the same
/// name never lends its type. The values are not checked: the interpreter
/// reads such a local as 0, a separate limit.
#[test]
fn local_of_unknown_type_bails() {
    let src = r#"
typedef struct packed { logic [9:2] d; logic [0:7] u; } el_t;
typedef struct packed { el_t [1:0] R; logic [2:0] t; } one_t;
module top;
  logic [34:0] in; int k; logic [3:0] o1; one_t a, w;
  assign a = in;
  assign w = ~in;
  function automatic logic [3:0] f1(int i);
    var type(a) w; w = a;
    return {w.R[i].d[3], w.R[1].u[0], w.R[0].d[9], w.R[i].u[7]};
  endfunction
  always_comb o1 = f1(k);
  initial begin
    k = 1;
    in = 35'h5_3a5c_71e2; #1 $display("T %b", o1);
    in = 35'h2_c5a3_8e1d; k = 0; #1 $display("T %b", o1);
  end
endmodule
"#;
    check_bails("localtype", src, Some(&["1011", "0101"]), "member_chain_local_type");
}

/// §13.4, §13.4.1: a function's return variable and a formal that omits its
/// type (`input s_t a, b`, which has the type before it) have declared types
/// that place their selects; the function stays inlined.
#[test]
fn return_variables_and_untyped_formals_place_selects() {
    let src = r#"
typedef struct packed { logic [9:2] d; logic [0:3] u; } el_t;
typedef struct packed { el_t [1:0] R; logic [3:0] e; } s_t;
typedef struct packed { logic [9:2] d; logic [0:3] u; } s9_t;
module top;
  logic [27:0] a, b; logic [11:0] y1; logic [11:0] y2;
  function automatic logic [11:0] f(input s_t a, b);
    return {a.R[0].d[5:2], b.R[1].d[9:6], b.R[0].u[1:3], b.e[0]};
  endfunction
  function automatic s9_t g(input logic [11:0] x);
    g = x;
    if (g.d[9:6] == 4'h3 || g.u[0]) g = ~x;
  endfunction
  always_comb y1 = f(a, b);
  always_comb y2 = g(a[11:0]);
  initial begin
    a = 28'h3a5_c71e; b = 28'hc5e_0f93;
    #1 $display("T %h %h", y1, y2);
    a = 28'h0f1_93ea; b = 28'h9e3_3a5c;
    #1 $display("T %h %h", y1, y2);
    a = 28'h6b2_e5d4; b = 28'h171_c0de;
    #1 $display("T %h %h", y1, y2);
  end
endmodule
"#;
    check_compiles(
        "retvar",
        src,
        &["7c3 8e1", "39a c15", "51a 5d4"],
        &["member_chain_local_type", "member_range_unknown"],
    );
}

/// §8.5, §7.4.1: a select of a class property read through a handle takes
/// the range the class declares: `[7:0]`, `[8:1]` (inherited) and `[0:7]`,
/// through a queue, a fixed array and an associative array of handles, and
/// `[W-1:0]` in a parameterized class, whose labels count from 0 in each
/// specialization. Methods compiled on the first call read `[8:1]` from
/// bit 0 before.
#[test]
fn class_property_ranges() {
    let src = r#"
class base;
  logic [8:1] odd;
endclass
class item extends base;
  logic [7:0] data; logic [0:7] rev;
  function new(logic [7:0] x); data = x; odd = ~x; rev = {x[3:0], x[7:4]}; endfunction
endclass
class pitem #(int W = 8);
  logic [W-1:0] data;
  function new(logic [W-1:0] x); data = x; endfunction
endclass
class box;
  item q [$]; item arr [3]; item aa [int]; pitem #(12) pq [$];
  function new();
    item t; pitem #(12) p;
    for (int i = 0; i < 3; i++) begin
      t = new(8'h3c + 8'(i * 77)); q.push_back(t);
      arr[i] = new(8'ha5 ^ 8'(i * 19));
      aa[i * 5] = new(8'h5a + 8'(i * 33));
      p = new(12'h9c3 + 12'(i * 301)); pq.push_back(p);
    end
  endfunction
  function int sum();
    int s = 0;
    for (int i = 0; i < q.size(); i++) s += q[i].data[7:0] + q[i].data[3];
    return s;
  endfunction
  function int odds();
    int s = 0;
    for (int i = 0; i < 3; i++) s += q[i].odd[8:5] + arr[i].odd[1] + aa[i * 5].odd[4:1];
    return s;
  endfunction
  function int revs();
    int s = 0;
    for (int i = 0; i < 3; i++) s += q[i].rev[0:3] + this.q[i].rev[7] + aa[i * 5].rev[1:2];
    return s;
  endfunction
  function int psum();
    int s = 0;
    for (int i = 0; i < pq.size(); i++) s += pq[i].data[11:8] + pq[i].data[0];
    return s;
  endfunction
  function logic [5:0] bits();
    return {q[0].data[7], q[1].odd[1], arr[2].odd[8], this.q[2].data[0], q[1].rev[0], aa[10].odd[8]};
  endfunction
endclass
module top;
  box b;
  initial begin
    b = new;
    $display("T %0d %0d %0d %0d %b", b.sum(), b.odds(), b.revs(), b.psum(), b.bits());
    b.q[1].odd = 8'h81; b.arr[2].odd = 8'h7f; b.q[1].rev = 8'h80; b.aa[10].odd = 8'h80; b.q[0].data = 8'h80;
    $display("T %0d %0d %0d %0d %b", b.sum(), b.odds(), b.revs(), b.psum(), b.bits());
  end
endmodule
"#;
    check_compiles(
        "classprop",
        src,
        &["413 34 33 33 000010", "480 33 32 33 110011"],
        &["member_range_unknown"],
    );
}

/// §8.5, §7.4.1: a property whose range the class declares with a
/// parameter and not from 0 (`logic [W:1] up`) cannot be placed here, so the
/// select keeps the interpreter.
#[test]
fn unresolved_class_property_ranges_bail() {
    let src = r#"
class pitem #(int W = 8);
  logic [W:1] up; logic [W-1:0] data;
  function new(logic [W-1:0] x); up = x; data = x; endfunction
endclass
class box;
  pitem #(12) pq [$];
  function new();
    pitem #(12) p;
    for (int i = 0; i < 3; i++) begin p = new(12'h9c3 + 12'(i * 301)); pq.push_back(p); end
  endfunction
  function int usum();
    int s = 0;
    for (int i = 0; i < pq.size(); i++) s += pq[i].up[12:9] + pq[i].up[1];
    return s;
  endfunction
endclass
module top;
  box b;
  initial begin
    b = new;
    $display("T %0d", b.usum());
    b.pq[1].up = 12'h801;
    $display("T %0d", b.usum());
  end
endmodule
"#;
    check_method_bails("classpropbail", src, &["33", "32"], "member_range_unknown");
}

/// Core #718, §6.6.7 and §7.4. Preserve both integral and real elements.
#[test]
fn fixed_array_nettype_whole_array_driver() {
    super::check_output::check(
        r#"
typedef real samples[5];
nettype samples real_net;
module top;
  typedef logic [3:0] row[2];
  nettype row nt;
  nt w;
  real_net r;
  assign w = '{4'h3,4'h5};
  assign r = '{1.5,0.0,0.0,0.0,2.5};
  initial #1 $display("row=%h %h real=%0.1f %0.1f", w[0], w[1], r[0], r[4]);
endmodule
"#,
        &["row=3 5 real=1.5 2.5"],
    );
}
