//! §8.12: a shallow copy `p2 = new p1` requires p2 to be a class handle and
//! p1 an assignment-compatible class-handle source. Before the fix, the LHS
//! source type fell out of the type pass as Unknown, so unrelated classes
//! (`A a = new b1`) and even a plain int (`int k = 1; a = new k`, where the
//! runtime shallow-copied whatever heap object sat at index 1) were silently
//! accepted. Both are now rejected at compile time.
#[test]
fn shallow_copy_rejects_unrelated_source_class() {
    let err = match xezim::simulate(
        r#"
class A; int x; endclass
class B; int y; endclass
module t;
  initial begin
    A a1 = new();
    B b1 = new();
    A a3;
    a3 = new a1;   // OK, same class
    a3 = new b1;   // ILLEGAL: A and B are unrelated
    $display("TAG_PASS");
  end
endmodule
"#,
        100_000,
    ) {
        Err(e) => e,
        Ok(_) => panic!("expected a compile-time rejection but the shallow copy was accepted"),
    };
    assert!(
        err.contains("class B is not A"),
        "unexpected error: {err}"
    );
}

#[test]
fn shallow_copy_rejects_non_class_source() {
    let err = match xezim::simulate(
        r#"
class A; int x; endclass
module t;
  initial begin
    A a2;
    int k = 1;
    a2 = new k;    // ILLEGAL: k is an int, not a class handle
    $display("TAG_PASS");
  end
endmodule
"#,
        100_000,
    ) {
        Err(e) => e,
        Ok(_) => panic!("expected a compile-time rejection but the shallow copy was accepted"),
    };
    assert!(
        err.contains("shallow copy source must be a class handle"),
        "unexpected error: {err}"
    );
}