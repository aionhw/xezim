//! §7.2.1, §7.4.5, §7.6: a struct member that is a queue or dynamic array of
//! queues or dynamic arrays keeps its rows wherever the struct lives: in a
//! class object, an element of an array, or a variable. Patterns for the
//! member or the whole struct, and copies of the struct, carry the rows.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn members_of_an_object() {
    check(
        r#"module t;
  typedef struct { int d[][][]; int k; } st3;
  typedef struct { int d[][]; string s[$][$]; byte m[$][]; } st2;
  typedef struct { st2 in; } outer;
  class C;
    st3 a; st2 b; outer o; st3 fa[2]; st2 aa[string];
    function void go();
      a.d = '{'{'{1,2}, '{3}}, '{'{4,5,6}}};
      $display("three %p %0d %0d", a.d, a.d[0][0].size(), a.d[1][0][2]);
      b.d = '{'{1}, '{2,3}}; b.s = '{'{"a"}, '{"b","cd"}}; b.m.push_back('{-1,2});
      $display("two %p", b);
      b.s[0].push_back("e"); b.d[1][0] = 9; b.d[0] = '{7,8};
      $display("writes %p %p", b.s, b.d);
      o.in.d = '{'{1}, '{2,3}};
      fa[1].d = '{'{'{1,2}}};
      aa["k"].d = '{'{4}, '{5,6}};
      $display("elements %p %p %p", o.in.d, fa[1].d, aa["k"].d);
      a.d = new[2]; a.d[1] = new[2]; a.d[1][0] = new[2]; a.d[1][0][1] = 9;
      $display("new %p", a.d);
    endfunction
  endclass
  C c, e;
  initial begin
    c = new; e = new;
    c.go();
    c.b.d = '{'{1}, '{2,3}}; e.b.d = '{'{4,5}};
    $display("outside %p %p %0d", c.b.d, e.b.d, c.b.d[1].size());
    foreach (c.b.d[i,j]) $display("each %0d %0d %0d", i, j, c.b.d[i][j]);
  end
endmodule"#,
        &[
            "three '{'{'{1, 2}, '{3}}, '{'{4, 5, 6}}} 2 6",
            r#"two '{d:'{'{1}, '{2, 3}}, s:'{'{"a"}, '{"b", "cd"}}, m:'{'{-1, 2}}}"#,
            r#"writes '{'{"a", "e"}, '{"b", "cd"}} '{'{7, 8}, '{9, 3}}"#,
            "elements '{'{1}, '{2, 3}} '{'{'{1, 2}}} '{'{4}, '{5, 6}}",
            "new '{'{}, '{'{0, 9}, '{}}}",
            "outside '{'{1}, '{2, 3}} '{'{4, 5}} 2",
            "each 0 0 1",
            "each 1 0 2",
            "each 1 1 3",
        ],
    );
}

#[test]
fn whole_structs() {
    check(
        r#"module t;
  typedef struct { int d[$][$]; int k; } st;
  typedef struct { int d[$]; } one;
  class C;
    st s;
    function st mk(int i);
      st l;
      l.d = '{'{i}, '{i,i+1}}; l.k = i;
      return l;
    endfunction
    function void outer();
      st l;
      l.d = '{'{1}, '{2,3}};
      void'(flat(7));
      l.d[1].push_back(4);
      $display("after a call %p", l.d);
    endfunction
    function one flat(int i);
      one l;
      l.d = '{i,i+1};
      return l;
    endfunction
  endclass
  C c;
  one f;
  st v, w, q[$];
  initial begin
    c = new;
    c.s = '{'{'{1,2}, '{3}}, 5};
    $display("pattern %p", c.s);
    v = '{'{'{4}}, 6};
    $display("variable %p", v);
    w = v; w.d[0][0] = 40; w.d.push_back('{5});
    $display("copy %p %p", v, w);
    c.s = w; c.s = c.s; w.d[0][0] = 0;
    $display("to an object %p", c.s);
    w = v; $display("equal %0d", v == w);
    w.d[0][0] = 1; $display("equal %0d", v == w);
    q.push_back(v); q.push_back(v);
    q[1].d[0] = '{8,9};
    $display("queue %p", q);
    v = c.mk(4);
    $display("returned %p", v);
    f = c.flat(2);
    $display("one dimension %p", f);
    c.outer();
  end
endmodule"#,
        &[
            "pattern '{d:'{'{1, 2}, '{3}}, k:5}",
            "variable '{d:'{'{4}}, k:6}",
            "copy '{d:'{'{4}}, k:6} '{d:'{'{40}, '{5}}, k:6}",
            "to an object '{d:'{'{40}, '{5}}, k:6}",
            "equal 1",
            "equal 0",
            "queue '{'{d:'{'{4}}, k:6}, '{d:'{'{8, 9}}, k:6}}",
            "returned '{d:'{'{4}, '{4, 5}}, k:4}",
            "one dimension '{d:'{2, 3}}",
            "after a call '{'{1}, '{2, 3, 4}}",
        ],
    );
}
