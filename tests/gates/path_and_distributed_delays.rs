//! §30.6: when a module has both module path delays and distributed delays
//! (on its primitives), the larger of the two applies to each path. The two
//! were added together.

use xezim::simulate;

#[test]
fn the_larger_of_path_and_distributed_delay_applies() {
    let src = r#"
`timescale 1ns/1ns
module short_inside(input a, output y);
  wire m;
  buf #2 (m, a);
  buf (y, m);
  specify (a => y) = 6; endspecify
endmodule
module long_inside(input a, output y);
  wire m;
  buf #9 (m, a);
  buf (y, m);
  specify (a => y) = 6; endspecify
endmodule
module tb;
  reg a = 0;
  wire y, y2;
  short_inside u(a, y);
  long_inside u2(a, y2);
  always @(y) $display("n y %0t %b", $time, y);
  always @(y2) $display("n y2 %0t %b", $time, y2);
  initial begin #10 a = 1; #50 $finish; end
endmodule
"#;
    let sim = simulate(src, 1_000_000).expect("simulate failed");
    let out: Vec<String> = sim
        .output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("n "))
        .collect();
    assert_eq!(out, ["n y 6 0", "n y2 9 0", "n y 16 1", "n y2 19 1"]);
}
