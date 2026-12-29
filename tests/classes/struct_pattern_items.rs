//! §7.2.1, §10.9.1, §10.9.2: a struct used as an item of an assignment pattern
//! brings its queue, dynamic and associative array members, whatever names the
//! struct and wherever the pattern is stored.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn stored_in_variables() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; } st;
  typedef struct { st i; int z; } nst;
  typedef struct { st q[$]; st f[2]; } qs;
  typedef struct { int a[string]; string s[$]; int g[][]; } mx;
  st v, w, q[$], f[2], dy[], a[string], n2[2][2]; nst n; qs x; mx m, mq[$];
  initial begin
    v.d = '{1,2}; v.k = 3; w.d = '{4}; w.k = 5;
    q = '{v, w}; $display("queue %p", q);
    q[0].d.push_back(8); $display("source kept %p", v);
    q = '{q[1], q[0]}; $display("own elements %p", q);
    dy = '{w, v}; $display("dynamic %p", dy);
    a = '{"x": v, "y": w}; $display("associative %p", a);
    f = '{v, w}; $display("fixed %p", f);
    f = '{1: v, 0: w}; $display("by index %p", f);
    f = '{default: v}; $display("default %p", f);
    f = '{2{w}}; $display("replicated %p", f);
    n2 = '{'{v, w}, '{w, v}}; $display("two dimensions %p", n2[1]);
    n = '{v, 7}; $display("struct member %p", n);
    n = '{i: w, z: 8}; $display("by name %p", n);
    x = '{'{w}, '{v, w}}; $display("array members %p", x);
    q = '{n.i, 1 ? v : w, a["y"]}; $display("other names %p", q);
    m.a["p"] = 1; m.s = '{"u"}; m.g = '{'{1}, '{2,3}}; mq = '{m};
    $display("every kind %p", mq);
    q <= '{w, v}; f <= '{w, v}; w.d = '{0}; #1; $display("nonblocking %p %p", q, f);
  end
endmodule"#,
        &[
            "queue '{'{d:'{1, 2}, k:3}, '{d:'{4}, k:5}}",
            "source kept '{d:'{1, 2}, k:3}",
            "own elements '{'{d:'{4}, k:5}, '{d:'{1, 2, 8}, k:3}}",
            "dynamic '{'{d:'{4}, k:5}, '{d:'{1, 2}, k:3}}",
            "associative '{\"x\":'{d:'{1, 2}, k:3}, \"y\":'{d:'{4}, k:5}}",
            "fixed '{'{d:'{1, 2}, k:3}, '{d:'{4}, k:5}}",
            "by index '{'{d:'{4}, k:5}, '{d:'{1, 2}, k:3}}",
            "default '{'{d:'{1, 2}, k:3}, '{d:'{1, 2}, k:3}}",
            "replicated '{'{d:'{4}, k:5}, '{d:'{4}, k:5}}",
            "two dimensions '{'{d:'{4}, k:5}, '{d:'{1, 2}, k:3}}",
            "struct member '{i:'{d:'{1, 2}, k:3}, z:7}",
            "by name '{i:'{d:'{4}, k:5}, z:8}",
            "array members '{q:'{'{d:'{4}, k:5}}, f:'{'{d:'{1, 2}, k:3}, '{d:'{4}, k:5}}}",
            "other names '{'{d:'{4}, k:5}, '{d:'{1, 2}, k:3}, '{d:'{4}, k:5}}",
            "every kind '{'{a:'{\"p\":1}, s:'{\"u\"}, g:'{'{1}, '{2, 3}}}}",
            "nonblocking '{'{d:'{4}, k:5}, '{d:'{1, 2}, k:3}} '{'{d:'{4}, k:5}, '{d:'{1, 2}, k:3}}",
        ],
    );
}

#[test]
fn stored_in_an_object() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; } st;
  typedef struct { st q[$]; st f[2]; } qs;
  class C;
    st s, q[$], f[2], a[int], dy[]; qs x; static st sq[$];
    function void m(st v);
      st l, lq[$]; l = v; q = '{v, l}; lq = '{l, s};
      $display("method %p %p", q, lq);
    endfunction
  endclass
  C c; st v, w;
  initial begin
    c = new; v.d = '{1,2}; v.k = 3; w.d = '{4}; w.k = 5; c.s = w;
    c.q = '{v, w}; $display("queue %p", c.q);
    c.q = '{c.q[1], c.q[0]}; $display("own elements %p", c.q);
    c.q = '{c.s, v}; $display("property %p", c.q);
    c.dy = '{w, v}; $display("dynamic %p", c.dy);
    c.a = '{1: v, 2: w}; $display("associative %p", c.a);
    c.f = '{v, w}; $display("fixed %p", c.f);
    c.x.q = '{v}; c.x.f = '{w, v}; $display("struct %p", c.x);
    C::sq = '{v, w}; $display("static %p", C::sq);
    c.m(v);
  end
endmodule"#,
        &[
            "queue '{'{d:'{1, 2}, k:3}, '{d:'{4}, k:5}}",
            "own elements '{'{d:'{4}, k:5}, '{d:'{1, 2}, k:3}}",
            "property '{'{d:'{4}, k:5}, '{d:'{1, 2}, k:3}}",
            "dynamic '{'{d:'{4}, k:5}, '{d:'{1, 2}, k:3}}",
            "associative '{1:'{d:'{1, 2}, k:3}, 2:'{d:'{4}, k:5}}",
            "fixed '{'{d:'{1, 2}, k:3}, '{d:'{4}, k:5}}",
            "struct '{q:'{'{d:'{1, 2}, k:3}}, f:'{'{d:'{4}, k:5}, '{d:'{1, 2}, k:3}}}",
            "static '{'{d:'{1, 2}, k:3}, '{d:'{4}, k:5}}",
            "method '{'{d:'{1, 2}, k:3}, '{d:'{1, 2}, k:3}} '{'{d:'{1, 2}, k:3}, '{d:'{4}, k:5}}",
        ],
    );
}
