// §8.14 with randomize, waits, statics, three levels, structs, parameterised classes and handles kept alive only by a hidden member.
class node; int id; function new(int i); id = i; endfunction endclass
typedef struct { int a; int b; } st_t;
class rb; rand int q[$]; rand bit [7:0] f[3]; constraint cb { q.size() == 3; foreach (q[i]) q[i] inside {[10:19]}; foreach (f[i]) f[i] inside {[50:59]}; }
  function int ok(); if (q.size() != 3) return 0; foreach (q[i]) if (q[i] < 10 || q[i] > 19) return 0; foreach (f[i]) if (f[i] < 50 || f[i] > 59) return 0; return 1; endfunction endclass
class rd extends rb; rand int f[$]; rand bit [7:0] q[2]; constraint cd { f.size() == 2; foreach (f[i]) f[i] inside {[70:79]}; foreach (q[i]) q[i] inside {[90:99]}; }
  function int dok(); if (f.size() != 2) return 0; foreach (f[i]) if (f[i] < 70 || f[i] > 79) return 0; foreach (q[i]) if (q[i] < 90 || q[i] > 99) return 0; return 1; endfunction endclass
class wb; int q[$]; bit seen; task w(); wait (q.size() == 2); seen = 1; endtask function void add(); q.push_back(1); endfunction endclass
class wd extends wb; int q[string]; endclass
class sb; static int s[$]; function void a(); s.push_back(1); endfunction function int n(); return s.size(); endfunction endclass
class sd extends sb; int s[string]; function void b(); s["x"] = 7; endfunction function int m(); return s["x"]; endfunction endclass
class ib; int s[$]; function void a(); s.push_back(5); endfunction function int n(); return s.size() * 10 + s[0]; endfunction endclass
class id extends ib; static int s[string]; function void b(); s["x"] = 7; endfunction function int m(); return s["x"]; endfunction endclass
class l1; int p[$]; function void f1(); p.push_back(1); p.push_back(1); endfunction function int g1(); return p.size() * 10 + p[0]; endfunction endclass
class l2 extends l1; string p[int]; function void f2(); p[4] = "two"; endfunction function string g2(); return p[4]; endfunction endclass
class l3 extends l2; int p[2] = '{3, 3}; function int g3(); return p[0] + p[1]; endfunction endclass
class tb; st_t p[$]; function void f(); st_t t = '{1, 2}; p.push_back(t); p[0].b = 5; endfunction function int g(); return p[0].a * 10 + p[0].b; endfunction endclass
class td extends tb; st_t p[string]; function void h(); st_t t = '{7, 8}; p["k"] = t; p["k"].a = 9; endfunction function int i(); return p["k"].a * 10 + p["k"].b; endfunction endclass
class pb #(type T = int, int N = 2); T p[$]; T a[N]; function void f(T v); p.push_back(v); a[N-1] = v; endfunction function T g(); return p[0]; endfunction function int n(); return $size(a); endfunction endclass
class pd extends pb #(byte, 5); int p[string]; int a[$]; function void h(); p["z"] = 1000; a.push_back(1); endfunction function int i(); return p["z"] + a.size(); endfunction endclass
class gb; node p[$]; function void f(); repeat (3) begin node t = new(5); p.push_back(t); end endfunction function int g(); g = 0; foreach (p[i]) g += p[i].id; endfunction endclass
class gd extends gb; node p[string]; function void h(); node t = new(7); p["a"] = t; endfunction function int i(); return p["a"].id; endfunction endclass
class cb; int q[$]; endclass
class cd extends cb; int q[string]; endclass
class ch; cb b; cd d; function int f(); this.b.q.push_back(4); return b.q.size(); endfunction endclass
class cg; ch h; endclass
module top;
  int errs = 0;
  `define CK(N, GOT, WANT) begin if ((GOT) !== (WANT)) begin errs++; $display("FAIL %s got %0d want %0d", N, GOT, WANT); end else $display("PASS %s", N); end
  rd r; rb rh; wd w; sd s; id i; l3 l; l2 lh2; l1 lh1; td t; pd p; gd g; node junk; string str; int good, dgood; ib ih; rb plain; int n; ch h; cb hb; cd hd; cg g2;
  initial begin
    r = new; rh = r; good = 0; dgood = 0;
    repeat (20) begin n = r.randomize(); good += n & r.ok(); dgood += r.dok(); end
    `CK("randomize base copy", good, 20) `CK("randomize derived copy", dgood, 20)
    plain = new; n = plain.randomize(); `CK("randomize base object", n & plain.ok(), 1)
    w = new; fork w.w(); join_none #1 w.add(); #1 `CK("wait early", int'(w.seen), 0) w.add(); #1 `CK("wait on hidden queue", int'(w.seen), 1)
    s = new; s.a(); s.b(); `CK("static base", s.n(), 1) `CK("instance over static", s.m(), 7) `CK("static by class", sb::s.size(), 1)
    i = new; i.a(); i.b(); ih = i; `CK("instance base under static", i.n(), 15) `CK("static derived", i.m(), 7) `CK("base handle under static", ih.s[0], 5)
    l = new; lh2 = l; lh1 = l; l.f1(); l.f2();
    `CK("level 1", l.g1(), 21) str = l.g2(); `CK("level 2", str == "two", 1'b1) `CK("level 3", l.g3(), 6)
    str = lh2.p[4]; `CK("level 2 handle", str == "two", 1'b1) `CK("level 1 handle", lh1.p.size(), 2) `CK("level 3 handle", l.p[1], 3)
    t = new; t.f(); t.h(); `CK("struct queue", t.g(), 15) `CK("struct assoc", t.i(), 98)
    p = new; p.f(8'sd77); p.h(); `CK("parameter element", int'(p.g()), 77) `CK("parameter size", p.n(), 5) `CK("parameter derived", p.i(), 1001)
    g = new; g.f(); g.h(); repeat (20000) begin junk = new(1); end #1;
    `CK("collected base", g.g(), 15) `CK("collected derived", g.i(), 7)
    hd = new; hb = hd; h = new; h.b = hd; h.d = hd; hd.q["d"] = 1; hb.q.push_back(5);
    h.b.q.push_back(6); `CK("chain push", hb.q.size(), 2) `CK("chain sum", h.b.q.sum(), 11) `CK("chain in method", h.f(), 3)
    n = h.b.q.pop_front(); `CK("chain pop", n, 5) n = 0; foreach (h.b.q[i]) n += h.b.q[i]; `CK("chain foreach", n, 10)
    `CK("chain num", h.d.q.num(), 1) `CK("chain exists", h.d.q.exists("d"), 1)
    g2 = new; g2.h = h; `CK("long chain", g2.h.b.q.size() * 10 + g2.h.b.q[1], 24) `CK("long chain derived", g2.h.d.q["d"], 1)
    h.b.q.delete(); `CK("chain delete", hb.q.size(), 0) `CK("chain delete derived", hd.q.size(), 1)
    if (errs == 0) $display("ALL PASS"); else $display("%0d FAILED", errs);
    $finish;
  end
endmodule
