//! §8.6, §8.9, §23.9: a static collection of one class and an object's
//! collection of the same name in an unrelated class are separate. The static
//! one was stored under its bare name, so an element written in a method of
//! the other class was lost or landed in the static collection.
use super::check_output::check;

#[test]
fn struct_elements_of_an_object_collection() {
    check(
        r#"module t;
  typedef struct { int a; int b; } st;
  class X; static st q[$]; static st d[]; static st m[string]; static st f[2]; endclass
  class P;
    st q[$], d[], m[string], f[2];
    function new();
      st v; v = '{1, 2};
      q.push_back(v); q.push_back(v); d = new[2]; d[0] = v; d[1] = v; m["k"] = v; f[0] = v; f[1] = v;
    endfunction
    function void own(); q[0].a = 10; d[0].a = 11; m["k"].a = 12; f[0].a = 13; endfunction
  endclass
  class C extends P;
    st w;
    function void inh();
      w = '{5, 6};
      q[1] = w; d[1] = w; m["n"] = w; f[1] = w;
      q[0].b++; d[0].b++; m["k"].b++; f[0].b++;
    endfunction
    function int rd(); return q[0].a + d[0].a + m["k"].a + f[0].a; endfunction
    task nb(); q[0].a <= 20; d[0].a <= 21; q[1] <= '{7, 8}; #1; endtask
  endclass
  C c;
  initial begin
    c = new; c.own(); c.inh();
    $display("%0d %0d %0d %0d", c.q[0].a, c.d[0].a, c.m["k"].a, c.f[0].a);
    $display("%0d %0d %0d %0d", c.q[0].b, c.d[0].b, c.m["k"].b, c.f[0].b);
    $display("%0d %0d %0d %0d", c.q[1].b, c.d[1].b, c.m["n"].b, c.f[1].b);
    $display("rd %0d", c.rd());
    c.nb(); $display("nb %0d %0d %0d", c.q[0].a, c.d[0].a, c.q[1].b);
    $display("X %0d %0d %0d %0d", X::q.size(), X::d.size(), X::m.num(), X::f[0].a);
  end
endmodule"#,
        &[
            "10 11 12 13",
            "3 3 3 3",
            "6 6 6 6",
            "rd 46",
            "nb 20 21 8",
            "X 0 0 0 0",
        ],
    );
}

#[test]
fn static_collection_beside_an_object_one() {
    check(
        r#"module t;
  typedef struct { int a; } st;
  class O; st q[$]; int n[$]; int m[$]; string s[$]; endclass
  class S;
    static st q[$]; static int n[$]; static int m[string]; static string s[$];
    function void add(int k);
      st v; v.a = k; q.push_back(v); n.push_back(k); m[$sformatf("k%0d", k)] = k;
    endfunction
    function int sum();
      sum = 0;
      foreach (q[i]) sum += q[i].a;
      foreach (n[i]) sum += n[i];
      foreach (m[k]) sum += m[k];
    endfunction
  endclass
  class D extends S;
    function void inh(); q[0].a = 30; n[0]++; endfunction
    task nb(); n[1] <= 40; #1; endtask
  endclass
  class H; static S sh = new; endclass
  D d; H h; string k; O o; int r;
  initial begin
    d = new; h = new; o = new;
    d.add(1); d.add(2); $display("sum %0d", d.sum());
    repeat (300) r = d.sum();
    $display("hot %0d", r);
    d.inh(); d.nb(); $display("%0d %p", S::q[0].a, S::n);
    $display("%0d %s", S::m.first(k), k);
    $display("%0d %s", h.sh.m.last(k), k);
    d.s = {d.s, "ab"}; d.s = {d.s, "cd"}; $display("%p", S::s);
    $display("O %0d %0d %0d %0d", o.q.size(), o.n.size(), o.m.size(), o.s.size());
  end
endmodule"#,
        &[
            "sum 9",
            "hot 9",
            "30 '{2, 40}",
            "1 k1",
            "1 k2",
            "'{\"ab\", \"cd\"}",
            "O 0 0 0 0",
        ],
    );
}

#[test]
fn two_classes_declare_the_static_collection() {
    check(
        r#"module t;
  typedef struct { int a; } st;
  class A; static st q[$]; static int m[string]; static string s[$]; endclass
  class B; static st q[$]; static int m[string]; static string s[$];
    static function void go(); st v; v.a = 1; q.push_back(v); q[0].a = 5; m["b"] = 1; m["c"] = 2; endfunction
  endclass
  class P; st q[$]; function void w(); st v; v.a = 2; q.push_back(v); q[0].a = 6; endfunction endclass
  P p; B b; string k; int r;
  initial begin
    p = new; b = new; p.w(); B::go();
    $display("%0d %0d %0d", A::q.size(), B::q[0].a, p.q[0].a);
    r = B::m.first(k); $display("%0d %s", r, k);
    r = B::m.next(k); $display("%0d %s", r, k);
    b.s = {b.s, "ab"}; b.s = {b.s, "cd"}; $display("%p %0d", B::s, A::s.size());
  end
endmodule"#,
        &["0 5 6", "1 b", "1 c", "'{\"ab\", \"cd\"} 0"],
    );
}

/// §8.25, §26.3: `foreach` over a static queue of structures in a method reads
/// the store of the running specialization, or of the package's class.
#[test]
fn foreach_over_a_static_collection_of_a_scoped_class() {
    check(
        r#"package p;
  typedef struct { int a; } st;
  class K; static st q[$];
    function int sum(); sum = 0; foreach (q[i]) sum += q[i].a; endfunction
  endclass
endpackage
module t;
  typedef struct { int a; } pt;
  class G #(type T = int, int W = 1); static T q[$];
    function int num(); num = 0; foreach (q[i]) num++; endfunction
  endclass
  p::K k; G#(pt, 2) g; G#(pt, 3) h; p::st v; pt w;
  initial begin
    k = new; g = new; h = new; v.a = 4; w.a = 5;
    p::K::q.push_back(v); p::K::q.push_back(v);
    G#(pt, 2)::q.push_back(w); G#(pt, 2)::q.push_back(w); G#(pt, 3)::q.push_back(w);
    $display("%0d %0d %0d", k.sum(), g.num(), h.num());
  end
endmodule"#,
        &["8 2 1"],
    );
}

/// §26.3: a package variable that shares its name with a class of another
/// package keeps the queue of its struct.
#[test]
fn package_struct_named_like_a_class() {
    check(
        r#"package p1; typedef struct { int seqs[$]; } h_t; h_t lib; endpackage
package p2; class lib #(int W = 8); static int seqs[$]; endclass endpackage
class Z; static int seqs[$]; endclass
class Y; int seqs[$]; endclass
module t;
  initial begin
    p1::lib.seqs.push_back(7); p1::lib.seqs[0] = 70;
    $display("%0d %p", p1::lib.seqs.size(), p1::lib.seqs);
    foreach (p1::lib.seqs[i]) $display("i %0d %0d", i, p1::lib.seqs[i]);
    $display("%0d %0d", p2::lib#(8)::seqs.size(), Z::seqs.size());
  end
endmodule"#,
        &["1 '{70}", "i 0 70", "0 0"],
    );
}
