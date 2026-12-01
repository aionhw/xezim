//! IEEE 1800-2023 §11.4.3 Table 11-4 and §11.8.1: negative integral powers.

fn check(source: &str, expected: &[&str]) {
    let sim = xezim::simulate(source, 100).expect("simulate integral powers");
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(lines, expected);
}

/// §6.20.4, §8.6, §9.2.2 and §13.4: negative exponent row across elaboration and runtime paths.
#[test]
fn table_in_elaboration_and_runtime_contexts() {
    let source = r#"
`define CELLS(z, o, m, t, n, odd, even) \
    {((z) ** (odd)), ((o) ** (odd)), ((m) ** (odd)), \
     ((m) ** (even)), ((t) ** (odd)), ((n) ** (odd))}

module top;
  localparam logic [191:0] EXPECTED = {32'bx, 32'd1, 32'hffff_ffff, 32'd1, 32'd0, 32'd0};
  localparam logic [191:0] PARAMETER = `CELLS(32'sd0, 32'sd1, -32'sd1, 32'sd2, -32'sd2, -3, -2);
  logic signed [31:0] zero, one, minus_one, two, minus_two, odd, even;
  logic clk;
  logic [191:0] continuous_result, comb_result, edge_result, initial_const, initial_var;

  assign continuous_result = `CELLS(zero, one, minus_one, two, minus_two, odd, even);
  always_comb comb_result = `CELLS(zero, one, minus_one, two, minus_two, odd, even);
  always @(posedge clk)
    edge_result <= `CELLS(zero, one, minus_one, two, minus_two, odd, even);

  function automatic logic [191:0] power_function(
    logic signed [31:0] z, o, m, t, n, a, b
  );
    return `CELLS(z, o, m, t, n, a, b);
  endfunction

  class Power;
    function logic [191:0] power_method(
      logic signed [31:0] z, o, m, t, n, a, b
    );
      return `CELLS(z, o, m, t, n, a, b);
    endfunction
  endclass
  Power obj;

  initial begin
    clk = 0;
    obj = new;
    zero = 0;
    one = 1;
    minus_one = -1;
    two = 2;
    minus_two = -2;
    odd = -3;
    even = -2;
    initial_const = `CELLS(32'sd0, 32'sd1, -32'sd1, 32'sd2, -32'sd2, -3, -2);
    initial_var = `CELLS(zero, one, minus_one, two, minus_two, odd, even);
    #2 clk = 1;
    #2;
    $display("T|contexts|%b%b%b%b%b%b%b%b",
      PARAMETER === EXPECTED, initial_const === EXPECTED, initial_var === EXPECTED,
      continuous_result === EXPECTED, comb_result === EXPECTED, edge_result === EXPECTED,
      power_function(zero, one, minus_one, two, minus_two, odd, even) === EXPECTED,
      obj.power_method(zero, one, minus_one, two, minus_two, odd, even) === EXPECTED);
    $finish;
  end
endmodule
`undef CELLS
"#;
    check(source, &["T|contexts|11111111"]);
}

/// §11.4.3 and §11.8.1: 1-bit, 64-bit unsigned max, and >64-bit bases/exponents.
#[test]
fn full_width_bases_and_exponents() {
    let source = r#"
module top;
  localparam logic signed [0:0] LP_S0 = 1'sb0 ** -1;
  localparam logic signed [0:0] LP_S1 = 1'sb1 ** -3;
  localparam logic [0:0] LP_U0 = 1'b0 ** -1;
  localparam logic [0:0] LP_U1 = 1'b1 ** -3;
  localparam logic [7:0] LP_Z8 = 8'd0 ** -1;
  localparam logic [63:0] LP_UMAX = 64'hffff_ffff_ffff_ffff ** -1;
  localparam logic [127:0] LP_W0 = 128'd0 ** -1;
  localparam logic [127:0] LP_WHI = 128'h1_0000_0000_0000_0000 ** -1;
  localparam logic [127:0] LP_WHI1 = 128'h1_0000_0000_0000_0001 ** -1;
  localparam logic signed [127:0] LP_WM1_ODD = (-128'sd1) ** -3;
  localparam logic signed [127:0] LP_WM1_EVEN = (-128'sd1) ** -2;
  localparam logic [31:0] LP_WEXP_ODD = 0 ** (-128'sd1);
  localparam logic [31:0] LP_WEXP_EVEN = 0 ** (-128'sh1_0000_0000_0000_0000);
  localparam int LP_WPOS_ODD = (-1) ** 65'sh0_8000_0000_0000_0001;
  localparam int LP_WPOS_EVEN = (-1) ** 65'sh0_8000_0000_0000_0000;
  localparam logic [63:0] LP_UMAX_WPOS = 64'hffff_ffff_ffff_ffff ** 65'sh0_8000_0000_0000_0001;

  logic signed [0:0] s0, s1;
  logic [0:0] u0, u1;
  logic [63:0] umax;
  logic [127:0] w0, whi, whi1;
  logic signed [127:0] wm1, wexp_odd, wexp_even;
  logic signed [64:0] wpos_odd, wpos_even;
  logic signed [31:0] neg_odd, neg_even, minus_one;

  wire signed [0:0] r_s0 = s0 ** neg_odd;
  wire signed [0:0] r_s1 = s1 ** neg_odd;
  wire [0:0] r_u0 = u0 ** neg_odd;
  wire [0:0] r_u1 = u1 ** neg_odd;
  wire [63:0] r_umax = umax ** neg_odd;
  wire [127:0] r_w0 = w0 ** neg_odd;
  wire [127:0] r_whi = whi ** neg_odd;
  wire [127:0] r_whi1 = whi1 ** neg_odd;
  wire signed [127:0] r_wm1_odd = wm1 ** neg_odd;
  wire signed [127:0] r_wm1_even = wm1 ** neg_even;
  wire [31:0] r_wexp_odd = 32'd0 ** wexp_odd;
  wire [31:0] r_wexp_even = 32'd0 ** wexp_even;
  wire signed [31:0] r_wpos_odd = minus_one ** wpos_odd;
  wire signed [31:0] r_wpos_even = minus_one ** wpos_even;
  wire [63:0] r_umax_wpos = umax ** wpos_odd;

  initial begin
    s0 = 1'sb0;
    s1 = 1'sb1;
    u0 = 1'b0;
    u1 = 1'b1;
    umax = 64'hffff_ffff_ffff_ffff;
    w0 = 128'd0;
    whi = 128'h1_0000_0000_0000_0000;
    whi1 = 128'h1_0000_0000_0000_0001;
    wm1 = -128'sd1;
    wexp_odd = -128'sd1;
    wexp_even = -128'sh1_0000_0000_0000_0000;
    wpos_odd = 65'sh0_8000_0000_0000_0001;
    wpos_even = 65'sh0_8000_0000_0000_0000;
    neg_odd = -3;
    neg_even = -2;
    minus_one = -1;
    #2;
    $display("T|lp|%b%b%b%b%b%b%b%b%b%b%b%b%b%b%b%b",
      LP_S0 === 1'bx, LP_S1 === 1'b1, LP_U0 === 1'bx, LP_U1 === 1'b1,
      LP_Z8 === 8'bx, LP_UMAX === 64'd0, LP_W0 === 128'bx,
      LP_WHI === 128'd0, LP_WHI1 === 128'd0,
      LP_WM1_ODD === -128'sd1, LP_WM1_EVEN === 128'sd1,
      LP_WEXP_ODD === 32'bx, LP_WEXP_EVEN === 32'bx,
      LP_WPOS_ODD === -1, LP_WPOS_EVEN === 1,
      LP_UMAX_WPOS === 64'hffff_ffff_ffff_ffff);
    $display("T|rt|%b%b%b%b%b%b%b%b%b%b%b%b%b%b%b",
      r_s0 === 1'bx, r_s1 === 1'b1, r_u0 === 1'bx, r_u1 === 1'b1,
      r_umax === 64'd0, r_w0 === 128'bx, r_whi === 128'd0, r_whi1 === 128'd0,
      r_wm1_odd === -128'sd1, r_wm1_even === 128'sd1,
      r_wexp_odd === 32'bx, r_wexp_even === 32'bx,
      r_wpos_odd === -1, r_wpos_even === 1,
      r_umax_wpos === 64'hffff_ffff_ffff_ffff);
    $finish;
  end
endmodule
"#;
    check(source, &["T|lp|1111111111111111", "T|rt|111111111111111"]);
}

/// §11.4.3: non-negative integral and real power controls remain unchanged.
#[test]
fn nonnegative_integral_and_real_controls() {
    let source = r#"
module top;
  localparam logic [3:0] LP_X_BASE = 4'bx ** 2;
  localparam logic [3:0] LP_X_EXP = 2 ** 4'bx;
  localparam logic [3:0] LP_Z_EXP = 2 ** 4'bz;
  logic [3:0] x_var, z_var;
  logic [127:0] two_wide;
  logic signed [31:0] neg_base, minus_one;
  wire [63:0] large_power = 2 ** 51;
  wire [127:0] wide = two_wide ** 100;
  wire signed [31:0] negative = neg_base ** 3, odd = minus_one ** 3, even = minus_one ** 2;
  wire [3:0] x_base = x_var ** 2, x_exp = 2 ** x_var, z_exp = 2 ** z_var;
  real fractional_exponent, fractional_base;

  initial begin
    x_var = 4'bx;
    z_var = 4'bz;
    two_wide = 128'd2;
    neg_base = -2;
    minus_one = -1;
    fractional_exponent = 4 ** -0.5;
    fractional_base = 2.0 ** -1;
    #2;
    $display("T|controls|%b%b%b%b%b%b%b%b%b%b%b%b%b%b%b",
      (0 ** 0) === 1, (0 ** 1) === 0,
      large_power === 64'h8_0000_0000_0000,
      wide === 128'h10_0000_0000_0000_0000_0000_0000,
      negative === -8, odd === -1, even === 1,
      LP_X_BASE === 4'bx, LP_X_EXP === 4'bx, LP_Z_EXP === 4'bx,
      x_base === 4'bx, x_exp === 4'bx, z_exp === 4'bx,
      fractional_exponent == 0.5, fractional_base == 0.5);
    $finish;
  end
endmodule
"#;
    check(source, &["T|controls|111111111111111"]);
}

/// §11.4.3 Table 11-4: a `**` with constant operands in a continuous or
/// combinational assignment is folded by the bytecode compiler; the fold
/// follows the table and the operand types as the run-time power does.
#[test]
fn constant_folded_powers() {
    let source = r#"
module top;
  logic [31:0] w, c, w2, w3, w4, w5, w6;
  logic signed [31:0] sw;
  localparam int N = -1;
  localparam int M = 3;
  assign w = 0 ** -1;
  always_comb c = 0 ** -1;
  assign w2 = (-1) ** -3;
  assign w3 = (-1) ** -2;
  assign w4 = 0 ** N;
  assign w5 = 3 ** 65;
  assign sw = (-2) ** M;
  assign w6 = 1 ** -5;
  initial begin
    #1;
    $display("T|fold|%h %h %h %h %h %h %0d %h", w, c, w2, w3, w4, w5, sw, w6);
    $finish;
  end
endmodule
"#;
    check(
        source,
        &["T|fold|xxxxxxxx xxxxxxxx ffffffff 00000001 xxxxxxxx 6c7c3703 -8 00000001"],
    );
}

/// §11.8.1 Table 11-21: the exponent is self-determined, so the base alone
/// gives a power its signedness.
#[test]
fn power_takes_the_type_of_its_base() {
    let source = r#"
module top;
  logic signed [31:0] s, m;
  logic [1:0] u3;
  logic [63:0] wide;
  localparam int L1 = (-2) ** 2'd3;
  initial begin
    s = -2; m = -1; u3 = 3;
    wide = (-2) ** 2'd3;
    $display("T|sg|%0d %0d %0d %0d", (-2) ** 2'd3, s ** u3, L1, m ** u3);
    $display("T|sg2|%h %0d %0d", wide, (s ** u3) < 0, ((-2) ** 2'd3) < 0);
    $display("T|sg3|%0d %0d", m ** 2'sb11, 2'sb11 ** -1);
    $finish;
  end
endmodule
"#;
    check(
        source,
        &["T|sg|-8 -8 -8 -1", "T|sg2|fffffffffffffff8 1 1", "T|sg3|-1 -1"],
    );
}

/// §11.4.3: every bit of a non-negative exponent counts. `3 ** 2^64` is 1
/// modulo 2^32 by the arithmetic; the reference simulator prints aaaaaaab.
#[test]
fn exponent_wider_than_64_bits() {
    let source = r#"
module top;
  logic [127:0] one = 1;
  parameter logic [7:0] B8 = 3 ** 5001;
  logic [7:0] b8;
  initial begin
    b8 = 3 ** 5001;
    #1;
    $display("T|wexp|%h %h %h %h %h", 2 ** (one << 64), 3 ** (one << 64),
             3 ** ((one << 64) + 1), B8, b8);
    $finish;
  end
endmodule
"#;
    check(source, &["T|wexp|00000000 00000001 00000003 e3 e3"]);
}

/// §6.20.2: a parameter typed by a module typedef holds the typedef's width
/// and sign when another parameter reads it.
#[test]
fn typedef_typed_parameters_keep_width_and_sign() {
    let source = r#"
package pk;
  typedef logic signed [63:0] ps64_t;
  localparam ps64_t PM1 = -1;
  localparam longint PA = PM1 / 2;
endpackage
module top;
  import pk::*;
  typedef logic signed [63:0] s64_t;
  typedef int i_t;
  typedef bit [63:0] u64_t;
  localparam s64_t TM1 = -1;
  localparam i_t TI = -1;
  localparam u64_t TU = 5;
  localparam longint A1 = TM1 / 2;
  localparam longint A2 = TI / 2;
  localparam longint A3 = PM1 / 2;
  localparam longint A4 = TU;
  localparam int W1 = $bits(TM1);
  localparam int W2 = TM1 == 64'hffff_ffff_ffff_ffff;
  parameter s64_t PTM1 = -1;
  localparam longint A5 = PTM1 / 2;
  localparam longint A7 = TM1;
  localparam logic [127:0] A9 = TM1;
  localparam s64_t TB = 64'h8000_0000_0000_0000;
  localparam logic [127:0] A10 = TB;
  localparam longint P1 = TM1 ** -3;
  localparam longint P2 = 0 ** TM1;
  initial begin
    $display("T|q3|%0d %0d %0d %0d %0d %0d %0d %0d", A1, A2, A3, PA, A4, W1, W2, A5);
    $display("T|q4|%0d %h %h", A7, A9, A10);
    $display("T|pw|%0d %0d", P1, P2);
    $finish;
  end
endmodule
"#;
    check(
        source,
        &[
            "T|q3|0 0 0 0 5 64 1 0",
            "T|q4|-1 ffffffffffffffffffffffffffffffff ffffffffffffffff8000000000000000",
            "T|pw|-1 0",
        ],
    );
}

/// §6.11.2, §10.7: a bit, part or element select of a 2-state variable
/// stores x/z bits as 0, from compiled and interpreted code alike.
#[test]
fn two_state_selects_store_x_as_zero() {
    let source = r#"
module top;
  bit [15:0] bv, bv2, bv3, bw, bn, tv, tv2, tv3;
  logic [7:0] xs;
  int iv;
  bit [15:0] mem [0:1];
  task automatic t();
    tv[7:0] = 1 / 0;
    tv2[3] = xs[0];
    tv3[iv+:4] = 0 ** -1;
  endtask
  initial begin
    xs = 8'bx;
    bv[7:0] = 8'bx;
    bv2[3] = 1'bx;
    bv3[iv+:4] = 0 ** -1;
    bw = 16'bx;
    mem[0][7:0] = xs;
    bn <= 16'bx;
    #1 bn[7:0] <= xs;
    t();
    #1 $display("T|sel|%b %b %b %b %b %b", bv, bv2, bv3, bw, mem[0], bn);
    $display("T|task|%b %b %b", tv, tv2, tv3);
    $finish;
  end
endmodule
"#;
    check(
        source,
        &[
            "T|sel|0000000000000000 0000000000000000 0000000000000000 0000000000000000 0000000000000000 0000000000000000",
            "T|task|0000000000000000 0000000000000000 0000000000000000",
        ],
    );
}

/// §6.20.2, §7.2.1: a member of a struct-typed parameter is a constant of the
/// member's own type, in a package, in a header bound by an instance and in
/// a module body.
#[test]
fn struct_parameter_members_keep_their_sign() {
    let source = r#"
package pk;
  typedef struct packed { logic signed [63:0] a; longint b; int c; logic [7:0] u; } st_t;
  localparam st_t PS = '{a: -1, b: -1, c: -1, u: 8'hff};
endpackage
module sub #(parameter pk::st_t H = '{a: -1, b: -1, c: -1, u: 8'hff}) ();
  localparam longint H1 = H.a ** -3;
  localparam int H2 = H.c < 0;
  localparam int H3 = H.u < 0;
  initial $display("T|hdr|%0d %0d %0d %0d %0d %0d", H1, H2, H3, H.a ** -3, H.c < 0, H.b / 2);
endmodule
module top;
  import pk::*;
  typedef struct packed { logic signed [63:0] a; longint b; int c; logic signed [7:0] d; } st_t;
  localparam st_t S = '{a: -1, b: -1, c: -1, d: -1};
  localparam longint P1 = PS.a ** -3;
  localparam int P2 = PS.c < 0;
  localparam int P3 = pk::PS.b < 0;
  localparam int P4 = PS.u < 0;
  localparam longint B1 = S.a ** -3;
  localparam longint B2 = S.b ** -3;
  localparam int B3 = S.d < 0;
  localparam longint B4 = S.b / 2;
  sub u();
  initial begin
    #1;
    $display("T|pkg|%0d %0d %0d %0d %0d %0d %0d", P1, P2, P3, P4, PS.a ** -3, PS.c < 0, pk::PS.b / 2);
    $display("T|body|%0d %0d %0d %0d %0d %0d", B1, B2, B3, B4, S.c ** -3, S.a < 0);
  end
endmodule
"#;
    check(
        source,
        &[
            "T|hdr|-1 1 0 -1 1 0",
            "T|pkg|-1 1 1 0 -1 1 0",
            "T|body|-1 -1 1 0 -1 1",
        ],
    );
}
