//! §8.4 — a non-virtual method through a null handle still runs (bound to the
//! receiver's declared class), but a bare or `this.` non-static property
//! access inside its body dereferences the null `this` and is a runtime fatal,
//! exactly as the reference simulator (which SIGSEGV-fatals and stops at the
//! access) does. `return x;` and `return this.x;` (as well as writes) must
//! fault — not silently evaluate to 0 or drop.

use xezim::simulate;

#[test]
fn null_this_bare_property_read_is_fatal() {
    let src = r#"
class C;
  int x = 7;
  function int get_x();
    return x;          // reads `this.x` through a null `this`
  endfunction
endclass
module tb;
  C p;
  initial begin
    $display("T|pre");
    p = null;
    $display("T|call", p.get_x());
    $display("T|post");
  end
endmodule
"#;
    let sim = simulate(src, 20).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert!(
        msgs.iter().any(|m| m.contains("null object dereference")),
        "null-deref reported: {msgs:?}"
    );
    assert!(msgs.iter().any(|m| m == "T|pre"));
    assert!(
        !msgs.iter().any(|m| m == "T|post"),
        "sim must stop at the deref"
    );
}

#[test]
fn null_this_explicit_property_read_is_fatal() {
    let src = r#"
class C;
  int x = 7;
  function int get_x();
    return this.x;     // `this` is null
  endfunction
endclass
module tb;
  C p;
  initial begin
    $display("T|pre");
    p = null;
    $display("T|call", p.get_x());
    $display("T|post");
  end
endmodule
"#;
    let sim = simulate(src, 20).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert!(
        msgs.iter().any(|m| m.contains("null object dereference")),
        "null-deref reported: {msgs:?}"
    );
    assert!(msgs.iter().any(|m| m == "T|pre"));
    assert!(
        !msgs.iter().any(|m| m == "T|post"),
        "sim must stop at the deref"
    );
}

#[test]
fn null_this_shadowed_and_string_property_read_is_fatal() {
    let src = r#"
class B;
  string s = "hi";
endclass
class D extends B;
  string s = "bye";
  function string get_s();
    return s;
  endfunction
endclass
module tb;
  D p;
  initial begin
    $display("T|pre");
    p = null;
    $display("T|s=%s", p.get_s());
    $display("T|post");
  end
endmodule
"#;
    let sim = simulate(src, 20).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert!(
        msgs.iter().any(|m| m.contains("null object dereference")),
        "null-deref reported: {msgs:?}"
    );
    assert!(msgs.iter().any(|m| m == "T|pre"));
    assert!(
        !msgs.iter().any(|m| m == "T|post"),
        "sim must stop at the deref"
    );
}

#[test]
fn null_this_bare_and_explicit_property_write_is_fatal() {
    for stmt in ["x = 9;", "this.x = 9;"] {
        let src = format!(
            r#"
class C;
  int x = 7;
  function void set_x();
    {stmt}
  endfunction
endclass
module tb;
  C p;
  initial begin
    $display("T|pre");
    p = null;
    p.set_x();
    $display("T|post");
  end
endmodule
"#
        );
        let sim = simulate(&src, 20).expect("simulate failed");
        let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
        assert!(
            msgs.iter().any(|m| m.contains("null object dereference")),
            "null-deref reported for `{stmt}`: {msgs:?}"
        );
        assert!(msgs.iter().any(|m| m == "T|pre"));
        assert!(
            !msgs.iter().any(|m| m == "T|post"),
            "sim must stop at the deref for `{stmt}`"
        );
    }
}

#[test]
fn null_this_nonvirtual_static_and_param_reads_succeed() {
    let src = r#"
class Other;
  static int x = 99;
endclass
class C #(int W = 12);
  static int s = 42;
  int x = 7;
  function int get_static_and_param();
    return s + W;
  endfunction
  function int get_x();
    return x;
  endfunction
endclass
module tb;
  C #(5) p = null;
  Other o = new;
  initial begin
    $display("T|sp=%0d", p.get_static_and_param());
    $display("T|mid");
    $display("T|x=%0d", p.get_x());
    $display("T|post");
  end
endmodule
"#;
    let sim = simulate(src, 20).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert!(
        msgs.iter().any(|m| m == "T|sp=47"),
        "static + param read through null nonvirtual method must succeed: {msgs:?}"
    );
    assert!(msgs.iter().any(|m| m == "T|mid"));
    assert!(
        msgs.iter().any(|m| m.contains("null object dereference")),
        "instance property `x` (even though `Other::x` is static) must fault: {msgs:?}"
    );
    assert!(
        !msgs.iter().any(|m| m == "T|post"),
        "sim must stop at the deref"
    );
}
