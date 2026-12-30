//! §8.13, §8.25: an argument computed in an `extends` clause
//! (`class M #(int U) extends B#(U + 1)`) names the specialization by its
//! value. A class that extends `M#(6)` kept its statics under the text
//! `U + 1`, apart from `B#(7)`.
use super::check_output::check;

#[test]
fn statics_are_those_of_the_computed_specialization() {
    check(
        r#"package pk; parameter N = 9; endpackage
module t;
  class B #(int V = 0); static int n; static string s;
    function void put(); n++; s = {s, "x"}; endfunction
    function int v(); return V; endfunction
  endclass
  class T #(type T = int); static int n; function void put(); n++; endfunction endclass
  class M #(int U = 3) extends B#(U + 1); endclass
  class M2 #(int U = 3) extends B#((U * 2) - 1); endclass
  class M3 #(int U = 3) extends B#($clog2(U)); endclass
  class M4 #(int U = 3) extends B#(pk::N + U); endclass
  class M5 #(int U = 3) extends T#(logic [U-1:0]); endclass
  class L extends M#(6); endclass
  class L0 extends M; endclass
  class LL extends L; endclass
  class L2 extends M2#(6); endclass
  class L3 extends M3#(256); endclass
  class L4 extends M4#(6); endclass
  class L5 extends M5#(6); endclass
  L l; L0 l0; LL ll; L2 l2; L3 l3; L4 l4; L5 l5; M#(6) m;
  initial begin
    l = new; l0 = new; ll = new; l2 = new; l3 = new; l4 = new; l5 = new; m = new;
    l.put(); ll.put(); m.put(); l.n += 10; L::n += 100;
    $display("%0d %0d %0d %0d %s", B#(7)::n, l.n, ll.n, m.n, B#(7)::s);
    l0.put(); l2.put(); l3.put(); l4.put(); l5.put();
    $display("%0d %0d %0d %0d %0d", B#(4)::n, B#(11)::n, B#(8)::n, B#(15)::n, T#(logic [5:0])::n);
    $display("%0d %0d %0d %0d", l.v(), l2.v(), l3.v(), l4.v());
  end
endmodule"#,
        &["113 113 113 113 xxx", "1 1 1 1 1", "7 11 8 15"],
    );
}

/// A string argument is no expression over the parameters it mentions.
#[test]
fn string_argument_is_kept() {
    check(
        r#"module t;
  class B #(string V = "a"); static int n; function void put(); n++; endfunction endclass
  class M #(int U = 3) extends B#("U"); endclass
  class M2 #(int U = 3) extends B#("U+1"); endclass
  class L extends M#(6); endclass
  class L2 extends M2#(6); endclass
  L l; L2 l2;
  initial begin
    l = new; l2 = new; l.put(); l2.put(); l2.put();
    $display("%0d %0d", B#("U")::n, B#("U+1")::n);
  end
endmodule"#,
        &["1 2"],
    );
}
