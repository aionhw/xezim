//! §29.8 UDP terminals bounded by a *constant index expression* rather than a
//! bare literal: `x[(g+5)%32]`, `v[W-1]`, `r[2*3+1]`. The generate pass
//! substitutes the genvar (or the localparam is elaborated) but leaves the
//! arithmetic unfolded, so the former UDP lowerer reported `UNRESOLVED` and
//! dropped the instance (leaving the output undriven). The terminal bit-select
//! index must be folded at `lower_udp_instances` so the UDP drives the right
//! 1-bit net. LHS (output) selects like `r[W-2]` must fold too.
//!
//! Output values validated against the reference simulator.

use xezim::simulate;

/// Majority-of-3 UDP whose terminals use genvar-arithmetic bit-selects on both
/// the input and output sides (`x[(g+1)%4]`, `x[(g+5)%4]`), the exact shape of
/// `work/gate_udp.sv` (modulo arity).
#[test]
fn genvar_arithmetic_indices_resolve() {
    let src = r#"
primitive maj3 (y, a, b, c);
  output y; input a, b, c;
  table
    0 0 ? : 0;
    0 ? 0 : 0;
    ? 0 0 : 0;
    1 1 ? : 1;
    1 ? 1 : 1;
    ? 1 1 : 1;
  endtable
endprimitive
module top;
  reg [3:0] x;
  wire [3:0] z;
  genvar g;
  for (g=0; g<4; g=g+1) begin : cells
    maj3 (z[g], x[g], x[(g+1)%4], x[(g+5)%4]);
  end
  initial begin
    x = 4'b0110; #1 $display("Z|%b", z);
    x = 4'b1100; #1 $display("Z|%b", z);
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("genvar arithmetic UDP indices must resolve");
    let got: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.starts_with("Z|"))
        .collect();
    assert_eq!(got, ["Z|0011", "Z|0110"]);
}

/// An output terminal whose bit-select index is a localparam (`r[W-2]`).
/// Previously UDP OUTPUT UNRESOLVED dropped the instance.
#[test]
fn localparam_output_index_resolves() {
    let src = r#"
primitive buf0 (y, a); input a; output y;
  table 0:0; 1:1; endtable
endprimitive
module top;
  reg a;
  localparam int W = 3;
  wire [3:0] r;
  buf0 u0 (r[W-2], a);
  initial begin
    a = 0; #1 $display("O|%b", r[1]);
    a = 1; #1 $display("O|%b", r[1]);
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("localparam output index must resolve");
    let got: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.starts_with("O|"))
        .collect();
    assert_eq!(got, ["O|0", "O|1"]);
}

/// A plain constant-arithmetic output index (`r[2*3+1]`) — no genvar or
/// parameter involved, purely a folded literal expression.
#[test]
fn constant_arithmetic_output_index_resolves() {
    let src = r#"
primitive buf0 (y, a); input a; output y;
  table 0:0; 1:1; endtable
endprimitive
module top;
  reg a;
  wire [15:0] r;
  buf0 u1 (r[2*3+1], a);
  initial begin
    a = 1; #1 $display("K|%b", r[7]);
    a = 0; #1 $display("K|%b", r[7]);
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("constant arithmetic output index must resolve");
    let got: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.starts_with("K|"))
        .collect();
    assert_eq!(got, ["K|1", "K|0"]);
}

/// A genvar-arithmetic *input* terminal with a bare genvar first index and a
/// genvar-arithmetic second index; both folded so the whole UDP low-level
/// resolves, not just the output.
#[test]
fn genvar_modulo_input_index_resolves() {
    let src = r#"
primitive buf2 (y, a, b);
  output y; input a, b;
  table
    0 0 : 0;
    0 1 : 1;
    1 0 : 1;
    1 1 : 0;
  endtable
endprimitive
module top;
  reg [3:0] x;
  wire [3:0] z;
  genvar g;
  for (g=0; g<4; g=g+1) begin : cells
    buf2 (z[g], x[g], x[(g+3)%4]);
  end
  initial begin
    x = 4'b1010; #1 $display("X|%b", z);
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("genvar modulo input index must resolve");
    let got: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.starts_with("X|"))
        .collect();
    assert_eq!(got, ["X|1111"]);
}
/// §11.6.1 and §29.8: the index sum wraps at its declared four-bit width.
#[test]
fn udp_terminal_index_keeps_self_determined_width() {
    let sim = xezim::simulate(
        r#"
primitive pass1(q, a);
  output q;
  input a;
  table
    0 : 0;
    1 : 1;
    x : x;
  endtable
endprimitive
module top;
  wire [31:0] q;
  reg a = 1;
  reg [31:0] plain = 1;
  pass1 u(q[4'd15 + 4'd1], a);
  initial begin
    #2 $display("T|q0=%b q16=%b plain=%b", q[0], q[16], plain[4'd15 + 4'd1]);
    $finish;
  end
endmodule
"#,
        10_000,
    )
    .expect("simulate");
    let messages: Vec<_> = sim.output.iter().map(|line| line.message.as_str()).collect();
    assert!(messages.contains(&"T|q0=1 q16=z plain=1"), "{messages:?}");
}
