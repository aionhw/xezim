//! §7.2.1, §7.6: assigning a whole unpacked struct copies every member. A
//! struct read out of a class object brings its queues, dynamic arrays and
//! associative arrays, whatever it is assigned to and however it is reached.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn copied_to_a_variable() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; } st;
  typedef struct { int d[]; string s[$]; int m[string]; int g[][$]; st in; } all;
  class B; st s; static st t; endclass
  class C; st s; all z; st fa[2]; st q[$]; B b; function new; b = new; endfunction endclass
  C c; st v; all w;
  initial begin
    c = new; c.s.d = '{1,2}; c.s.k = 5; c.b.s.d = '{7}; B::t.d = '{4,4};
    v.d = '{9,9,9}; v = c.s; $display("property %p", v);
    v.d.push_back(3); $display("source kept %p", c.s);
    v = c.b.s; $display("through a handle %p", v.d);
    v = B::t; $display("static %p", v.d);
    v = 1 ? c.s : c.b.s; $display("conditional %p", v.d);
    c.fa[1] = v; c.q.push_back(v); v.d = {};
    v = c.fa[1]; $display("array element %p", v); v.d = {};
    v = c.q[0]; $display("queue element %p", v);
    c.z.d = '{1}; c.z.s = '{"a","bc"}; c.z.m["x"] = 3; c.z.g = '{'{1}, '{2,3}};
    c.z.in.d = '{6}; c.z.in.k = 8;
    w.m["old"] = 1; w = c.z;
    $display("every kind %p %p %p %p %p", w.d, w.s, w.m, w.g, w.in);
    v = c.z.in; $display("nested struct %p", v);
    c.s.d = {}; v = c.s; $display("empty %p", v);
  end
endmodule"#,
        &[
            "property '{d:'{1, 2}, k:5}",
            "source kept '{d:'{1, 2}, k:5}",
            "through a handle '{7}",
            "static '{4, 4}",
            "conditional '{1, 2}",
            "array element '{d:'{1, 2}, k:5}",
            "queue element '{d:'{1, 2}, k:5}",
            "every kind '{1} '{\"a\", \"bc\"} '{\"x\":3} '{'{1}, '{2, 3}} '{d:'{6}, k:8}",
            "nested struct '{d:'{6}, k:8}",
            "empty '{d:'{}, k:5}",
        ],
    );
}

#[test]
fn copied_in_a_method_and_returned() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; } st;
  typedef struct { st in; } outer;
  class C;
    st s; outer o; st fa[2];
    function st whole(); return s; endfunction
    function st inner(); return o.in; endfunction
    function st element(int i); return fa[i]; endfunction
    function void go();
      st e;
      e = s; $display("local %p", e);
      e = this.o.in; $display("nested %p", e);
      e = fa[1]; $display("element %p", e);
      e.d.push_back(4); $display("source kept %p", fa[1]);
      s = s; $display("itself %p", s);
    endfunction
  endclass
  C c, c2; st v;
  initial begin
    c = new; c2 = new;
    c.s.d = '{1,2}; c.s.k = 5; c.o.in.d = '{6}; c.o.in.k = 8; c.fa[1].d = '{3,3}; c.fa[1].k = 4;
    c.go();
    v = c.whole(); $display("returned %p", v);
    v = c.inner(); $display("returned nested %p", v);
    v = c.element(1); $display("returned element %p", v);
    c2.s = c.element(1); $display("returned to an object %p", c2.s);
  end
endmodule"#,
        &[
            "local '{d:'{1, 2}, k:5}",
            "nested '{d:'{6}, k:8}",
            "element '{d:'{3, 3}, k:4}",
            "source kept '{d:'{3, 3}, k:4}",
            "itself '{d:'{1, 2}, k:5}",
            "returned '{d:'{1, 2}, k:5}",
            "returned nested '{d:'{6}, k:8}",
            "returned element '{d:'{3, 3}, k:4}",
            "returned to an object '{d:'{3, 3}, k:4}",
        ],
    );
}
