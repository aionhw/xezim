//! IEEE 1800-2023 §8.26.3 (interface classes), §8.12 (class member typedefs):
//! a typedef declared as a member of an interface class is *not* visible
//! unqualified inside a class that `implements` it — only via `I::t1`
//! qualification or an explicit `import`. The reference simulator rejects
//! `class C implements I; t1 x; endclass` with
//! `Invalid type 't1'. Please check the type of the variable 'x'`.
//!
//! Class-member typedefs are otherwise class-scoped (§8.19): they are visible
//! unqualified within the declaring class itself and along an `extends` base
//! chain (§8.13), but not in unrelated classes. The flat "declared anywhere"
//! pass used to leak any class typedef into every other class's unqualified
//! namespace.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 10_000)
        .expect("simulate")
        .output
        .iter()
        .map(|l| l.message.clone())
        .collect()
}

fn err_of(src: &str) -> String {
    simulate(src, 10_000)
        .err()
        .unwrap_or_else(|| panic!("accepted, expected rejection"))
}

#[test]
fn unqualified_interface_typedef_not_visible_in_implementing_class() {
    let err = err_of(
        r#"
interface class I;
  typedef int t1;
endclass
class C implements I;
  t1 x;
endclass
module t8_26_ij;
  C c = new();
  initial $display("C|never");
endmodule
"#,
    );
    assert!(
        err.contains("'t1' is not a declared type") && err.contains("type of 'x'"),
        "got `{err}`"
    );
}

#[test]
fn qualified_interface_typedef_is_visible() {
    let out = lines(
        r#"
interface class I;
  typedef int t1;
endclass
class C implements I;
  I::t1 x;
  function void set(int v); x = v; endfunction
endclass
module t8_26_ijq;
  C c = new();
  initial begin c.set(4); $display("C|q %0d", c.x); end
endmodule
"#,
    );
    assert!(out.iter().any(|m| m == "C|q 4"), "out:\n{out:?}");
}

#[test]
fn interface_class_may_use_its_own_typedef() {
    let out = lines(
        r#"
interface class I;
  typedef int t1;
  pure virtual function int mf(t1 v);
endclass
class C implements I;
  virtual function int mf(int v); return v; endfunction
endclass
module t8_26_ijself;
  C c = new();
  initial $display("C|s %0d", c.mf(9));
endmodule
"#,
    );
    assert!(out.iter().any(|m| m == "C|s 9"), "out:\n{out:?}");
}

#[test]
fn extends_chain_inherits_typedef_unqualified() {
    let out = lines(
        r#"
class A;
  typedef int ta;
endclass
class B extends A;
  ta x;
  function void set(int v); x = v; endfunction
endclass
module t8_26_ijext;
  B b = new();
  initial begin b.set(5); $display("C|e %0d", b.x); end
endmodule
"#,
    );
    assert!(out.iter().any(|m| m == "C|e 5"), "out:\n{out:?}");
}

#[test]
fn unrelated_class_typedef_not_visible_unqualified() {
    let err = err_of(
        r#"
class A;
  typedef int ta;
endclass
class B;
  ta x;
endclass
module t8_26_ijrow;
  B b = new();
  initial $display("C|never");
endmodule
"#,
    );
    assert!(
        err.contains("'ta' is not a declared type") && err.contains("type of 'x'"),
        "got `{err}`"
    );
}