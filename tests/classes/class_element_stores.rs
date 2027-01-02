//! IEEE 1800-2023 §7.4.5, §7.8.6, §7.10.1, §8.4, §8.11, §11.5.1: a store into
//! an element of a class array property, or into bits of one, reaches the
//! object whatever names it (`p`, `this.p`, `h.p`, `a.b.p`, `arr[i].p`,
//! `C::p`) and whatever writes it: a bit select, a concatenation (§11.4.12),
//! a mailbox (§15.4), `$sscanf` (§21.3.4.3) or a nonblocking assignment
//! (§10.4.2). Expected values are the reference simulator's, except for x and z, unknown and
//! out-of-range indices and nonblocking stores into a class property, where
//! they are the standard's.

use std::path::PathBuf;
use std::process::Command;

fn t_lines(src: &str) -> Vec<String> {
    xezim::simulate(src, 1000)
        .expect("simulate failed")
        .output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect()
}

/// The issue's shapes: a bit of an element through a handle or `this`.
#[test]
fn bit_store_reaches_the_element_through_any_receiver() {
    let src = r#"
class C;
  logic [15:0] f [4]; bit [7:0] d []; logic [7:0] q [$]; logic [7:0] a [int];
  logic [7:0] g [2][3];
  function new();
    foreach (f[i]) f[i] = 0;
    d = new[2]; q = {8'h0, 8'h0}; a[-5] = 0; foreach (g[i, j]) g[i][j] = 0;
  endfunction
  function void bare(int r, int b);
    f[r][b] = 1; d[r][b] = 1; q[r][b] = 1; a[-5][b] = 1; g[r][2][b] = 1;
  endfunction
  function void ths(int r, int b);
    this.f[r][b] = 1; this.d[r][b] = 1; this.q[r][b] = 1; this.a[-5][b] = 1;
    this.g[r][2][b] = 1;
  endfunction
  function void show(string t);
    $display("T|%s %h %h %h %h %h", t, f[1], d[1], q[1], a[-5], g[1][2]);
  endfunction
endclass
class D extends C;
  function void sup(int r, int b); super.f[r][b] = 1; this.q[r][b] = 1; endfunction
endclass
class N; C c; function new(); c = new; endfunction
  function void in(int r, int b); c.f[r][b] = 1; this.c.q[r][b] = 1; endfunction
endclass
module top;
  C s, ha [2]; N n; D e; int i = 1, b = 3;
  initial begin
    s = new; s.bare(1, 3); s.show("bare");
    s = new; s.ths(1, 3); s.show("this");
    s = new;
    s.f[1][3] = 1; s.d[i][b] = 1; s.q[1][3] = 1; s.a[-5][3] = 1; s.g[i][2][3] = 1;
    s.show("hand");
    n = new;
    n.c.f[1][3] = 1; n.c.d[1][3] = 1; n.c.q[i][b] = 1; n.c.a[-5][3] = 1; n.c.g[1][2][3] = 1;
    n.c.show("nest"); n.in(1, 0); n.c.show("in");
    ha[1] = new;
    ha[1].f[1][3] = 1; ha[i].d[1][3] = 1; ha[1].q[1][b] = 1; ha[1].a[-5][3] = 1;
    ha[1].g[1][2][3] = 1; ha[1].show("elem");
    e = new; e.sup(1, 2); e.f[1][15] = 1; e.show("inh");
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|bare 0008 08 08 08 08",
            "T|this 0008 08 08 08 08",
            "T|hand 0008 08 08 08 08",
            "T|nest 0008 08 08 08 08",
            "T|in 0009 08 09 08 08",
            "T|elem 0008 08 08 08 08",
            "T|inh 8004 00 04 00 00",
        ]
    );
}

/// §7.4.1, §7.2.1: the bit is the one the element's declared range labels.
#[test]
fn bit_store_follows_the_element_type() {
    let src = r#"
typedef enum logic [3:0] {A = 0, B = 9} en_t;
typedef struct packed { logic [3:0] hi; logic [1:0][3:0] lo; } st_t;
class C;
  logic [0:7] asc [2]; logic [15:8] off [2]; byte sg [2]; integer it [2];
  logic [99:0] w [2]; en_t en [2]; st_t st [2]; logic [3:0][7:0] mp [2]; bit [7:0] dn [3:1];
  function new();
    foreach (asc[i]) begin asc[i] = 0; off[i] = 0; sg[i] = 0; it[i] = 0; w[i] = 0;
      en[i] = A; st[i] = 0; mp[i] = 0; end
  endfunction
  task go();
    this.asc[1][0] = 1; this.asc[1][5:6] = '1; this.off[1][8] = 1; this.off[1][15] = 1;
    this.sg[1][7] = 1; this.it[1][31] = 1; this.w[1][99] = 1; this.w[1][70 +: 4] = 4'h9;
    this.en[1][3] = 1; this.en[1][0] = 1; this.st[1].hi[3] = 1; this.st[1].lo[1][0] = 1;
    this.mp[1][2] = 8'h5a; this.mp[1][3][7] = 1; this.dn[3][1] = 1; this.dn[1][0] = 1;
  endtask
endclass
module top;
  C c;
  initial begin
    c = new; c.go();
    $display("T|%h %h %0d %0d", c.asc[1], c.off[1], c.sg[1], c.it[1]);
    $display("T|%h %s %h %h", c.w[1], c.en[1].name(), c.st[1], c.mp[1]);
    $display("T|%h %h %h %h", c.dn[3], c.dn[2], c.dn[1], c.asc[0]);
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|86 81 -128 -2147483648",
            "T|8000002400000000000000000 B 810 805a0000",
            "T|02 00 01 00",
        ]
    );
}

/// §11.4.12: each element of a concatenation target takes its own width.
#[test]
fn concatenation_target_gives_each_element_its_width() {
    let src = r#"
class C;
  bit [3:0] p [3]; logic [7:0] q [$]; logic [11:0] a [string]; logic [1:0][3:0] m [2];
  function new(); q = {8'h0, 8'h0}; m[0] = 0; m[1] = 0; endfunction
  function void go(int r);
    {p[0], q[r]} = 12'ha5c; {this.p[r], this.a["k"]} = 16'h7123;
    {this.q[0][3], this.p[2][1:0], this.m[1][0]} = 7'b1_10_0110;
  endfunction
  function void show(string t);
    $display("T|%s %h %h %h %h %h %h %h", t, p[0], p[1], p[2], q[0], q[1], a["k"], m[1]);
  endfunction
endclass
module top;
  C c; C ha [2]; logic [2:0] x;
  initial begin
    c = new; c.go(1); c.show("in");
    {c.p[2], x, c.q[1]} = 15'h7bcd; c.show("hand"); $display("T|x %h", x);
    ha[1] = c; {ha[1].p[0], ha[1].m[1][1]} = 8'h3e; c.show("elem");
    {c.p[0], c.q[0]} <= 12'h9ab; #1 c.show("nba");
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|in a 7 2 08 5c 123 06",
            "T|hand a 7 f 08 cd 123 06",
            "T|x 3",
            "T|elem 3 7 f 08 cd 123 e6",
            "T|nba 9 7 f ab cd 123 e6",
        ]
    );
}

/// §15.4.5-§15.4.8, §21.3.4.3, §13.5: values handed back into an element.
#[test]
fn output_arguments_reach_the_element() {
    let src = r#"
class item; int id; function new(int i); id = i; endfunction endclass
class C;
  item it [3]; logic [15:0] f [3]; string s [2]; real r [2]; int n [int];
  mailbox #(item) mb = new; mailbox #(logic [15:0]) mf = new;
  mailbox #(string) ms = new; mailbox #(real) mr = new;
  task put(output logic [15:0] o); o = 16'hbeef; endtask
  task go(int k); item t; int rc;
    t = new(7); void'(mb.try_put(t)); void'(mb.try_get(it[k])); $display("T|try_get %b", it[k] == t);
    void'(mb.try_put(t)); void'(mb.try_peek(this.it[0])); mb.get(this.it[2]);
    $display("T|peek get %0d %0d", it[0].id, it[2].id);
    void'(mf.try_put(16'h1234)); mf.peek(this.f[k]); mf.get(f[0]); $display("T|vec %h %h", f[k], f[0]);
    void'(ms.try_put("a longer string")); void'(ms.try_get(this.s[k])); $display("T|str %s", s[k]);
    void'(mr.try_put(2.5)); mr.get(this.r[k]); $display("T|real %0.2f", r[k]);
    rc = $sscanf("55 ab word", "%d %h %s", n[5], this.f[2], this.s[0]);
    $display("T|scan %0d %0d %h %s", rc, n[5], f[2], s[0]);
    put(this.f[k]); $display("T|out %h", f[k]);
  endtask
endclass
module top;
  C c; mailbox #(logic [15:0]) mx = new; int rc;
  initial begin
    c = new; c.go(1);
    void'(mx.try_put(16'h4321)); mx.get(c.f[2]); rc = $sscanf("9", "%d", c.n[-1]);
    $display("T|hand %h %0d", c.f[2], c.n[-1]);
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|try_get 1",
            "T|peek get 7 7",
            "T|vec 1234 1234",
            "T|str a longer string",
            "T|real 2.50",
            "T|scan 3 55 00ab word",
            "T|out beef",
            "T|hand 4321 9",
        ]
    );
}

/// §§7.4.6, 7.8.4, 7.8.6, 11.5.1: invalid array and bit selects
/// discard the write. An associative int key converts X/Z to zero first.
/// §7.10.1: `$` is the last element.
#[test]
fn invalid_index_writes_nothing() {
    let src = r#"
class C;
  logic [7:0] f [4]; logic [7:0] q [$]; logic [7:0] a [int]; bit [7:0] b [int]; integer ix;
  function new(); foreach (f[i]) f[i] = 0; q = {8'h0, 8'h0}; endfunction
  function void ths();
    this.f[ix][1] = 1; this.f[-1][1] = 1; this.f[4][1] = 1; this.f[1][ix] = 1; this.f[1][8] = 1;
    this.q[2][1] = 1; this.q[ix][1] = 1; this.a[ix][1] = 1; this.a[3][ix] = 1;
    {this.f[ix], this.f[4], this.f[2]} = 24'h123456; {this.a[ix], this.f[3]} = 16'h789a;
  endfunction
endclass
module top;
  C c; integer ix; int rc;
  function void show(string t);
    $display("T|%s %h %h %h %h %0d %h %h %0d %0d", t, c.f[0], c.f[1], c.f[2], c.f[3],
             c.q.size(), c.q[0], c.q[1], c.a.num(), c.b.num());
  endfunction
  initial begin
    c = new; c.ths(); show("this");
    c = new;
    c.f[ix][1] = 1; c.f[-1][1] = 1; c.f[4][1] = 1; c.f[1][ix] = 1; c.f[1][8] = 1; c.f[1][-1] = 1;
    c.q[2][1] = 1; c.q[ix][1] = 1; c.a[ix][1] = 1; c.a[3][ix] = 1; c.b[ix][0] = 1;
    {c.f[ix], c.f[4], c.f[2]} = 24'h123456; {c.a[ix], c.f[3]} = 16'h789a; show("hand");
    rc = $sscanf("11 22", "%h %h", c.a[ix], c.f[0]); show("scan");
    c.q[$][4] = 1; c.q[$-1][5] = 1; {c.q[2], c.f[3]} = 16'h1122; show("last"); $display("T|%h", c.q[2]);
    c.f[0][0] = 1'bx; c.f[0][1] = 1'bz; c.b[1][0] = 1'bx; c.b[1][7] = 1; c.a[1][2] = 1;
    $display("T|%b %b %b", c.f[0], c.b[1], c.a[1]);
  end
endmodule
"#;
    // The associative writes target key 0. The invalid bit select
    // a[3][ix] must leave key 3 absent.
    assert_eq!(
        t_lines(src),
        [
            "T|this 00 00 56 9a 2 00 00 1 0",
            "T|hand 00 00 56 9a 2 00 00 1 1",
            "T|scan 22 00 56 9a 2 00 00 1 1",
            "T|last 22 00 56 22 3 20 10 1 1",
            "T|11",
            "T|001000zx 10000000 xxxxx1xx",
        ]
    );
    // A four-state index retains X/Z and selects no entry.
    assert_eq!(
        t_lines(&src.replace("[int]", "[integer]")),
        [
            "T|this 00 00 56 9a 2 00 00 0 0",
            "T|hand 00 00 56 9a 2 00 00 0 0",
            "T|scan 22 00 56 9a 2 00 00 0 0",
            "T|last 22 00 56 22 3 20 10 0 0",
            "T|11",
            "T|001000zx 10000000 xxxxx1xx",
        ]
    );
}

