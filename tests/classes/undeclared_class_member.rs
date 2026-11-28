//! IEEE 1800-2017 §8.4, §8.6: a member reached through a class handle must
//! be declared in the handle's class or a base class. xezim accepted any
//! name: `c.nope()` did nothing and read 0, `c.b = 1` wrote nowhere, and the
//! run passed, whether or not the code ran. The reference simulator rejects
//! it (`Class method 'nope' not found in class 'C'`). Classes whose chain is
//! not fully visible or is parameterized are not checked.
use xezim::simulate;

const C: &str = "class B; int pb; function void fb(); endfunction endclass\n\
                 class C extends B; int a; function void f(); endfunction endclass\n";

fn rejected(body: &str) -> String {
    let src = format!(
        "{C}module tb;\n  C c; int v;\n  initial begin\n    c = new;\n{body}\n  end\nendmodule\n"
    );
    match simulate(&src, 10) {
        Ok(_) => panic!("accepted: {body}"),
        Err(e) => e,
    }
}

/// The issue's case: the call sits in a branch that never runs.
#[test]
fn a_call_to_an_undeclared_method_in_an_unreached_branch_is_rejected() {
    let e = rejected("    if (0) c.nope();");
    assert!(e.contains("'nope' is not a member of class 'C'"), "{e}");
}

#[test]
fn a_call_to_an_undeclared_method_that_runs_is_rejected() {
    let e = rejected("    c.nope();");
    assert!(e.contains("'nope' is not a member of class 'C'"), "{e}");
    let e = rejected("    v = c.nope();");
    assert!(e.contains("'nope' is not a member of class 'C'"), "{e}");
}

#[test]
fn an_undeclared_property_is_rejected() {
    let e = rejected("    c.b = 1;");
    assert!(e.contains("'b' is not a member of class 'C'"), "{e}");
    let e = rejected("    v = c.pb + c.q;");
    assert!(e.contains("'q' is not a member of class 'C'"), "{e}");
}

#[test]
fn an_undeclared_member_through_this_is_rejected() {
    let src = "class D; function void g(); this.nope(); endfunction endclass\n\
               module tb; initial $display(\"x\"); endmodule\n";
    let e = match simulate(src, 10) {
        Ok(_) => panic!("accepted"),
        Err(e) => e,
    };
    assert!(e.contains("'nope' is not a member of class 'D'"), "{e}");
}

/// Guard: inherited members, constraints, covergroups, built-in methods,
/// class-scope enum literals and parameters, and members of a class with a
/// parameterized base are all accepted.
#[test]
fn declared_inherited_and_built_in_members_are_accepted() {
    let src = r#"
class P #(int W = 4); int pw = W; function int fp(); return W; endfunction endclass
class B; int pb = 1; function int fb(); return 2; endfunction endclass
class C extends B;
  localparam int L = 3;
  typedef enum { E0, E1 } e_t;
  rand bit [3:0] r;
  int a = 4;
  constraint cn { r < 8; }
  covergroup cg; coverpoint a; endgroup
  function new(); super.new(); cg = new; endfunction
  function int f(); return this.a + this.pb; endfunction
endclass
class D extends P #(8); endclass
module tb;
  C c; D d; int v;
  initial begin
    c = new; d = new;
    c.cn.constraint_mode(0);
    c.r.rand_mode(1);
    c.srandom(1);
    void'(c.randomize());
    c.cg.sample();
    v = c.pb + c.fb() + c.f() + c.L + c.E1 + d.pw + d.fp();
    $display("GUARD %0d", v);
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("simulate");
    let out: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert!(out.iter().any(|l| l == "GUARD 28"), "{out:?}");
}

/// Guard: `this` in an out-of-block body of a nested class names the nested
/// class, and `rand_mode` on a random struct member is the built-in method
/// (§8.24, §18.8).
#[test]
fn nested_out_of_block_bodies_and_struct_rand_mode_are_accepted() {
    let src = r#"
class O;
  class I;
    int k;
    extern function new(int k);
  endclass
  function I::new(int k); this.k = k; endfunction
endclass
typedef struct packed { bit [3:0] v; } s_t;
class R; rand s_t s; endclass
module tb;
  O::I i; R r;
  initial begin
    i = new(5); r = new;
    r.s.rand_mode(0);
    $display("NESTED %0d", i.k);
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("simulate");
    let out: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert!(out.iter().any(|l| l == "NESTED 5"), "{out:?}");
}
