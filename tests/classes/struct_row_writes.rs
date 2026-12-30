//! §7.2, §7.4.5, §7.10.1, §10.9.1: a whole unpacked struct, or a row of them,
//! assigned below a multi-dimensional array that a class object holds.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn elements() {
    check(
        r#"module t;
  typedef struct { int a; int b; } st;
  class C;
    st q[$][2], dy[][2], qq[$][$], aa[string][2], de[$][1:0], f[2][2];
    function void m(st x); q[1][0] = x; this.q[1][1] = '{x.b, x.a}; endfunction
    function st get(int i); return q[0][i]; endfunction
  endclass
  function automatic st mk(int k); st r; r.a = k; r.b = k + 1; return r; endfunction
  C c, e; st u, w; int i;
  initial begin
    c = new; e = new; u = '{1,2}; w = '{3,4}; i = 1;
    c.q.push_back('{w,w}); c.q.push_back('{w,w}); e.q.push_back('{w,u});
    c.q[0][0] = u; $display("variable %p", c.q);
    c.q[0][i] = '{8,9}; $display("pattern %p", c.q);
    c.q[0][1] = '{c.q[0][1].b, c.q[0][1].a}; $display("own members %p", c.q);
    c.q[1][0] = c.q[0][1]; $display("element %p", c.q);
    c.q[$][1] = mk(5); $display("call %p", c.q);
    c.q[0][0] = i == 0 ? u : w; $display("conditional %p", c.q);
    c.q[0][0] = e.q[0][1]; $display("other object %p", c.q);
    c.m('{20,21}); $display("method %p", c.q);
    c.q[0][1] <= u; w = c.q[0][1]; #1 $display("nonblocking %p %p", w, c.q);
    c.q[0][2] = w; c.q[5][0] = w; $display("outside %p", c.q);
    c.dy = new[2]; c.dy[1][0] = u; c.dy[2][0] = u; $display("dynamic %p", c.dy);
    c.qq.push_back('{w}); c.qq[0][1] = u; c.qq[0][3] = u; $display("queue row %p", c.qq);
    c.aa["x"][1] = u; $display("associative %p", c.aa);
    c.de.push_back('{w,w}); c.de[0][0] = u; $display("descending %p", c.de);
    c.f[1][0] = u; $display("fixed %0d %0d %0d", c.f[1][0].a, c.f[1][0].b, c.f[1][1].a);
    w = c.get(1); $display("returned %p", w);
    $display("compared %b %b %b", c.q[0][1] == u, c.q[0][0] != u, c.q[1][0] == u);
  end
endmodule"#,
        &[
            "variable '{'{'{a:1, b:2}, '{a:3, b:4}}, '{'{a:3, b:4}, '{a:3, b:4}}}",
            "pattern '{'{'{a:1, b:2}, '{a:8, b:9}}, '{'{a:3, b:4}, '{a:3, b:4}}}",
            "own members '{'{'{a:1, b:2}, '{a:9, b:8}}, '{'{a:3, b:4}, '{a:3, b:4}}}",
            "element '{'{'{a:1, b:2}, '{a:9, b:8}}, '{'{a:9, b:8}, '{a:3, b:4}}}",
            "call '{'{'{a:1, b:2}, '{a:9, b:8}}, '{'{a:9, b:8}, '{a:5, b:6}}}",
            "conditional '{'{'{a:3, b:4}, '{a:9, b:8}}, '{'{a:9, b:8}, '{a:5, b:6}}}",
            "other object '{'{'{a:1, b:2}, '{a:9, b:8}}, '{'{a:9, b:8}, '{a:5, b:6}}}",
            "method '{'{'{a:1, b:2}, '{a:9, b:8}}, '{'{a:20, b:21}, '{a:21, b:20}}}",
            "nonblocking '{a:9, b:8} '{'{'{a:1, b:2}, '{a:1, b:2}}, '{'{a:20, b:21}, '{a:21, b:20}}}",
            "outside '{'{'{a:1, b:2}, '{a:1, b:2}}, '{'{a:20, b:21}, '{a:21, b:20}}}",
            "dynamic '{'{'{a:0, b:0}, '{a:0, b:0}}, '{'{a:1, b:2}, '{a:0, b:0}}}",
            "queue row '{'{'{a:9, b:8}, '{a:1, b:2}}}",
            "associative '{\"x\":'{'{a:0, b:0}, '{a:1, b:2}}}",
            "descending '{'{'{a:9, b:8}, '{a:1, b:2}}}",
            "fixed 1 2 0",
            "returned '{a:1, b:2}",
            "compared 1 0 0",
        ],
    );
}

#[test]
fn rows() {
    check(
        r#"module t;
  typedef struct { int a; int b; } st;
  class C;
    st q[$][2], dy[][2], qq[$][$], de[$][1:0], x[$][2][2], z[$][$][$];
    function void m(st p); q[0] = '{p, p}; endfunction
  endclass
  C c, e; st u, w, fv[2], qv[$];
  initial begin
    c = new; e = new; u = '{1,2}; w = '{3,4}; fv = '{u,w}; qv = '{w,u,w};
    c.q.push_back('{w,w}); c.q.push_back('{w,w});
    c.q[0] = '{u, '{6,7}}; $display("pattern %p", c.q);
    c.q[0] = '{c.q[0][1], c.q[0][0]}; $display("swapped %p", c.q);
    c.q[1] = c.q[0]; $display("row %p", c.q);
    c.q[0] = fv; $display("variable %p", c.q);
    c.q[2] = '{w,u}; $display("appended %p", c.q);
    c.q[7] = '{u,u}; $display("outside %p", c.q);
    c.m('{5,5}); $display("method %p", c.q);
    c.dy = new[1]; c.dy[0] = '{w,u}; $display("dynamic %p", c.dy);
    c.qq.push_back('{u}); c.qq[0] = qv; c.qq[1] = '{u}; $display("queues %p", c.qq);
    c.qq[0] = '{w}; $display("shorter %p", c.qq);
    c.de.push_back('{w,w}); c.de[0] = '{u,w}; $display("descending %0d %0d", c.de[0][1].a, c.de[0][0].a);
    c.x.push_back('{'{w,w},'{w,w}}); c.x[0] = '{'{u,w},'{w,u}}; $display("plane %p", c.x);
    c.x[0][1] = c.x[0][0]; $display("plane row %p", c.x);
    e.x.push_back('{'{w,w},'{w,w}}); e.x[0] = c.x[0]; $display("plane copy %p", e.x);
    c.z.push_back('{'{u},'{w,w}}); c.z[0] = '{'{u},'{w,w}};
    c.z[0] = '{c.z[0][1], c.z[0][0]}; $display("queues swapped %p", c.z);
  end
endmodule"#,
        &[
            "pattern '{'{'{a:1, b:2}, '{a:6, b:7}}, '{'{a:3, b:4}, '{a:3, b:4}}}",
            "swapped '{'{'{a:6, b:7}, '{a:1, b:2}}, '{'{a:3, b:4}, '{a:3, b:4}}}",
            "row '{'{'{a:6, b:7}, '{a:1, b:2}}, '{'{a:6, b:7}, '{a:1, b:2}}}",
            "variable '{'{'{a:1, b:2}, '{a:3, b:4}}, '{'{a:6, b:7}, '{a:1, b:2}}}",
            "appended '{'{'{a:1, b:2}, '{a:3, b:4}}, '{'{a:6, b:7}, '{a:1, b:2}}, '{'{a:3, b:4}, '{a:1, b:2}}}",
            "outside '{'{'{a:1, b:2}, '{a:3, b:4}}, '{'{a:6, b:7}, '{a:1, b:2}}, '{'{a:3, b:4}, '{a:1, b:2}}}",
            "method '{'{'{a:5, b:5}, '{a:5, b:5}}, '{'{a:6, b:7}, '{a:1, b:2}}, '{'{a:3, b:4}, '{a:1, b:2}}}",
            "dynamic '{'{'{a:3, b:4}, '{a:1, b:2}}}",
            "queues '{'{'{a:3, b:4}, '{a:1, b:2}, '{a:3, b:4}}, '{'{a:1, b:2}}}",
            "shorter '{'{'{a:3, b:4}}, '{'{a:1, b:2}}}",
            "descending 1 3",
            "plane '{'{'{'{a:1, b:2}, '{a:3, b:4}}, '{'{a:3, b:4}, '{a:1, b:2}}}}",
            "plane row '{'{'{'{a:1, b:2}, '{a:3, b:4}}, '{'{a:1, b:2}, '{a:3, b:4}}}}",
            "plane copy '{'{'{'{a:1, b:2}, '{a:3, b:4}}, '{'{a:1, b:2}, '{a:3, b:4}}}}",
            "queues swapped '{'{'{'{a:3, b:4}, '{a:3, b:4}}, '{'{a:1, b:2}}}}",
        ],
    );
}

#[test]
fn structs_with_queues() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; string s; } sq;
  class C; sq r[$][2], n[$][$];
    function sq get(); return r[0][1]; endfunction
  endclass
  function automatic sq mk(int k); sq x; x.d.push_back(k); x.k = k; x.s = "f"; return x; endfunction
  C c, e; sq v, w, z;
  initial begin
    c = new; e = new; v.d = '{1,2}; v.k = 3; v.s = "v"; w.d = '{7}; w.k = 8; w.s = "w";
    c.r.push_back('{w,w}); c.n.push_back('{w}); e.r.push_back('{v,v});
    c.r[0][1] = v; v.d.push_back(5); $display("variable %p", c.r);
    c.r[0][0] = '{'{9,9,9}, 4, "p"}; $display("pattern %p", c.r);
    c.r[0][0] = mk(6); $display("call %p", c.r);
    c.r[0] = '{c.r[0][1], c.r[0][0]}; $display("swapped %p", c.r);
    c.r[0][1] <= v; v.d = '{}; #1 $display("nonblocking %p", c.r);
    c.r[0][0] = e.r[0][1]; c.r[0][0].d.push_back(77); $display("copy %p %p", c.r[0][0], e.r[0][1]);
    c.n[0][1] = w; c.n[1] = '{w, e.r[0][0]}; $display("queues %p", c.n);
    z = c.get(); $display("returned %p", z);
    $display("compared %b %b", c.r[0][1] == z, c.r[0][0] == z);
  end
endmodule"#,
        &[
            "variable '{'{'{d:'{7}, k:8, s:\"w\"}, '{d:'{1, 2}, k:3, s:\"v\"}}}",
            "pattern '{'{'{d:'{9, 9, 9}, k:4, s:\"p\"}, '{d:'{1, 2}, k:3, s:\"v\"}}}",
            "call '{'{'{d:'{6}, k:6, s:\"f\"}, '{d:'{1, 2}, k:3, s:\"v\"}}}",
            "swapped '{'{'{d:'{1, 2}, k:3, s:\"v\"}, '{d:'{6}, k:6, s:\"f\"}}}",
            "nonblocking '{'{'{d:'{1, 2}, k:3, s:\"v\"}, '{d:'{1, 2, 5}, k:3, s:\"v\"}}}",
            "copy '{d:'{1, 2, 77}, k:3, s:\"v\"} '{d:'{1, 2}, k:3, s:\"v\"}",
            "queues '{'{'{d:'{7}, k:8, s:\"w\"}, '{d:'{7}, k:8, s:\"w\"}}, '{'{d:'{7}, k:8, s:\"w\"}, '{d:'{1, 2}, k:3, s:\"v\"}}}",
            "returned '{d:'{1, 2, 5}, k:3, s:\"v\"}",
            "compared 1 0",
        ],
    );
}
