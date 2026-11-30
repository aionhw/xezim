//! §8.12: a shallow copy copies the object's randomization state (the
//! `rand_mode` of random variables and the `constraint_mode` of constraints)
//! and shares instance handles, including a bound virtual-interface property.
//! Before the fix, `rand_mode_disabled`/`constraint_mode_disabled` were keyed
//! by handle but never re-keyed onto a shallow copy, so the copy read back
//! enabled (`rand_mode(0)` / `constraint_mode(0)` on the source leaked only to
//! the source), and a bound `virtual I vi` property lost its binding in the
//! copy, so a write through the copy no longer reached the interface the
//! source saw.
#[test]
fn shallow_copy_preserves_rand_and_constraint_mode() {
    let result = xezim::simulate(
        r#"
class C;
  rand bit rx;
  rand bit rx2;
  constraint c1 { rx == 1; }
  function void show(string tag);
    $display("%s rx=%0d rx2=%0d c1=%0d", tag,
             this.rx.rand_mode(), this.rx2.rand_mode(), this.c1.constraint_mode());
  endfunction
endclass
module t;
  initial begin
    C p1 = new();
    C p2;
    p1.rx.rand_mode(0);
    p1.c1.constraint_mode(0);
    p2 = new p1;
    p1.show("p1");
    p2.show("p2");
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
    // §8.12: the copy inherits the source's rand/constraint mode.
    assert_eq!(
        lines,
        ["p1 rx=0 rx2=1 c1=0", "p2 rx=0 rx2=1 c1=0"]
    );
}

#[test]
fn shallow_copy_shares_a_bound_virtual_interface() {
    let result = xezim::simulate(
        r#"
interface I;
  logic a;
endinterface
class C;
  virtual I vi;
  function new(input virtual I v);
    vi = v;
  endfunction
endclass
module t;
  I ii();
  initial begin
    C p1 = new(ii);
    C p2;
    p2 = new p1;
    // §8.12: instance handles are copied — both names reach the same
    // interface instance, so a write through the copy is visible through it.
    p2.vi.a = 1'b1;
    if (p1.vi.a == 1'b1) $display("shared");
    else $display("indep");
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
    assert_eq!(lines, ["shared"]);
}