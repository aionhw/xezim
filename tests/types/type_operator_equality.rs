//! §6.23, §6.22.1: type references compare equal iff the types match,
//! including array kind and fixed bounds (§6.22.1(f)), anonymous struct
//! declaration identity (§6.22.1(c)), and a size cast's result type
//! (§6.24.1). Compiled (`always_comb`) and interpreted paths agree.

use xezim::simulate;

#[test]
fn type_operator_equality_uses_matching_types() {
    let src = r#"
module top;
  typedef int A_bus_t;
  typedef int B_bus_t;
  typedef bit [7:0] C_bus_t;
  A_bus_t a_bus;
  B_bus_t b_bus;
  C_bus_t c_bus;
  struct packed {int A; int B;} AB1, AB2;
  struct packed {int A; int B;} AB3;
  typedef logic MD_ARY [][2:0];
  typedef logic MD_ARY_TOO [][0:2];
  MD_ARY ma;
  MD_ARY_TOO mb;
  logic f1 [2:0];
  logic f2 [0:2];
  logic [7:0] lr;
  bit [7:0] bq;
  bit [3:0] bv;
  logic [3:0] lv;
  int comb_eq;
  always_comb comb_eq = (type(lr) == type(bq));
  initial begin
    $display("T|%0d %0d %0d %0d %0d %0d %0d %0d %0d",
      type(a_bus) == type(b_bus),
      type(a_bus) != type(c_bus),
      type(bit[12:0]) != type(bit[11:0]),
      type(AB1) == type(AB2),
      type(AB1) != type(AB3),
      type(ma) != type(mb),
      type(MD_ARY) != type(MD_ARY_TOO),
      type(f1) != type(f2),
      type(8'(bv)) != type(8'(lv)));
    #1 $display("C|%0d", comb_eq);
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("type comparisons are legal");
    let got: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.contains('|'))
        .collect();
    assert_eq!(
        got,
        ["T|1 1 1 1 1 1 1 1 1", "C|0"],
        "{:?}",
        sim.output
    );
}
