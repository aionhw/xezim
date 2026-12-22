use xezim::simulate;

/// §10.9.1 and §23.2.2.4. Defaults take the declared element width
/// before evaluating either an unbased literal or an arithmetic expression.
#[test]
fn unpacked_defaults_evaluate_in_element_context() {
    let sim = simulate(
        r#"
module child #(parameter int N=2,
               parameter logic [3:0] A=4'd15, B=4'd1)
 (input logic [7:0] fill[N]='{default:'1},
  input logic [7:0] sums[N]='{N{A+B}});
 initial #1 $display("T|%h %h %h %h",fill[0],fill[1],sums[0],sums[1]);
endmodule
typedef logic [7:0] pair_t[2];
module child_alias(input pair_t fill='{default:'1});
 initial #1 $display("T|alias %h %h",fill[0],fill[1]);
endmodule
module top; child u(); child_alias v(); endmodule
"#,
        10,
    )
    .expect("array defaults elaborate");
    assert!(
        sim.output
            .iter()
            .any(|line| line.message == "T|ff ff 10 10")
    );
    assert!(sim.output.iter().any(|line| line.message == "T|alias ff ff"));
}

/// IEEE 1800 §7.6 and §23.3.3.1. Equal bit counts cannot make a packed
/// select and an unpacked port assignment-compatible.
#[test]
fn a_packed_select_is_not_an_unpacked_port_actual() {
    let error = simulate(
        r#"
typedef struct packed { logic [3:0] f; } word_t;
module child(input word_t a[2]); endmodule
module top; word_t [1:0][1:0] packed_words; child u(.a(packed_words[1])); endmodule
"#,
        10,
    )
    .err()
    .expect("reject incompatible port");
    assert!(
        error.contains("packed and unpacked array types are incompatible"),
        "{error}"
    );
}

/// IEEE 1800 §7.6 and §23.3.3.1. A packed port cannot implicitly flatten
/// a whole unpacked array, even when the total widths agree.
#[test]
fn an_unpacked_array_is_not_a_packed_port_actual() {
    let error = simulate(
        r#"
module child(input logic [7:0] data); endmodule
module top; logic [3:0] words[2]; child u(.data(words)); endmodule
"#,
        10,
    )
    .err()
    .expect("reject incompatible port");
    assert!(
        error.contains("packed and unpacked array types are incompatible"),
        "{error}"
    );
}

/// §23.4. Identically named nested interfaces and modules are independent.
#[test]
fn nested_definitions_are_local_to_the_declaring_module() {
    let sim = simulate(
        r#"
module a(output int i, output int j);
  interface bus; logic [3:0] x; endinterface
  module leaf(output int v); assign v = 5; endmodule
  bus b(); leaf l(j); initial #1 i = $bits(b.x);
endmodule
module b(output int i, output int j);
  interface bus; logic [7:0] x; endinterface
  module leaf(output int v); assign v = 9; endmodule
  bus b(); leaf l(j); initial #1 i = $bits(b.x);
endmodule
module top;
  int ai, aj, bi, bj;
  a u(ai, aj); b v(bi, bj);
  initial #2 $display("T|%0d %0d %0d %0d", ai, aj, bi, bj);
endmodule
"#,
        10,
    )
    .expect("nested definitions elaborate");
    assert!(sim.output.iter().any(|line| line.message == "T|4 5 8 9"));
}
