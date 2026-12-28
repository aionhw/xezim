//! §30.4.4.1, §31.7: conditions made of one-bit signals and comparisons with
//! `1'b0` and `1'b1`, joined by `&&`, are evaluated from the signals. They
//! select the same path, or enable the same check, as the general expression.
//! An x or z path condition enables its path.
use xezim::simulate;

/// The delay of `a => y` for each value `{b, c}` of 00, 01, 10, 11, 0x, 1x,
/// x0, x1: 3 when `cond` enables the path, else 7 (`ifnone`).
fn delays(cond: &str) -> String {
    let src = format!(
        "`timescale 1ns/1ns
module cell3(input a, b, c, input [1:0] v, output y);
  buf (y, a);
  specify
    if ({cond}) (a => y) = 3;
    ifnone (a => y) = 7;
  endspecify
endmodule
module tb;
  reg a = 0, b = 0, c = 0; wire y; integer t;
  cell3 u(a, b, c, {{b, c}}, y);
  always @(y) if ($time > 10) $write(\"%0d\", $time - t);
  task go(input x, input z);
    begin b = x; c = z; #10 t = $time; a = ~a; #10; end
  endtask
  initial begin
    $write(\"D|\"); #10;
    go(0, 0); go(0, 1); go(1, 0); go(1, 1);
    go(0, 1'bx); go(1, 1'bx); go(1'bx, 0); go(1'bx, 1);
    $display(\"\"); $finish;
  end
endmodule
"
    );
    let result = simulate(&src, 1_000_000).expect("simulate failed");
    let out: String = result.output.iter().map(|o| o.message.as_str()).collect();
    let line = out.split("D|").nth(1).unwrap_or_else(|| panic!("no result: {out}"));
    line.chars().take_while(char::is_ascii_digit).collect()
}

#[test]
fn a_condition_of_terms_selects_the_path_its_value_enables() {
    //                               00 01 10 11 0x 1x x0 x1
    assert_eq!(delays("b"), "77337333");
    assert_eq!(delays("!b"), "33773733");
    assert_eq!(delays("b == 1'b1"), "77337333");
    assert_eq!(delays("1'b0 == b"), "33773733");
    assert_eq!(delays("b != 1'b1"), "33773733");
    assert_eq!(delays("b === 1'b1"), "77337377");
    assert_eq!(delays("b !== 1'b1"), "33773733");
    assert_eq!(delays("b && c"), "77737373");
    assert_eq!(delays("b == 1'b1 && c == 1'b0"), "77377337");
    assert_eq!(delays("(b == 1'b0) && !c"), "37773737");
    assert_eq!(delays("b === 1'b1 && c === 1'b0"), "77377777");
}

/// Forms that are not terms: a bit-select, a bitwise operator, `||`.
#[test]
fn other_conditions_are_evaluated_as_expressions() {
    assert_eq!(delays("v[1] == 1'b1 && v[0] == 1'b0"), "77377337");
    assert_eq!(delays("v == 2'b10"), "77377337");
    assert_eq!(delays("b & ~c"), "77377337");
    assert_eq!(delays("b || c"), "73333333");
}

/// §11.6.1: a condition is evaluated at its own width. `~` and `~^` of
/// one-bit operands were 32 bits wide, never 0, and always enabled the path.
#[test]
fn an_inverted_condition_can_disable_the_path() {
    //                               00 01 10 11 0x 1x x0 x1
    assert_eq!(delays("~b"), "33773733");
    assert_eq!(delays("~(b & c)"), "33373333");
    assert_eq!(delays("b ~^ c"), "37733333");
    assert_eq!(delays("~v[1]"), "33773733");
    assert_eq!(delays("~v"), "33373333");
}

/// §31.7: a conjunction in a timing check must be known true. Exercise
/// both the signal terms and the equivalent general expression.
#[test]
fn timing_check_conjunction_with_unknown_inputs() {
    for condition in ["b == 1'b1 && c === 1'b1", "(b & 1'b1) && (c === 1'b1)"] {
        let src = format!(
            "`timescale 1ns/1ps
module cell3(input ck, d, b, c);
  specify
    $setup(d, posedge ck &&& ({condition}), 2);
  endspecify
endmodule
module tb;
  reg ck = 0, d = 0, b, c;
  cell3 u(ck, d, b, c);
  task automatic pulse(input x, y);
    b = x; c = y;
    #5 d = ~d;
    #1 ck = 1;
    #4 ck = 0;
  endtask
  initial begin
    pulse(1'bx, 1);
    pulse(1, 1);
    pulse(1, 1'bz);
    pulse(0, 1);
    $finish;
  end
endmodule"
        );
        let sim = simulate(&src, 100_000).unwrap();
        let violations: Vec<_> = sim.output.iter()
            .filter(|o| o.message.contains("$setup") && o.message.contains("violation"))
            .map(|o| o.message.as_str())
            .collect();
        assert_eq!(violations.len(), 1, "{condition}: {violations:?}");
        assert!(violations[0].contains("at time 16 ns"), "{violations:?}");
    }
}
