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
#[test]
fn static_method_foreach_var_shadows_nonstatic_member() {
    // §12.7.3: the foreach index variable is an implicit local declaration,
    // so it shadows a same-named non-static member inside the loop body.
    let result = xezim::simulate(
        r#"
class C;
  int instr_name;
  static bit registry[int];
  static function void create_list();
    foreach (registry[instr_name]) $display("key=%0d", instr_name);
  endfunction
endclass
module t;
  initial begin
    C::registry[7] = 1;
    C::create_list();
    $display("ok");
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
    assert_eq!(lines, ["key=7", "ok"]);
}

#[test]
fn static_method_member_access_outside_foreach_still_rejected() {
    // The foreach shadow is scoped to the loop body (§12.7.3); reading the
    // non-static member after the loop is still a §8.10 violation.
    let err = match xezim::simulate(
        r#"
class C;
  int instr_name;
  static bit registry[int];
  static function int bad();
    foreach (registry[instr_name]) $display("%0d", instr_name);
    return instr_name;
  endfunction
endclass
module t;
  initial $display("%0d", C::bad());
endmodule
"#,
        100_000,
    ) {
        Err(e) => e,
        Ok(_) => panic!("expected rejection for member access outside the foreach body"),
    };
    assert!(
        err.contains("cannot access non-static member(s) instr_name"),
        "unexpected error: {err}"
    );
}

#[test]
fn static_method_for_init_var_shadows_nonstatic_member() {
    // §12.7.1: a for-init declaration is a local of the loop, shadowing a
    // same-named non-static member in the condition, step and body.
    let result = xezim::simulate(
        r#"
class C;
  int i;
  static function int sum();
    int total = 0;
    for (int i = 0; i < 3; i++) total += i;
    return total;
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
    assert_eq!(lines, ["sum=3"]);
}

fn expect_static_reject(src: &str, member: &str) {
    let err = match xezim::simulate(src, 100_000) {
        Err(e) => e,
        Ok(_) => panic!("expected rejection for non-static member {member} in a static method"),
    };
    assert!(
        err.contains(&format!("cannot access non-static member(s) {member}")),
        "unexpected error: {err}"
    );
}

#[test]
fn static_method_member_access_after_for_still_rejected() {
    // The for-init shadow is scoped to the loop (§12.7.1); reading the
    // non-static member after the loop is still a §8.10 violation.
    expect_static_reject(
        r#"
class C;
  int i;
  static function int bad();
    int total = 0;
    for (int i = 0; i < 3; i++) total += i;
    return total + i;
  endfunction
endclass
module t;
  initial $display("%0d", C::bad());
endmodule
"#,
        "i",
    );
}

#[test]
fn static_method_for_init_rhs_reads_member() {
    // A for-init declaration enters scope after its own initializer, so
    // `for (int i = i; ...)` reads the non-static member on the RHS.
    expect_static_reject(
        r#"
class C;
  int i;
  static function int bad();
    int total = 0;
    for (int i = i; i < 3; i++) total += i;
    return total;
  endfunction
endclass
module t;
  initial $display("%0d", C::bad());
endmodule
"#,
        "i",
    );
    // Same for a differently-named loop variable initialized from a member.
    expect_static_reject(
        r#"
class C;
  int start;
  static function int bad();
    int total = 0;
    for (int j = start; j < 3; j++) total += j;
    return total;
  endfunction
endclass
module t;
  initial $display("%0d", C::bad());
endmodule
"#,
        "start",
    );
}

#[test]
fn static_method_for_init_assign_to_member_rejected() {
    // `for (i = 0; ...)` declares nothing: `i` is the non-static member.
    expect_static_reject(
        r#"
class C;
  int i;
  static function int bad();
    int total = 0;
    for (i = 0; i < 3; i++) total += i;
    return total;
  endfunction
endclass
module t;
  initial $display("%0d", C::bad());
endmodule
"#,
        "i",
    );
}

#[test]
fn static_method_foreach_over_nonstatic_array_rejected() {
    // The foreach array expression is evaluated in the outer scope; the
    // index variable's shadow does not cover it (§12.7.3).
    expect_static_reject(
        r#"
class C;
  int arr[3];
  static function int bad();
    int total = 0;
    foreach (arr[i]) total += arr[i];
    return total;
  endfunction
endclass
module t;
  initial $display("%0d", C::bad());
endmodule
"#,
        "arr",
    );
}

#[test]
fn static_method_foreach_multi_var_shadows_members() {
    // Every foreach index variable shadows a same-named non-static member
    // in the body, including with an omitted first variable (§12.7.3).
    let result = xezim::simulate(
        r#"
class C;
  int i;
  int j;
  static int grid[2][3] = '{'{1, 2, 3}, '{4, 5, 6}};
  static function int sum();
    int total = 0;
    foreach (grid[i, j]) total += grid[i][j];
    foreach (grid[, j]) total += j;
    return total;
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
    assert_eq!(lines, ["sum=24"]);
}

#[test]
fn static_method_foreach_omitted_var_member_access_rejected() {
    // An omitted foreach variable declares nothing, so the member of that
    // name stays inaccessible in the body.
    expect_static_reject(
        r#"
class C;
  int i;
  static int grid[2][3];
  static function int bad();
    int total = 0;
    foreach (grid[, j]) total += i + j;
    return total;
  endfunction
endclass
module t;
  initial $display("%0d", C::bad());
endmodule
"#,
        "i",
    );
}

#[test]
fn static_method_case_pattern_member_access_rejected() {
    // Case item patterns are expressions in the method scope too.
    expect_static_reject(
        r#"
class C;
  int k;
  static function int bad(int sel);
    case (sel)
      k: return 1;
      default: return 0;
    endcase
  endfunction
endclass
module t;
  initial $display("%0d", C::bad(1));
endmodule
"#,
        "k",
    );
}
