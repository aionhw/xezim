//! §6.22.1, §8.25: a specialization used as a type argument takes part in
//! the comparison of class types with its own arguments. A `C#(H#(4))`
//! handle was assigned to a `C#(H#(5))` one.
use super::check_output::check;
use xezim::simulate;

/// `y = x` for `x` a `C#(a)` and `y` a `C#(b)`, with `x` a variable of the
/// module and a class property.
fn assign(a: &str, b: &str) -> String {
    format!(
        r#"package pk;
  localparam N = 4;
  class H #(int V = 0); endclass
endpackage
interface ifc; endinterface
interface ifd; endinterface
module t;
  localparam LP = 4;
  typedef int myint;
  class H #(int V = 0); endclass
  class G #(type T = int); endclass
  class S #(string N = ""); endclass
  class M #(int V = 0, type T = int); endclass
  typedef H#(4) h4;
  class C #(type T = int); int n; endclass
  class R; C#({a}) p; endclass
  R r; C#({a}) x; C#({b}) y;
  initial begin
    x = new; x.n = 5; y = x; $display("%0d", y.n);
    r = new; r.p = x; y = r.p; $display("%0d", y.n);
  end
endmodule"#
    )
}

#[test]
fn equal_nested_arguments_are_one_type() {
    for (a, b) in [
        ("H#(4)", "H#(4)"),
        ("H#(2 + 2)", "H#(4)"),
        ("H#(LP)", "H#(4)"),
        ("H#(.V(4))", "H#(4)"),
        ("H#($clog2(16))", "H#(4)"),
        ("H#()", "H"),
        ("H#(0)", "H"),
        ("h4", "H#(4)"),
        ("G#(myint)", "G#(int)"),
        ("G#(H#(4))", "G#(H#(2 + 2))"),
        ("S#(\"a,b\")", "S#(\"a,b\")"),
        ("pk::H#(pk::N)", "pk::H#(4)"),
        ("M#(4)", "M#(.T(int), .V(4))"),
    ] {
        check(&assign(a, b), &["5", "5"]);
    }
}

#[test]
fn different_nested_arguments_are_different_types() {
    for (a, b) in [
        ("H#(4)", "H#(5)"),
        ("H#(LP)", "H#(5)"),
        ("H#(.V(4))", "H#(.V(5))"),
        ("H#(4)", "H"),
        ("H#(4)", "G#(int)"),
        ("h4", "H#(5)"),
        ("G#(int)", "G#(string)"),
        ("G#(H#(4))", "G#(H#(5))"),
        ("G#(virtual ifc)", "G#(virtual ifd)"),
        ("S#(\"a,b\")", "S#(\"a,c\")"),
        ("pk::H#(4)", "H#(4)"),
        ("M#(4, int)", "M#(4, string)"),
    ] {
        let err = simulate(&assign(a, b), 10)
            .err()
            .unwrap_or_else(|| panic!("C#({a}) to C#({b}) was accepted"));
        assert!(err.contains("distinct specializations"), "C#({a}) to C#({b}): {err}");
    }
}
