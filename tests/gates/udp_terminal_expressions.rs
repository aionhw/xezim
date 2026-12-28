//! IEEE 1800-2023 §23.3.3.5, §28.3.5, §29.8: an instance array of a user-
//! defined primitive takes one bit of a vector for each instance, and an
//! input terminal may be an expression.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// Vector and scalar terminals, an expression, a constant and a sequential
/// primitive.
#[test]
fn arrays_and_expressions() {
    let got = lines(
        r#"
primitive my (o, a, b);
  output o; input a, b;
  table 1 1 : 1; 0 ? : 0; ? 0 : 0; endtable
endprimitive
primitive ff (q, c, d);
  output reg q; input c, d;
  table r 0 : ? : 0; r 1 : ? : 1; f ? : ? : -; ? * : ? : -; endtable
endprimitive
module top;
  logic [1:0] v = 2'b11, d = 2'b10; logic x = 1, clk = 0; wire [1:0] o2, o5, q; wire o1, o3, o4;
  my a2 [1:0] (o2, v, 2'b11);
  my a5 [1:0] (o5, v, x);
  my a1 (o1, x & v[0], 1'b1);
  my a3 (o3, v[1], x ? v[0] : 1'b0);
  my a4 (o4, ~x, 1'b1);
  ff f [1:0] (q, clk, d ^ 2'b01);
  initial begin
    #1 clk = 1; #1 $display("T|%b %b %b %b %b", o2, o1, o3, o4, q);
    v = 2'b01; clk = 0; d = 2'b11; #1 clk = 1; #1 $display("T|%b %b %b %b %b", o2, o1, o3, o4, q);
    if (o5 !== 2'b01) $display("T|scalar input failed");
    x = 0; #1 $display("T|%b %b %b %b", o2, o1, o3, o4);
  end
endmodule
"#,
    );
    assert_eq!(got, ["11 1 1 0 11", "01 1 0 0 10", "01 0 0 1",]);
}
