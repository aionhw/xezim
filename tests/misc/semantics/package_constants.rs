use super::output;

#[test]
fn core_unit_enum_shadow_811() {
    let mut got = output(
        r##"
typedef enum logic [1:0] {RED, GREEN} color_t;
module child (input logic [7:0] d);
  logic [7:0] RED = 8'h33;
  initial #1 $display("child: RED %h, d %h", RED, d);
endmodule
module top;
  logic [7:0] GREEN = 8'h5a;
  color_t c = RED;
  child u (.d(GREEN));
  initial #2 $display("top: GREEN %h, c %0d", GREEN, c);
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["child: RED 33, d 5a", "top: GREEN 5a, c 0"]);
}

#[test]
fn core_qualified_constant_select_812() {
    let mut got = output(
        r##"
package p;
  typedef struct packed { logic v; logic [7:0] a; } r_t;
  typedef r_t [2:0] map_t;
  localparam map_t W = '{'{v: 1'b1, a: 8'd9}, '{v: 1'b0, a: 8'd0}, '{v: 1'b1, a: 8'd5}};
endpackage

module top;
  localparam int N = p::W[0].a;
  logic [N-1:0] q;
  if (p::W[2].a == 9) begin : g
    initial $display("generate block");
  end
  initial $display("W %b, N %0d, q %0d bits", p::W, N, $bits(q));
endmodule
"##,
    );
    got.sort();
    assert_eq!(
        got,
        [
            "W 100001001000000000100000101, N 5, q 5 bits",
            "generate block"
        ]
    );
}

#[test]
fn core_nested_record_pattern_813() {
    let mut got = output(
        r##"
module top;
  typedef struct packed { logic v; logic [7:0] a; } r_t;
  typedef struct packed { r_t [2:0] m; logic z; } big_t;
  localparam big_t W = '{m: '{'{1'b1, 8'd9}, '{1'b0, 8'd0}, '{1'b1, 8'd5}}, z: 1'b1};
  initial $display("%b_%b_%b_%b", W.m[2], W.m[1], W.m[0], W.z);
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["100001001_000000000_100000101_1"]);
}

#[test]
fn core_record_call_pattern_814() {
    let mut got = output(
        r##"
module top;
  typedef struct packed { logic v; logic [7:0] a; } r_t;
  typedef r_t [2:0] map_t;
  function automatic r_t entry(int n); return '{v: 1'b1, a: n}; endfunction
  localparam r_t ONE = entry(5);
  localparam map_t W = '{entry(9), entry(0), entry(5)};
  initial $display("ONE %b, W %b", ONE, W);
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["ONE 100000101, W 100001001100000000100000101"]);
}

#[test]
fn core_package_element_bits_815() {
    let mut got = output(
        r##"
package p;
  typedef struct packed { logic v; logic [7:0] a; } r_t;
  localparam r_t W [3] = '{9'h109, 9'h000, 9'h105};
endpackage

module top;
  localparam int N = $bits(p::W[2]);
  initial $display("N %0d", N);
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["N 9"]);
}

#[test]
fn core_constant_record_writes_817() {
    let mut got = output(
        r##"
package p;
  typedef struct packed { logic v; logic [7:0] a; } r_t;
  typedef r_t [2:0] map_t;
  function automatic map_t make();
    map_t m;
    m = '0;
    m[0].v=1; m[0].a=5;
    m[2].v=1; m[2].a=9;
    return m;
  endfunction
  localparam map_t M = make();
endpackage

module top;
  initial begin
    $display("constant %b", p::M);
    $display("run time %b", p::make());
  end
endmodule
"##,
    );
    got.sort();
    assert_eq!(
        got,
        [
            "constant 100001001000000000100000101",
            "run time 100001001000000000100000101"
        ]
    );
}

