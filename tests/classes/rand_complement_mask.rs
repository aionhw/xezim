//! Reproduction for issue #2903: `(b & ~a) == 0` is satisfiable (`a = b = 0`)
//! even when the upper 32 bits of both 64-bit vectors are fixed to zero.
#[test]
fn complement_masked_equality_solves() {
    let result = xezim::simulate(
        r#"
class item;
  rand bit [63:0] a, b;
  constraint c { a[63:32] == 0; b[63:32] == 0; (b & ~a) == 0; }
endclass

class masked;
  rand bit [63:0] a, b;
  constraint c {
    (a & 64'hFFFF_FFFF_0000_0000) == 0;
    (b & 64'hFFFF_FFFF_0000_0000) == 0;
    (b & ~a) == 0;
  }
endclass

class reversed;
  rand bit [63:0] a, b;
  constraint c { a[63:32] == 0; b[63:32] == 0; (a & ~b) == 0; }
endclass

module top;
  initial begin
    item o = new;
    masked m = new;
    reversed r = new;
    int n = 0;
    int nm = 0;
    int nr = 0;
    int bad = 0;
    repeat (200) begin
      if (o.randomize()) begin
        n++;
        if ((o.b & ~o.a) != 0) bad++;
      end
      if (m.randomize()) begin
        nm++;
        if ((m.b & ~m.a) != 0) bad++;
      end
      if (r.randomize()) begin
        nr++;
        if ((r.a & ~r.b) != 0) bad++;
      end
    end
    if (n == 200 && nm == 200 && nr == 200 && bad == 0) $display("TEST PASSED");
    else $display("TEST FAILED: %0d/%0d/%0d of 200 succeeded, %0d violating values", n, nm, nr, bad);
    $finish;
  end
endmodule
"#,
        100_000,
    )
    .unwrap();

    let lines: Vec<_> = result.output.iter().map(|e| e.message.as_str()).collect();
    assert_eq!(lines, ["TEST PASSED"], "{:?}", lines);
}

/// §11.4.8, §18.5: a nonzero mask needs at least one bit set only on
/// the uncomplemented side. Equal bits do not witness that inequality.
#[test]
fn complement_masked_inequality_requires_a_difference() {
    let result = xezim::simulate(
        r#"
class mask;
  rand bit [7:0] a, b;
  constraint c { (b & ~a) != 0; }
endclass
module top;
  initial begin
    mask m = new;
    int ok = m.randomize() with { a == 8'h00; b == 8'hff; };
    $display("possible %0d", ok);
    ok = m.randomize() with { a == 8'hff; b == 8'hff; };
    $display("impossible %0d", ok);
  end
endmodule
"#,
        100,
    )
    .unwrap();
    let lines: Vec<_> = result.output.iter().map(|o| o.message.as_str()).collect();
    assert!(
        lines.contains(&"possible 1") && lines.contains(&"impossible 0"),
        "{lines:?}"
    );
}
