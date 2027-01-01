//! §8.7 / §8.23: a class may declare a method with the same name as the
//! class itself (constructor is always `new`). Bare calls inside the class
//! must dispatch to that method rather than constructing an instance, and
//! `Class::static_member` must resolve `Class` as the class type rather than
//! as the same-named method (including out-of-block definitions and package-
//! scoped classes). Cases 1 & 2 verified byte-for-byte against reference
//! simulators; Case 3 per §8.23.

use xezim::simulate;

fn run(src: &str) -> Vec<String> {
    simulate(src, 100_000)
        .unwrap_or_else(|e| panic!("simulate failed: {e}"))
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect()
}

#[test]
fn bare_call_to_method_named_like_class_interpreted_and_compiled() {
    let out = run(r#"
module top;
  class mon;
    string nm;
    int n;
    function new(string name = "built");
      nm = name;
      $display("new %s", name);
    endfunction
    virtual task mon();
      n++;
      $display("task mon of %s, call %0d", nm, n);
    endtask
    task run();
      fork
        mon();
      join
      mon();
    endtask
    task run_compiled();
      mon();
    endtask
  endclass
  initial begin
    mon m;
    m = new("a");
    m.run();
    m.run_compiled();
    m.mon();
    $display("calls %0d", m.n);
  end
endmodule
"#);
    assert_eq!(
        out,
        vec![
            "new a",
            "task mon of a, call 1",
            "task mon of a, call 2",
            "task mon of a, call 3",
            "task mon of a, call 4",
            "calls 4",
        ]
    );
}

#[test]
fn scoped_static_call_with_extern_method_named_like_class() {
    let out = run(r#"
module top;
  class mon;
    extern task mon();
    static function int twice(int x);
      return 2 * x;
    endfunction
  endclass
  task mon::mon();
    $display("t");
  endtask
  initial begin
    mon m;
    m = new;
    m.mon();
    $display("%0d", mon::twice(4));
  end
endmodule
"#);
    assert_eq!(out, vec!["t", "8"]);
}

#[test]
fn package_class_scoped_static_call_with_same_named_method() {
    let out = run(r#"
package p;
  class c;
    static function void show(int x); $display("p show %0d", x); endfunction
    static function int c(); $display("p c"); return 0; endfunction
    function void go(); c::show(1); endfunction
  endclass
endpackage
package q;
  class c;
    static function void show(int x); $display("q show %0d", x); endfunction
    static function int c(); $display("q c"); return 0; endfunction
    function void go(); c::show(2); endfunction
  endclass
endpackage
module top;
  initial begin
    p::c a;
    q::c b;
    a = new;
    b = new;
    a.go();
    b.go();
  end
endmodule
"#);
    assert_eq!(out, vec!["p show 1", "q show 2"]);
}
