//! §8.25, §26.3: a typedef named through its package is a type argument like
//! any other: an object of `G#(p::st)` and the scope `G#(p::st)::` are one
//! specialization. The object had none, and kept its statics in a store of its
//! own.
use super::check_output::check;

#[test]
fn object_and_class_scope_share_the_statics() {
    check(
        r#"package p;
  typedef struct { int a; } st; typedef int it; typedef enum { A, B } en; typedef string sty;
  typedef logic [7:0] byt; class K; endclass typedef K kt; typedef int qt[$];
endpackage
module t;
  class G #(type T = int, int W = 1);
    static T q[$]; static int n; static int m[string]; static int f[2];
    function int sz(); return q.size(); endfunction
    static function int ssz(); return q.size(); endfunction
    function void inc(); n++; m["k"] = n; f[1] = n; endfunction
  endclass
  G#(p::st) a; G#(p::it) b; G#(p::en) c; G#(p::sty) d; G#(p::byt) e; G#(p::kt) f; G#(p::qt) h;
  typedef G#(p::st) gst; gst a2;
  p::st v; p::byt w;
  initial begin
    a = new; b = new; c = new; d = new; e = new; f = new; h = new; a2 = new;
    G#(p::st)::q.push_back(v); gst::q.push_back(v);
    G#(p::it)::q.push_back(1); G#(p::en)::q.push_back(p::B); G#(p::sty)::q.push_back("x");
    G#(p::byt)::q.push_back(w); G#(p::kt)::q.push_back(null);
    $display("%0d %0d %0d", a.sz(), a2.sz(), G#(p::st)::ssz());
    $display("%0d %0d %0d %0d %0d", b.sz(), c.sz(), d.sz(), e.sz(), f.sz());
    a.inc(); G#(p::st)::n++; a2.inc(); h.inc();
    $display("%0d %0d %0d %0d", G#(p::st)::n, a.n, G#(p::st)::m["k"], G#(p::st)::f[1]);
    $display("%0d %0d", G#(p::qt)::n, G#(int)::n);
    $display("%0d", G#(p::K)::q.size());
  end
endmodule"#,
        &["2 2 2", "1 1 1 1 1", "3 3 3 3", "1 0", "1"],
    );
}

/// Types of the same name in two packages name two specializations.
#[test]
fn same_name_in_two_packages() {
    check(
        r#"package p; typedef bit [3:0] vt; endpackage
package q; typedef bit [7:0] vt; endpackage
module t;
  class G #(type T = int);
    static int n; static T last[$];
    function void put(T v); n++; last.push_back(v); endfunction
  endclass
  G#(p::vt) a; G#(q::vt) b;
  initial begin
    a = new; b = new;
    a.put(5); b.put(255); b.put(254);
    G#(p::vt)::n += 10; G#(q::vt)::n += 20;
    $display("%0d %0d %0d %0d", a.n, b.n, G#(p::vt)::last.size(), G#(q::vt)::last.size());
  end
endmodule"#,
        &["11 22 1 2"],
    );
}
