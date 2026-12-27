//! Declaration, selection and scheduling checks.
fn output(source: &str) -> String {
    xezim::simulate(source, 1000)
        .unwrap()
        .output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn body_parameter() {
    let text = output(
        r#"module top;
  parameter int P = 1;
  defparam P = 5;
  wire [P-1:0] w;
  initial #1 $display("P=%0d bits=%0d", P, $bits(w));
endmodule
"#,
    );
    assert!(text.contains("P=5 bits=5"), "{text}");
}

#[test]
fn generated_parameter() {
    let text = output(
        r#"module leaf #(int P = 1) (); initial #1 $display("%m P=%0d", P); endmodule
module top;
  parameter EN = 0;
  if (EN) begin : g leaf u(); end
  defparam EN = 1;
  defparam g.u.P = 7;
endmodule
"#,
    );
    assert!(text.contains("top.g.u P=7"), "{text}");
}

#[test]
fn expression_bits() {
    let text = output(
        r#"module top;
  real r = 1.5;
  logic [3:0] v = 4'h5;
  logic [127:0] wide = 128'h0123_4567_89ab_cdef_fedc_ba98_7654_3210;
  logic n = 1;
  localparam int A = $bits(r), B = $bits(r + v), C = $bits(n ? r : wide);
  initial begin
    $display("constant  %0d %0d %0d", A, B, C);
    $display("run time  %0d %0d %0d", $bits(r), $bits(r + v), $bits(n ? r : wide));
    $display("%h", wide[0 +: $bits(r)]);
  end
endmodule
"#,
    );
    assert!(
        text.contains("constant  64 64 128\nrun time  64 64 128\nfedcba9876543210"),
        "{text}"
    );
}

#[test]
fn concat_bound() {
    let text = output(
        r#"module top;
  logic [63:0] src = 64'hfedc_ba98_7654_3210;
  logic [7:0] v = 0;
  initial begin
    $display("%h", src[$clog2(16) : 0]);
    $display("%h", src[{1'b0, 3'd4} : 0]);
    $display("%h", src[{1'b0, $clog2(16)} : 0]);
    $display("%h", src[4 +: {1'b0, $bits(v)}]);
  end
endmodule
"#,
    );
    assert!(text.contains("10\n10\n10\n21"), "{text}");
}

#[test]
fn missing_parameter() {
    let error = xezim::simulate(
        r#"module top; parameter int P = 1; defparam top.missing = 5; endmodule
"#,
        1000,
    )
    .err()
    .expect("expected elaboration error")
    .to_string();
    assert!(error.contains("not an overridable"), "{error}");
}

#[test]
fn stationary_step() {
    let error = xezim::simulate(
        r#"module leaf; initial #1 $display("%m"); endmodule
module top;
  genvar i;
  for (i = 0; i < 2; i = i) begin : g leaf u(); end
endmodule
"#,
        1000,
    )
    .err()
    .expect("expected elaboration error")
    .to_string();
    assert!(error.contains("repeats the value"), "{error}");
}

#[test]
fn implicit_generate_label() {
    let error = xezim::simulate(
        r#"module leaf #(int P = 1) (); initial #1 $display("%m P=%0d", P); endmodule
module top;
  for (genvar i = 0; i < 2; i++) leaf u();
  defparam genblk1[0].u.P = 9;
endmodule
"#,
        1000,
    )
    .err()
    .expect("expected elaboration error")
    .to_string();
    assert!(error.contains("implicit name"), "{error}");
}

#[test]
fn kill_type_mask() {
    let text = output(
        r#"module top;
  logic go = 0; int y;
  always @(posedge go) begin unique if (go) y = 1; else if (go) y = 2; end
  always @(posedge go) #0 $assertcontrol(5, 96);
  initial begin #1 go = 1; #1 $display("done"); $finish; end
endmodule
"#,
    );
    assert_eq!(text.matches("unique violation").count(), 0, "{text}");
}

#[test]
fn kill_instance() {
    let temp = std::env::temp_dir().join(format!("xezim-qualifiers-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    let write = |name: &str, text: &str| std::fs::write(temp.join(name), text).unwrap();
    let run = |files: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
            .current_dir(&temp)
            .args(["--no-cache", "--simulate", "-s", "top"])
            .args(files)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_string()
            + &String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{text}");
        text
    };
    write(
        "child.sv",
        r#"module child(input logic go);
  int y;
  always @(posedge go) begin unique if (go) y = 1; else if (go) y = 2; end
endmodule
module top;
  logic go = 0; child u1(go); child u2(go);
  always @(posedge go) #0 $assertcontrol(5, 32, 7, 0, u1);
  initial begin #1 go = 1; #1 $finish; end
endmodule
"#,
    );
    let text = run(&["child.sv"]);
    assert_eq!(text.matches("unique violation").count(), 1, "{text}");
    write(
        "sub.sv",
        r#"module sub (input logic [1:0] s, output logic y);
  always_comb begin
    y = 0;
    unique case (s)
      2'd0: y = 1;
      2'd1: y = 0;
    endcase
  end
endmodule
"#,
    );
    write(
        "top.sv",
        r#"module top;
  logic [1:0] s = 0;
  logic y;
  sub u (.s, .y);
  initial begin
    #1 s = 2;
    #1 $display("y %b", y);
    $finish;
  end
endmodule
// Padding, so that this file is also long enough to hold the offset of the
// statement in sub.sv.
"#,
    );
    let text = run(&["sub.sv", "top.sv"]);
    assert!(text.contains("sub.sv:4:"), "{text}");
    std::fs::remove_dir_all(temp).unwrap();
}

#[test]
fn process_random_stability() {
    let extra = r#"module top;
  int a, b, c, d;
  initial begin
    void'($urandom);
    a = $urandom;
  end
  initial b = $urandom;
  initial begin
    fork
      c = $urandom;
      d = $urandom;
    join
  end
  initial #1 $display("%h %h %h %h", a, b, c, d);
endmodule
"#;
    let baseline = output(&extra.replace("void'($urandom);", ""));
    let changed = output(extra);
    let base: Vec<_> = baseline.split_whitespace().collect();
    let alt: Vec<_> = changed.split_whitespace().collect();
    assert_eq!(base.len(), 4);
    assert_ne!(base[0], alt[0]);
    assert_eq!(base[1..], alt[1..]);
}

#[test]
fn signed_casez() {
    let text = output(
        r#"module top;
  logic signed [1:0] s = 2'b01;
  logic [7:0] y, z;
  always_comb casez (s) 3'sb011: y = 1; default: y = 4; endcase
  always_comb case (s) 3'sb011: z = 1; default: z = 4; endcase
  initial begin
    #1 s = 2'b11;
    #1 $display("casez %0d case %0d", y, z);
    $finish;
  end
endmodule
"#,
    );
    assert!(text.contains("casez 4 case 4"), "{text}");
}

#[test]
fn unknown_member_carry() {
    let text = output(
        r#"module top;
  typedef struct packed {logic [4:0] f; logic g;} t;
  t a [0:1];
  t [1:0] v;
  t p;
  logic [4:0] s;
  logic [3:0] y0, y1, y2, y3;
  always_comb y0 = a[1].f + 1;
  always_comb y1 = v[1].f + 1;
  always_comb y2 = p.f + 1;
  always_comb y3 = s + 1;
  initial begin
    a[1].f = 5'bx0001; v[1].f = 5'bx0001; p.f = 5'bx0001; s = 5'bx0001;
    #1 $display("%b %b %b %b", y0, y1, y2, y3);
    $finish;
  end
endmodule
"#,
    );
    assert!(text.contains("xxxx xxxx xxxx xxxx"), "{text}");
}

#[test]
fn matrix_element_sign() {
    let text = output(
        r#"module top;
  logic [7:0] u [4][4];
  logic signed [7:0] s [4][4];
  logic signed [31:0] b = -7;
  int i = 1, j = 2;
  logic [63:0] sum, shifted, picked, pick_bit, pick_const;
  always_comb begin
    sum = u[i][j] + b;
    shifted = (u[i][2] >>> 2) + b;
    picked = i == 1 ? b : u[i][j];
    pick_bit = s[i][j][7] + b;
    pick_const = s[1][2][7] + b;
  end
  initial begin
    foreach (u[x, y]) begin
      u[x][y] = 100;
      s[x][y] = -100;
    end
    #1 $display("%h %h %h %h %h", sum, shifted, picked, pick_bit, pick_const);
  end
endmodule
"#,
    );
    assert!(
        text.contains(
            "000000010000005d 0000000100000012 00000000fffffff9 00000000fffffffa 00000000fffffffa"
        ),
        "{text}"
    );
}

#[test]
fn signed_typedef() {
    let text = output(
        r#"typedef logic signed [3:0] nib_t;
module top;
  nib_t [1:0] p, a [3], b [3][3];
  int i = 1, j = 2;
  logic signed [7:0] plain, one, two;
  always_comb plain = p[1];
  always_comb one = a[i][1];
  always_comb two = b[i][j][1];
  initial begin
    p = 8'hf3;
    foreach (a[x]) a[x] = 8'hf3;
    foreach (b[x, y]) b[x][y] = 8'hf3;
    #1 $display("%0d %0d %0d", plain, one, two);
  end
endmodule
"#,
    );
    assert!(text.contains("-1 -1 -1"), "{text}");
}

#[test]
fn undriven_lanes() {
    let text = output(
        r#"module top;
  wire [2:0] w;
  initial begin
    #1 $deposit(w, 3'b100);
    #1 $display("after deposit   %b", w);
    force w[1] = 1;
    force w[0] = 1;
    #1 $display("after forces    %b", w);
    release w[0];
    #1 $display("after release 0 %b", w);
    release w[1];
    #1 $display("after release 1 %b", w);
    $finish;
  end
endmodule
"#,
    );
    assert!(
        text.contains("after forces    111\nafter release 0 11z\nafter release 1 1zz"),
        "{text}"
    );
}

#[test]
fn clip_member() {
    let text = output(
        r#"module top;
  typedef struct packed { logic [11:0] wd; logic [3:0] t; } t_t;
  class c_t; logic [11:0] wd; endclass
  t_t s; c_t o = new;
  logic [11:0] v;  // the same store to a plain vector
  logic signed [3:0] n = 4'sb1010;
  int k;
  initial begin
    k = 6;  {s, v, o.wd} = '0;
    s.wd[k +: 8] = n;      v[k +: 8] = n;      o.wd[k +: 8] = n;
    $display("1: %h %h %h", s.wd, v, o.wd);
    k = -2; {s, v, o.wd} = '0;
    s.wd[k +: 8] = 8'hfa;  v[k +: 8] = 8'hfa;  o.wd[k +: 8] = 8'hfa;
    $display("2: %h %h %h", s.wd, v, o.wd);
    k = -9; s = '1; v = '1; o.wd = '1;
    s.wd[k +: 8] = 8'h00;  v[k +: 8] = 8'h00;  o.wd[k +: 8] = 8'h00;
    $display("3: %h %h %h", s.wd, v, o.wd);
  end
endmodule
"#,
    );
    assert!(
        text.contains("1: e80 e80 e80\n2: 03e 03e 03e\n3: fff fff fff"),
        "{text}"
    );
}

#[test]
fn ascending_task_signal() {
    let text = output(
        r#"module n; logic [0:15] z = 16'h1234; endmodule
module top;
  n u();
  function automatic logic [3:0] f(); return u.z[4:7]; endfunction
  task st; u.z[4:7] = 4'hd; endtask
  initial begin
    #1 $display("function %h initial %h", f(), u.z[4:7]);
    st;
    #1 $display("store %h", u.z);
    $finish;
  end
endmodule
"#,
    );
    assert!(text.contains("function 2 initial 2\nstore 1d34"), "{text}");
}

#[test]
fn task_partial_force() {
    let text = output(
        r#"module bank(input logic [7:0] d);
  wire [7:0] w = d;
endmodule

module top;
  logic [7:0] d = 8'h08;
  bank u(d);
  task set;
    force u.w[5] = 1'b1;
  endtask
  initial begin
    #1 set();
    #1 $display("%b", u.w);
    d = 8'h13;
    #1 $display("%b", u.w);
  end
endmodule
"#,
    );
    assert!(text.contains("00101000\n00110011"), "{text}");
}

#[test]
fn force_port_member() {
    let text = output(
        r#"typedef struct packed { logic [3:0] x, y; } s_t;
module m(input s_t d); endmodule
module top;
  s_t s = 8'h22, s2 = 8'h22;
  m u(s);
  m u2(s2);
  initial begin
    #1 force u.d.x = 4'ha;
    force u2.d[7:4] = 4'ha;
    #1 $display("member: s=%h d=%h", s, u.d);
    $display("range:  s=%h d=%h", s2, u2.d);
  end
endmodule
"#,
    );
    assert!(
        text.contains("member: s=22 d=a2\nrange:  s=22 d=a2"),
        "{text}"
    );
}

#[test]
fn force_selected_port() {
    let text = output(
        r#"module leaf(input i, output o); assign o = ~i; endmodule
module mid(input [1:0] p, output [1:0] o);
  leaf l0(.i(p[0]), .o(o[0]));
  leaf l1(.i(p[1]), .o(o[1]));
endmodule
module top;
  logic [1:0] v = 0; wire [1:0] n, o, q, r; assign n = v;
  mid a(.p(v), .o(o));
  mid b(.p(v), .o(q));
  mid c(.p(n), .o(r));
  initial begin
    force a.l0.i = 1'b1;
    force b.l0.i = 1'b1;
    force c.l0.i = 1'b1;
    #1 $display("a=%b b=%b c=%b", o, q, r);
    if (v[1]) force b.p[1] = 1'b1;
  end
endmodule
"#,
    );
    assert!(text.contains("a=10 b=10 c=10"), "{text}");
}

#[test]
fn pathpulse_selected_terminals() {
    let text = output(
        r#"module m(input [1:0] a, output [1:0] q);
  assign q = a;
  specify
    (a[0] => q[0]) = 5;
    (a[1] => q[1]) = 5;
    specparam PATHPULSE$a[0]$q[0] = (2, 4);
  endspecify
initial $display("ok"); endmodule
"#,
    );
    assert!(text.contains("ok"), "{text}");
}

#[test]
fn packed_array_port_dependencies() {
    let path = std::env::temp_dir().join(format!("xezim-array-port-{}.sv", std::process::id()));
    std::fs::write(&path, r#"module rd #(parameter N = 1) (input logic [7:0] mem [0:N-1], input logic [16:0] ix, output logic [7:0] q);
  assign q = mem[ix];
endmodule
module top;
  parameter N = 1001;
  logic [7:0] mem [0:N-1];
  logic [16:0] ix = 5;
  wire [7:0] q;
  logic e = 0;
  wire s = ~e;
  initial mem[5] = 7;
  rd #(.N(N)) u (.mem(mem), .ix(ix), .q(q));
  initial begin
    repeat (40) begin #1 e = ~e; end
    #1 $display("T %b %0d", s, q);
    $finish;
  end
endmodule
"#).unwrap();
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .env("XEZIM_PACKED_MEM_MIN_CELLS", "1000")
        .args(["--profile", "-s", "top", "--no-cache"])
        .arg(&path)
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    let text = String::from_utf8_lossy(&result.stdout).to_string()
        + &String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success() && text.contains("T 1 7") && text.contains("unresolved_entries=0/"),
        "{text}"
    );
}

#[test]
fn shadowed_array() {
    let text = output(
        r#"module top;
  function automatic logic [7:0] f(input logic [7:0] a);
    logic [7:0] q;
    q = a;
    begin
      logic [7:0] q [2];
      q[0] = 0;
      q[1] = 8'h42;
      $display("inner %h %h", q[0], q[1]);
    end
    return q;
  endfunction
  initial $display("outer %h", f(8'ha5));
endmodule
"#,
    );
    assert!(text.contains("inner 00 42\nouter a5"), "{text}");
}

#[test]
fn type_parameter_scope() {
    let text = output(
        r#"module top;
  typedef byte T;
  class box #(type T = int);
    T v;
    function T named(); named = v; endfunction
    function T local_var(); T y; y = v; return y; endfunction
    function longint formal(T x); return x; endfunction
    function int size(); return $bits(T); endfunction
  endclass
  box #(longint) b;
  initial begin
    b = new; b.v = 64'h1234_5678_9abc_def0;
    $display("property %h named %h local %h formal %h bits %0d",
             b.v, b.named(), b.local_var(), b.formal(b.v), b.size());
  end
endmodule
"#,
    );
    assert!(text.contains("property 123456789abcdef0 named 123456789abcdef0 local 123456789abcdef0 formal 123456789abcdef0 bits 64"), "{text}");
}

#[test]
fn type_parameter_string() {
    let text = output(
        r#"package p; typedef byte T; endpackage
class box #(type T = int);
  function T local_var(T x); T y; y = x; return y; endfunction
endclass
module top;
  box #(longint) b = new;
  box #(string) s = new;
  initial #1 $display("R %h %s", b.local_var(64'h1234_5678_9abc_def0), s.local_var("word"));
endmodule
"#,
    );
    assert!(text.contains("R 123456789abcdef0 word"), "{text}");
}

#[test]
fn enum_receivers() {
    let text = output(
        r#"class c;
  typedef enum {LOW=3, HIGH=7} t_t;
  enum {A=5, B} e;
  c q[$];
  function int f(c x); return x.HIGH; endfunction
  function int g(); return this.HIGH; endfunction
endclass
module top;
  c o;
  initial begin
    o = new; o.q.push_back(o);
    $display("o.HIGH=%0d o.B=%0d", o.HIGH, o.B);
    $display("o.q[0].HIGH=%0d f=%0d g=%0d", o.q[0].HIGH, o.f(o), o.g());
    o.e = o.B;
    $display("e=%0d", o.e);
  end
endmodule
"#,
    );
    assert!(
        text.contains("o.HIGH=7 o.B=6\no.q[0].HIGH=7 f=7 g=7\ne=6"),
        "{text}"
    );
}

#[test]
fn packed_member_driver() {
    let text = output(
        r#"typedef struct packed { logic [0:3][3:0] p; } st;
module top;
  st b, c;
  assign b.p[1][3:2] = 2'b11;
  initial begin
    c.p[1][3:2] = 2'b11;
    #1 $display("assign %b  procedural %b", b.p[1][3:2], c.p[1][3:2]);
    $finish;
  end
endmodule
"#,
    );
    assert!(text.contains("assign 11  procedural 11"), "{text}");
}

#[test]
fn ascending_array_port() {
    let text = output(
        r#"module sub; logic [0:7] x; endmodule
module buf1 (input a, output z);
  assign z = a;
endmodule
module top;
  sub q ();
  sub qa [2] ();
  wire a = 1'b1;
  buf1 u0 (.a(a), .z(q.x[1]));
  buf1 u1 (.a(a), .z(qa[1].x[1]));
  assign qa[0].x[1] = a;
  initial begin
    #1 $display("%b %b %b", q.x, qa[1].x, qa[0].x);
    $finish;
  end
endmodule
"#,
    );
    assert!(text.contains("x1xxxxxx x1xxxxxx x1xxxxxx"), "{text}");
}

#[test]
fn generate_force_index() {
    let text = output(
        r#"typedef struct packed { logic we; logic [7:0] nx; } s_t;
typedef struct packed { s_t [1:0] M; } in_t;

module dut;
  in_t a;
  assign a = {9'h0aa, 9'h0bb};
endmodule

module top;
  dut u();
  for (genvar i = 0; i < 2; i++) begin : g
    initial #1 force top.u.a.M[i].nx = 8'h5a;
  end
  initial #2 $display("a=%h", u.a);
endmodule
"#,
    );
    assert!(text.contains("a=0b45a"), "{text}");
}

#[test]
fn specialized_base_alias() {
    let text = output(
        r#"class outer #(int W = 6);
  class base;
    logic [W-1:0] x;
    function int store(int v); x = v; return int'(x); endfunction
  endclass
  class plain extends base; endclass
  class sized #(int A = 4) extends base; endclass
endclass

class flat_base #(int W = 6);
  logic [W-1:0] x;
  function int store(int v); x = v; return int'(x); endfunction
endclass
class flat_sized #(int A = 4) extends flat_base #(8); endclass

module top;
  typedef outer #(8) o8;
  o8::plain p;
  o8::sized #(5) s;
  flat_sized #(5) f;
  initial begin
    p = new; s = new; f = new;
    $display("store: plain %0d sized %0d flat %0d", p.store(300), s.store(300), f.store(300));
    $display("bits:  plain %0d sized %0d flat %0d", $bits(p.x), $bits(s.x), $bits(f.x));
  end
endmodule
"#,
    );
    assert!(
        text.contains("store: plain 44 sized 44 flat 44\nbits:  plain 8 sized 8 flat 8"),
        "{text}"
    );
}

#[test]
fn specialized_nested_alias() {
    let text = output(
        r#"class P #(int W = 4);
  class In #(int V = 2);
    logic [V-1:0] inner;
    logic [W-1:0] outer;
  endclass
endclass
module top;
  typedef P #(12)::In #(20) d_t;
  d_t d;
  initial begin
    d = new;
    d.inner = '1;
    d.outer = '1;
    $display("%0d %0d", $countones(d.inner), $countones(d.outer));
  end
endmodule
"#,
    );
    assert!(text.contains("20 12"), "{text}");
}

#[test]
fn type_operator_decl_and_match() {
    let text = output(
        r#"module top;
  localparam logic [7:0] P = '1; logic [7:0] v;
  var type(P) p; var type(v) w;
  initial begin
    $display("P %0d %0d", type(P) == type(logic [7:0]), type(P) == type(logic [3:0]));
    $display("v %0d %0d", type(v) == type(logic [7:0]), type(v) == type(logic [3:0]));
    $display("bits %0d %0d", $bits(p), $bits(w));
  end
endmodule
"#,
    );
    assert!(text.contains("P 1 0\nv 1 0\nbits 8 8"), "{text}");
}

#[test]
fn struct_array_member_read() {
    let text = output(
        r#"typedef struct { bit [1:0][7:0] pk [2]; bit [1:0][7:0] one; } s_t;
module tb;
  s_t v, f[2], q[$], aa[int];
  initial begin
    v.pk[1][0] = 8'h44; v.one[1] = 8'h66;
    f[1] = v; q.push_back(v); aa[5] = v;
    $display("%h %h", v.pk[1][0], v.one[1]);
    $display("%h %h", f[1].pk[1][0], f[1].one[1]);
    $display("%h %h", q[0].pk[1][0], q[0].one[1]);
    $display("%h %h", aa[5].pk[1][0], aa[5].one[1]);
  end
endmodule
"#,
    );
    assert!(text.contains("44 66\n44 66\n44 66\n44 66"), "{text}");
}

#[test]
fn assoc_array_member_insert() {
    let text = output(
        r#"module top;
  typedef struct { int id; int v[3]; } s_t;
  s_t aa[int];
  initial begin
    aa[5].v[2] = 8;
    $display("n=%0d exists=%0d v=%0d", aa.num(), aa.exists(5), aa[5].v[2]);
  end
endmodule
"#,
    );
    assert!(text.contains("n=1 exists=1 v=8"), "{text}");
}

#[test]
fn struct_array_member_selects() {
    let text = output(
        r#"module top;
  typedef struct { logic [7:0] v[3]; } s_t;
  s_t s, f[2], q[$], aa[int];
  int i = 1;
  initial begin
    s.v = '{0, 0, 0}; f[1] = s; q.push_back(s); aa[1] = s;
    s.v[2][0] = 1; f[1].v[2][0] = 1; q[0].v[2][0] = 1; aa[1].v[2][0] = 1;
    $display("bit   s=%0d f=%0d q=%0d aa=%0d", s.v[2], f[1].v[2], q[0].v[2], aa[1].v[2]);
    s.v[1][7:4] = 5; f[1].v[1][7:4] = 5; q[0].v[1][7:4] = 5; aa[1].v[1][7:4] = 5;
    $display("slice s=%0d f=%0d q=%0d aa=%0d", s.v[1], f[1].v[1], q[0].v[1], aa[1].v[1]);
    s.v[0][i +: 2] = 3; f[1].v[0][i +: 2] = 3; q[0].v[0][i +: 2] = 3; aa[1].v[0][i +: 2] = 3;
    $display("+:    s=%0d f=%0d q=%0d aa=%0d", s.v[0], f[1].v[0], q[0].v[0], aa[1].v[0]);
  end
endmodule
"#,
    );
    assert!(
        text.contains("bit   s=1 f=1 q=1 aa=1\nslice s=80 f=80 q=80 aa=80\n+:    s=6 f=6 q=6 aa=6"),
        "{text}"
    );
}

#[test]
fn nested_packed_range() {
    let text = output(
        r#"module top;
  typedef struct packed { logic [7:0] b; logic [5:2][2:0] of; } g_t;
  typedef struct { g_t s; } u_t;
  u_t v[2]; g_t p;
  initial begin
    p = '0; v[1].s = '0;
    p.of[3:2] = 6'b101_011;
    v[1].s.of[3:2] = 6'b101_011;
    $display("p.of=%b v[1].s.of=%b", p.of, v[1].s.of);
    v[1].s.of = 12'b110_001_101_011;
    $display("read %b", v[1].s.of[3:2]);
  end
endmodule
"#,
    );
    assert!(
        text.contains("p.of=000000101011 v[1].s.of=000000101011\nread 101011"),
        "{text}"
    );
}

#[test]
fn indexed_hier_packed_ranges() {
    let text = output(
        r#"typedef struct packed { logic [3:0] we; logic [1:0][1:0] nx; } f_t;
interface ifc; f_t w [2]; endinterface
module leaf; f_t w [2]; endmodule
module top;
  f_t w [2];
  leaf ua [2] ();
  ifc ib [2] ();
  for (genvar g = 0; g < 2; g++) begin : gn f_t w [2]; end
  initial begin
    #1 w[1] = 8'h39; ua[1].w[1] = 8'h39; ib[1].w[1] = 8'h39; gn[1].w[1] = 8'h39;
    #1 $display("read  own %b inst %b intf %b gen %b root %b", w[1].nx[1], ua[1].w[1].nx[1], ib[1].w[1].nx[1], gn[1].w[1].nx[1], $root.top.w[1].nx[1]);
    $display("whole own %h inst %h intf %h gen %h root %h", w[1].we, ua[1].w[1].we, ib[1].w[1].we, gn[1].w[1].we, $root.top.w[1].we);
    ua[1].w[1].nx[1:1] = 2'b01; ib[1].w[1].nx[1:1] = 2'b01; gn[1].w[1].nx[1:1] = 2'b01; $root.top.w[1].nx[1:1] = 2'b01;
    #1 $display("write own %h inst %h intf %h gen %h", w[1], ua[1].w[1], ib[1].w[1], gn[1].w[1]);
  end
endmodule
"#,
    );
    assert!(text.contains("read  own 10 inst 10 intf 10 gen 10 root 10\nwhole own 3 inst 3 intf 3 gen 3 root 3\nwrite own 35 inst 35 intf 35 gen 35"), "{text}");
}

#[test]
fn ref_array_stride() {
    let text = output(
        r#"module top;
  typedef struct packed { logic [3:0] we; logic [1:0][1:0] nx; } f_t;
  f_t v [2];
  task automatic set(ref f_t f, input logic a, b);
    f.nx[0+:1] = a + b;
  endtask
  initial begin
    v[1] = '0;
    set(v[1], 1, 1);
    $display("%b", v[1].nx[0]);
  end
endmodule
"#,
    );
    assert!(text.contains("10"), "{text}");
}

#[test]
fn type_of_instance_variable() {
    let text = output(
        "module sub; logic [5:0] x; endmodule
module top; sub u(); var type(u.x) q; initial $display(\"width=%0d\",$bits(q)); endmodule",
    );
    assert_eq!(text, "width=6");
}

#[test]
fn selected_delay_line_dependencies() {
    let path = std::env::temp_dir().join(format!("xezim-delay-line-{}.sv", std::process::id()));
    std::fs::write(
        &path,
        r#"`timescale 1ns/1ps
module top;
  reg en = 0;
  wire [32:0] t;
  assign t[0] = en & ~t[32];
  for (genvar g = 0; g < 32; g++) begin : s
    assign #0.05 t[g+1] = t[g];
  end
  int rises = 0;
  always @(posedge t[32]) rises++;
  initial begin
    #5 en = 1;
    #20 $display("rises=%0d", rises);
    $finish;
  end
endmodule"#,
    )
    .unwrap();
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .env("XEZIM_BIT_SENS", "1")
        .args(["--profile", "-s", "top", "--no-cache"])
        .arg(&path)
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    let text = String::from_utf8_lossy(&result.stdout).to_string()
        + &String::from_utf8_lossy(&result.stderr);
    let evaluations = text
        .split("entry_evals=")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse::<usize>()
        .unwrap();
    assert!(
        result.status.success() && text.contains("rises=6") && evaluations < 3000,
        "{text}"
    );
}

#[test]
fn packed_dynamic_leaf_mux() {
    let text = output(
        r#"module top;
  typedef struct packed { logic [3:0] data; logic other; } word_t;
  typedef struct packed { logic flag; word_t [1:0][2:0] words; logic tail; } block_t;
  block_t st;
  int i, j;
  logic [3:0] out;
  always_comb out = st.words[i][j].data;
  initial begin
    st = '0; st.words[1][2].data = 4'hb; st.words[0][1].data = 4'h3;
    i=1; j=2; #1 $display("a=%h",out);
    i=0; j=1; #1 $display("b=%h",out);
    j=3; #1 $display("bad=%h",out);
  end
endmodule"#,
    );
    assert_eq!(text, "a=b\nb=3\nbad=x");
}

#[test]
fn unique_warning_uses_declaring_file() {
    let dir = std::env::temp_dir().join(format!("xezim-unique-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("sub.sv"),
        r#"module sub (input logic [1:0] s, output logic y);
  always_comb begin
    y = 0;
    unique case (s)
      2'd0: y = 1;
      2'd1: y = 0;
    endcase
  end
endmodule"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("top.sv"),
        r#"module top;
  logic [1:0] s = 0;
  logic y;
  sub u (.s, .y);
  initial begin
    #1 s = 2;
    #1 $display("y %b", y);
    $finish;
  end
endmodule"#,
    )
    .unwrap();
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--no-cache", "-s", "top", "sub.sv", "top.sv"])
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    let text = String::from_utf8_lossy(&result.stdout).to_string()
        + &String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success() && text.contains("sub.sv:4:12: Warning: unique case"),
        "{text}"
    );
}
