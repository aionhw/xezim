//! §8.13, §8.25: an argument computed inside the type argument of an
//! `extends` clause (`class M #(int U) extends B#(H#(U + 1))`) names the
//! specialization by its value. The statics of `M#(6)` were kept under the
//! text `H#(U + 1)`, apart from those of `B#(H#(7))`.
use super::check_output::check;

#[test]
fn statics_are_those_of_the_nested_specialization() {
    check(
        r#"module t;
  class H #(int K = 0, int J = 1); endclass
  class HT #(type X = int, int K = 0); endclass
  class B #(type T = int); static int n; static int q[$];
    function void put(int x); n++; q.push_back(x); endfunction
  endclass
  class M #(int U = 3) extends B#(H#(U + 1)); endclass
  class M2 #(int U = 3) extends B#(H#(.J(U * 2), .K($clog2(U)))); endclass
  class M3 #(int U = 3) extends B#(HT#(HT#(H#(U - 1)), U + 2)); endclass
  class M4 #(int U = 3) extends B#(HT#(bit [U-1:0], 2)); endclass
  class L extends M#(6); endclass
  class L2 extends M2#(8); endclass
  class L3 extends M3#(6); endclass
  class L4 extends M4#(6); endclass
  L l; M#(6) m; M d; L2 l2; M2#(8) m2; L3 l3; M3#(6) m3; L4 l4; M4#(6) m4;
  initial begin
    l = new; m = new; d = new; l2 = new; m2 = new; l3 = new; m3 = new; l4 = new; m4 = new;
    l.put(1); m.put(2); d.put(3); l.n += 10; m.n += 100;
    $display("%0d %0d %0d %0d", l.n, m.n, B#(H#(7))::n, B#(H#(7))::q.size());
    $display("%0d %0d", d.n, B#(H#(4))::n);
    l2.put(1); m2.put(2); l3.put(1); m3.put(2); l4.put(1); m4.put(2);
    $display("%0d %0d %0d", B#(H#(3, 16))::n, B#(HT#(HT#(H#(5)), 8))::n,
             B#(HT#(bit [5:0], 2))::n);
  end
endmodule"#,
        &["112 112 112 2", "1 1", "2 2 2"],
    );
}

/// A static of the type argument, through the type parameter.
#[test]
fn statics_through_the_type_parameter() {
    check(
        r#"module t;
  class H #(int K = 0); static int n; endclass
  class B #(type T = int);
    function void put(int x); T::n = x; endfunction
    function int get(); return T::n; endfunction
  endclass
  class M #(int U = 3) extends B#(H#(U + 1)); endclass
  class L extends M#(6); endclass
  L l; M#(6) m;
  initial begin
    l = new; m = new;
    H#(7)::n = 5; $display("%0d %0d", l.get(), m.get());
    l.put(8); $display("%0d %0d %0d", l.get(), m.get(), H#(7)::n);
    m.put(9); $display("%0d %0d %0d", l.get(), m.get(), H#(7)::n);
  end
endmodule"#,
        &["5 5", "8 8 8", "9 9 9"],
    );
}

/// The text of a string argument names no parameter.
#[test]
fn nested_string_argument_is_kept() {
    check(
        r##"module t;
  class H #(string S = "", int K = 0); endclass
  class B #(type T = int); static int n; function void put(); n++; endfunction endclass
  class M #(int U = 3) extends B#(H#("U", U + 1)); endclass
  class M2 #(int U = 3) extends B#(H#("#(U)", U + 1)); endclass
  class L extends M#(6); endclass
  class L2 extends M2#(6); endclass
  L l; L2 l2; M#(6) m; M2#(6) m2;
  initial begin
    l = new; l2 = new; m = new; m2 = new;
    l.put(); m.put(); l2.put(); l2.put(); m2.put();
    $display("%0d %0d", B#(H#("U", 7))::n, B#(H#("#(U)", 7))::n);
  end
endmodule"##,
        &["2 3"],
    );
}
