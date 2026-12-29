//! §7.2, §7.2.1: assigning a whole struct to a struct member inside a class
//! object's struct (`c.n.i = p`) stores every member, from a variable, another
//! object, a pattern, a call or a conditional, blocking or nonblocking.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn blocking() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; } st;
  typedef struct { int a; string s; } pl;
  typedef struct { pl i; st j; int z; } nst;
  typedef struct { nst m; pl g[2]; } deep;
  class C;
    nst n, fa[2], q[$]; deep w; static nst sn;
    function void m(pl p, st v); pl l; l = p; l.a++; n.i = l; this.n.j = v; endfunction
  endclass
  C c, e; pl p; st v; nst x; int j;
  function automatic pl mk(int a); pl r; r.a = a; r.s = "f"; return r; endfunction
  function automatic st mks(int a); st r; r.d.push_back(a); r.k = a; return r; endfunction
  function int idx(); j++; return 1; endfunction
  initial begin
    c = new; e = new; p = '{1,"ab"}; v.d = '{1,2}; v.k = 5;
    c.n.i = p; c.n.j = v; $display("variable %p", c.n);
    v.d.push_back(3); p.a = 2; $display("source kept %p", c.n);
    c.n.i = '{3,"cd"}; c.n.j = '{'{7}, 8}; $display("pattern %p", c.n);
    c.n.i = mk(9); c.n.j = mks(9); $display("call %p", c.n);
    c.n.j = 1 ? v : c.n.j; $display("conditional %p", c.n);
    e.n.i = c.n.i; e.n.j = c.n.j; $display("object %p", e.n);
    c.n = '{p, v, 4}; $display("whole %p", c.n);
    c.fa[idx()].i = p; $display("element %p %0d", c.fa[1].i, j);
    c.q.push_back(x); c.q[0].j = v; c.q[0].j = '{'{6}, 6}; $display("queue element %p", c.q[0].j);
    C::sn.i = p; $display("static %0d %s", C::sn.i.a, C::sn.i.s);
    c.w.m.i = p; c.w.m.j = v; c.w.g[1] = p;
    $display("deeper %0d %s %0d %0d", c.w.m.i.a, c.w.m.i.s, c.w.m.j.d.size(), c.w.g[1].a);
    e.w.m = c.w.m; $display("deeper struct %0d %0d", e.w.m.i.a, e.w.m.j.k);
    c.m(p, v); $display("method %p", c.n);
  end
endmodule"#,
        &[
            "variable '{i:'{a:1, s:\"ab\"}, j:'{d:'{1, 2}, k:5}, z:0}",
            "source kept '{i:'{a:1, s:\"ab\"}, j:'{d:'{1, 2}, k:5}, z:0}",
            "pattern '{i:'{a:3, s:\"cd\"}, j:'{d:'{7}, k:8}, z:0}",
            "call '{i:'{a:9, s:\"f\"}, j:'{d:'{9}, k:9}, z:0}",
            "conditional '{i:'{a:9, s:\"f\"}, j:'{d:'{1, 2, 3}, k:5}, z:0}",
            "object '{i:'{a:9, s:\"f\"}, j:'{d:'{1, 2, 3}, k:5}, z:0}",
            "whole '{i:'{a:2, s:\"ab\"}, j:'{d:'{1, 2, 3}, k:5}, z:4}",
            "element '{a:2, s:\"ab\"} 1",
            "queue element '{d:'{6}, k:6}",
            "static 2 ab",
            "deeper 2 ab 3 2",
            "deeper struct 2 5",
            "method '{i:'{a:3, s:\"ab\"}, j:'{d:'{1, 2, 3}, k:5}, z:4}",
        ],
    );
}

/// §10.4.2: the source is read when the statement runs.
#[test]
fn nonblocking() {
    check(
        r#"module t;
  typedef struct { int a; string s; } pl;
  typedef struct { pl i; int z; } nst;
  class C; nst n; task nb(pl p); n.i <= p; endtask endclass
  C c; pl p; bit ck;
  function automatic pl mk(int a); pl r; r.a = a; r.s = "f"; return r; endfunction
  always @(posedge ck) c.n.i <= p;
  initial begin
    c = new; p = '{1,"ab"};
    c.n.i <= p; p.a = 2; $display("before %0d", c.n.i.a); #1; $display("after %p", c.n);
    ck = 1; #1; $display("always %p", c.n);
    p.a = 3; c.nb(p); #1; $display("task %p", c.n);
    c.n.i <= #2 mk(4); #1; $display("delay before %0d", c.n.i.a); #2; $display("delay after %p", c.n);
  end
endmodule"#,
        &[
            "before 0",
            "after '{i:'{a:1, s:\"ab\"}, z:0}",
            "always '{i:'{a:2, s:\"ab\"}, z:0}",
            "task '{i:'{a:3, s:\"ab\"}, z:0}",
            "delay before 3",
            "delay after '{i:'{a:4, s:\"f\"}, z:0}",
        ],
    );
}