/// §11.4.1, §11.4.2: an index, or a call naming the object, runs once and in
/// source order.
#[test]
fn index_and_receiver_run_once() {
    let src = r#"
class C; logic [7:0] f [4]; logic [7:0] q [$]; logic [7:0] d [][2];
  function new(); foreach (f[i]) f[i] = 0; q = {8'h0, 8'h0, 8'h0}; d = new[2]; endfunction
  function void go(); int i = 0;
    this.f[i++][i++] = 1; {this.f[i++], this.q[i - 1]} = 16'habcd;
    $display("T|this %0d %h %h %h", i, f[0], f[2], q[2]);
  endfunction
endclass
module top;
  C c; int n; string log; C ha [2]; mailbox #(logic [7:0]) mb = new;
  function automatic C get(); n++; return c; endfunction
  function automatic int nx(int k); log = {log, $sformatf("%0d ", k)}; return k; endfunction
  initial begin
    c = new; c.go(); c = new; ha[1] = c;
    ha[nx(1)].f[nx(3)][nx(5)] = 1; {c.f[nx(0)], c.q[nx(2)]} = 16'h1234;
    $display("T|%s%h %h %h", log, c.f[3], c.f[0], c.q[2]);
    get().f[1][6] = 1; $display("T|%0d %h", n, c.f[1]);
    n = 0; {get().f[2]} = 8'h77; $display("T|%0d %h", n, c.f[2]);
    void'(mb.try_put(8'h5a)); n = 0; mb.get(get().d[1][1]); $display("T|%0d %h", n, c.d[1][1]);
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|this 3 02 ab cd",
            "T|1 3 5 0 2 20 12 34",
            "T|1 40",
            "T|1 77",
            "T|1 5a",
        ]
    );
}

/// §9.4.2, §9.4.3: the store wakes a process waiting on the element.
#[test]
fn stored_bit_wakes_a_waiting_process() {
    let src = r#"
class C; logic [7:0] f [4]; logic [7:0] q [$]; logic [7:0] a [int];
  function new(); foreach (f[i]) f[i] = 0; q = {8'h0, 8'h0}; a[1] = 0; endfunction
  task setq(); this.q[1][2] = 1; endtask
endclass
module top;
  C c;
  initial begin
    c = new;
    fork
      begin wait (c.f[1][3]); $display("T|f %0t", $time); end
      begin wait (c.q[1] == 4); $display("T|q %0t", $time); end
      begin wait (c.a[1][0]); $display("T|a %0t", $time); end
      begin wait (c.f[2] == 8'h5a); $display("T|cat %0t", $time); end
    join_none
    #1 c.f[1][3] = 1; #1 c.setq(); #1 c.a[1][0] = 1; #1 {c.f[2], c.f[3]} = 16'h5a00; #1 $finish;
  end
endmodule
"#;
    assert_eq!(t_lines(src), ["T|f 1", "T|q 2", "T|a 3", "T|cat 4"]);
}

/// §8.9, §8.25: static properties, and properties sized by a class parameter.
#[test]
fn static_and_parameterized_properties() {
    let src = r#"
class S; static logic [7:0] f [3]; static logic [7:0] q [$];
  static function void ini(); foreach (f[i]) f[i] = 0; q = {8'h0, 8'h0}; endfunction
  static function void st(); f[1][3] = 1; q[1][3] = 1; {f[0], q[0]} = 16'habcd; endfunction
  function void th(); this.f[1][4] = 1; this.q[1][4] = 1; {this.f[2], this.q[0]} = 16'h1234; endfunction
  static function void show(string t); $display("T|%s %h %h %h %h %h", t, f[0], f[1], f[2], q[0], q[1]); endfunction
endclass
class P #(int N = 8, type E = byte);
  logic [N-1:0] f [2]; E e [2]; static logic [N-1:0] sf [2]; static logic [N-1:0] sq [$];
  function new(); foreach (f[i]) begin f[i] = 0; e[i] = 0; sf[i] = 0; end sq = {0, 0}; endfunction
  function void go(); this.f[1][N-1] = 1; {this.f[0], sf[0]} = 64'h123456789a; this.sf[1][N-2] = 1;
    this.sq[1][1] = 1; this.e[1][2] = 1; {sq[0], this.e[0]} = 64'h13579b; endfunction
  function void show(string t);
    $display("T|%s %h %h %h %h %h %h %h %h", t, f[0], f[1], sf[0], sf[1], sq[0], sq[1], e[0], e[1]);
  endfunction
endclass
class X extends P #(20, shortint); endclass
module top;
  S s; P #() p8; P #(12, int) p12; P #(20, shortint) p20; X x;
  initial begin
    S::ini(); S::st(); S::show("static"); s = new; s.th(); S::show("this");
    S::f[1][0] = 1; S::q[1][0] = 1; {S::f[0], S::f[2]} = 16'h5566; S::show("scope");
    s.f[1][1] = 1; {s.f[0], s.q[1]} = 16'h7788; S::show("hand");
    p8 = new; p8.go(); p8.show("p8"); p12 = new; p12.go(); p12.show("p12"); p20 = new; x = new; x.go(); x.show("x");
    x.f[1][3] = 1; {x.f[0], p20.sf[0]} = 40'habcdef0123; p20.sf[1][3] = 1; x.show("xh"); p12.show("p12");
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|static ab 08 00 cd 08",
            "T|this ab 18 12 34 18",
            "T|scope 55 19 66 34 19",
            "T|hand 77 1b 66 34 88",
            "T|p8 78 80 9a 40 57 02 9b 04",
            "T|p12 567 800 89a 400 000 002 0013579b 00000004",
            "T|x 12345 80000 6789a 40000 00013 00002 579b 0004",
            "T|xh abcde 80008 f0123 40008 00013 00002 579b 0004",
            "T|p12 567 800 89a 400 000 002 0013579b 00000004",
        ]
    );
}

/// §8.9, §8.13, §8.25: a class that extends one specialization shares its static
/// arrays, whichever object, method or class name reaches them.
#[test]
fn derived_class_shares_the_static_array_it_inherits() {
    let src = r#"
class P #(int W = 8);
  static logic [W-1:0] s [3]; static logic [W-1:0] m [2][2];
  function void set(int i, int v); s[i] = v; m[1][i % 2] = v; endfunction
  function void ths(int i, int v); this.s[i] = v; this.m[0][i % 2][3:0] = v; endfunction
  static function void sset(int i, int v); s[i] = v; m[0][i % 2] = v; endfunction
  function int get(int i); return s[i]; endfunction
endclass
class E extends P;
  function void eset(int i, int v); s[i] = v; this.m[1][i % 2] = v; super.s[0][0] = 1; endfunction
  function int eget(int i); return s[i]; endfunction
endclass
class F extends P #(12);
  function void fset(int i, int v); s[i] = v; this.m[1][i % 2] = v; super.s[0][11] = 1;
    endfunction
endclass
class F2 extends F; endclass
module top;
  P h = new, h2 = new; E e = new, e2 = new, ea [2]; F f = new; F2 f2 = new; P #(12) g = new;
  initial begin
    ea[1] = e2;
    h.s[0] = 5; h.m[1][0] = 9;
    $display("T|h %h %h %h %h %h", h2.s[0], e.s[0], e2.s[0], ea[1].s[0], e.m[1][0]);
    e.s[1] = 6; e.m[0][1] = 'h1a; ea[1].s[2][5] = 1;
    $display("T|e %h %h %h %h", h.s[1], e2.s[1], h.m[0][1], h.s[2][5]);
    h.set(2, 7); $display("T|set %h %0d %0d %h", e.s[2], e.get(2), e.eget(2), e.m[1][0]);
    e.set(0, 'h108); $display("T|eset %h %0d %h", h.s[0], h.get(0), h.m[1][0]);
    e.ths(1, 'h33); $display("T|ths %h %0d %h", h.s[1], h.get(1), h.m[0][1]);
    e.eset(2, 'h1c4); $display("T|own %h %h %h", h.s[2], h.m[1][0], h.s[0]);
    P#()::s[1] = 'h21; E::s[2] = 'h22; P#(8)::m[0][0] = 'h23; E::m[1][1] = 'h24;
    $display("T|cls %h %h %h %h", e.s[1], h.s[2], e.m[0][0], h.m[1][1]);
    $display("T|rd %h %h %h %h", P#(8)::s[1], E::s[1], P#()::m[1][1], E::m[0][0]);
    E::sset(0, 'h77); $display("T|sset %h %h %h", h.s[0], e.s[0], P#()::m[0][0]);
    f.m[0][0] = 0; f.s[0] = 'h1345; f.m[0][1] = 'h1678; $display("T|f %h %h %h", g.s[0], f2.s[0],
      g.m[0][1]);
    g.s[1] = 'habc; f2.s[1][11:8] = 5; $display("T|g %h %h %h", f.s[1], g.s[1], P#(12)::s[1]);
    f.set(2, 'h1def); f2.fset(1, 'h1321); f.ths(2, 'h2f);
    $display("T|fm %h %h %h %h %h", g.s[0], g.s[1], g.s[2], g.m[0][0], g.m[1][1]);
    {f.s[0], e.s[0]} = 20'habcde; $display("T|cc %h %h", g.s[0], h.s[0]);
    f.s[0] += 'h600; e.s[0]++; $display("T|op %h %h", g.s[0], h.s[0]);
    {P#(12)::s[2], h.s[1]} = 20'h9a87b; $display("T|sp %h %h", f.s[2], e.s[1]);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|h 05 05 05 05 09",
            "T|e 06 06 1a 1",
            "T|set 07 7 7 07",
            "T|eset 08 8 08",
            "T|ths 33 51 13",
            "T|own c4 c4 09",
            "T|cls 21 22 23 24",
            "T|rd 21 21 24 23",
            "T|sset 77 77 77",
            "T|f 345 345 678",
            "T|g 5bc 5bc 5bc",
            "T|fm b45 321 02f 00f 321",
            "T|cc abc de",
            "T|op 0bc df",
            "T|sp 9a8 7b",
        ]
    );
}

/// §8.13, §8.25: the same below several levels of inheritance, and for a base
/// from a package whose specialization no object names.
#[test]
fn static_array_of_a_deeper_base_is_shared() {
    let src = r#"
class B #(int N = 2, type T = byte);
  static T a [N]; static int k [3]; static logic [N-1:0] z [2][2][2];
  function void w(int i, T v); a[i] = v; k[i]++; endfunction
endclass
class L extends B #(5, shortint); endclass
class L2 extends L;
  static function int sr(int i); return a[i]; endfunction
  static function void sw(int i, int v); a[i] = v; endfunction
endclass
class R #(int Y = 9) extends L; function void rw(int i, int v); a[i] = v; endfunction endclass
package pk;
  class PB #(int W = 4); static bit [W-1:0] t [2]; endclass
  class PE extends PB #(10); endclass
endpackage
module top;
  import pk::*;
  L l = new; L2 l2 = new; R #(1) r = new; R #(2) r2 = new; B #(5, shortint) b = new; B b0 = new;
  PE pe = new; PB #(10) pb = new; int sum = 0;
  initial begin
    foreach (l.a[i]) b.a[i] = 0; foreach (l.k[i]) l.k[i] = 0; foreach (b0.k[i]) b0.k[i] = 0;
    l.a[4] = -5; $display("T|a %0d %0d %0d %0d", l2.a[4], r.a[4], r2.a[4], b.a[4]);
    l2.w(2, 70000); r.rw(3, 33); L2::sw(1, 9);
    $display("T|b %0d %0d %0d %0d", b.a[2], l.a[3], L2::sr(3), r2.a[1]);
    $display("T|k %0d %0d %0d", b.k[2], l2.k[2], b0.k[2]);
    r2.z[1][0][1] = 'h7a; $display("T|z %h %h", l.z[1][0][1], b.z[1][0][1]);
    $display("T|s %0d %0d", $size(l.a), $size(b0.a));
    foreach (l2.a[i]) sum += l2.a[i];
    l.a[5] = 1; l.a[-1] = 1; $display("T|f %0d %0d %0d", sum, b.a[0], b.a[4]);
    pe.t[1] = 'h1fff; $display("T|p %h %h", pb.t[1], pe.t[1]);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|a -5 -5 -5 -5",
            "T|b 4464 33 33 9",
            "T|k 1 1 0",
            "T|z 1a 1a",
            "T|s 5 2",
            "T|f 4501 0 -5",
            "T|p 3ff 3ff",
        ]
    );
}

/// §8.9, §23.9: a class declared in a module has its statics per instance
/// (values from the standard: the reference simulator cannot build this).
#[test]
fn module_class_static_array_is_per_instance() {
    let src = r#"
module sub #(int ID = 0, int N = 4);
  class P #(int W = 6); static logic [W-1:0] v [2]; endclass
  class E extends P #(9); endclass
  class F extends P #(N); endclass
  E e; P #(9) p; F f; P #(N) g;
  initial begin
    E::v[1] = 16'hfffe;
    #(ID) e = new; p = new; f = new; g = new; e.v[0] = 100 + ID; p.v[1] -= ID;
    f.v[0] = 16'hffff; g.v[1] = 16'hfffe;
    #10 $display("T|%0d %0d %0d %0d %0d", ID, e.v[0], p.v[0], e.v[1], p.v[1]);
    $display("T|%0d %b %b", ID, g.v[0], f.v[1]);
  end
endmodule
module top; sub #(1, 5) s1(); sub #(2, 11) s2(); endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|1 101 101 509 509",
            "T|1 11111 11110",
            "T|2 102 102 508 508",
            "T|2 11111111111 11111111110",
        ]
    );
}

/// §7.4.5, §8.11: a whole element below a dynamic, queue or associative
/// dimension, stored through `this` or an element of an array of handles.
#[test]
fn whole_element_of_a_nested_collection() {
    let src = r#"
class C; logic [7:0] d [][2]; logic [7:0] q [int][$]; logic [7:0] t [][2][2]; string s [][2];
  function new(); d = new[2]; t = new[2]; s = new[2]; repeat (2) q[1].push_back(0);
    foreach (d[i, j]) d[i][j] = 8'h0; endfunction
  function void go();
    this.d[1][1] = 8'h5a; this.d[0][1][3] = 1; this.q[1][1] = 8'ha5; this.q[7][0] = 8'h77;
    this.t[1][0][1] = 8'h3c; this.s[1][0] = "str";
  endfunction
  function void show(string l);
    $display("T|%s %h %h %h %h %h", l, d[1][1], d[0][1], q[1][1], q[7][0], t[1][0][1]);
    $display("T|read %h %h %h", this.d[1][1], this.q[1][1], this.t[1][0][1]);
  endfunction
endclass
module top;
  C c; C ha [2];
  initial begin
    c = new; c.go(); c.show("this");
    ha[1] = new; ha[1].d[1][1] = 8'h5a; ha[1].d[0][1][3] = 1; ha[1].q[1][1] = 8'ha5;
    ha[1].q[7][0] = 8'h77; ha[1].t[1][0][1] = 8'h3c; ha[1].show("elem");
    $display("T|read %h %h %h", ha[1].d[1][1], ha[1].q[1][1], ha[1].t[1][0][1]);
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|this 5a 08 a5 77 3c",
            "T|read 5a a5 3c",
            "T|elem 5a 08 a5 77 3c",
            "T|read 5a a5 3c",
            "T|read 5a a5 3c",
        ]
    );
}

