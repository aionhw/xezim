//! IEEE 1800-2017 §8.25: two specializations of a class with equal value
//! arguments are one specialization. A body constant of another class,
//! `P::w` (a `localparam` of a class with no parameter list), was kept as
//! its spelling, so `db #(P::w)` keyed a second specialization next to
//! `db #(16)` and the two had separate static members.

#[test]
fn class_scope_constant_argument_names_the_same_specialization() {
    let src = r#"
class P; localparam int w = 16; endclass
class Q; parameter int k = 4 * 2; endclass
class db #(int N = 0);
  static int count;
  static function int n(); return N; endfunction
endclass
module top;
  initial begin
    db #(P::w)::count = 5;
    db #(8)::count = 7;
    $display("T|%0d %0d %0d", db #(16)::count, db #(Q::k)::count, db #(P::w)::n());
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate class-scope constant argument");
    let got: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(got, ["T|5 7 16"]);
}
