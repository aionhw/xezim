//! §11.2.1, §11.4.13, §27.5: `inside` over constant operands is a constant
//! expression, so it may decide a generate `if` and set a parameter. The
//! generate condition used to be rejected as not constant.
#[test]
fn inside_over_parameters_is_a_constant_expression() {
    let sim = xezim::simulate(
        r#"
module tb #(parameter int W = 3);
  localparam bit P = W inside {1, [2:4]};
  localparam int Q = (W inside {7, 8}) ? 10 : 20;
  logic [Q-1:0] v;
  if (W inside {[2:3]}) begin : g initial $display("gen in"); end
  else begin : h initial $display("gen out"); end
  initial #1 $display("P=%0d Q=%0d bits=%0d", P, Q, $bits(v));
endmodule
"#,
        10,
    )
    .expect("simulate");
    let out: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(out, ["gen in", "P=1 Q=20 bits=20"]);
}
