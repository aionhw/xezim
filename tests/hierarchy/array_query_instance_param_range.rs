//! §20.7, §23.10: `$high(d)` / `$left(d)` of `logic [W-1:0] d` in a module
//! below the top are constants of the instance. The compiled continuous
//! assignment and always_comb folded the query with the design's parameter
//! table, which holds `W` only under the instance's name (`u.W`), so the
//! query did not fold and the bit select `d[$high(d)]` read x.
use xezim::simulate;

#[test]
fn high_and_left_of_a_parameter_sized_variable_in_a_submodule() {
    let out: Vec<String> = simulate(
        r#"
module sub #(parameter W = 8) (input logic [7:0] x);
  logic [W-1:0] d; logic za, zc, zl;
  logic [3:0] h;
  assign d  = x;
  assign za = d[$high(d)];
  always_comb zc = d[$high(d)];
  assign zl = d[$left(d)];
  assign h  = $high(d);
  initial #1 $display("T|%b %b %b %0d", za, zc, zl, h);
endmodule
module top; sub u(.x(8'h82)); endmodule
"#,
        100,
    )
    .expect("simulate")
    .output
    .iter()
    .map(|l| l.message.clone())
    .filter(|m| m.starts_with("T|"))
    .collect();
    assert_eq!(out, ["T|1 1 1 7"]);
}
