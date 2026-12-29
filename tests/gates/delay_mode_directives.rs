//! IEEE 1800-2023 Annex E.6, E.7: `` `delay_mode_zero `` and
//! `` `delay_mode_unit `` set the structural delays of the modules declared
//! after them to 0, or to 1 where they are not 0. The directives had no
//! effect.

use xezim::simulate;

/// The times at which the design prints its `n ...` lines.
fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 1_000_000).expect("simulate failed");
    sim.output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("n "))
        .collect()
}

/// `dcell` (a gate, a net delay, a continuous assignment and a module path)
/// under `directive`, next to `plain`, which follows a `resetall`.
fn design(directive: &str) -> String {
    format!(
        r#"
`timescale 1ns/1ns
{directive}
module dcell(a, g, n, c, p);
  input a;
  output g, n, c, p;
  not #5 (g, a);
  wire #6 n = a;
  assign #7 c = a;
  buf (p, a);
  specify (a => p) = 8; endspecify
endmodule
`resetall
`timescale 1ns/1ns
module plain(input a, output g);
  not #5 (g, a);
endmodule
module tb;
  reg a = 0;
  wire g, n, c, p, q;
  dcell u(a, g, n, c, p);
  plain w(a, q);
  initial #20 a = 1;
  always @(g) if ($time > 10) $display("n g %0t", $time);
  always @(n) if ($time > 10) $display("n n %0t", $time);
  always @(c) if ($time > 10) $display("n c %0t", $time);
  always @(p) if ($time > 10) $display("n p %0t", $time);
  always @(q) if ($time > 10) $display("n q %0t", $time);
  initial #50 $finish;
endmodule
"#
    )
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

#[test]
fn zero_mode_drops_the_delays_of_the_modules_after_it() {
    assert_eq!(
        sorted(lines(&design("`delay_mode_zero"))),
        ["n c 20", "n g 20", "n n 20", "n p 20", "n q 25"]
    );
}

#[test]
fn unit_mode_makes_each_delay_one() {
    assert_eq!(
        sorted(lines(&design("`delay_mode_unit"))),
        ["n c 21", "n g 21", "n n 21", "n p 21", "n q 25"]
    );
}

#[test]
fn without_a_directive_the_delays_hold() {
    for directive in ["", "`delay_mode_path", "`delay_mode_distributed"] {
        assert_eq!(
            sorted(lines(&design(directive))),
            ["n c 27", "n g 25", "n n 26", "n p 28", "n q 25"],
            "{directive}"
        );
    }
}
