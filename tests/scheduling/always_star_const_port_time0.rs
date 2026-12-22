//! IEEE 1800-2023 §9.4.2.2, §10.3.2, §23.3.3: an `always @(*)` process
//! observes the time-zero X→1 settle of an input port driven by a literal.
//! The value must also propagate through a second inferred-sensitivity block.
//! A declaration initializer is deliberately different: it produces no event,
//! and an unrelated block in the same instance must not be woken.

use xezim::simulate;

#[test]
fn literal_input_port_wakes_always_star_at_time_zero() {
    let sim = simulate(
        r#"
`timescale 1ns/1ps
module child #(
  parameter LRE_BITS = 1
) (
  input wire ece_i,
  input wire lre_i,
  input wire [3:0] q_i,
  output reg [3:0] gated_lre,
  output reg [3:0] bit_we,
  output reg [3:0] other_o
);
  logic [3:0] internal = 4'b0001;

  always @(*) begin
    if (LRE_BITS == 4)
      gated_lre = q_i;
    else
      gated_lre = ece_i ? {{4-LRE_BITS{1'b0}}, lre_i} : q_i;
  end

  always @(*) begin
    bit_we = {4{gated_lre[0]}};
  end

  always @(*) begin
    other_o = internal;
  end
endmodule

module tb;
  reg [3:0] q;
  wire [3:0] gated_lre;
  wire [3:0] bit_we;
  wire [3:0] other_o;

  child u_child (
    .ece_i(1'b1),
    .lre_i(1'b1),
    .q_i(q),
    .gated_lre(gated_lre),
    .bit_we(bit_we),
    .other_o(other_o)
  );

  initial begin
    #1 $display("INITIAL gated=%b we=%b other=%b", gated_lre, bit_we, other_o);
    q = 4'b0000;
    #1 $display("AFTER_Q gated=%b we=%b other=%b", gated_lre, bit_we, other_o);
    $finish;
  end
endmodule
"#,
        2_000,
    )
    .expect("simulate");
    let lines: Vec<_> = sim.output.iter().map(|out| out.message.as_str()).collect();
    assert!(
        lines.contains(&"INITIAL gated=0001 we=1111 other=xxxx"),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"AFTER_Q gated=0001 we=1111 other=xxxx"),
        "{lines:?}"
    );
}