/// §10.7, §6.3.1: a whole element below a dynamic dimension takes the declared
/// width, sign and state count; a string, real or handle keeps its value.
#[test]
fn element_of_a_nested_collection_takes_its_type() {
    let src = r#"
typedef struct packed { logic [3:0] a; logic [3:0] b; } st_t;
class I; int v = 3; endclass
class C #(type T = logic [7:0]);
  logic [7:0] d [][2]; logic signed [6:0] h [][2]; bit [3:0] b [][2]; st_t p [][2];
  logic [3:0] e [][2][2]; byte g [][2][2]; T t [][2];
  real r [][2]; I i [][2]; string ns [][2][2]; real nr [][2][2];
  function new();
    d = new[2]; h = new[2]; b = new[2]; p = new[2]; e = new[2]; g = new[2]; t = new[2];
    r = new[2]; i = new[2]; ns = new[2]; nr = new[2];
  endfunction
  function void bare(); d[0][1] = 16'h1234; h[0][1] = 16'h12f4; b[0][1] = 6'b11xx11;
    p[1][0] = 12'habc;
    e[1][0][1] = 8'h5a; g[1][1][0] = 12'h1fe; t[1][1] = 24'h123456; endfunction
  function void ths(); this.d[0][1] = 16'h1234; this.h[0][1] = 16'h12f4; this.b[0][1] = 6'b11xx11;
    this.p[1][0] = 12'habc; this.e[1][0][1] = 8'h5a; this.g[1][1][0] = 12'h1fe;
    this.t[1][1] = 24'h123456; endfunction
  function void keep(string x, real y, I z); this.r[1][1] = y; this.i[1][1] = z;
    this.ns[1][0][1] = x; this.nr[1][0][1] = y; endfunction
  function void show(string x); $display("T|%s %h %h %b %h %h %h %h | %0d %0d %0d", x, d[0][1],
    h[0][1],
    b[0][1], p[1][0], e[1][0][1], g[1][1][0], t[1][1], h[0][1], h[0][1] + 1, g[1][1][0]);
      endfunction
endclass
module top;
  C c, a [2]; C #(logic [15:0]) w; I o; int k = 1;
  initial begin
    c = new; c.bare(); c.show("bare"); c = new; c.ths(); c.show("this");
    c = new; c.d[0][1] = 16'h1234; c.h[0][1] = 16'h12f4; c.b[0][1] = 6'b11xx11;
      c.p[k][0] = 12'habc;
    c.e[1][0][k] = 8'h5a; c.g[1][1][0] = 12'h1fe; c.t[1][1] = 24'h123456; c.show("hand");
    c = new; a[1] = c; a[1].d[0][1] = 16'h1234; a[1].h[0][1] = 16'h12f4; a[k].b[0][1] = 6'b11xx11;
    a[1].p[1][0] = 12'habc; a[k].e[1][0][1] = 8'h5a; a[1].g[1][1][0] = 12'h1fe;
    a[1].t[1][1] = 24'h123456; c.show("arr");
    w = new; w.ths(); $display("T|w %h", w.t[1][1]); w.t[1][1] = 24'habcdef; $display("T|w %h",
      w.t[1][1]);
    c.h[1][1] = -3; c.d[1][1] = -3; c.e[0][1][1] = '1; c.d[1][0] = 2.6; c.e[0][0][0] = 2.6;
    c.d[0][1] += 16'h1f0; c.e[1][0][1]++;
    $display("T|v %0d %h %h %h %h %h %h", c.h[1][1], c.d[1][1], c.e[0][1][1], c.d[1][0],
      c.e[0][0][0], c.d[0][1], c.e[1][0][1]);
    o = new; c.keep("hello", 2.5, o);
    $display("T|k %0.2f %0d %s %0.2f", c.r[1][1], c.i[1][1].v, c.ns[1][0][1], c.nr[1][0][1]);
    a[1].r[0][1] = 3; c.i[0][0] = o; a[1].ns[1][1][1] = "three"; a[1].nr[1][1][1] = 7;
    $display("T|k %0.2f %0d %s %0.2f", c.r[0][1], c.i[0][0].v, c.ns[1][1][1], c.nr[1][1][1]);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|bare 34 74 0011 bc a fe 56 | -12 -11 -2",
            "T|this 34 74 0011 bc a fe 56 | -12 -11 -2",
            "T|hand 34 74 0011 bc a fe 56 | -12 -11 -2",
            "T|arr 34 74 0011 bc a fe 56 | -12 -11 -2",
            "T|w 3456",
            "T|w cdef",
            "T|v -3 fd f 03 3 24 b",
            "T|k 2.50 3 hello 2.50",
            "T|k 3.00 3 three 7.00",
        ]
    );
}

/// §7.6, §8.9, §8.23, §8.25: a whole static array of a parameterized class is
/// the store its elements use, whatever names it: a handle, a derived class,
/// `this`, `super`, a bare name, `P#(..)::s` or a typedef.
#[test]
fn whole_static_array_of_a_specialization() {
    let src = r#"
typedef logic [11:0] a3_t [3];
class P #(int W = 8);
  static logic [W-1:0] s [3];
  function void bare(logic [W-1:0] v [3]); s = v; endfunction
  function void ths(logic [W-1:0] v [3]); this.s = v; endfunction
  static function void stat(logic [W-1:0] v [3]); s = v; endfunction
  function void get(output logic [W-1:0] v [3]); v = s; endfunction
endclass
class E extends P #(12);
  function void inh(a3_t v); s = v; endfunction
  function a3_t sup(); return super.s; endfunction
endclass
class H; E e; E a [2]; function new(); e = new; a[1] = e; endfunction endclass
class N; static logic [11:0] s [3]; endclass
module top;
  typedef P #(12) alias_t;
  P n; P #(12) p; E e; H h; N c; a3_t a, b; logic [7:0] a8 [3];
  function automatic void show(string l);
    b = p.s;
    $display("T|%s %h %h %h | %h %h %h", l, p.s[0], p.s[1], p.s[2], b[0], b[1], b[2]);
  endfunction
  initial begin
    n = new; p = new; e = new; h = new; c = new;
    a8 = '{8'h11, 8'h12, 8'h13}; n.s = a8;
    a = '{12'h801, 12'h802, 12'h803}; p.s = a; show("handle");
    a[0]++; e.s = a; show("derived");
    a[0]++; h.e.s = a; show("nested");
    a[0]++; h.a[1].s = a; show("element");
    a[0]++; P#(12)::s = a; show("scope");
    a[0]++; alias_t::s = a; show("typedef");
    a[0]++; p.bare(a); show("bare");
    a[0]++; e.ths(a); show("this");
    a[0]++; e.inh(a); show("inherited");
    a[0]++; P#(12)::stat(a); show("static");
    a = P#(12)::s; $display("T|read %h", a[0]); a = alias_t::s; $display("T|read %h", a[0]);
    a = e.sup(); $display("T|read %h", a[0]); a = h.a[1].s; $display("T|read %h", a[0]);
    p.s[0] = 5; p.get(a); $display("T|read %h %h", a[0], a[2]);
    a8 = n.s; $display("T|other %h %h %h", a8[0], a8[1], a8[2]);
    c.s = a; b = N::s; $display("T|plain %h %h %h", b[0], c.s[1], b[2]);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|handle 801 802 803 | 801 802 803",
            "T|derived 802 802 803 | 802 802 803",
            "T|nested 803 802 803 | 803 802 803",
            "T|element 804 802 803 | 804 802 803",
            "T|scope 805 802 803 | 805 802 803",
            "T|typedef 806 802 803 | 806 802 803",
            "T|bare 807 802 803 | 807 802 803",
            "T|this 808 802 803 | 808 802 803",
            "T|inherited 809 802 803 | 809 802 803",
            "T|static 80a 802 803 | 80a 802 803",
            "T|read 80a",
            "T|read 80a",
            "T|read 80a",
            "T|read 80a",
            "T|read 005 803",
            "T|other 11 12 13",
            "T|plain 005 802 803",
        ]
    );
}

