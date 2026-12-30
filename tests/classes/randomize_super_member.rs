//! IEEE 1800-2017 §8.15/§18.7: `super.member` in a constraint names the
//! inherited member of the randomized object. It was not recognized as a
//! random variable, so `randomize() with {super.x < 5}` (and a class
//! constraint written the same way) reported "no solution" although the
//! plain and `this.` spellings solve.

#[test]
fn super_member_in_inline_and_class_constraints_solves() {
    let result = xezim::simulate(
        r#"
class B1;
  rand int x;
  constraint cx { x >= 0; x < 100; }
endclass
class D1 extends B1;
endclass
class D2 extends B1;
  constraint cd { super.x < 5; }
endclass
module t;
  D1 f;
  D2 g;
  int s;
  initial begin
    f = new();
    s = f.randomize() with { super.x < 5; };
    $display("inline s=%0d ok=%0d", s, (f.x >= 0 && f.x < 5));
    g = new();
    s = g.randomize();
    $display("class s=%0d ok=%0d", s, (g.x >= 0 && g.x < 5));
    $finish;
  end
endmodule
"#,
        100_000,
    )
    .unwrap();
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|entry| entry.message.as_str())
        .collect();
    assert!(lines.contains(&"inline s=1 ok=1"), "{lines:?}");
    assert!(lines.contains(&"class s=1 ok=1"), "{lines:?}");
}
