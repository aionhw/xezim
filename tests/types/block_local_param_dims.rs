//! IEEE 1800-2023 §6.20.1, §9.3: a parameter declared in a procedural block
//! sizes the locals declared after it in the same block.
//!
//! A local sized by its block's own `localparam` (`localparam int n = 5;
//! logic [n-1:0] a;`) was one bit wide in the top module and in a module
//! without parameters, in an `initial` block, a named block and a task:
//! `$bits(a)` was 1 and `a = '1` stored 1. In a module with parameters it
//! was already right.

use xezim::simulate;

fn output(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

#[test]
fn block_parameter_sizes_locals_of_the_top_module() {
    let out = output(
        r#"
module top;
  localparam int M = 4;
  initial begin
    localparam int n = 5;
    parameter int q = 3;
    logic [n-1:0] a;
    logic [M-1:0] c;
    logic [q:0] d;
    a = '1; d = '1;
    $display("%0d %0d %0d %b %b", $bits(a), $bits(c), $bits(d), a, d);
  end
  initial begin : nb
    localparam int r = 7;
    logic [r-1:0] g;
    g = '1;
    #1 $display("%0d %b", $bits(g), g);
  end
  task automatic t;
    localparam int k = 6;
    logic [k-1:0] f;
    f = '1;
    $display("%0d %b", $bits(f), f);
  endtask
  initial #2 t();
endmodule
"#,
    );
    assert_eq!(out, ["5 4 4 11111 1111", "7 1111111", "6 111111"], "{out:?}");
}

#[test]
fn block_parameter_sizes_locals_of_a_module_without_parameters() {
    let out = output(
        r#"
module leaf;
  initial begin
    localparam int n = 5;
    logic [n-1:0] a;
    a = '1;
    $display("%0d %b", $bits(a), a);
  end
endmodule
module top;
  leaf u ();
endmodule
"#,
    );
    assert_eq!(out, ["5 11111"], "{out:?}");
}

#[test]
fn inner_block_parameter_shadows_the_outer_one() {
    let out = output(
        r#"
module top;
  initial begin
    localparam int n = 3;
    logic [n-1:0] a;
    begin : inner
      localparam int n = 6;
      logic [n-1:0] b;
      b = '1;
      $display("%0d %b", $bits(b), b);
    end
    a = '1;
    $display("%0d %b", $bits(a), a);
  end
endmodule
"#,
    );
    assert_eq!(out, ["6 111111", "3 111"], "{out:?}");
}