/// §7.4.5, §7.6, §8.25: so are a static array of several dimensions and a row
/// of it.
#[test]
fn two_dimensional_static_array_and_its_rows() {
    let src = r#"
class P #(int W = 8);
  static logic [W-1:0] m [2][3]; static logic [W-1:0] n [2][2][2];
  function void put(logic [W-1:0] v [2][3]); m = v; endfunction
  function void row(logic [W-1:0] v [3]); this.m[0] = v; endfunction
  function void sh(string l); $display("T|%s %h %h %h %h %h %h", l, m[0][0], m[0][1], m[0][2],
    m[1][0], m[1][1], m[1][2]); endfunction
endclass
class E extends P #(12); endclass
module top;
  P g; P #(12) p; E e; logic [11:0] a [2][3]; logic [11:0] r [3]; logic [11:0] n [2][2][2];
  int k = 1;
  initial begin
    g = new; p = new; e = new; foreach (g.m[i, j]) g.m[i][j] = 0;
    a = '{'{12'h111, 12'h222, 12'h333}, '{12'h444, 12'h555, 12'h666}};
    r = '{12'h701, 12'h702, 12'h703};
    p.m = a; p.sh("whole"); a[0][0] = 1; e.m = a; p.sh("derived");
    a[0][0] = 2; P#(12)::m = a; p.sh("scope"); a[0][0] = 3; e.put(a); p.sh("bare");
    p.m[1] = r; e.sh("row"); p.row(r); e.sh("this"); r[0] = 4; P#(12)::m[k] = r; p.sh("scope");
    e.m[1][1] = 5; a = p.m; r = e.m[1];
    $display("T|read %h %h %h | %h %h %h", a[0][2], a[1][0], a[1][1], r[0], r[1], r[2]);
    r = P#(12)::m[0]; p.m[1] = p.m[0]; $display("T|rows %h %h", r[0], p.m[1][2]);
    foreach (n[i, j, l]) n[i][j][l] = 12'h800 + 4 * i + 2 * j + l;
    e.n = n; n = P#(12)::n; $display("T|3d %h %h", p.n[1][0][1], n[1][1][0]); g.sh("other");
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|whole 111 222 333 444 555 666",
            "T|derived 001 222 333 444 555 666",
            "T|scope 002 222 333 444 555 666",
            "T|bare 003 222 333 444 555 666",
            "T|row 003 222 333 701 702 703",
            "T|this 701 702 703 701 702 703",
            "T|scope 701 702 703 004 702 703",
            "T|read 703 004 005 | 004 005 703",
            "T|rows 701 703",
            "T|3d 805 806",
            "T|other 00 00 00 00 00 00",
        ]
    );
}

/// §21.2.1.7, §8.25: `%p` prints the static array the elements are in, a whole
/// one or a row, and a local array hides a static one of its name (§23.9).
#[test]
fn static_array_displayed_with_p() {
    let src = r#"
class P #(int W = 8, type T = logic [7:0]);
  static logic [W-1:0] s [3]; static logic [W-1:0] m [2][3]; static T t [2];
  function void bare(); $display("T|bare %p %p %p", s, m, m[1]); endfunction
  function void ths(); $display("T|this %p %p %p", this.s, this.m, this.m[1]); endfunction
  function void hidden(); logic [3:0] s [2]; s = '{1, 2}; $display("T|local %p", s); endfunction
endclass
class E extends P #(12, logic [15:0]);
  function void sup(); $display("T|super %p %p", super.s, super.m[0]); endfunction
endclass
class N; static logic [7:0] s [2]; static logic [7:0] m [2][2]; endclass
module top;
  P n; P #(12, logic [15:0]) p; E e; N c;
  initial begin
    n = new; p = new; e = new; c = new;
    foreach (p.s[i]) begin p.s[i] = 12'hf00 + i; n.s[i] = i; end
    foreach (p.m[i, j]) begin p.m[i][j] = 12'ha00 + 16 * i + j; n.m[i][j] = 0; end
    foreach (p.t[i]) p.t[i] = 16'hbeef + i;
    foreach (c.m[i, j]) begin c.s[i] = i; c.m[i][j] = 16 * i + j; end
    $display("T|handle %p %p %p %p", p.s, p.m, p.m[1], p.t);
    $display("T|derived %p %p %p %p", e.s, e.m, e.m[0], e.t);
    $display("T|scope %p %p", P#(12, logic [15:0])::s, P#(12, logic [15:0])::m[1]);
    p.bare(); e.ths(); e.sup(); p.hidden();
    $display("T|other %p", n.s);
    $display("T|plain %p %p %p %p", c.s, c.m, N::m[1], N::s);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|handle '{'hf00, 'hf01, 'hf02} '{'{'ha00, 'ha01, 'ha02}, '{'ha10, 'ha11, 'ha12}} '{'ha10, 'ha11, 'ha12} '{'hbeef, 'hbef0}",
            "T|derived '{'hf00, 'hf01, 'hf02} '{'{'ha00, 'ha01, 'ha02}, '{'ha10, 'ha11, 'ha12}} '{'ha00, 'ha01, 'ha02} '{'hbeef, 'hbef0}",
            "T|scope '{'hf00, 'hf01, 'hf02} '{'ha10, 'ha11, 'ha12}",
            "T|bare '{'hf00, 'hf01, 'hf02} '{'{'ha00, 'ha01, 'ha02}, '{'ha10, 'ha11, 'ha12}} '{'ha10, 'ha11, 'ha12}",
            "T|this '{'hf00, 'hf01, 'hf02} '{'{'ha00, 'ha01, 'ha02}, '{'ha10, 'ha11, 'ha12}} '{'ha10, 'ha11, 'ha12}",
            "T|super '{'hf00, 'hf01, 'hf02} '{'ha00, 'ha01, 'ha02}",
            "T|local '{'h1, 'h2}",
            "T|other '{'h0, 'h1, 'h2}",
            "T|plain '{'h0, 'h1} '{'{'h0, 'h1}, '{'h10, 'h11}} '{'h10, 'h11} '{'h0, 'h1}",
        ]
    );
}

/// §10.9.1, §8.25: an assignment pattern fills a static array of a class, a row
/// of it or an unpacked struct in it, at the element type of the
/// specialization.
#[test]
fn assignment_pattern_on_a_static_array() {
    let src = r#"
typedef struct { int a; logic [7:0] b; } us_t;
class P #(int W = 8, type T = logic [7:0]);
  static logic [W-1:0] s [3]; static logic [W-1:0] d [3:1]; static logic [W-1:0] m [2][3];
  static T t [2]; static us_t u [2];
  function void bare(); s = '{3, 2, 1}; this.d = '{12'hc03, 12'hc02, 12'hc01}; endfunction
endclass
class E extends P #(12, logic [15:0]); endclass
class N; static logic [7:0] s [3]; endclass
module top;
  P g; P #(12, logic [15:0]) p; E e; N c;
  function automatic void show(string l);
    $display("T|%s %h %h %h | %h %h %h", l, p.s[0], p.s[1], p.s[2], p.d[3], p.d[2], p.d[1]);
  endfunction
  initial begin
    g = new; p = new; e = new; c = new; g.s = '{7, 8, 9}; p.d = '{0, 0, 0};
    p.s = '{3{12'hf07}}; show("repeat"); e.s = '{1: 12'h801, default: 12'h802}; show("default");
    P#(12, logic [15:0])::s = '{12'hd01, 12'hd02, 12'hd03}; show("scope");
    e.d = '{12'he03, 12'he02, 12'he01}; show("down"); e.bare(); show("bare");
    p.m = '{'{1, 2, 12'hf03}, '{3{12'hf04}}}; e.m[0] = '{12'hf05, 6, 7};
    $display("T|m %h %h %h %h", p.m[0][0], p.m[0][2], p.m[1][0], p.m[1][2]);
    p.t = '{20'habcde, 1}; $display("T|t %h %h", e.t[0], e.t[1]);
    p.u = '{'{1, 9'h1ff}, '{3, 4}}; e.u[1] = '{5, 6}; p.u[0].a = 7;
    $display("T|u %0d %h %0d %h", e.u[0].a, e.u[0].b, p.u[1].a, p.u[1].b);
    c.s = '{3{8'h07}}; $display("T|plain %h %h %h", c.s[0], c.s[1], N::s[2]);
    $display("T|other %h %h %h", g.s[0], g.s[1], g.s[2]);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|repeat f07 f07 f07 | 000 000 000",
            "T|default 802 801 802 | 000 000 000",
            "T|scope d01 d02 d03 | 000 000 000",
            "T|down d01 d02 d03 | e03 e02 e01",
            "T|bare 003 002 001 | c03 c02 c01",
            "T|m f05 007 f04 f04",
            "T|t bcde 0001",
            "T|u 7 ff 5 06",
            "T|plain 07 07 07",
            "T|other 07 08 09",
        ]
    );
}

/// §13.5, §8.25: a static array or a row of it is passed as an input, output,
/// inout or `ref` argument.
#[test]
fn static_array_as_an_argument() {
    let src = r#"
class P #(int W = 8); static logic [W-1:0] s [3]; static logic [W-1:0] m [2][3]; endclass
class E extends P #(12); endclass
module top;
  P g; P #(12) p; E e;
  function automatic int sum(logic [11:0] v [3]); return v[0] + 3 * v[1] + 5 * v[2]; endfunction
  function automatic int sum2(logic [11:0] v [2][3]); return v[0][1] + 3 * v[1][2]; endfunction
  function automatic void put(output logic [11:0] v [3]);
    foreach (v[i]) v[i] = 32'hffff_f800 + i;
  endfunction
  function automatic void inc(inout logic [11:0] v [3]); foreach (v[i]) v[i] += 12'h10; endfunction
  function automatic void refs(ref logic [11:0] v [3]);
    v[1] = 32'hffff_ff7f; $display("T|ref %h", p.s[1]); v[2][0] = 1;
  endfunction
  function automatic void put2(output logic [11:0] v [2][3]);
    foreach (v[i, j]) v[i][j] = 12'h900 + 16 * i + j;
  endfunction
  function automatic void show(string l); $display("T|%s %h %h %h", l, p.s[0], p.s[1], p.s[2]);
  endfunction
  initial begin
    g = new; p = new; e = new; g.s = '{7, 8, 9}; p.s[0] = 12'h801; p.s[1] = 2; p.s[2] = 3;
    $display("T|in %0d %0d %0d", sum(p.s), sum(e.s), sum(P#(12)::s));
    put(e.s); show("out"); inc(P#(12)::s); show("inout"); refs(p.s); show("ref");
    put2(e.m); $display("T|2d %h %h %0d", p.m[0][1], p.m[1][2], sum2(P#(12)::m));
    put(p.m[1]); $display("T|row %h %h %0d", e.m[0][2], e.m[1][2], sum(e.m[1]));
    $display("T|other %h %h %h", g.s[0], g.s[1], g.s[2]);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|in 2070 2070 2070",
            "T|out 800 801 802",
            "T|inout 810 811 812",
            "T|ref f7f",
            "T|ref 810 f7f 813",
            "T|2d 901 912 9271",
            "T|row 902 802 18445",
            "T|other 07 08 09",
        ]
    );
}

/// §7.4.2, §11.4.5, §8.25: `==` and `!=` compare the elements of whole static
/// arrays and rows.
#[test]
fn static_arrays_compare_by_element() {
    let src = r#"
class P #(int W = 8);
  static logic [W-1:0] s [3]; static logic [W-1:0] m [2][3];
  function bit same(logic [W-1:0] v [3]); return s == v && this.s == v && !(s != v); endfunction
endclass
class E extends P #(12); endclass
module top;
  P g; P #(12) p; E e; logic [11:0] a [3]; logic [11:0] b [2][3];
  initial begin
    g = new; p = new; e = new; foreach (g.s[i]) g.s[i] = 0; foreach (g.m[i, j]) g.m[i][j] = 0;
    foreach (a[i]) begin a[i] = 12'h800 + i; p.s[i] = a[i]; end
    foreach (b[i, j]) begin b[i][j] = 12'h800 + 3 * i + j; p.m[i][j] = b[i][j]; end
    $display("T|1d %b %b %b %b", p.s == a, e.s == p.s, P#(12)::s != a, e.same(a));
    $display("T|2d %b %b %b %b", p.m == b, e.m == p.m, P#(12)::m != b, p.m[1] == b[1]);
    p.s[2] = 5; p.m[1][2] = 5;
    $display("T|1d %b %b %b %b", p.s == a, e.s == p.s, P#(12)::s != a, e.same(a));
    $display("T|2d %b %b %b %b", p.m == b, e.m == p.m, P#(12)::m != b, p.m[1] == b[1]);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|1d 1 1 0 1",
            "T|2d 1 1 0 1",
            "T|1d 0 1 1 0",
            "T|2d 0 1 1 0",
        ]
    );
}

/// §8.15, §8.14, §8.9: `super.s` names the static array of the base class when
/// the class declares an `s` of its own.
#[test]
fn super_names_the_hidden_static_array() {
    let src = r#"
typedef logic [11:0] a3_t [3];
class P #(int W = 8); static logic [W-1:0] s [3]; static logic [W-1:0] m [2][3]; endclass
class L extends P #(12);
  static logic [15:0] s [3];
  function void bits(int v); super.s[1] = v; s[1] = 16'hffff; super.s[2][0] = 1; endfunction
  function void whole(a3_t v); s = '{1, 2, 3}; super.s = v; super.m[1] = v; endfunction
  function void pat(); super.s = '{3{12'hf07}}; s[0] = 0; endfunction
  function a3_t get(); return super.s; endfunction
endclass
module top;
  P #(12) p; L l; a3_t a;
  function automatic void show(string t);
    $display("T|%s %h %h %h | %h %h %h", t, p.s[0], p.s[1], p.s[2], l.s[0], l.s[1], l.s[2]);
  endfunction
  initial begin
    p = new; l = new; foreach (p.s[i]) begin p.s[i] = 0; l.s[i] = 0; end
    l.bits(234); show("bits"); a = '{12'h801, 12'h802, 12'h803}; l.whole(a); show("whole");
    $display("T|m %h", p.m[1][2]); l.pat(); show("pattern"); a = l.get();
    $display("T|get %h", a[2]);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|bits 000 0ea 001 | 0000 ffff 0000",
            "T|whole 801 802 803 | 0001 0002 0003",
            "T|m 803",
            "T|pattern f07 f07 f07 | 0000 0002 0003",
            "T|get f07",
        ]
    );
}

