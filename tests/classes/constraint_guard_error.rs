//! §18.5.13 (Fig. 18-3): a constraint guard whose evaluation errors
//! (a read through a null handle) is ERROR and the constraint fails, so
//! randomize() returns 0 — unless a definite operand overrides the
//! error: FALSE && ERROR is FALSE and TRUE || ERROR is TRUE.

use xezim::simulate;

fn run(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).expect("simulate");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn error_guard_fails_randomize() {
    // FALSE || ERROR = ERROR; TRUE && ERROR = ERROR; !ERROR = ERROR.
    for guard in ["a.x == 5 || b.x == 5", "a.x == 8 && b.x == 5", "!(b.x == 5)"] {
        let src = format!(
            r#"
class A; int x; endclass
class T;
  rand int x, y;
  A a; A b;
  constraint c {{ ({guard}) -> (x + y == 10);
                  x inside {{[0:20]}}; y inside {{[0:20]}}; }}
endclass
module t;
  initial begin
    T o; int st;
    o = new; o.a = new; o.a.x = 8; o.b = null;
    st = o.randomize();
    $display("R|%0d", st);
  end
endmodule
"#
        );
        let out = run(&src);
        assert!(
            out.iter().any(|m| m == "R|0"),
            "guard {guard}: {out:?}"
        );
    }
}

#[test]
fn definite_operand_overrides_error_guard() {
    // FALSE && ERROR = FALSE (implication holds vacuously);
    // TRUE || ERROR = TRUE (consequent must hold).
    let src = r#"
class A; int x; endclass
class T;
  rand int x, y;
  A a; A b;
  constraint c { (a.x == 5 && b.x == 5) -> (x + y == 10);
                 (a.x == 8 || b.x == 5) -> (x + y == 12);
                 x inside {[0:20]}; y inside {[0:20]}; }
endclass
module t;
  initial begin
    T o; int st;
    o = new; o.a = new; o.a.x = 8; o.b = null;
    st = o.randomize();
    $display("R|%0d %0d", st, o.x + o.y);
  end
endmodule
"#;
    let out = run(src);
    assert!(out.iter().any(|m| m == "R|1 12"), "{out:?}");
}
