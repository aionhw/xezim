//! IEEE 1800-2023 §11.4.11 (Table 7-1 / object-handle default): when a
//! `?:` condition is X/z and either arm is a CLASS HANDLE, the result is
//! indeterminate and resolves to the default (null) handle — NOT a bit-wise
//! merge of the two 32-bit handle ids, which XORs distinct ids into an X-bit
//! bogus handle and makes `r == null` read `x` instead of `1`. Issue #2026
//! item 1. Expected `cr_eq=1` follows the issue's documented IEEE 1800-2023
//! reading (the reference simulator prints `cr_eq=0`; see the comment).

use xezim::simulate;

fn sim_lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 500).unwrap_or_else(|e| panic!("simulation failed: {e}\n{src}"));
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn x_conditional_on_class_handle_resolves_to_null() {
    let src = r#"
class C;
  int id;
endclass

module top;
  C c1 = new, c2 = new, cr;
  initial begin
    // X condition on two distinct, non-null handles => default (null).
    cr = 1'bx ? c1 : c2;
    $display("cr_eq=%b", cr == null);

    // Z condition behaves the same as X for the conditional.
    cr = 1'bz ? c1 : c2;
    $display("cr_eq_z=%b", cr == null);

    cr = 1'bx ? c1 : c1;
    $display("same_eq=%b", cr == c1);

    // A known condition still picks the taken arm (non-null).
    cr = 1'b1 ? c1 : c2;
    $display("known_eq=%b", cr == null);
  end
endmodule
"#;
    let lines = sim_lines(src);
    assert_eq!(
        lines,
        vec!["cr_eq=1", "cr_eq_z=1", "same_eq=1", "known_eq=0"],
        "\n--- source ---\n{src}\n--- output ---\n{lines:#?}"
    );
}