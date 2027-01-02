//! §11.6.1 Table 11-21: context-determined binary expressions in procedural
//! code propagate max(ctx, L(left), L(right)) into both operands whether the
//! expression is signed or unsigned, so a nested shift widens before shifting
//! and truncates only at the destination store.

use xezim::simulate;

#[test]
fn signed_context_determined_binary_ops_propagate_width_into_nested_shifts() {
    const SRC: &str = r#"
module top;
  logic clk = 0;
  logic signed [15:0] c = 0;
  logic [15:0] u = 0;
  logic signed [5:0] e = -7; // 6'b111001; widened signed 16'hfff9, >> 1 = 16'h7ffc

  logic [7:0] q_nba_add, q_blk_add, q_nba_or, q_nba_sub, q_comm;
  logic [7:0] q_ashr, q_shl, q_alone, q_unsigned, q_upper, q_fn, q_pow;
  logic [15:0] q_concat;
  logic [7:0] pa = 8'd20;
  int pb = 2;
  real rr = 0.0;
  real r_out;
  int ri = -2;
  wire [7:0] q_cont = c + (e >> 1);
  int fails = 0;
  int pass_count = 0;

  function automatic logic [7:0] eval_fn(
    input logic signed [15:0] fc,
    input logic signed [5:0] fe
  );
    return fc + (fe >> 1);
  endfunction

  task automatic check(input bit ok, input string label);
    if (ok) pass_count++;
    else begin
      $display("FAIL %s", label);
      fails++;
    end
  endtask

  always_ff @(posedge clk) begin
    q_nba_add  <= c + (e >> 1);
    q_nba_or   <= c | (e >> 1);
    q_nba_sub  <= c - (e >> 1);
    q_comm     <= (e >> 1) + c;
    q_ashr     <= c + (e >>> 1);
    q_shl      <= c + (e << 1);
    q_alone    <= e >> 1;
    q_unsigned <= u + (e >> 1);
    q_upper    <= (c + (e >> 1)) >> 8;
    q_concat   <= {c + (e >> 1)};
    q_fn       <= eval_fn(c, e);
    q_pow      <= (pa ** pb) >> 4;
    r_out      <= rr + (ri >> 1);
  end

  initial begin
    q_blk_add = c + (e >> 1);
    #5 clk = 1;
    #5;
    // Signed 16-bit context: 16'hfff9 >> 1 == 16'h7ffc -> low byte 8'hfc
    check(q_cont === 8'hfc, "continuous_control");
    check(q_nba_add === 8'hfc, "nba_signed_add_shift");
    check(q_blk_add === 8'hfc, "blocking_signed_add_shift");
    check(q_nba_or === 8'hfc, "nba_signed_or_shift");
    check(q_nba_sub === 8'h04, "nba_signed_sub_shift");
    check(q_comm === 8'hfc, "nba_commuted_shift_add");
    check(q_ashr === 8'hfc, "nba_signed_ashr");
    check(q_shl === 8'hf2, "nba_signed_shl");
    // Standalone shift with 8-bit LHS: 8'hf9 >> 1 == 8'h7c (must NOT widen to 16)
    check(q_alone === 8'h7c, "standalone_shift_unchanged");
    // Mixed unsigned 16-bit context: 16'h0039 >> 1 == 16'h001c
    check(q_unsigned === 8'h1c, "unsigned_context_shift");
    // Upper byte must not be truncated before outer shift or inside concat
    check(q_upper === 8'h7f, "nested_shift_preserves_upper_bits");
    check(q_concat === 16'h7ffc, "concat_self_determined_full_width");
    check(q_fn === 8'hfc, "function_return_context_shift");
    // Power right operand is self-determined: 8'd20 ** 2 wraps to 8'h90, >> 4 == 8'h09
    check(q_pow === 8'h09, "power_rhs_stays_self_determined");
    // Real operand keeps integer shift self-determined at 32 bits
    check(r_out == 2147483647.0, "real_add_keeps_int_shift_32bit");
    $finish;
  end
endmodule
"#;

    let sim = simulate(SRC, 100).expect("simulate failed");
    let fails = sim
        .get_signal("fails")
        .and_then(|v| v.to_u64())
        .expect("fails missing");
    let passes = sim
        .get_signal("pass_count")
        .and_then(|v| v.to_u64())
        .expect("pass_count missing");
    assert_eq!(fails, 0, "unexpected failures");
    assert_eq!(passes, 15, "expected all 15 checks to run");
}
