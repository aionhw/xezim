//! §7.4.5, §7.5, §10.9.1: an assignment pattern for a class member with three
//! or more unpacked dimensions stores the innermost rows, also when the rows
//! around them are dynamic arrays, whose size a write never changes. An item
//! that names an array copies it with its own rows (§7.6).
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn nested_patterns() {
    check(
        r#"module t;
  class O; int v; function new(int v); this.v = v; endfunction endclass
  class B; int p[][][]; endclass
  class C extends B;
    int n[][][], dq[][][$], qd[$][][], a[string][][], four[][$][][], m[][][string];
    byte sb[][][]; string s[][][]; real r[][][]; O o[][][];
    function void go();
      O x = new(5), y = new(6);
      n = '{'{'{1,2}, '{3}}, '{'{4,5,6}}};
      $display("n %p", n);
      dq = '{'{'{1,2}, '{3}}}; dq[0][1].push_back(7);
      qd = '{'{'{1,2}, '{3}}};
      $display("kinds %p %p", dq, qd);
      a = '{"x":'{'{1,2}, '{3}}};
      m = '{'{'{"a":1}, '{"b":2}}};
      $display("keyed %p %p", a, m);
      four = '{'{'{'{1}, '{2,3}}, '{'{4}}}};
      $display("four %p", four);
      sb = '{'{'{-1,2}}}; s = '{'{'{"a","long string"}}}; r = '{'{'{1.5}}};
      $display("types %p %p %p", sb, s, r);
      o = '{'{'{x,y}}, '{'{y}}};
      $display("handles %0d %0d", o[0][0][0].v, o[1][0][0].v);
      p = '{'{'{8}}};
      $display("inherited %p", p);
    endfunction
  endclass
  C c, d;
  initial begin
    c = new; d = new;
    c.go();
    c.n = '{'{'{51}}}; d.n = '{'{}, '{'{}, '{41,42}}};
    $display("objects %p %p %0d", c.n, d.n, d.n[1][1].size());
    foreach (d.n[i,j,k]) $display("each %0d %0d %0d %0d", i, j, k, d.n[i][j][k]);
  end
endmodule"#,
        &[
            "n '{'{'{1, 2}, '{3}}, '{'{4, 5, 6}}}",
            "kinds '{'{'{1, 2}, '{3, 7}}} '{'{'{1, 2}, '{3}}}",
            "keyed '{\"x\":'{'{1, 2}, '{3}}} '{'{'{\"a\":1}, '{\"b\":2}}}",
            "four '{'{'{'{1}, '{2, 3}}, '{'{4}}}}",
            "types '{'{'{-1, 2}}} '{'{'{\"a\", \"long string\"}}} '{'{'{1.5}}}",
            "handles 5 6",
            "inherited '{'{'{8}}}",
            "objects '{'{'{51}}} '{'{}, '{'{}, '{41, 42}}} 2",
            "each 1 1 0 41",
            "each 1 1 1 42",
        ],
    );
}

#[test]
fn rows_after_a_pattern_and_from_arrays() {
    check(
        r#"module t;
  class C; int n[][][], q[$][$][$], z[][]; endclass
  C c;
  int z[][], zq[$][$];
  initial begin
    c = new;
    c.n = '{'{'{1,2}, '{3}}, '{'{4,5,6}}};
    c.n = '{c.n[1], c.n[0]};
    $display("swap %p", c.n);
    c.n[0] = '{'{7,8}, '{9}};
    $display("row %p", c.n);
    c.n[0][1] = '{1,2,3}; c.n[0][1][2] = 33;
    $display("inner %p", c.n);
    c.n[1] = c.n[0]; c.n[1][0][0] = 70;
    $display("copy %p", c.n);
    z = '{'{1}, '{2,3}}; c.z = z; zq = '{'{4}, '{5,6}};
    c.n = '{z, c.z};
    $display("items %p", c.n);
    c.n = new[2]; c.n[1] = z;
    $display("new %p", c.n);
    c.q = '{zq, zq};
    $display("queue %p", c.q);
    c.q = '{'{'{9}}}; c.q[0] = zq;
    $display("queue row %p", c.q);
  end
endmodule"#,
        &[
            "swap '{'{'{4, 5, 6}}, '{'{1, 2}, '{3}}}",
            "row '{'{'{7, 8}, '{9}}, '{'{1, 2}, '{3}}}",
            "inner '{'{'{7, 8}, '{1, 2, 33}}, '{'{1, 2}, '{3}}}",
            "copy '{'{'{7, 8}, '{1, 2, 33}}, '{'{70, 8}, '{1, 2, 33}}}",
            "items '{'{'{1}, '{2, 3}}, '{'{1}, '{2, 3}}}",
            "new '{'{}, '{'{1}, '{2, 3}}}",
            "queue '{'{'{4}, '{5, 6}}, '{'{4}, '{5, 6}}}",
            "queue row '{'{'{4}, '{5, 6}}}",
        ],
    );
}
