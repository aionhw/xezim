//! §8.7: a derived class's property EXPLICIT default initializers run only
//! AFTER its `super.new(...)` completes. So the verbatim LRM example —
//! `D::new` calling `super.new(d3)` before `d3`'s `= 6` initializer has run —
//! passes the still-uninitialized `d3` (default 0) into the base constructor,
//! and `c3` holds undefined, not the folded `6`. Before the fix, the constant
//! initializers were pre-seeded onto the instance before any constructor ran,
//! so `super.new(d3)` saw `d3 == 6` and printed `c3=6`.
#[test]
fn derived_property_initializers_run_after_super_new() {
    let result = xezim::simulate(
        r#"
class C;
  int c1 = 1;
  int c2 = 1;
  int c3 = 1;
  function new(int a);
    c2 = 2;
    c3 = a;
  endfunction
endclass
class D extends C;
  int d1 = 4;
  int d2 = c2;
  int d3 = 6;
  function new;
    super.new(d3);
  endfunction
endclass
module t;
  initial begin
    D d = new();
    $display("c1=%0d c2=%0d c3=%0d d1=%0d d2=%0d d3=%0d",
             d.c1, d.c2, d.c3, d.d1, d.d2, d.d3);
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
    assert_eq!(lines, ["c1=1 c2=2 c3=0 d1=4 d2=2 d3=6"]);
}

/// §8.7: the base-class property initializers run when the base's `new`
/// body begins (before its body executes), and are visible to it; a derived
/// class with an implicit super.new and no user body still initializes its
/// own properties after the base finishes.
#[test]
fn implicit_super_new_initializes_derived_defaults() {
    let result = xezim::simulate(
        r#"
class A;
  int a1 = 5;
  function new();
    $display("A a1=%0d", a1);
  endfunction
endclass
class B extends A;
  int b1 = 7;
  function new();
    super.new();
    $display("B b1=%0d a1=%0d", b1, a1);
  endfunction
endclass
module t;
  initial begin
    B b = new();
    $display("final=%0d", b.b1);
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
    assert_eq!(lines, ["A a1=5", "B b1=7 a1=5", "final=7"]);
}