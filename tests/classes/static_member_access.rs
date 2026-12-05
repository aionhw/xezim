//! §8.10: a static method has no implicit `this` handle, so it cannot access
//! a non-static property or method of its own class by bare name. This is
//! rejected (matching the reference simulator), while accessing a static
//! member, a local that shadows a non-static member name, or a non-static
//! member through an explicit receiver handle all remain legal.
#[test]
fn static_method_cannot_read_nonstatic_property() {
    let err = match xezim::simulate(
        r#"
class C;
  int x;
  static function int bad();
    return x;   // bare read of a non-static property from a static method
  endfunction
endclass
module t;
  initial begin
    int v = C::bad();
    $display("TAG_PASS");
  end
endmodule
"#,
        100_000,
    ) {
        Err(e) => e,
        Ok(_) => panic!("expected a rejection but a static method read a non-static property"),
    };
    assert!(
        err.contains("cannot access non-static member(s) x"),
        "unexpected error: {err}"
    );
}

#[test]
fn static_method_cannot_call_nonstatic_method() {
    let err = match xezim::simulate(
        r#"
class C;
  function int helper(); return 3; endfunction
  static function int bad();
    return helper();   // bare call of a non-static method from a static method
  endfunction
endclass
module t;
  initial begin
    int v = C::bad();
    $display("TAG_PASS");
  end
endmodule
"#,
        100_000,
    ) {
        Err(e) => e,
        Ok(_) => panic!("expected a rejection but a static method called a non-static method"),
    };
    assert!(
        err.contains("cannot access non-static member(s) helper()"),
        "unexpected error: {err}"
    );
}

#[test]
fn static_method_local_shadows_nonstatic_member() {
    let result = xezim::simulate(
        r#"
class C;
  int verbosity = 5;
  static function int init();
    int verbosity = 9;   // local shadows the non-static property - legal
    return verbosity;
  endfunction
endclass
module t;
  initial begin
    $display("init=%0d", C::init());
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
    assert_eq!(lines, ["init=9"]);
}

#[test]
fn static_method_may_access_static_members() {
    let result = xezim::simulate(
        r#"
class C;
  static int sx = 4;
  static function int helper(); return 3; endfunction
  static function int sum();
    return sx + helper();
  endfunction
endclass
module t;
  initial begin
    $display("sum=%0d", C::sum());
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
    assert_eq!(lines, ["sum=7"]);
}

#[test]
fn static_method_may_use_nonstatic_member_through_a_receiver() {
    let result = xezim::simulate(
        r#"
class C;
  int x = 3;
  function int getx(); return x; endfunction
  static function int sum(C obj);
    return obj.x + obj.getx();   // accessed via an explicit receiver handle
  endfunction
endclass
module t;
  initial begin
    C c = new();
    $display("sum=%0d", C::sum(c));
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
    assert_eq!(lines, ["sum=6"]);
}

#[test]
fn static_method_cannot_reference_super() {
    let err = match xezim::simulate(
        r#"
class B;
  int x = 5;
endclass
class D extends B;
  static function int bad();
    return super.x;
  endfunction
endclass
module t;
  initial $display("%0d", D::bad());
endmodule
"#,
        100_000,
    ) {
        Err(e) => e,
        Ok(_) => panic!("expected rejection for `super` in static method"),
    };
    assert!(
        err.contains("static method cannot reference 'super'"),
        "unexpected error: {err}"
    );
}

#[test]
fn static_method_cannot_access_inherited_nonstatic_member() {
    let err = match xezim::simulate(
        r#"
class B;
  int bx = 5;
  function int bm(); return 2; endfunction
endclass
class D extends B;
  static function int bad();
    return bx;
  endfunction
endclass
module t;
  initial $display("%0d", D::bad());
endmodule
"#,
        100_000,
    ) {
        Err(e) => e,
        Ok(_) => panic!("expected rejection for inherited non-static property in static method"),
    };
    assert!(
        err.contains("cannot access non-static member(s) bx"),
        "unexpected error: {err}"
    );
}