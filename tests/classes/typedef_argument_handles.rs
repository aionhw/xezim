//! §6.22.1, §8.25: a typedef used as a type argument names the type behind
//! it. Assigning a `C#(myint)` handle to a `C#(int)` one was rejected
//! because the names of the arguments differ.
use super::check_output::check;
use xezim::simulate;

/// `y = x` for `x` a `C#(a)` and `y` a `C#(b)`, with `x` a variable of the
/// module and a class property.
fn assign(a: &str, b: &str) -> String {
    format!(
        r#"package pk;
  typedef int pint;
  class PK; endclass
  class K; endclass
endpackage
interface ifc; endinterface
module t;
  localparam LP = 4;
  typedef int myint;
  typedef myint myint2;
  typedef bit [7:0] b8;
  typedef bit [3:0] b4;
  typedef logic [7:0] l8;
  typedef string str;
  typedef real rl;
  typedef enum {{A, B}} e_t;
  typedef e_t e2;
  typedef enum {{P, Q}} f_t;
  typedef struct {{ int a; }} st;
  typedef st s2;
  typedef struct {{ int a; }} other;
  typedef int arr[4];
  typedef int arr2[4];
  typedef int arr5[5];
  typedef virtual ifc vif;
  class K; endclass
  class K2; endclass
  class H #(int V = 0); endclass
  typedef K k_t;
  typedef pk::PK pk_t;
  typedef H#(4) h4;
  class C #(type T = int, int W = 1); int n; endclass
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
fn a_typedef_is_the_type_behind_it() {
    for (a, b) in [
        ("myint", "int"),
        ("myint", "myint2"),
        ("pk::pint", "int"),
        ("", "myint"),
        (".T(myint)", "int"),
        ("myint, 2 + 2", "int, 4"),
        ("b8", "bit [7:0]"),
        ("b8", "bit [LP+3:0]"),
        ("l8", "reg [7:0]"),
        ("str", "string"),
        ("rl", "realtime"),
        ("e2", "e_t"),
        ("s2", "st"),
        ("arr", "arr2"),
        ("vif", "virtual ifc"),
        ("k_t", "K"),
        ("pk_t", "pk::PK"),
        ("h4", "H#(4)"),
        ("C#(myint)", "C#(int)"),
        // Predefined types and vectors of the same shape (§6.22.1).
        ("int", "bit signed [31:0]"),
        ("integer", "logic signed [31:0]"),
    ] {
        check(&assign(a, b), &["5", "5"]);
    }
}

#[test]
fn typedefs_of_different_types_stay_apart() {
    for (a, b) in [
        ("myint", "string"),
        ("myint", "int unsigned"),
        ("myint", "integer"),
        ("myint", "int, 2"),
        ("b8", "b4"),
        ("b8", "l8"),
        ("b8", "bit [3:0]"),
        ("b8", "byte"),
        ("rl", "shortreal"),
        ("e_t", "f_t"),
        ("e_t", "int"),
        ("st", "other"),
        ("arr", "arr5"),
        ("arr", "int"),
        ("vif", "int"),
        ("k_t", "K2"),
        ("pk::K", "K"),
        ("h4", "H"),
    ] {
        let err = simulate(&assign(a, b), 10)
            .err()
            .unwrap_or_else(|| panic!("C#({a}) to C#({b}) was accepted"));
        assert!(err.contains("distinct specializations"), "C#({a}) to C#({b}): {err}");
    }
}