/// §7.6: a copy between arrays of classes pairs the elements from the left bound
/// of each, whatever the ranges and their directions.
#[test]
fn class_array_copy_pairs_elements_from_the_left() {
    let src = r#"
class C;
  logic [7:0] up [3]; logic [7:0] down [3:1]; logic [7:0] one [1:3];
  static logic [7:0] s_up [3]; static logic [7:0] s_down [3:1]; static logic [7:0] s_one [1:3];
endclass
module top;
  C a, b; logic [7:0] m [2:0];
  function automatic void show(string l, logic [7:0] v [3]);
    $display("T|%s %h %h %h", l, v[0], v[1], v[2]);
  endfunction
  initial begin
    a = new; b = new; foreach (a.up[i]) begin a.up[i] = i + 1; a.down[3 - i] = i + 17; end
    b.up = a.down; show("prop", b.up);
    b.down = a.up; $display("T|down %h %h", b.down[3], b.down[1]);
    b.one = a.down; $display("T|one %h %h", b.one[1], b.one[3]);
    C::s_up = a.down; show("static", b.s_up); a.s_down = C::s_up;
    $display("T|down %h %h", C::s_down[3], C::s_down[1]); C::s_one = a.s_down;
    $display("T|one %h %h", b.s_one[1], b.s_one[3]); m = a.s_down; show("module", m);
    b.up = C::s_one; show("prop", b.up); a.s_down = '{5, 6, 7}; show("pattern", C::s_down);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|prop 11 12 13",
            "T|down 01 03",
            "T|one 11 13",
            "T|static 11 12 13",
            "T|down 11 13",
            "T|one 11 13",
            "T|module 11 12 13",
            "T|prop 11 12 13",
            "T|pattern 05 06 07",
        ]
    );
}

/// §10.7, §8.25: an element of `static T t [N]` has the width and sign of the
/// type the specialization binds, for an element, whole-array or pattern store.
#[test]
fn static_array_element_takes_its_type_parameter() {
    let src = r#"
class P #(type T = int, int W = 8);
  static T t [3]; static logic signed [W-1:0] s [3]; static T m [2][2];
  function void put(T v [3]); t = v; endfunction
endclass
class E extends P #(byte, 4); endclass
module top;
  P g; P #(byte, 4) p; E e; byte b [3]; logic signed [3:0] n [3];
  initial begin
    g = new; p = new; e = new;
    g.t[1] = 300; g.t[0] = -1; p.t[1] = 300; e.t[2] = 200; p.m[1][1] = 511;
    $display("T|elem %0d %0d %0d %0d %0d", g.t[0], g.t[1], p.t[1], p.t[2], e.m[1][1]);
    b = '{100, -2, 3}; p.t = b; e.t[0] += 100;
    $display("T|whole %0d %0d %0d", e.t[0], e.t[1], p.t[1] + 1);
    p.t = '{300, 511, 7}; $display("T|pattern %0d %0d %0d", e.t[0], e.t[1], g.t[1]);
    n = '{7, -8, 1}; p.s = n; $display("T|signed %0d %0d %0d", e.s[0], e.s[1], p.s[1] < 0);
    e.put(b); $display("T|method %0d %0d", p.t[0], p.t[1]);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|elem -1 300 44 -56 -1",
            "T|whole -56 -2 -1",
            "T|pattern 44 -1 300",
            "T|signed 7 -8 1",
            "T|method 100 -2",
        ]
    );
}

/// §7.4.6, §6.8: a row store at an invalid index writes nothing, and a copy
/// keeps x and z bits and unwritten elements. The reference simulator is two-state, so
/// the values are the standard's.
#[test]
fn static_array_with_unknown_bits_and_invalid_rows() {
    let src = r#"
class P #(int W = 8);
  static logic [W-1:0] s [3]; static logic [W-1:0] m [2][3]; logic [W-1:0] i [2][3];
endclass
module top;
  P #(12) p; logic [11:0] r [3]; logic [11:0] a [2][3]; int k; logic [1:0] x;
  initial begin
    p = new; r = '{1, 2, 3}; foreach (p.m[i, j]) begin p.m[i][j] = 0; p.i[i][j] = 0; end
    k = 2; p.m[k] = r; p.m[-1] = '{1, 2, 3}; p.m[x] = '{1, 2, 3}; p.i[x] = '{1, 2, 3};
    p.m[x] = r; $display("T|write %p %p", p.m, p.i);
    p.s[1] = 9; r = p.s; $display("T|unwritten %h %h %h %p", r[0], r[1], r[2], p.s);
    r[0] = 12'b1x0z_1111_0000; p.s = r; $display("T|xz %b %b", p.s[0], P#(12)::s[2]);
    $display("T|eq %b %b %b", p.s == r, p.s === r, P#(12)::s !== r);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|write '{'{'h0, 'h0, 'h0}, '{'h0, 'h0, 'h0}} '{'{'h0, 'h0, 'h0}, '{'h0, 'h0, 'h0}}",
            "T|unwritten xxx 009 xxx '{'hXXX, 'h9, 'hXXX}",
            "T|xz 1x0z11110000 xxxxxxxxxxxx",
            "T|eq x 1 0",
        ]
    );
}

