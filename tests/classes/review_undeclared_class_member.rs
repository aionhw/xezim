//! §8.4, §8.6 review guards for the undeclared-member check: the built-in
//! classes (§15.4, §15.5, §9.7), classes of the same name in two modules,
//! package classes, and `this` in an inline constraint (§18.7) are
//! accepted; a member read in a condition, a loop test or a task argument
//! is checked like any other.
use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).expect("simulate");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn built_in_classes_are_not_checked() {
    let out = lines(
        r#"
module tb;
  mailbox #(int) mb = new;
  semaphore s = new(1);
  process p;
  int v;
  initial begin
    p = process::self();
    mb.put(3); mb.get(v); void'(mb.try_get(v));
    s.get(1); s.put(1); void'(s.try_get(1));
    p.srandom(5);
    $display("B %0d %0d %0d", v, mb.num(), p.status() == process::RUNNING);
  end
endmodule
"#,
    );
    assert!(out.iter().any(|l| l == "B 3 0 1"), "{out:?}");
}

#[test]
fn classes_of_one_name_in_two_modules_and_package_classes_are_accepted() {
    let out = lines(
        r#"
package pk; class B; int b = 1; endclass class C extends B; int c = 2; endclass endpackage
module m1; class C; int y = 2; endclass C h; initial begin h = new; $display("M1 %0d", h.y); end endmodule
module m2; class C; int z = 3; endclass C h; initial begin h = new; $display("M2 %0d", h.z); end endmodule
module tb;
  pk::C g;
  m1 u1(); m2 u2();
  initial begin g = new; $display("PK %0d", g.b + g.c); end
endmodule
"#,
    );
    for want in ["M1 2", "M2 3", "PK 3"] {
        assert!(out.iter().any(|l| l == want), "{want}: {out:?}");
    }
}

#[test]
fn this_in_an_inline_constraint_names_the_randomized_object() {
    let out = lines(
        r#"
class C; rand int x; int lim = 5; endclass
class D;
  function void go(C c);
    void'(c.randomize() with { x < this.lim; x > 0; });
    $display("I %0d", c.x > 0 && c.x < 5);
  endfunction
endclass
module tb; C c; D d; initial begin c = new; d = new; d.go(c); end endmodule
"#,
    );
    assert!(out.iter().any(|l| l == "I 1"), "{out:?}");
}

#[test]
fn members_read_in_conditions_and_arguments_are_checked() {
    let src = r#"
class C; int a; endclass
module tb; C c;
  initial begin
    c = new;
    if (c.nope) $display("x");
    while (c.nope2 < 0) ;
    $display("%0d", c.nope3);
  end
endmodule
"#;
    let e = match simulate(src, 10) {
        Ok(_) => panic!("accepted"),
        Err(e) => e,
    };
    for m in ["'nope'", "'nope2'", "'nope3'"] {
        assert!(
            e.contains(&format!("{m} is not a member of class 'C'")),
            "{m}: {e}"
        );
    }
}
