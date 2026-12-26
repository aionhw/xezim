//! IEEE 1800-2023 §11.4.3, §18.5: a constraint on a quotient or a remainder
//! of a signed variable has solutions with the signs that the operators give.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// Every solution of the set is right, and both signs are reached.
#[test]
fn quotients_and_remainders() {
    let got = lines(
        r#"
module top;
  class C; rand int a; constraint c { a / 8 == 5; a % 8 == 3; } endclass
  class N; rand int a; constraint c { a / 8 == -5; a % 8 == -3; } endclass
  class Z; rand int a; constraint c { a / 8 == 0; a != 0; } endclass
  class R; rand int a, b; constraint c { a % 5 == b; a inside {[-20:20]}; b < 0; } endclass
  class B; rand byte a; rand byte unsigned u; constraint c { a / 3 > 10; u / 3 > 80; } endclass
  C c = new; N n = new; Z z = new; R r = new; B y = new; int bad = 0, neg = 0, pos = 0;
  initial begin
    if (!c.randomize() || c.a != 43) bad++;
    if (!n.randomize() || n.a != -43) bad++;
    repeat (40) begin
      if (!z.randomize() || z.a == 0 || z.a < -7 || z.a > 7) bad++;
      if (z.a < 0) neg++; else pos++;
      if (!r.randomize() || r.a % 5 != r.b || r.b >= 0 || r.a < -20 || r.a > 20) bad++;
      if (!y.randomize() || y.a / 3 <= 10 || y.u / 3 <= 80) bad++;
    end
    $display("T|%0d %0d %0d", bad, neg > 0, pos > 0);
  end
endmodule
"#,
    );
    assert_eq!(got, ["0 1 1"]);
}

/// A set without a solution still fails.
#[test]
fn an_unsatisfiable_quotient() {
    let got = lines(
        r#"
module top;
  class C; rand int a; constraint c { a / 8 == 5; a < 40; } endclass
  class D; rand int a; constraint c { a % 8 == 9; } endclass
  C c = new; D d = new;
  initial begin $display("T|%0d", c.randomize()); $display("T|%0d", d.randomize()); end
endmodule
"#,
    );
    assert_eq!(got, ["0", "0",]);
}
