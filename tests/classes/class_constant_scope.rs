//! §23.9, §6.20.4: the initializer of a class constant sees the scope of its
//! class, not that of the method that reads the constant. The expected values
//! are those of the reference simulator.

use super::check_output::check;

#[test]
fn formal_or_local_with_a_parameters_name() {
    check(
        r#"
class own #(int W = 1);
  localparam int J = W + 11;
  localparam int K = J * 2;
  function int formal(int W); return J * 100 + W; endfunction
  function int chain(int J); return K * 100 + J; endfunction
  function int loc(); int W; W = 50; return J; endfunction
  function int block(); for (int W = 50; W < 51; W++) block = K; endfunction
  static function int stat(int W); return J * 100 + W; endfunction
  function int read(); return J; endfunction
endclass
module top;
  own #(4) o = new;
  initial begin
    $display("formal %0d chain %0d", o.formal(50), o.chain(7));
    $display("local %0d block %0d", o.loc(), o.block());
    $display("static %0d read %0d", own#(4)::stat(50), o.read());
    $finish;
  end
endmodule
"#,
        &[
            "formal 1550 chain 3007",
            "local 15 block 30",
            "static 1550 read 15",
        ],
    );
}

#[test]
fn inherited_through_an_extends_argument() {
    check(
        r#"
class C #(int W = 1);
  localparam int J = W + 11;
  function int base(); return J; endfunction
  function int formal(int W); return J * 100 + W; endfunction
  function int loc(); int W; W = 50; return J; endfunction
  static function int stat(int W); return J * 100 + W; endfunction
endclass
class D #(int W = 1) extends C #(W + 2);
  function int derived(); return J; endfunction
  function int dform(int W); return J * 100 + W; endfunction
endclass
class E #(int W = 1) extends D #(W * 3);
  function int leaf(); return J; endfunction
endclass
class call #(int W = 1);
  function void go(D #(4) d, C #(6) c);
    $display("called %0d %0d %0d", d.base(), d.derived(), d.dform(50));
    $display("base handle %0d %0d", c.base(), c.formal(50));
  endfunction
endclass
module top;
  D #(4) d = new; E #(5) e = new; call #(9) k = new;
  initial begin
    $display("base %0d derived %0d local %0d", d.base(), d.derived(), d.loc());
    $display("formals %0d %0d", d.formal(50), d.dform(50));
    $display("static %0d", D#(4)::stat(50));
    $display("two levels %0d %0d %0d", e.base(), e.derived(), e.leaf());
    k.go(d, d);
    $finish;
  end
endmodule
"#,
        &[
            "base 17 derived 17 local 17",
            "formals 1750 1750",
            "static 1750",
            "two levels 28 28 28",
            "called 17 17 1750",
            "base handle 17 1750",
        ],
    );
}

#[test]
fn string_and_part_select() {
    check(
        r#"
class own #(int W = 1);
  localparam int A[2] = '{W, W + 11};
  localparam logic [7:0] V = 8'(W * 16 + 3);
  localparam string N = $sformatf("w%0d", W);
  function int elem(int W); return A[1] * 100 + W; endfunction
  function int part(int W); return V[7:4] * 100 + W; endfunction
  function string name(int W); return N; endfunction
endclass
class D #(int W = 1) extends own #(W + 2);
  function int delem(); return A[1]; endfunction
  function int dpart(); return V[7:4]; endfunction
endclass
module top;
  own #(4) o = new; D #(4) d = new;
  initial begin
    $display("element %0d part %0d name %s", o.elem(50), o.part(50), o.name(50));
    $display("derived %0d %0d", d.delem(), d.dpart());
    $finish;
  end
endmodule
"#,
        &["element 1550 part 450 name w4", "derived 17 6"],
    );
}

/// Core #757–758. Each instance supplies its own type and value arguments.
/// Test default and explicit arguments in the same instance (§8.25).
#[test]
fn class_arguments_follow_the_module_instance() {
    check(
        r#"
module m #(parameter int W = 16, parameter type T = logic [4:0]);
  class data #(int N = W, type U = T);
    byte a[N];
    function int size(); return $size(a); endfunction
    function int width(); return $bits(U); endfunction
  endclass
  data #() d = new;
  data #(4, T) e = new;
  function void show();
    $display("%0d %0d %0d %0d", d.size(), e.size(), d.width(), e.width());
  endfunction
endmodule
module top;
  m a();
  m #(12, logic [8:0]) b();
  initial begin #1 a.show(); b.show(); end
endmodule
"#,
        &["16 4 5 5", "12 4 9 9"],
    );
}

/// Core #756. A string expression in a typedef is evaluated in its own scope.
#[test]
fn string_arguments_in_class_typedefs() {
    check(
        r#"
module top;
  class c #(string S = "default");
    static function string get(); return S; endfunction
  endclass
  localparam string LP = "lp";
  typedef c #({"a", "b"}) pair;
  typedef c #(LP) plain;
  typedef c #({LP, "!"}) suffix;
  initial $display("[%s] [%s] [%s]", pair::get(), plain::get(), suffix::get());
endmodule
"#,
        &["[ab] [lp] [lp!]"],
    );
}
