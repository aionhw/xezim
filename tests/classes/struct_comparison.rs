//! §7.2, §11.4.5: `==`, `!=`, `===` and `!==` compare unpacked structs member
//! by member: a queue, dynamic or associative array with its size and entries,
//! a fixed array and a nested struct with every element and member, wherever
//! the two structs are stored.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

/// Each line: the comparison of equal structs, then of structs that differ in
/// one place.
#[test]
fn struct_in_an_object() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; } st;
  typedef struct { string s; real r; st in; } nst;
  typedef struct { int f[3]; st e[2]; } fx;
  typedef struct { int a[string]; string q[$]; st s[$]; int g[][]; } dy;
  class S; static st s; endclass
  class C;
    st s, z; nst n; fx f; dy y; st arr[2]; st q[$]; st m[int];
    function bit same(st v); return s == v; endfunction
    function bit own(); return s == z; endfunction
    function bit loc(int i); st l; l = s; if (i) l.d.push_back(1); return l == s; endfunction
  endclass
  C c, e; st v; nst n; fx f; dy y; bit a;
  initial begin
    c = new; e = new;
    c.s.d = '{1,2}; c.s.k = 5; v = c.s; e.s = c.s; c.z = c.s;
    c.arr[1] = v; c.q.push_back(v); c.m[3] = v; S::s = v;
    $display("operators %b%b%b%b", c.s == v, v != c.s, c.s === v, c.s !== v);
    a = c.s == v;
    $display("method %b%b%b", c.same(v), c.own(), c.loc(0));
    $display("places %b%b%b%b%b", c.s == e.s, c.arr[1] == v, c.q[0] == v, c.m[3] == v, S::s == v);
    v.d[1] = 3; e.s.d.push_back(1); c.z.d[0] = 0;
    $display("operators %b%b%b%b", c.s == v, v != c.s, c.s === v, c.s !== v);
    $display("method %b%b%b", c.same(v), c.own(), c.loc(1));
    $display("places %b%b%b%b%b", c.s == e.s, c.arr[1] == v, c.q[0] == v, c.m[3] == v, S::s == v);
    n.s = "ab"; n.r = 1.5; n.in = c.s; c.n = n; a = c.n == n; n.in.d[0] = 9;
    $display("nested %b%b%b", a, c.n == n, c.n.in == c.s);
    n = c.n; n.s = "ac"; a = c.n == n; n = c.n; n.r = 1.25;
    $display("string and real %b%b", a, c.n == n);
    f.f = '{1,2,3}; f.e[1] = c.s; c.f = f; a = c.f == f; f.f[2] = 0;
    $display("fixed array %b%b", a, c.f == f);
    f = c.f; f.e[1].d[0] = 0; $display("its elements %b", c.f == f);
    y.a["x"] = 1; y.q = '{"p"}; y.s.push_back(c.s); y.g = '{'{1}, '{2,3}}; c.y = y;
    a = c.y == y; y.a["x"] = 2; $display("associative %b%b", a, c.y == y);
    y = c.y; y.q[0] = "q"; $display("queue of strings %b", c.y == y);
    y = c.y; y.s[0].d[0] = 0; $display("queue of structs %b", c.y == y);
    y = c.y; y.g[1][0] = 0; $display("nested dynamic %b", c.y == y);
  end
endmodule"#,
        &[
            "operators 1010",
            "method 111",
            "places 11111",
            "operators 0101",
            "method 000",
            "places 00000",
            "nested 101",
            "string and real 00",
            "fixed array 10",
            "its elements 0",
            "associative 10",
            "queue of strings 0",
            "queue of structs 0",
            "nested dynamic 0",
        ],
    );
}