/// §7.6, §13.5, §8.23, §8.25: `P#(..)::s`, `Cls::s` and a typedef scope pass a
/// static array or queue to a dynamic array or queue formal, from the left
/// bound. The reference simulator doesn't build this, so the values are the standard's.
#[test]
fn static_array_as_a_dynamic_or_queue_argument() {
    let src = r#"
class P #(int W = 8);
  static logic [W-1:0] s [3]; static logic [W-1:0] d [3:1]; static logic [W-1:0] q [$];
endclass
class N; static logic [11:0] s [3]; endclass
module top;
  typedef P #(12) alias_t;
  P #(12) p; N n;
  function automatic int dyn(logic [11:0] v []);
    dyn = v.size(); foreach (v[i]) dyn = dyn * 10 + v[i];
  endfunction
  function automatic int queue(logic [11:0] v [$]);
    queue = v.size(); foreach (v[i]) queue = queue * 10 + v[i];
  endfunction
  function automatic void push(ref logic [11:0] v [$]); v.push_back(9); endfunction
  initial begin
    p = new; n = new; p.q = {12'h5, 12'h6};
    foreach (p.s[i]) begin p.s[i] = i + 1; p.d[i + 1] = i + 1; n.s[i] = i + 4; end
    $display("T|handle %0d %0d %0d %0d", dyn(p.s), queue(p.s), dyn(p.d), dyn(n.s));
    $display("T|scope %0d %0d %0d", dyn(P#(12)::s), queue(P#(12)::d), queue(N::s));
    $display("T|typedef %0d %0d", dyn(alias_t::s), queue(alias_t::d));
    push(P#(12)::q); $display("T|queue %0d %0d", queue(P#(12)::q), queue(alias_t::q));
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|handle 3123 3123 3321 3456",
            "T|scope 3123 3321 3456",
            "T|typedef 3123 3321",
            "T|queue 3569 3569",
        ]
    );
}

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A compiled method body and the interpreter store the same bits.
#[test]
fn compiled_methods_agree_with_the_interpreter() {
    let src = r#"
class C; logic [7:0] f [4]; logic [7:0] q [$]; logic [7:0] a [int]; logic [7:0] v; logic [7:0] g [2][2];
  function new(); foreach (f[i]) f[i] = 0; q = {8'h0, 8'h0}; foreach (g[i, j]) g[i][j] = 0; endfunction
  function void bits(int r); this.f[r][2] = 1; f[r][3] = 1; this.q[r][r] = 1; this.a[r][0] = 1; this.g[r][0][7] = 1; endfunction
  function void cat(int r); {this.f[0], f[2], v} = 24'h123456; {q[0], this.g[r][1]} = 16'h789a; endfunction
endclass
module top;
  C c;
  initial begin
    c = new; c.a[1] = 0;
    for (int k = 0; k < 1500; k++) begin c.f[1] = 0; c.bits(1); c.cat(1); end
    $display("T|%h %h %h %h %h", c.f[0], c.f[1], c.f[2], c.q[0], c.q[1]);
    $display("T|%h %h %h %h", c.a[1], c.v, c.g[1][0], c.g[1][1]);
  end
endmodule
"#;
    let dir = Dir(std::env::temp_dir().join(format!("xezim-class-elem-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let file = dir.0.join("design.sv");
    std::fs::write(&file, src).unwrap();
    for (key, value) in [
        ("XEZIM_COMPILE_METHODS", "0"),
        ("XEZIM_COMPILE_METHODS", "1"),
        ("XEZIM_JIT", "1"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .env(key, value)
            .env("XEZIM_JIT_EAGER", "1")
            .env("XEZIM_FALLBACK_SITES", "1")
            .args(["--simulate", "--no-cache", "-s", "top"])
            .arg(&file)
            .output()
            .expect("run xezim");
        let log = format!(
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let got: Vec<&str> = log.lines().filter(|l| l.starts_with("T|")).collect();
        assert_eq!(
            got,
            ["T|12 0c 34 78 02", "T|01 56 80 9a"],
            "{key}={value}:\n{log}"
        );
        assert_eq!(
            log.contains("runs-compiled scope=C.bits"),
            (key, value) != ("XEZIM_COMPILE_METHODS", "0"),
            "{key}={value}:\n{log}"
        );
    }
}

/// §7.4.5, §7.6, §8.9, §10.9.1, §13.5: a static array with a descending second
/// or later dimension pairs every dimension from its left bound in a pattern, a
/// copy either way, a row copy and an argument, before any object exists too.
#[test]
fn a_static_array_pairs_every_dimension_from_its_left_bound() {
    let src = r#"
class S;
  static int n [2][1:0]; static int d [1:0][2:0]; static int c [2][2][1:0];
  int in [2][1:0]; int id [1:0][2:0]; int ic [2][2][1:0];
endclass
module top;
  int mn [2][1:0]; int md [1:0][2:0]; int mc [2][2][1:0]; int up [2][2]; S s;
  function automatic void on(output int x [2][1:0]); x = '{'{1, 2}, '{3, 4}}; endfunction
  function automatic void od(output int x [1:0][2:0]); x = '{'{1, 2, 3}, '{4, 5, 6}}; endfunction
  function automatic void oc(output int x [2][2][1:0]);
    x = '{'{'{1, 2}, '{3, 4}}, '{'{5, 6}, '{7, 8}}};
  endfunction
  function automatic int vn(int x [2][1:0]);
    return x[0][1] * 1000 + x[0][0] * 100 + x[1][1] * 10 + x[1][0];
  endfunction
  function automatic void pn(string t, int x [2][1:0]);
    $display("T|%s %0d %0d %0d %0d", t, x[0][1], x[0][0], x[1][1], x[1][0]);
  endfunction
  function automatic void pd(string t, int x [1:0][2:0]);
    $display("T|%s %0d %0d %0d %0d %0d %0d", t, x[1][2], x[1][1], x[1][0], x[0][2], x[0][1], x[0][0]);
  endfunction
  function automatic void pc(string t, int x [2][2][1:0]);
    $display("T|%s %0d %0d %0d %0d %0d %0d %0d %0d", t, x[0][0][1], x[0][0][0], x[0][1][1],
             x[0][1][0], x[1][0][1], x[1][0][0], x[1][1][1], x[1][1][0]);
  endfunction
  initial begin
    // With no object of the class yet.
    S::n = '{'{1, 2}, '{3, 4}}; S::d = '{'{1, 2, 3}, '{4, 5, 6}};
    S::c = '{'{'{1, 2}, '{3, 4}}, '{'{5, 6}, '{7, 8}}};
    $display("T|pat %0d %0d %0d %0d | %0d %0d | %0d %0d", S::n[0][1], S::n[0][0], S::n[1][1],
             S::n[1][0], S::d[1][2], S::d[0][0], S::c[0][0][1], S::c[1][1][0]);
    mn = S::n; md = S::d; mc = S::c; pn("out", mn); pd("out", md); pc("out", mc);
    foreach (mn[i, j]) mn[i][j] = i * 10 + j;
    foreach (md[i, j]) md[i][j] = i * 10 + j;
    foreach (mc[i, j, k]) mc[i][j][k] = i * 100 + j * 10 + k;
    S::n = mn; S::d = md; S::c = mc;
    $display("T|in %0d %0d | %0d %0d | %0d %0d", S::n[0][1], S::n[1][0], S::d[1][2], S::d[0][1],
             S::c[0][1][0], S::c[1][0][1]);
    s = new; s.in = S::n; s.id = S::d; s.ic = S::c; pn("prop", s.in); pd("prop", s.id); pc("prop", s.ic);
    s.in[0][1] = 7; s.id[1][2] = 8; s.ic[1][1][0] = 9; S::n = s.in; S::d = s.id; S::c = s.ic;
    pn("back", S::n); pd("back", S::d); pc("back", S::c);
    S::n[1] = '{5, 6}; S::d[1] = S::d[0]; S::c[0] = S::n; S::c[1][1] = '{3, 4}; s.in[0] = S::c[1][1];
    pn("row", S::n); pd("row", S::d); pc("row", S::c); pn("row", s.in);
    up = S::n; $display("T|up %0d %0d %0d %0d %0d", up[0][0], up[0][1], up[1][0], up[1][1], vn(S::n));
    on(S::n); od(S::d); oc(S::c); pn("arg", S::n); pd("arg", S::d); pc("arg", S::c);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|pat 1 2 3 4 | 1 6 | 1 8",
            "T|out 1 2 3 4",
            "T|out 1 2 3 4 5 6",
            "T|out 1 2 3 4 5 6 7 8",
            "T|in 1 10 | 12 1 | 10 101",
            "T|prop 1 0 11 10",
            "T|prop 12 11 10 2 1 0",
            "T|prop 1 0 11 10 101 100 111 110",
            "T|back 7 0 11 10",
            "T|back 8 11 10 2 1 0",
            "T|back 1 0 11 10 101 100 111 9",
            "T|row 7 0 5 6",
            "T|row 2 1 0 2 1 0",
            "T|row 7 0 5 6 101 100 3 4",
            "T|row 3 4 11 10",
            "T|up 7 0 5 6 7056",
            "T|arg 1 2 3 4",
            "T|arg 1 2 3 4 5 6",
            "T|arg 1 2 3 4 5 6 7 8",
        ]
    );
}

/// §6.18, §7.4.5, §8.25: so do bounds that a parameter, a constant of the
/// module, a specialization or a typedef gives.
#[test]
fn a_static_array_keeps_the_bounds_of_its_declaration() {
    let src = r#"
package pk;
  typedef int row_t [1:0];
  class K; static row_t t [2]; static int n [2][1:0]; endclass
endpackage
class P #(int N = 2);
  static logic [N:0] n [2][N-1:0]; static int m [N:1][0:N-1][N-1:0];
  function void fill(); n = '{'{default: 1}, '{default: 2}}; n[1] = n[0]; n[0][N-1] = 7; endfunction
endclass
module top;
  localparam int H = 3;
  class C; static int h [2][H:1]; static int k [H-1:0][2]; endclass
  int a [2][1:0]; int h [2][3:1]; int k [2:0][2]; logic [2:0] p2 [2][1:0]; logic [3:0] p3 [2][2:0];
  int m2 [2:1][0:1][1:0]; int m3 [3:1][0:2][2:0]; P #(3) p;
  initial begin
    foreach (a[i, j]) a[i][j] = i * 10 + j;
    foreach (h[i, j]) h[i][j] = i * 10 + j;
    foreach (k[i, j]) k[i][j] = i * 10 + j;
    foreach (p2[i, j]) p2[i][j] = i * 2 + j;
    foreach (p3[i, j]) p3[i][j] = i * 3 + j;
    foreach (m2[i, j, l]) m2[i][j][l] = i * 100 + j * 10 + l;
    foreach (m3[i, j, l]) m3[i][j][l] = i * 100 + j * 10 + l;
    pk::K::t = a; pk::K::n = a; C::h = h; C::k = k;
    P#(2)::n = p2; P#(3)::n = p3; P#()::m = m2; P#(3)::m = m3;
    $display("T|pkg %0d %0d %0d %0d", pk::K::t[0][1], pk::K::t[1][0], pk::K::n[0][1], pk::K::n[1][0]);
    $display("T|const %0d %0d %0d %0d", C::h[0][3], C::h[1][1], C::k[2][0], C::k[0][1]);
    $display("T|param %0d %0d %0d %0d", P#(2)::n[0][1], P#(2)::n[1][0], P#(3)::n[0][2], P#(3)::n[1][0]);
    $display("T|nd %0d %0d %0d", P#()::m[2][0][1], P#()::m[1][1][0], P#()::m[2][1][1]);
    $display("T|nd %0d %0d %0d", P#(3)::m[3][0][2], P#(3)::m[1][2][0], P#(3)::m[2][1][1]);
    P#(3)::n[1] = '{1, 2, 3}; P#(3)::n[0] = P#(3)::n[1]; p3 = P#(3)::n;
    $display("T|row %0d %0d %0d %0d", p3[0][2], p3[0][0], p3[1][2], p3[1][0]);
    p = new; p.fill();
    $display("T|this %0d %0d %0d %0d", P#(3)::n[0][2], P#(3)::n[0][0], P#(3)::n[1][2], P#(2)::n[0][0]);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|pkg 1 10 1 10",
            "T|const 3 11 20 1",
            "T|param 1 2 2 3",
            "T|nd 201 110 211",
            "T|nd 302 120 211",
            "T|row 1 3 1 3",
            "T|this 7 1 1 0",
        ]
    );
}

/// §12.7.3, §20.7: `foreach` visits a descending static array from its left
/// bound, and `$left` and `$right` give the declared ones.
#[test]
fn a_descending_static_array_is_visited_from_its_left_bound() {
    let src = r#"
class P #(int N = 2); static int s [N:1]; static int n [2][N:0]; endclass
class Q; static int s [2:0]; static int n [1:0][3:2]; static int u [0:2]; endclass
module top;
  P #(3) p; string t;
  initial begin
    foreach (Q::s[i]) Q::s[i] = i + 1;
    foreach (Q::n[i, j]) Q::n[i][j] = i * 10 + j;
    t = ""; foreach (Q::s[i]) t = {t, $sformatf(" %0d", i)}; $display("T|s%s", t);
    t = ""; foreach (Q::n[i, j]) t = {t, $sformatf(" %0d%0d", i, j)}; $display("T|n%s", t);
    t = ""; foreach (Q::u[i]) t = {t, $sformatf(" %0d", i)}; $display("T|u%s", t);
    $display("T|q %0d %0d %0d %0d", $left(Q::s), $right(Q::s), $left(Q::u), $increment(Q::s));
    $display("T|qn %0d %0d %0d %0d", $left(Q::n, 1), $right(Q::n, 1), $left(Q::n, 2), $right(Q::n, 2));
    p = new;
    t = ""; foreach (p.s[i]) t = {t, $sformatf(" %0d", i)}; $display("T|ps%s", t);
    t = ""; foreach (p.n[i, j]) t = {t, $sformatf(" %0d%0d", i, j)}; $display("T|pn%s", t);
    $display("T|p %0d %0d %0d %0d", $left(P#(3)::s), $right(P#(3)::s), $left(P#(2)::s), $right(P#(2)::s));
    $display("T|p2 %0d %0d %0d %0d", $left(P#(3)::n, 2), $right(P#(3)::n, 2), $left(P#(2)::n, 2), $size(P#(2)::n, 2));
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|s 2 1 0",
            "T|n 13 12 03 02",
            "T|u 0 1 2",
            "T|q 2 0 0 1",
            "T|qn 1 0 3 2",
            "T|ps 3 2 1",
            "T|pn 03 02 01 00 13 12 11 10",
            "T|p 3 1 2 1",
            "T|p2 3 0 2 3",
        ]
    );
}

/// §6.18, §8.4, §8.25: a store through a module-level handle whose type is a
/// typedef reaches the property, not a module variable of the same name.
#[test]
fn a_typedef_handle_reaches_the_property_and_not_a_module_array() {
    let src = r#"
package pk; class R; static int s [3]; int i [3]; endclass typedef R R_t; endpackage
class P #(int W = 8); static logic [W-1:0] s [3]; logic [W-1:0] i [3]; static int n [2][2]; int v; endclass
class Q; static int s [3]; int i [3]; logic [7:0] pv; int q [$]; endclass
class E extends Q; endclass
module top;
  int s [3]; int i [3]; int n [2][2]; int v; logic [7:0] pv; int q [$];
  typedef P #(12) P12; typedef P12 PA; typedef Q QT; typedef pk::R_t RT; typedef E ET;
  P12 pa; PA pb; QT qt; RT r; pk::R_t r2; ET e; P #(12) d;
  function automatic void bump(ref int x); x += 100; endfunction
  task show(string t);
    $display("T|%s %h %h %h %h | %0d %0d %0d | %0d %0d %0d", t, d.s[0], d.s[1], d.s[2], P#()::s[1],
             Q::s[0], Q::s[1], Q::s[2], qt.i[0], qt.i[1], qt.i[2]);
    $display("T|mod %0d%0d%0d %0d%0d%0d %0d%0d%0d%0d %0d %h %0d", s[0], s[1], s[2], i[0], i[1], i[2],
             n[0][0], n[0][1], n[1][0], n[1][1], v, pv, q.size());
  endtask
  initial begin
    P#()::s[1] = 8'h44; pa = new; pb = pa; d = pa; qt = new; r = new; r2 = new; e = new;
    s = '{1, 2, 3}; i = '{4, 5, 6}; n = '{'{1, 2}, '{3, 4}}; v = 7; pv = 8'h55; q = {1, 2};
    pa.s = '{12'h1, 12'h2, 12'h3}; pa.i = '{12'h4, 12'h5, 12'h6}; pb.n = '{'{5, 6}, '{7, 8}};
    qt.s = '{4, 5, 6}; qt.i = '{7, 8, 9}; qt.pv = 0; pa.v = 1; show("init");
    pa.s[1] = 12'h122; pa.i[1] = 12'h123; qt.s[1] = 23; qt.i[1] = 24; pb.n[1][0] = 25; pa.v = 26;
    show("elem"); $display("T|hnd %h %0d %0d", pa.i[1], d.n[1][0], d.v);
    pa.s[1]++; pb.s[2] += 5; qt.s[0]--; qt.i[2] *= 2; show("op");
    {pa.s[0], pa.i[0]} = 24'habc123; {qt.s[2], qt.i[0]} = {32'd30, 32'd31}; show("cat");
    pa.s[1][11:4] = 8'hff; pa.i[1][0] = 0; qt.s[0][3] = 1; qt.pv[3] = 1; qt.pv[1:0] = 3; show("sel");
    $display("T|sel %h %h %h", pa.i[0], pa.i[1], qt.pv);
    foreach (qt.i[k]) begin qt.i[k] = k * 7; pa.s[k] = k * 8; end show("loop");
    void'($sscanf("55 66", "%d %d", qt.i[1], qt.s[1])); bump(qt.i[2]); qt.q.push_back(4); show("args");
    pa.s[1] <= 12'h77; pa.i[1] <= 12'h78; qt.s[2] <= 79; qt.i[0] <= 80; pa.v <= 81; #1 show("nba"); $display("T|nba %h %0d", pa.i[1], pa.v);
    r.s[1] = 31; r2.s[2] = 32; r.i[0] = 33; r2.i[0] = 34; e.s[0] = 35; e.i[1] = 36; show("other");
    $display("T|other %0d %0d %0d %0d %0d %0d %0d", pk::R::s[1], pk::R::s[2], r.i[0], r2.i[0], Q::s[0],
             e.i[1], qt.q[0]);
    s = qt.s; i = qt.i; $display("T|copy %0d %0d %0d %0d", s[0], s[1], i[1], i[2]);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|init 001 002 003 44 | 4 5 6 | 7 8 9",
            "T|mod 123 456 1234 7 55 2",
            "T|elem 001 122 003 44 | 4 23 6 | 7 24 9",
            "T|mod 123 456 1234 7 55 2",
            "T|hnd 123 25 26",
            "T|op 001 123 008 44 | 3 23 6 | 7 24 18",
            "T|mod 123 456 1234 7 55 2",
            "T|cat abc 123 008 44 | 3 23 30 | 31 24 18",
            "T|mod 123 456 1234 7 55 2",
            "T|sel abc ff3 008 44 | 11 23 30 | 31 24 18",
            "T|mod 123 456 1234 7 55 2",
            "T|sel 123 122 0b",
            "T|loop 000 008 010 44 | 11 23 30 | 0 7 14",
            "T|mod 123 456 1234 7 55 2",
            "T|args 000 008 010 44 | 11 66 30 | 0 55 114",
            "T|mod 123 456 1234 7 55 2",
            "T|nba 000 077 010 44 | 11 66 79 | 80 55 114",
            "T|mod 123 456 1234 7 55 2",
            "T|nba 078 81",
            "T|other 000 077 010 44 | 35 66 79 | 80 55 114",
            "T|mod 123 456 1234 7 55 2",
            "T|other 31 32 33 34 35 36 4",
            "T|copy 35 66 55 114",
        ]
    );
}

/// §6.18, §8.9, §8.23, §10.4.2: so does one through the typedef itself
/// (`T::s[1]`), with or without parameters, and one through a null handle.
#[test]
fn a_typedef_scope_reaches_the_static_array_and_not_a_module_array() {
    let src = r#"
class P #(int W = 8); static logic [W-1:0] s [3]; static int n [2][2]; endclass
class Q; static int s [3]; static int n [2][2]; int u; endclass
module top;
  typedef P #() PD; typedef PD PE; typedef Q QT; typedef QT QU; typedef P #(12) P12;
  int s [3]; int n [2][2]; int m [2][2]; logic [7:0] b [3]; int i; QT nq; P12 np;
  initial begin
    s = '{1, 2, 3}; n = '{'{1, 2}, '{3, 4}};
    PD::s = '{8'd31, 8'd32, 8'd33}; b = PE::s; $display("T|whole %0d %0d", b[1], P#(8)::s[2]);
    PD::s[1] = 21; PE::s[0] = 22; PD::n[1][0] = 25; QT::s[1] = 23; QU::s[2] = 24; QT::n[0][1] = 26;
    $display("T|elem %0d %0d %0d %0d %0d %0d", P#(8)::s[1], P#()::s[0], P#(8)::n[1][0], Q::s[1], Q::s[2], Q::n[0][1]);
    $display("T|read %0d %0d %0d %0d %0d %0d", PD::s[1], PE::s[0], PD::n[1][0], QT::s[1], QU::s[2], QT::n[0][1]);
    QT::n = n; m = QU::n; QU::n[1] = '{41, 42}; $display("T|2-d %0d %0d %0d", m[1][0], Q::n[0][1], QT::n[1][1]);
    P12::s = '{12'h1, 12'h2, 12'h3}; P12::s[1][11:8] = 3; QT::s[0] = 0; QT::s[0][4:1] = 5; QT::s[0]++;
    {PD::s[1], QT::s[2]} = {8'd61, 32'd62}; $display("T|bits %h %0d %0d %0d", P#(12)::s[1], Q::s[0], P#(8)::s[1], Q::s[2]);
    i = 1; QT::s[i] <= 81; PD::s[i] <= 82; P12::s[i][7:4] <= 5; P12::n[1][i] <= 83; i = 2; #1;
    $display("T|nba %0d %0d %h %0d", Q::s[1], P#(8)::s[1], P#(12)::s[1], P#(12)::n[1][1]);
    nq.s[1] = 51; np.s[1] = 12'h53; nq.n[1][0] = 54; $display("T|null %0d %h %0d %0d", Q::s[1], P#(12)::s[1], Q::n[1][0], nq.s[1]);
    $display("T|mod %0d %0d %0d %0d %0d", s[0], s[1], s[2], n[1][0], n[1][1]);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|whole 32 33",
            "T|elem 21 22 25 23 24 26",
            "T|read 21 22 25 23 24 26",
            "T|2-d 3 2 42",
            "T|bits 302 11 61 62",
            "T|nba 81 82 352 83",
            "T|null 51 053 54 51",
            "T|mod 1 2 3 3 4",
        ]
    );
}

/// §10.9.1, §13.5.2: a row pattern through a `ref` formal reaches a class array,
/// static or not. The swap reads both elements before it writes (§10.9).
#[test]
fn a_row_pattern_through_a_ref_formal_reaches_a_class_array() {
    let src = r#"
class P #(int W = 8); static int n [2][2]; int in [2][2]; static logic [W-1:0] b [2][2]; endclass
class Q; static int n [2][2]; static int c [2][2][2]; int d [1:0][2:0];
  static function void st(ref int x [2][2]); x[0] = '{31, 32}; endfunction
  function void both(); st(n); endfunction
endclass
module top;
  int m [2][2]; int m3 [2][2][2]; int md [1:0][2:0]; P #(12) p; Q q;
  function automatic void row(ref int x [2][2]); x[1] = '{41, 42}; endfunction
  function automatic void swap(ref int x [2][2]); int i; i = 1; x[i] = '{x[i][1], x[i][0]}; endfunction
  function automatic void key(ref int x [2][2]); x[1] = '{1: 7, 0: 8}; x[0] = '{default: 9}; endfunction
  function automatic void cat(ref int x [2][2]); int a; a = 3; x[0] = {a, 4}; endfunction
  function automatic void copy(ref int x [2][2]); int r [2]; r = '{71, 72}; x[1] = r; x[0] = x[1]; endfunction
  function automatic void cube(ref int x [2][2][2]); x[1] = '{'{1, 2}, '{3, 4}}; x[0][1] = '{5, 6}; endfunction
  function automatic void desc(ref int x [1:0][2:0]); x[1] = '{1, 2, 3}; endfunction
  function automatic void wide(ref logic [11:0] x [2][2]); x[1] = '{12'habc, 13'h1fff}; endfunction
  task automatic late(ref int x [2][2]); #1 x[1] = '{51, 52}; #1; endtask
  task show(string t);
    $display("T|%s %0d %0d %0d %0d | %0d %0d %0d %0d | %0d %0d %0d %0d | %0d %0d %0d %0d", t, m[0][0], m[0][1],
             m[1][0], m[1][1], p.n[0][0], p.n[0][1], p.n[1][0], p.n[1][1], p.in[0][0], p.in[0][1],
             p.in[1][0], p.in[1][1], Q::n[0][0], Q::n[0][1], Q::n[1][0], Q::n[1][1]);
  endtask
  initial begin
    p = new; q = new; m = '{'{1, 2}, '{3, 4}}; p.n = m; p.in = m; Q::n = m;
    row(m); row(p.n); row(p.in); row(q.n); show("row");
    key(m); key(p.n); key(p.in); key(Q::n); show("key");
    cat(m); cat(p.n); cat(p.in); cat(q.n); show("cat");
    copy(m); copy(p.n); copy(p.in); copy(q.n); show("copy");
    late(m); late(p.n); late(p.in); late(q.n); show("late");
    q.both(); show("method");
    cube(m3); cube(Q::c); $display("T|cube %0d %0d %0d | %0d %0d %0d", m3[1][0][1], m3[1][1][0], m3[0][1][1],
                                   Q::c[1][0][1], Q::c[1][1][0], Q::c[0][1][1]);
    desc(md); desc(q.d); $display("T|desc %0d %0d %0d %0d", md[1][2], md[1][0], q.d[1][2], q.d[1][0]);
    wide(p.b); $display("T|wide %h %h", p.b[1][0], p.b[1][1]);
    swap(m); swap(p.n); swap(p.in); swap(q.n); show("swap");
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|row 1 2 41 42 | 1 2 41 42 | 1 2 41 42 | 1 2 41 42",
            "T|key 9 9 8 7 | 9 9 8 7 | 9 9 8 7 | 9 9 8 7",
            "T|cat 3 4 8 7 | 3 4 8 7 | 3 4 8 7 | 3 4 8 7",
            "T|copy 71 72 71 72 | 71 72 71 72 | 71 72 71 72 | 71 72 71 72",
            "T|late 71 72 51 52 | 71 72 51 52 | 71 72 51 52 | 71 72 51 52",
            "T|method 71 72 51 52 | 71 72 51 52 | 71 72 51 52 | 31 32 51 52",
            "T|cube 2 3 6 | 2 3 6",
            "T|desc 1 3 1 3",
            "T|wide abc fff",
            "T|swap 71 72 52 51 | 71 72 52 51 | 71 72 52 51 | 31 32 52 51",
        ]
    );
}

/// §7.4.5, §7.6: a row two selects deep, of a class or a module array, copies to
/// and from a class array.
#[test]
fn a_row_of_a_three_dimensional_array_reaches_a_class_array() {
    let src = r#"
class S; static int c [2][2][2]; static int n [2][2]; int in [2][2]; int ic [2][2][1:0];
  function void f(); int l [2][2][2]; int r [2]; l = c; in[0] = l[1][0]; r = ic[0][1]; in[1] = r; n[0] = c[0][1]; endfunction
endclass
module top;
  S s; int m [2][2]; int m3 [2][2][2]; int r [2]; int i;
  function automatic void set(output int x [2]); x = '{91, 92}; endfunction
  initial begin
    s = new; i = 1;
    foreach (m3[i, j, k]) begin
      m3[i][j][k] = i * 4 + j * 2 + k; S::c[i][j][k] = i * 4 + j * 2 + k + 10; s.ic[i][j][k] = i * 4 + j * 2 + k + 20;
    end
    s.in[0] = m3[1][0]; s.in[1] = S::c[1][1]; S::n[0] = s.ic[i][0]; S::n[1] = m3[0][i];
    $display("T|2-d %0d %0d %0d %0d | %0d %0d %0d %0d", s.in[0][0], s.in[0][1], s.in[1][0], s.in[1][1],
             S::n[0][0], S::n[0][1], S::n[1][0], S::n[1][1]);
    m[0] = S::c[0][1]; m[1] = s.ic[1][1]; r = m3[1][1]; $display("T|mod %0d %0d %0d %0d %0d", m[0][0], m[0][1], m[1][0], m[1][1], r[1]);
    S::c[0][0] = m3[1][1]; s.ic[1][0] = S::c[1][0]; m3[0][0] = s.ic[1][1]; S::c[1][1] = r; m3[0][1] = m[0];
    $display("T|3-d %0d %0d %0d %0d %0d %0d %0d %0d", S::c[0][0][0], S::c[0][0][1], s.ic[1][0][1], s.ic[1][0][0],
             m3[0][0][0], m3[0][0][1], S::c[1][1][0], m3[0][1][1]);
    s.f(); $display("T|this %0d %0d %0d %0d %0d", s.in[0][0], s.in[0][1], s.in[1][0], s.in[1][1], S::n[0][1]);
    set(S::c[1][0]); set(s.ic[0][0]); set(m3[1][0]);
    $display("T|arg %0d %0d %0d %0d", S::c[1][0][0], s.ic[0][0][1], s.ic[0][0][0], m3[1][0][1]);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|2-d 4 5 16 17 | 25 24 2 3",
            "T|mod 12 13 27 26 7",
            "T|3-d 6 7 14 15 27 26 6 13",
            "T|this 14 15 23 22 13",
            "T|arg 91 91 92 92",
        ]
    );
}

