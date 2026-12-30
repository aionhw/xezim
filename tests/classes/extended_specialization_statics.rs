//! §8.9, §8.13, §8.25: a class that extends a specialization uses the statics
//! of that specialization, set up before time 0. When no object of the
//! specialization itself was built, its collections were set up at the first
//! `G#(int, 2)::q`, which emptied what a derived object had stored.
use super::check_output::check;

#[test]
fn derived_object_writes_before_the_class_scope_reads() {
    check(
        r#"package p;
  class PB #(type T = int); static T q[$] = {5}; static int c[string];
    function void put(T x); q.push_back(x); c["a"]++; endfunction
  endclass
  class PD extends PB#(byte); endclass
endpackage
module t;
  class G #(type T = int, int W = 1);
    static T q[$]; static int d[]; static int m[string]; static T iq[$] = {7, 8}; static int n;
    function void put(T x); q.push_back(x); d = new[2]; m["k"] = x; iq.push_back(x); n++; endfunction
    static function void sput(T x); q.push_back(x); endfunction
    function string s(); return $sformatf("%0d %0d %0d %0d %0d", q.size(), d.size(), m.num(), iq.size(), n); endfunction
  endclass
  class D extends G#(int, 2); endclass
  class E extends D; function void own(); q.push_back(1); endfunction endclass
  class F extends G#(byte, 3); endclass
  virtual class VB #(int V = 0); static int q[$];
    pure virtual function void f();
    function void put(int x); q.push_back(x); endfunction
  endclass
  class VD extends VB#(3); virtual function void f(); endfunction endclass
  D d; E e; p::PD pd; VD v; G#(int, 2) g;
  initial begin
    d = new; e = new; pd = new; v = new;
    d.put(4); $display("d %s", d.s());
    $display("G %0d %0d %0d %0d", G#(int, 2)::q.size(), G#(int, 2)::d.size(), G#(int, 2)::m["k"], G#(int, 2)::iq.size());
    e.own(); $display("e %s", e.s());
    g = new; $display("g %s", g.s());
    F::sput(3); $display("F %p %p", G#(byte, 3)::q, G#(byte, 3)::iq);
    pd.put(6); $display("p %p %0d", p::PB#(byte)::q, p::PB#(byte)::c["a"]);
    v.put(9); $display("v %p", VB#(3)::q);
  end
endmodule"#,
        &[
            "d 1 2 1 3 1",
            "G 1 2 4 3",
            "e 2 2 1 3 1",
            "g 2 2 1 3 1",
            "F '{3} '{7, 8}",
            "p '{5, 6} 1",
            "v '{9}",
        ],
    );
}

/// §6.21, §10.5: a static with a call or `new` as its initializer is
/// initialized before any procedure starts.
#[test]
fn computed_initializers_run_before_time_zero() {
    check(
        r#"module t;
  class K; int a = 3; endclass
  class G #(int W = 1);
    static int n = f(); static K k = new;
    static function int f(); $display("init %0d", W); return W + 1; endfunction
    function string s(); return $sformatf("%0d %0d %0d", n, k == null, k.a); endfunction
  endclass
  class D extends G#(4); endclass
  D d;
  initial begin
    $display("start"); d = new;
    $display("%s", d.s()); $display("%0d", G#(4)::n);
  end
endmodule"#,
        &["init 4", "start", "5 0 3", "5"],
    );
}

/// §23.9: in a module with several instances the argument is the instance's.
#[test]
fn argument_of_the_module_instance() {
    check(
        r#"module sub #(int N = 1);
  class SB #(int V = 0); static int q[$] = {V};
    function void put(int x); q.push_back(x); endfunction
  endclass
  class SD extends SB#(N); endclass
  SD d;
  initial begin #N d = new; d.put(4); $display("%0d %p", N, SB#(N)::q); end
endmodule
module t; sub #(1) s1(); sub #(2) s2(); endmodule"#,
        &["1 '{1, 4}", "2 '{2, 4}"],
    );
}
