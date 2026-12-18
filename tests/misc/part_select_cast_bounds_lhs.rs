//! §11.5.1, §6.24.1: the bounds of a part-select target are constant
//! expressions, casts included (`a[unsigned'(63):unsigned'(0)]`,
//! `c[int'(63):0]`). In a continuous assignment or an always_comb the
//! compiled store did not fold a cast bound, took the 32-bit default
//! width for the target, and wrote only the low 32 bits.
use xezim::simulate;

#[test]
fn part_select_target_with_cast_bounds_writes_every_bit() {
    let out: Vec<String> = simulate(
        r#"
module top;
  logic [63:0] a, b, c, d, e, f;
  assign a[unsigned'(63):unsigned'(0)] = 64'hfff0000012345678;
  assign b[63:unsigned'(0)]            = 64'hfff0000012345678;
  assign c[int'(63):0]                 = 64'hfff0000012345678;
  assign d[$unsigned(63):0]            = 64'hfff0000012345678;
  always_comb e[unsigned'(63):unsigned'(0)] = 64'hfff0000012345678;
  assign f[unsigned'(47):unsigned'(8)] = 40'h0012345678;
  initial #1 $display("T|%h %h %h %h %h %h", a, b, c, d, e, f);
endmodule
"#,
        100,
    )
    .expect("simulate")
    .output
    .iter()
    .map(|l| l.message.clone())
    .filter(|m| m.starts_with("T|"))
    .collect();
    assert_eq!(
        out,
        ["T|fff0000012345678 fff0000012345678 fff0000012345678 fff0000012345678 fff0000012345678 xxxx0012345678xx"]
    );
}