#[test]
fn core_constant_named_elements_820() {
    let mut got = output(
        r##"
package p;
  typedef logic [1:0] id_t;
  typedef id_t [7:0] map_t;
  typedef enum logic [1:0] {OFF, PAR, MERGED} unit_t;
  typedef unit_t [3:0] units_t;

  function automatic int first_merged(units_t t);
    for (int i = 0; i < 4; i++) if (t[i] == MERGED) return i;
    return -1;
  endfunction

  function automatic map_t with_init();
    map_t r = '0;
    r[1] = 3;
    return r;
  endfunction

  function automatic map_t without_init();
    map_t r;
    r = '0;
    r[1] = 3;
    return r;
  endfunction
endpackage

module top;
  localparam int F = p::first_merged(8'b00_10_00_01);
  localparam p::map_t A = p::with_init();
  localparam p::map_t B = p::without_init();
  if (F == 2) begin : g
    initial $display("generate block");
  end
  initial begin
    $display("constant %0d %h %h", F, A, B);
    $display("run time %0d %h %h", p::first_merged(8'b00_10_00_01), p::with_init(), p::without_init());
  end
endmodule
"##,
    );
    got.sort();
    assert_eq!(
        got,
        [
            "constant 2 000c 000c",
            "generate block",
            "run time 2 000c 000c"
        ]
    );
}

#[test]
fn core_multidimensional_parameter_821() {
    let mut got = output(
        r##"
module child #(parameter int MAP [2][2] = '{'{0, 0}, '{0, 0}});
  function automatic int element(int i, int k);
    return MAP[i][k];
  endfunction
  localparam int E = element(1, 0);
  logic [E-1:0] v;
  if (E == 5) begin : g
    initial $display("generate block");
  end
  initial #1 $display("E %0d, v %0d bits, called at run time: %0d", E, $bits(v), element(1, 0));
endmodule

module top;
  localparam int MAP [2][2] = '{'{1, 3}, '{5, 2}};
  function automatic int element(int i, int k);
    return MAP[i][k];
  endfunction
  localparam int E = element(1, 0);
  logic [E-1:0] v;
  initial $display("E %0d, v %0d bits, called at run time: %0d", E, $bits(v), element(1, 0));

  child #(.MAP(MAP)) c();
endmodule
"##,
    );
    got.sort();
    assert_eq!(
        got,
        [
            "E 5, v 5 bits, called at run time: 5",
            "E 5, v 5 bits, called at run time: 5",
            "generate block"
        ]
    );
}

#[test]
fn core_child_enum_scope_824() {
    let mut got = output(
        r##"
module child; typedef enum logic {a, z} e_t; e_t e = z; endmodule
module top;
  logic [7:0] a = 8'h00;
  child u();
  initial begin #1 a = 8'h5a; #1 $display("%0d bits, %h", $bits(a), a); end
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["8 bits, 5a"]);
}

#[test]
fn core_string_order_836() {
    let mut got = output(
        r##"
module top;
  parameter string A = "b", B = "aa";
  localparam bit GT = A > B;
  localparam bit LT = A < B;
  string a = A, b = B;
  if (A > B) initial #1 $display("generate: greater");
  else       initial #1 $display("generate: not greater");
  initial $display("constant: %0d %0d  variables: %0d %0d", GT, LT, a > b, a < b);
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["constant: 1 0 variables: 1 0", "generate: greater"]);
}

#[test]
fn qualified_width_867() {
    let got = output(
        r##"
package cfg;
  typedef struct packed {
    logic [6:0] a;
    logic [11:0] b;
  } st_t;
  localparam st_t Default = '0;
  localparam logic [10:0] Plain = 11'h5;
endpackage

module top;
  logic [$bits(cfg::Default)-1:0] s;
  logic [$bits(cfg::Plain)-1:0] p;
  if ($bits(cfg::Default) == 19) begin : g
    initial $display("generate: right");
  end else begin : g
    initial $display("generate: wrong");
  end
  initial $display("struct %0d, vector %0d", $bits(s), $bits(p));
endmodule
"##,
    );
    assert_eq!(got, ["generate: right", "struct 19, vector 11"]);
}

#[test]
fn parent_size_868() {
    let got = output(
        r##"
module sync #(parameter int unsigned WIDTH = 1) (input logic [WIDTH-1:0] d);
  initial $display("WIDTH %0d, port %0d", WIDTH, $bits(d));
endmodule

module top;
  typedef enum logic [16:0] {A = 1, B = 2} state_e;
  state_e state;
  logic [2:0][4:0] rows;
  sync #(.WIDTH($size(state))) u0 (.d(state));
  sync #(.WIDTH($size(rows))) u1 (.d('0));
endmodule
"##,
    );
    assert_eq!(got, ["WIDTH 17, port 17", "WIDTH 3, port 3"]);
}

#[test]
fn default_argument_881() {
    let got = output(
        r##"
module t;
  function automatic int cf(input int n = 4); return n; endfunction
  localparam int L = cf();
  initial begin
    $display("L=%0d rt=%0d", L, cf());
    $finish;
  end
endmodule
"##,
    );
    assert_eq!(got, ["L=4 rt=4"]);
}

#[test]
fn bound_interface_shape_866() {
    let got = output(
        r#"
interface bus #(parameter int W = 4);
  logic [W-1:0] id;
endinterface

module dut (bus p, input logic [$bits(p.id)-1:0] v);
  if ($bits(p.id) > 4) begin : g
    initial $display("generate: wide");
  end else begin : g
    initial $display("generate: narrow");
  end
  logic [$size(p.id):0] r;
  initial $display("port %0d, variable %0d, run time %0d", $bits(v), $bits(r), $bits(p.id));
endmodule

module top;
  bus #(.W(8)) b ();
  dut u (.p(b), .v(8'hff));
endmodule
"#,
    );
    assert_eq!(got, ["generate: wide", "port 8, variable 9, run time 8"]);
}