/// §11.4.11, §13.4.1: a struct that a call or a conditional computes. The
/// function runs once for each comparison.
#[test]
fn computed_struct() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; } st;
  typedef struct { int k; string s; } pl;
  class C; st s; pl p; function st get(); return s; endfunction endclass
  C c; st v, w; pl p; int n;
  function automatic st mk(int a); st r; n++; r.d.push_back(a); r.k = 1; return r; endfunction
  function automatic pl mkp(int a); pl r; n++; r.k = a; r.s = "z"; return r; endfunction
  initial begin
    c = new; v = mk(3); c.s = v; p = mkp(3); c.p = p; n = 0;
    $display("variable %b%b", v == mk(3), v == mk(4));
    $display("object %b%b", c.s == mk(3), mk(4) == c.s);
    $display("two calls %b%b", mk(3) == mk(3), mk(3) != mk(4));
    $display("no queue %b%b%b", p == mkp(3), c.p == mkp(3), p == mkp(2));
    $display("calls %0d", n);
    $display("method %b%b", c.get() == v, c.get() == w);
    $display("conditional %b%b", (n > 0 ? c.s : w) == v, (n > 0 ? w : v) == c.s);
    $display("nested %b", mk(3) == mk(v == mk(4) ? 4 : 3));
  end
endmodule"#,
        &[
            "variable 10",
            "object 10",
            "two calls 11",
            "no queue 110",
            "calls 11",
            "method 10",
            "conditional 10",
            "nested 1",
        ],
    );
}

/// §7.4.3, §11.4.5: whole arrays of structs.
#[test]
fn arrays_of_structs() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; } st;
  typedef struct { int k; string s; } pl;
  typedef struct { st q[$]; } qs;
  class C; st f[2]; st q[$]; st a[int]; pl p[3:1]; endclass
  C c; st f[2], g[2], q[$], r[$], a[int], b[int], n[2][2], m[2][2]; pl p[3:1]; qs x, y; st v; bit e;
  initial begin
    c = new; v.d = '{1,2}; v.k = 3;
    f[0] = v; f[1] = v; q.push_back(v); q.push_back(v); a[5] = v; foreach (n[i,j]) begin n[i][j] = v; m[i][j] = v; end
    p[1] = '{1,"a"}; p[2] = '{2,"b"}; p[3] = '{3,"c"}; x.q.push_back(v); y = x;
    g = f; r = q; b = a; c.f = f; c.q = q; c.a = a; c.p = p;
    $display("variables %b%b%b%b%b", f == g, q == r, a == b, n == m, x == y);
    $display("object %b%b%b%b", c.f == f, c.q == q, c.a == a, c.p == p);
    g[1].d[1] = 0; r[1].d[1] = 0; b[5].d[1] = 0; m[1][1].d[1] = 0; y.q[0].d[1] = 0; p[2].s = "x";
    $display("variables %b%b%b%b%b", f == g, q == r, a == b, n == m, x == y);
    $display("object %b%b%b%b", c.f == g, c.q == r, c.a == b, c.p == p);
  end
endmodule"#,
        &["variables 11111", "object 1111", "variables 00000", "object 0000"],
    );
}

#[test]
fn four_state_class_property_return_operands() {
    check(
        r#"module top;
  typedef struct {logic [3:0] tag; logic [3:0] q[$];} st;
  class C;
    st s;
    function st copy(); st tmp; tmp=s; return tmp; endfunction
  endclass
  C c;
  st expected, got;
  function automatic st read(); return c.s; endfunction
  task automatic check(input logic eq, input bit same);
    got=read();
    if (got.tag !== c.s.tag || got.q !== c.s.q) $fatal(1,"bad return");
    if ((read() == expected) !== eq || (expected != read()) !== !eq ||
        (expected === read()) !== same || (read() !== expected) !== !same)
      $fatal(1,"bad equality");
    if (c.copy() !== read()) $fatal(1,"direct vs local");
  endtask
  initial begin
    c=new;
    c.s.tag=4'ha; c.s.q='{4'h1,4'h3};
    expected=c.s; check(1,1);
    c.s.tag=4'b1xz0; expected=c.s; check(1'bx,1);
    expected.tag=4'b1zx0; check(1'bx,0);
    expected.q[1]=4'h5; check(0,0);
    c.s.tag=4'd2; c.s.q[0]=4'b0zx1; expected=c.s; check(1'bx,1);
    expected.q[0]=4'b0xz1; check(1'bx,0);
    expected.tag=4'd3; check(0,0);
    $display("four-state PASS");
  end
endmodule"#,
        &["four-state PASS"],
    );
}
