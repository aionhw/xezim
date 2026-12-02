//! §8.11: `this` is only legal inside a non-static class method. Referencing
//! it in a module process, in a static method, or reassigning the `this`
//! handle are all illegal and now rejected (the reference simulator rejects
//! them too).
#[test]
fn this_outside_class_method_is_rejected() {
    let err = match xezim::simulate(
        r#"
class C; int x; endclass
module t;
  initial begin
    C c = new();
    int q;
    q = this.x;
    $display("TAG_PASS");
  end
endmodule
"#,
        100_000,
    ) {
        Err(e) => e,
        Ok(_) => panic!("expected a rejection but `this` in a module was accepted"),
    };
    assert!(
        err.contains("only valid inside a non-static class method"),
        "unexpected error: {err}"
    );
}

#[test]
fn static_method_cannot_reference_this() {
    let err = match xezim::simulate(
        r#"
class C;
  int x;
  static function int get();
    return this.x;
  endfunction
endclass
module t;
  initial begin
    int v = C::get();
    $display("TAG_PASS");
  end
endmodule
"#,
        100_000,
    ) {
        Err(e) => e,
        Ok(_) => panic!("expected a rejection but a static method using this was accepted"),
    };
    assert!(
        err.contains("static method cannot reference 'this'"),
        "unexpected error: {err}"
    );
}

#[test]
fn assigning_to_this_is_rejected() {
    let err = match xezim::simulate(
        r#"
class C;
  function void f();
    this = new();
  endfunction
endclass
module t;
  initial begin
    C c = new();
    c.f();
    $display("TAG_PASS");
  end
endmodule
"#,
        100_000,
    ) {
        Err(e) => e,
        Ok(_) => panic!("expected a rejection but assigning to `this` was accepted"),
    };
    assert!(err.contains("'this' cannot be assigned"), "unexpected error: {err}");
}

#[test]
fn this_in_nonstatic_method_is_legal() {
    let result = xezim::simulate(
        r#"
class C;
  int x;
  function new(); x = 5; endfunction
  function int get();
    return this.x;
  endfunction
  function void set(int v);
    this.x = v;
  endfunction
endclass
module t;
  initial begin
    C c = new();
    c.set(7);
    $display("get=%0d", c.get());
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
    assert_eq!(lines, ["get=7"]);
}

#[test]
fn nested_assigning_to_this_is_rejected() {
    let err = match xezim::simulate(
        r#"
class C;
  function void f(bit cond);
    if (cond) begin
      this = new();
    end
  endfunction
endclass
module t;
  initial begin
    C c = new();
    c.f(1);
  end
endmodule
"#,
        100_000,
    ) {
        Err(e) => e,
        Ok(_) => panic!("expected rejection for nested assignment to `this`"),
    };
    assert!(err.contains("'this' cannot be assigned"), "unexpected error: {err}");
}

#[test]
fn this_in_package_and_module_free_functions_is_rejected() {
    let pkg_err = match xezim::simulate(
        r#"
package P;
  class C; int x; endclass
  function int free_fn();
    return this.x;
  endfunction
endpackage
module t;
  initial $display("%0d", P::free_fn());
endmodule
"#,
        100_000,
    ) {
        Err(e) => e,
        Ok(_) => panic!("expected rejection for `this` in package function"),
    };
    assert!(
        pkg_err.contains("only valid inside a non-static class method"),
        "unexpected error: {pkg_err}"
    );

    let mod_err = match xezim::simulate(
        r#"
class C; int x; endclass
module t;
  function int free_fn();
    return this.x;
  endfunction
  initial $display("%0d", free_fn());
endmodule
"#,
        100_000,
    ) {
        Err(e) => e,
        Ok(_) => panic!("expected rejection for `this` in module function"),
    };
    assert!(
        mod_err.contains("only valid inside a non-static class method"),
        "unexpected error: {mod_err}"
    );
}