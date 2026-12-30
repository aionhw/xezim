//! IEEE 1800-2023 Chapter 8 / §23 scoping regressions (Wave 3, Item C3):
//!
//! 1. §8.25/§6.18: a class-static write through a typedef that names a
//!    PACKAGE class must hit that package class even when a same-leaf local
//!    class shadows the bare name (`typedef p1::C t1; t1::x = 100;` with a
//!    module-local `class C`).
//! 2. §8.23: an unqualified call inside a NESTED class method to a static
//!    method of an enclosing lexical class must resolve through the outer
//!    class chain (`Outer::Inner::peek` calls `Outer::sfun`).
//! 3. §27.4: a class declared inside a `for (genvar ...)` generate loop gets
//!    a per-iteration copy, so its captured local variables do not collapse
//!    onto one shared class entry.

use xezim::simulate;

fn u(sim: &xezim::compiler::Simulator, n: &str) -> u64 {
    sim.get_signal(n)
        .or_else(|| sim.get_signal(&format!("top.{}", n)))
        .unwrap_or_else(|| panic!("signal not found: {}", n))
        .to_u64()
        .unwrap_or_else(|| panic!("{} not u64-able", n))
}

#[test]
fn pkg_class_typedef_static_write_shadows_local() {
    let src = r#"
package p1;
  class C;
    static int x = 11;
  endclass
endpackage
module top;
  class C; static int x = 21; endclass
  typedef p1::C t1;
  typedef C t2;
  int p1v, localv;
  initial begin
    t1::x = 100;
    #1;
    p1v = t1::x;
    localv = t2::x;
  end
endmodule
"#;
    let sim = simulate(src, 50).expect("simulate failed");
    assert_eq!(
        u(&sim, "p1v"),
        100,
        "typedef to package class must write the package class, not the shadowing local class"
    );
    assert_eq!(
        u(&sim, "localv"),
        21,
        "local class static must be untouched"
    );
}

#[test]
fn nested_class_unqualified_outer_static_call() {
    let src = r#"
class Outer;
  static function int sfun(); return 6; endfunction
  class Inner;
    function int peek(); return sfun(); endfunction
  endclass
endclass
module top;
  Outer::Inner inn = new;
  int got;
  initial begin
    #1;
    got = inn.peek();
  end
endmodule
"#;
    let sim = simulate(src, 50).expect("simulate failed");
    assert_eq!(
        u(&sim, "got"),
        6,
        "nested class must reach outer class's static method"
    );
}

#[test]
fn class_in_generate_for_gets_per_iteration_env() {
    let src = r#"
module sub #(parameter int P = 1);
  for (genvar i = 0; i < 2; i++) begin : g
    int v = 10 * P + i;
    class GC;
      function int get(); return v; endfunction
    endclass
    GC h = new;
  end
endmodule
module top;
  int a0, a1;
  sub #(1) u1();
  initial begin
    #2;
    a0 = u1.g[0].h.get();
    a1 = u1.g[1].h.get();
  end
endmodule
"#;
    let sim = simulate(src, 50).expect("simulate failed");
    assert_eq!(
        u(&sim, "a0"),
        10,
        "generate iteration 0 class must capture its own v=10"
    );
    assert_eq!(
        u(&sim, "a1"),
        11,
        "generate iteration 1 class must capture its own v=11"
    );
}