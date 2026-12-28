//! §7.4.5, §7.6, §7.10.2, §10.9.1, §10.10: a queue of arrays of unpacked
//! structs keeps the members of every struct pushed, inserted, moved or
//! copied with its array.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn pushed_and_moved_rows() {
    check(
        r#"module t;
  typedef struct { int a; string b; } st;
  typedef st stq[$];
  st v, u, q[$][$], q3[$][$][$], qd[$][]; stq tq[$];
  function automatic stq mk(int n);
    stq r; for (int i = 0; i < n; i++) begin st e; e.a = i; e.b = "m"; r.push_back(e); end return r;
  endfunction
  initial begin
    v = '{1,"x"}; u = '{3,"y"};
    q.push_back('{v}); $display("back %p", q);
    q.push_front('{u, v}); $display("front %p", q);
    q.insert(1, '{'{5,"z"}}); $display("insert %p", q);
    q.push_front('{q[2][0], u}); $display("own element %p", q[0]);
    q.delete(1); void'(q.pop_front()); $display("removed %p", q);
    q.push_back(q.pop_front()); $display("rotated %p", q);
    q.push_back({v, u}); q.push_back({q[0], v}); $display("concatenation %p %p", q[2], q[3]);
    q.push_back(mk(2)); q.push_back('{}); $display("function %p %p", q[4], q[5]);
    q[0].push_back(u); $display("pushed to a row %p", q[0]);
    tq.push_back('{v, u}); tq.push_front(stq'{u}); $display("typedef %p", tq);
    qd.push_back('{v, u}); $display("dynamic %p", qd);
    q3.push_back('{'{v}, '{u, v}}); $display("three %p", q3);
  end
endmodule"#,
        &[
            "back '{'{'{a:1, b:\"x\"}}}",
            "front '{'{'{a:3, b:\"y\"}, '{a:1, b:\"x\"}}, '{'{a:1, b:\"x\"}}}",
            "insert '{'{'{a:3, b:\"y\"}, '{a:1, b:\"x\"}}, '{'{a:5, b:\"z\"}}, '{'{a:1, b:\"x\"}}}",
            "own element '{'{a:1, b:\"x\"}, '{a:3, b:\"y\"}}",
            "removed '{'{'{a:5, b:\"z\"}}, '{'{a:1, b:\"x\"}}}",
            "rotated '{'{'{a:1, b:\"x\"}}, '{'{a:5, b:\"z\"}}}",
            "concatenation '{'{a:1, b:\"x\"}, '{a:3, b:\"y\"}} '{'{a:1, b:\"x\"}, '{a:1, b:\"x\"}}",
            "function '{'{a:0, b:\"m\"}, '{a:1, b:\"m\"}} '{}",
            "pushed to a row '{'{a:1, b:\"x\"}, '{a:3, b:\"y\"}}",
            "typedef '{'{'{a:3, b:\"y\"}}, '{'{a:1, b:\"x\"}, '{a:3, b:\"y\"}}}",
            "dynamic '{'{'{a:1, b:\"x\"}, '{a:3, b:\"y\"}}}",
            "three '{'{'{'{a:1, b:\"x\"}}, '{'{a:3, b:\"y\"}, '{a:1, b:\"x\"}}}}",
        ],
    );
}

#[test]
fn fixed_size_rows() {
    check(
        r#"module t;
  typedef struct { int a; string b; } st;
  st v, u, f[$][2], d[$][1:0], fa[2]; int i[$][1:0], ia[1:0];
  initial begin
    v = '{1,"x"}; u = '{3,"y"}; fa = '{v, u}; ia = '{1,2};
    f.push_back('{v, u}); f.push_front('{default: u}); $display("fixed %p", f);
    f.push_back(fa); f.push_back(f[0]); f.delete(0); $display("moved %p", f);
    d.push_back('{v, u}); d.push_front(fa); $display("descending %0d %0d %0d", d[0][1].a, d[1][1].a, d[1][0].a);
    i.push_back(ia); $display("int %0d %0d", i[0][1], i[0][0]);
  end
endmodule"#,
        &[
            "fixed '{'{'{a:3, b:\"y\"}, '{a:3, b:\"y\"}}, '{'{a:1, b:\"x\"}, '{a:3, b:\"y\"}}}",
            "moved '{'{'{a:1, b:\"x\"}, '{a:3, b:\"y\"}}, '{'{a:1, b:\"x\"}, '{a:3, b:\"y\"}}, '{'{a:3, b:\"y\"}, '{a:3, b:\"y\"}}}",
            "descending 1 1 3",
            "int 1 2",
        ],
    );
}

#[test]
fn rows_inside_objects_and_subroutines() {
    check(
        r#"module t;
  typedef struct { int a; int b; } st;
  class H; int id; function new(int i); id = i; endfunction endclass
  typedef struct { H h; int z; } hs;
  class C;
    st q[$][$], d[$][1:0]; int i[$][1:0]; static st s[$][$];
    function void m(st x); q.push_back('{x}); q.push_front('{x, x}); $display("method %p", q); endfunction
  endclass
  C c; st v; hs w, hq[$][$];
  function automatic void f(st x); st l[$][$]; l.push_back('{x}); l.push_front('{x, x}); $display("local %p", l); endfunction
  initial begin
    c = new; v = '{1,2}; c.m(v); c.q.push_back('{'{3,4}}); $display("handle %p", c.q[2]);
    c.d.push_back('{v, '{3,4}}); c.i.push_back('{1,2}); $display("descending %0d %0d %0d", c.d[0][1].a, c.d[0][0].a, c.i[0][1]);
    C::s.push_back('{v}); $display("static %p", C::s); f(v);
    w.h = new(4); hq.push_back('{w}); w.h = new(5); hq.push_front('{w, w});
    $display("objects %0d %0d", hq[0][1].h.id, hq[1][0].h.id);
  end
endmodule"#,
        &[
            "method '{'{'{a:1, b:2}, '{a:1, b:2}}, '{'{a:1, b:2}}}",
            "handle '{'{a:3, b:4}}",
            "descending 1 3 1",
            "static '{'{'{a:1, b:2}}}",
            "local '{'{'{a:1, b:2}, '{a:1, b:2}}, '{'{a:1, b:2}}}",
            "objects 5 4",
        ],
    );
}
