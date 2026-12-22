//! §9.2.2.2.1: an `always_comb` that writes one bit of an instance's output
//! port and reads another bit of it stays sensitive to the bit it reads. A
//! ready chain built from one block per bit (`y[j] = y[j-1] & a[j]`, as in a
//! retire stage) counted the whole port as self-written, because the port
//! had no declared width to place the selects in, so each block kept the
//! previous bit's stale value. Expected values are Verilator 5.054's.

use xezim::simulate;

fn messages(src: &str) -> Vec<String> {
    simulate(src, 30)
        .expect("simulate")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|m| m.starts_with("a="))
        .collect()
}

const STIMULUS: &str = r#"
  initial begin
    a = 4'b0000; #1 $display("a=%b y=%b", a, y);
    a = 4'b0111; #1 $display("a=%b y=%b", a, y);
    a = 4'b1101; #1 $display("a=%b y=%b", a, y);
    a = 4'b0110; #1 $display("a=%b y=%b", a, y);
    a = 4'b1111; #1 $display("a=%b y=%b", a, y);
  end
"#;

const EXPECTED: [&str; 5] = [
    "a=0000 y=0000",
    "a=0111 y=0111",
    "a=1101 y=0001",
    "a=0110 y=0000",
    "a=1111 y=1111",
];

#[test]
fn ansi_output_port_bit_chain() {
    for kind in ["always_comb", "always @*"] {
        let src = format!(
            r#"
module chain(input logic [3:0] a, output logic [3:0] y);
  {kind} y[0] = a[0];
  for (genvar j = 1; j < 4; j++) begin : g
    {kind} y[j] = y[j-1] & a[j];
  end
endmodule
module top;
  logic [3:0] a, y;
  chain u(.a(a), .y(y));
{STIMULUS}
endmodule
"#
        );
        assert_eq!(messages(&src), EXPECTED, "{kind}");
    }
}

#[test]
fn non_ansi_output_port_bit_chain_with_branches() {
    let src = format!(
        r#"
module chain(t, a, b, y);
  input  logic [3:0] t;
  input  logic [3:0] a;
  input  logic       b;
  output logic [3:0] y;
  genvar j;
  always_comb begin
    if (t[0]) y[0] = b;
    else      y[0] = a[0];
  end
  for (j = 1; j < 4; j++) begin
    always_comb begin
      if (t[j]) y[j] = y[j-1] & b;
      else      y[j] = y[j-1] & a[j];
    end
  end
endmodule
module top;
  logic [3:0] t = '0, a, y;
  logic b = 1'b1;
  chain u(.t(t), .a(a), .b(b), .y(y));
{STIMULUS}
endmodule
"#
    );
    assert_eq!(messages(&src), EXPECTED);
}

#[test]
fn unconnected_output_port_bit_chain() {
    let src = format!(
        r#"
module chain(input logic [3:0] a, output logic [3:0] y);
  always_comb y[0] = a[0];
  for (genvar j = 1; j < 4; j++) begin : g
    always_comb y[j] = y[j-1] & a[j];
  end
endmodule
module top;
  logic [3:0] a;
  wire [3:0] y = u.y;
  chain u(.a(a), .y());
{STIMULUS}
endmodule
"#
    );
    assert_eq!(messages(&src), EXPECTED);
}
