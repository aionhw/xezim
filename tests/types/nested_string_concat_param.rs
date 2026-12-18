//! IEEE 1800-2023 §11.4.12 and §11.10.3: an empty string inside an
//! integral concatenation contributes its NUL byte at any brace depth.

#[test]
fn nested_string_concat_keeps_the_empty_literal_byte() {
    let sim = xezim::simulate(r#"
module top;
  localparam bit [15:0] D = {"A", ""};
  localparam bit [23:0] C = {8'h42, {"A", ""}};
  localparam bit [23:0] E = {8'h42, ({"A", ""})};
  bit [23:0] v;
  initial begin
    v = {8'h42, {"A", ""}};
    $display("D=%h C=%h E=%h v=%h", D, C, E, v);
    $finish;
  end
endmodule
"#, 100).expect("fold nested constant concatenations");
    let actual: Vec<_> = sim.output.iter().map(|entry| entry.message.trim()).collect();
    assert_eq!(actual, ["D=4100 C=424100 E=424100 v=424100"]);
}