/// §7.6, §8.9: a whole static array needs no object of its class.
#[test]
fn a_whole_static_array_copies_with_no_object() {
    let src = r#"
class S; static int s [3]; static int n [2][2]; static logic [7:0] b [1:0]; endclass
module top;
  int a [3]; int m [2][2]; logic [7:0] c [1:0];
  function automatic void set(output int x [3]); x = '{7, 8, 9}; endfunction
  initial begin
    a = '{1, 2, 3}; m = '{'{1, 2}, '{3, 4}}; c = '{8'd5, 8'd6};
    S::s = a; S::n = m; S::b = c; $display("T|%0d %0d %0d %0d", S::s[1], S::n[1][0], S::b[1], S::b[0]);
    S::s = '{4, 5, 6}; S::n[0] = '{8, 9}; a = S::s; m = S::n; c = S::b;
    $display("T|%0d %0d %0d %0d %0d", a[1], m[0][1], m[1][1], c[1], S::s[2]);
    set(S::s); $display("T|%0d %0d %b", S::s[0], S::s[2], S::s == a); $finish;
  end
endmodule
"#;
    assert_eq!(t_lines(src), ["T|2 3 5 6", "T|5 9 4 5 6", "T|7 9 0"]);
}

/// §7.4.5, §8.9, §8.25, §10.9.1: the initial value of a class array pairs every
/// dimension from its left bound, as a copy or an argument then reads it, and
/// an element of a static one keeps its declared sign (§10.7).
#[test]
fn the_initial_value_of_an_array_starts_at_its_left_bound() {
    let src = r#"
package pk; class K; static int n [2][1:0] = '{'{1, 2}, '{3, 4}}; endclass endpackage
class S;
  static int n [2][1:0] = '{'{1, 2}, '{3, 4}}; static int k [1:0][2] = '{'{1, 2}, '{3, 4}};
  static int d [1:0][1:0] = '{'{1, 2}, '{3, 4}};
  static int c [2][2][1:0] = '{'{'{1, 2}, '{3, 4}}, '{'{5, 6}, '{7, 8}}};
  int i [2][1:0] = '{'{1, 2}, '{3, 4}}; int l [2][1:0];
  int o [3:1] = '{1, 2, 3}; static logic [7:0] u [1:0][2] = '{'{200, 201}, '{202, 203}}; static byte v [2][1:0] = '{'{200, 1}, '{2, 3}};
  static function int rd(); return n[0][1] * 10 + n[1][0]; endfunction
endclass
class P #(int N = 2, int A = 1);
  static int n [2][N-1:0] = '{'{A, 2}, '{3, 4}}; static logic [7:0] m [N:1][0:1] = '{'{8'h11, 8'h12}, '{8'h13, 8'h14}};
endclass
class E extends P #(2, 9); endclass
module top;
  int y [2][2]; int yd [2][1:0]; int c [2][2][2]; int r [2]; int rd [1:0]; S s; P #(2, 5) p; E e;
  function automatic int f(int x [2][2]);
    return x[0][0] * 1000 + x[0][1] * 100 + x[1][0] * 10 + x[1][1];
  endfunction
  initial begin
    $display("T|elem %0d %0d %0d %0d", S::n[0][1], S::n[1][0], S::k[1][0], S::k[0][1]);
    $display("T|elem %0d %0d %0d %0d %0d", S::d[1][1], S::d[0][0], S::c[0][0][1], S::c[1][1][0], S::rd());
    $display("T|arg %0d %0d %0d", f(S::n), f(S::k), f(S::d));
    y = S::n; yd = S::n; c = S::c; $display("T|copy %0d %0d %0d %0d %0d", f(y), yd[0][1], yd[1][0], c[0][0][0], c[1][1][1]);
    s = new; y = s.n; s.l = S::n; $display("T|obj %0d %0d %0d", f(y), s.l[0][1], s.l[1][0]);
    r = S::n[0]; $display("T|row %0d %0d", r[0], r[1]); r = S::c[1][0]; rd = S::k[1]; $display("T|row %0d %0d %0d %0d", r[0], r[1], rd[1], rd[0]);
    $display("T|eq %b %b", S::n == s.i, S::n == s.l);
    $display("T|param %0d %0d %0d %0d", P#(2)::n[0][1], P#()::n[0][0], P#(2, 5)::n[0][1], P#(2)::m[2][1]);
    p = new; y = p.n; $display("T|param %0d %0d", f(y), f(P#(2)::n)); y = P#(2, 7)::n; $display("T|param %0d", f(y));
    $display("T|one %0d %0d %0d | %0d %0d %0d", s.o[3], s.o[2], s.o[1], S::u[1][0], S::u[0][1], S::v[0][1]);
    e = new; y = e.n; $display("T|ext %0d %0d", f(y), e.n[0][1]);
    y = pk::K::n; $display("T|pkg %0d %0d", f(y), pk::K::n[1][1]);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|elem 1 4 1 4",
            "T|elem 1 4 1 8 14",
            "T|arg 1234 1234 1234",
            "T|copy 1234 1 4 1 8",
            "T|obj 1234 1 4",
            "T|row 1 2",
            "T|row 5 6 1 2",
            "T|eq 1 1",
            "T|param 1 2 5 18",
            "T|param 5234 1234",
            "T|param 7234",
            "T|one 1 2 3 | 200 203 -56",
            "T|ext 9234 9",
            "T|pkg 1234 3",
        ]
    );
}

/// §8.10, §8.16, §8.25, §23.9: a `$cast` destination that is a local, a formal or
/// a static property of the class is not the module variable of that name. A
/// bare `P` in `P` is the current specialization; the reference simulator takes the
/// default one, so the first and last lines are the standard's.
#[test]
fn cast_to_a_local_of_the_own_class_beside_a_module_variable() {
    let src = r#"
class B; endclass
module top;
  typedef class P;
  typedef logic [7:0] by_t; typedef P #(12) P12; typedef P #(16) P16; typedef P #() PD;
  by_t q, f; int i; P16 h, m; P16 sq; PD d; P12 g; P #(12) a, b; P16 c; B x; int t;
  class P #(int W = 8) extends B; int id; static P sq;
    function int loc(B b); P q; return $cast(q, b) ? q.id : -1; endfunction
    function int frm(B b, P f); return $cast(f, b) ? f.id : -1; endfunction
    function int tdh(B b); P h; return $cast(h, b) ? h.id : -1; endfunction
    function int sig(B b); P i; return $cast(i, b) ? i.id : -1; endfunction
    function int non(B b); P z; return $cast(z, b) ? z.id : -1; endfunction
    static function int st(B b); return $cast(sq, b) ? sq.id : -1; endfunction
    function int blk(B b); if (b != null) begin P h; if ($cast(h, b)) return h.id; end return -1; endfunction
    function int mod(B b); return $cast(m, b) ? m.id : -1; endfunction
  endclass
  function automatic int fn(B b); P #(12) h; return $cast(h, b) ? h.id : -1; endfunction
  initial begin
    a = new; b = new; c = new; b.id = 6; c.id = 7;
    $display("T|own %0d %0d %0d %0d %0d %0d %0d", a.loc(b), a.frm(b, null), a.tdh(b), a.sig(b), a.non(b), P#(12)::st(b), a.blk(b));
    $display("T|module %0d %0d %0d %0d", a.mod(b), a.mod(c), fn(b), fn(c));
    x = b; $display("T|handle %0d %0d %0d", $cast(g, x), $cast(h, x), $cast(d, x));
    x = c; $display("T|handle %0d %0d %0d", $cast(g, x), $cast(h, x), $cast(d, x));
    t = 0; for (int k = 0; k < 300; k++) t += a.loc(b) + a.frm(b, null) + a.tdh(b) + a.mod(c); $display("T|loop %0d", t);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|own 6 6 6 6 6 6 6",
            "T|module -1 7 6 -1",
            "T|handle 1 0 0",
            "T|handle 0 1 0",
            "T|loop 7500",
        ]
    );
}

