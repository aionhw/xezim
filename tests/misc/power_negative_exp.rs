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
