//! IEEE 1800-2023 §8.26.4 (forward typedef of an interface class) and §6.18
//! (forward class typedefs must resolve to a declared class):
//! - `typedef interface class IntfD;` forward-declares an interface class; a
//!   later `interface class IntfD …` definition then implements it and its
//!   methods resolve through implementing classes.
//! - An unresolved `typedef class Missing;` (no later class decl) is an error.
//! - A resolved forward class typedef is not flagged.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 10_000)
        .expect("simulate")
        .output
        .iter()
        .map(|l| l.message.clone())
        .collect()
}

#[test]
fn typedef_interface_class_forward_decl() {
    let out = lines(
        r#"
typedef interface class IntfD;
interface class IntfD;
  pure virtual function int g();
endclass
class ImplC implements IntfD;
  virtual function int g(); return 7; endfunction
endclass
module t8_27td;
  IntfD d;
  ImplC h;
  initial begin
    h = new;
    d = h;
    $display("C|d.g %0d", d.g());
    $display("C|h.g %0d", h.g());
  end
endmodule
"#,
    );
    assert!(out.iter().any(|m| m == "C|d.g 7"), "out:\n{out:?}");
    assert!(out.iter().any(|m| m == "C|h.g 7"), "out:\n{out:?}");
}

#[test]
fn unresolved_forward_class_typedef_rejected() {
    let err = simulate(
        r#"
typedef class Missing;
module t8_27miss;
  initial $display("C|never");
endmodule
"#,
        10_000,
    )
    .err()
    .expect("must be rejected");
    assert!(
        err.contains("Forward class typedef 'Missing' never resolves"),
        "got `{err}`"
    );
}

#[test]
fn resolved_forward_class_typedef_ok() {
    let out = lines(
        r#"
typedef class Base;
class Base;
  function int v(); return 3; endfunction
endclass
module t8_27res;
  Base b;
  initial begin
    b = new;
    $display("C|v %0d", b.v());
  end
endmodule
"#,
    );
    assert!(out.iter().any(|m| m == "C|v 3"), "out:\n{out:?}");
}