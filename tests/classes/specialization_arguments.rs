//! IEEE 1800-2023 §8.25, §23.9, §26.3: the arguments of a class
//! specialization are read in the scope that writes them, also in a typedef,
//! an `extends` clause and a module that is instantiated with other types.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// A package class as a type argument of a typedef and of a base class.
#[test]
fn package_classes_as_type_arguments() {
    let got = lines(
        r#"
package p;
  class k #(int N = 3); static function int id(); return N; endfunction endclass
  class q; static function int id(); return 11; endfunction endclass
endpackage
module top;
  class c #(type U = p::k); function int f(); return U::id(); endfunction endclass
  typedef c #(p::q) cq; typedef c #(p::k) ck; typedef c #(p::k #(5)) c5;
  class e extends c #(p::k #(7)); endclass
  cq a = new; ck b = new; c5 d = new; e x = new;
  initial $display("T|%0d %0d %0d %0d", a.f(), b.f(), d.f(), x.f());
endmodule
"#,
    );
    assert_eq!(got, ["11 3 5 7"]);
}

/// Default and explicit arguments that read the parameters of an instantiated
/// module.
#[test]
fn parameters_of_the_module() {
    let got = lines(
        r#"
module m #(parameter int W = 16, parameter type T = logic [4:0], parameter string S = "m");
  class c #(int N = W); byte u[N]; function int s(); return $size(u); endfunction endclass
  class t #(type U = T); function int w(); return $bits(U); endfunction endclass
  class g #(string X = "d"); static function string v(); return X; endfunction endclass
  class h extends t #(logic [W-1:0]); endclass
  typedef t #(T) tt; typedef g #({S, "!"}) gs; typedef c #(W + 1) c1;
  c #(4) a = new; c b = new; c1 b1 = new; t #() d = new; tt e = new; h f = new; t #(logic [W:0]) i = new;
  initial $display("T|%0d %0d %0d %0d %0d %0d %0d [%s]", a.s(), b.s(), b1.s(), d.w(), e.w(), f.w(), i.w(), gs::v());
endmodule
module top; m a(); if (1) begin : g m #(8, logic [8:0], "n") b(); end endmodule
"#,
    );
    assert_eq!(got, ["4 16 17 5 5 16 17 [m!]", "4 8 9 9 9 8 9 [n!]",]);
}

/// String expressions as arguments of a typedef.
#[test]
fn string_arguments() {
    let got = lines(
        r#"
module top;
  class c #(string S = "default"); static function string g(); return S; endfunction endclass
  localparam string LP = "lp";
  typedef c #({"a", "b"}) t1; typedef c #(LP) t2; typedef c #({LP, "!"}) t3; typedef c #({2{"x"}}) t4;
  initial $display("T|[%s] [%s] [%s] [%s]", t1::g(), t2::g(), t3::g(), t4::g());
endmodule
"#,
    );
    assert_eq!(got, ["[ab] [lp] [lp!] [xx]"]);
}

/// The type parameter of a package class is not the module's.
#[test]
fn a_class_keeps_its_own_type_name() {
    let got = lines(
        r#"
package p;
  class c #(type T = int, int W = 8); extern static function int f(); endclass
  function int c::f(); return $bits(T) + W; endfunction
endpackage
module m #(parameter type T = logic [4:0]) (); import p::*;
  T x;
  initial $display("T|%0d %0d", c#(logic [63:0], 70)::f(), c#(T, 1)::f());
endmodule
module top; m a(); m #(logic [9:0]) b(); endmodule
"#,
    );
    assert_eq!(got, ["134 6", "134 11",]);
}

/// A type argument `e_t [1:0]` of a module parameter.
#[test]
fn packed_arrays_of_package_typedefs() {
    let got = lines(
        r#"
package p;
  typedef enum logic [11:0] {EA} e_t; typedef logic [6:0] n_t; typedef struct packed {n_t x; e_t e;} s_t;
endpackage
module c #(parameter type T = int) (input T i); localparam int B = $bits(T); initial $display("T|%0d %0d", B, $bits(i)); endmodule
module top; import p::*;
  c #(.T(e_t [1:0])) a(.i('0)); c #(.T(n_t [3:0])) b(.i('0)); c #(.T(s_t [1:0])) d(.i('0)); c #(.T(p::n_t [1:0][2:0])) e(.i('0));
endmodule
"#,
    );
    assert_eq!(got, ["24 24", "28 28", "38 38", "42 42",]);
}
