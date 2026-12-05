//! §8.8: typed constructor assignments (`pkg::Base::new`, `Base2::new`,
//! `Base2#(int)::new`) must verify assignment compatibility against the
//! destination class handle.

use xezim::simulate;

fn must_fail(src: &str, ctx: &str) -> String {
    match simulate(src, 100_000) {
        Err(e) => e,
        Ok(_) => panic!("{ctx} must be rejected"),
    }
}

#[test]
fn typed_new_incompatible_package_and_param_classes_rejected() {
    let err1 = must_fail(
        r#"
package P;
  class B; endclass
  class D extends B; endclass
endpackage
module t;
  P::D pd;
  initial pd = P::B::new;
endmodule
"#,
        "`P::D pd = P::B::new`",
    );
    assert!(
        err1.contains("is not") || err1.contains("$cast"),
        "unexpected error: {err1}"
    );

    let err2 = must_fail(
        r#"
class B#(type T = int); endclass
class D#(type T = int) extends B#(T); endclass
module t;
  D#(int) d;
  initial d = B::new;
endmodule
"#,
        "`D#(int) d = B::new`",
    );
    assert!(
        err2.contains("is not") || err2.contains("$cast"),
        "unexpected error: {err2}"
    );

    let err3 = must_fail(
        r#"
class B#(type T = int); endclass
class D#(type T = int) extends B#(T); endclass
module t;
  D#(int) d;
  initial d = B#(int)::new;
endmodule
"#,
        "`D#(int) d = B#(int)::new`",
    );
    assert!(
        err3.contains("is not") || err3.contains("$cast"),
        "unexpected error: {err3}"
    );
}

#[test]
fn typed_new_compatible_package_and_param_classes_accepted() {
    let sim = simulate(
        r#"
package P;
  class B; int v = 3; endclass
  class D extends B; int w = 7; endclass
endpackage
class B2#(type T = int); T x; endclass
class D2#(type T = int) extends B2#(T); endclass
module t;
  P::B pb;
  B2#(int) b2;
  initial begin
    pb = P::D::new;
    b2 = D2#(int)::new;
    $display("ok v=%0d", pb.v);
    $finish;
  end
endmodule
"#,
        100_000,
    )
    .unwrap();
    let lines: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(lines, ["ok v=3"]);
}