/// §6.18, §8.16, §8.25: a module handle declared through a typedef keeps the
/// specialization of its typedef after a local of the same name has another.
#[test]
fn cast_to_a_typedef_handle_uses_its_own_specialization() {
    let src = r#"
class B; endclass
class P #(int W = 8) extends B; int id; static int s [2]; endclass
module top;
  typedef P #(12) P12; typedef P #(16) P16; typedef P #() PD; P12 h; P16 g; PD d; P #(12) a = new; P #(16) c = new; P #() e = new; B x;
  function automatic int fa(B b); P #(16) h; return $cast(h, b); endfunction
  function automatic int fb(B b); P16 h; return $cast(h, b); endfunction
  function automatic int fc(B b); P h; return $cast(h, b); endfunction
  function automatic int fd(B b, P #(12) g); return $cast(g, b); endfunction
  function automatic int fe(B b); return $cast(h, b); endfunction
  function automatic int nest(B b); P #(16) h; h = null; return fe(b); endfunction
  task automatic tk(B b); P #(12) d; #1 $display("T|task %0d", $cast(d, b)); endtask
  function automatic void all(string t, B b);
    $display("T|%s local %0d %0d %0d %0d callee %0d %0d", t, fa(b), fb(b), fc(b), fd(b, null), fe(b), nest(b));
    $display("T|%s module %0d %0d %0d", t, $cast(h, b), $cast(g, b), $cast(d, b));
  endfunction
  initial begin
    all("12", a); all("16", c); all("8", e); tk(a); tk(e);
    begin automatic P #(16) h; x = c; $display("T|block %0d", $cast(h, x)); x = a; $display("T|block %0d", $cast(h, x)); h = c; h.s[1] = 5; end
    begin automatic P12 d; x = a; $display("T|block %0d", $cast(d, x)); x = e; $display("T|block %0d", $cast(d, x)); d = a; d.s[1] = 6; end
    begin automatic P g; x = e; $display("T|block %0d", $cast(g, x)); x = c; $display("T|block %0d", $cast(g, x)); end
    x = a; $display("T|after %0d %0d %0d", $cast(h, x), $cast(g, x), $cast(d, x)); h.s[1] = 7; g = c; g.s[0] = 8; d = e; d.s[0] = 9;
    $display("T|store %0d %0d %0d %0d", P#(12)::s[1], P#(16)::s[1], P#(16)::s[0], P#(8)::s[0]);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|12 local 0 0 0 1 callee 1 1",
            "T|12 module 1 0 0",
            "T|16 local 1 1 0 0 callee 0 0",
            "T|16 module 0 1 0",
            "T|8 local 0 0 1 0 callee 0 0",
            "T|8 module 0 0 1",
            "T|task 1",
            "T|task 0",
            "T|block 1",
            "T|block 0",
            "T|block 1",
            "T|block 0",
            "T|block 1",
            "T|block 0",
            "T|after 1 0 0",
            "T|store 7 5 8 9",
        ]
    );
}

/// §8.25.1, §8.25, §8.15: a `$cast` destination declared through a
/// class-scope typedef of a specialization (`Cn #(Leaf, 2)::self2_t`, a
/// named-argument spelling, one inherited by a subclass) names the LEVEL the
/// qualifier carries, and keeps naming it after a returned function's
/// same-named local has recorded another level under the bare name.
#[test]
fn cast_to_a_class_scope_typedef_handle_keeps_its_level() {
    let src = r#"
class Leaf; int k = 5; endclass
class Cn #(type T = Leaf, int N = 1) extends T;
  typedef Cn #(T, N) self_t;
  typedef self_t self2_t;
  typedef Cn #(.T(T), .N(N)) named_t;
  int m = 7;
  virtual function int get(); return m; endfunction
endclass
class Fixed3 extends Cn #(Leaf, 3); endclass
module top;
  Cn #(Leaf, 2) two = new;
  Fixed3 fx = new;
  Cn #(Leaf, 2)::self_t  a_self;
  Cn #(Leaf, 2)::self2_t a_self2;
  Cn #(Leaf, 2)::named_t a_named;
  Fixed3::self_t         a_inherited;
  function automatic int sibling();
    Cn #(Leaf, 3)::self2_t a_self2;
    return $cast(a_self2, two);
  endfunction
  initial begin
    $display("T|shapes %0d %0d %0d %0d", $cast(a_self, two), $cast(a_self2, two),
             $cast(a_named, two), $cast(a_inherited, fx));
    $display("T|sibling %0d", sibling());
    $display("T|after %0d", $cast(a_self2, two));
    $display("T|member %0d", a_self2.get());
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        [
            "T|shapes 1 1 1 1",
            "T|sibling 0",
            "T|after 1",
            "T|member 7",
        ]
    );
}
