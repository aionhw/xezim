//! §7.4.5, §8.9: a static class property that is a collection of arrays
//! (`static int q[$][$]`) keeps its rows, as a module variable or an object's
//! property does. Only its outer dimension was recorded, so each row held one
//! element, and `%p` of its bare name in a method printed `null`.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn rows_are_written_and_read_in_a_method() {
    check(
        r#"module t;
  class C;
    static int q[$][$], dq[][$], qd[$][], dd[][];
    static string s[$][$];
    static int deep[$][$][$];
    static function void go();
      int l[$], n;
      q = '{'{1}, '{2,3}};
      $display("read %0d %0d %0d", q.size(), q[1].size(), q[1][1]);
      l = q[1]; $display("row %p", l);
      q[1][0] = 9; q[0] = '{7,8}; $display("write %p", q);
      q[1].push_back(4); q.push_back('{5,6}); $display("push %p", q);
      q.delete(1); n = 0; foreach (q[i,j]) n += q[i][j]; $display("sum %0d", n);
      q = '{q[1], q[0]}; $display("size %0d", q.size());
      dq = new[2]; dq[1] = '{4,5}; dq[0].push_back(6); $display("dq %p", dq);
      qd.push_back('{4,5}); qd.push_back('{6}); $display("qd %p", qd);
      dd = '{'{1}, '{2,3}, '{4}}; $display("dd %p", dd);
      s = '{'{"a"}, '{"b","cd"}}; $display("s %p", s);
      deep = '{'{'{1}, '{2,3}}, '{'{4,5,6}}}; $display("deep %p", deep);
    endfunction
  endclass
  initial C::go();
endmodule"#,
        &[
            "read 2 2 3",
            "row '{2, 3}",
            "write '{'{7, 8}, '{9, 3}}",
            "push '{'{7, 8}, '{9, 3, 4}, '{5, 6}}",
            "sum 26",
            "size 2",
            "dq '{'{6}, '{4, 5}}",
            "qd '{'{4, 5}, '{6}}",
            "dd '{'{1}, '{2, 3}, '{4}}",
            r#"s '{'{"a"}, '{"b", "cd"}}"#,
            "deep '{'{'{1}, '{2, 3}}, '{'{4, 5, 6}}}",
        ],
    );
}

#[test]
fn one_store_is_shared_by_every_name() {
    check(
        r#"package p; class K; static int q[$][$]; endclass endpackage
module t;
  class A; static int b[$][$]; int n[$][$], m[$][$]; endclass
  class B extends A;
    function void go();
      b = '{'{1,2}, '{3}}; $display("inherited %p", A::b);
      this.b[1] = '{4,5}; $display("this %p", b);
      n = '{'{5}, '{6,7}}; b = n; $display("from a member %p", b);
      m = n; $display("member to member %p", m);
      m = m; b = b; $display("to itself %p %p", m, b);
    endfunction
  endclass
  class P #(type T = int, int N = 2);
    static T q[$][$] = '{'{1}, '{N,N}};
    static function void go(T v); q.push_back('{v}); endfunction
  endclass
  B o = new;
  int r[$], v[$][$];
  initial begin
    o.go();
    A::b = '{'{8}, '{9,1}}; r = A::b[1]; v = A::b;
    $display("module %p %p %0d", r, v, o.b[1][0]);
    P#(int)::go(7); P#(byte unsigned, 3)::go(255);
    $display("specializations %p %p", P#(int)::q, P#(byte unsigned, 3)::q);
    p::K::q = '{'{1}, '{2,3}}; p::K::q.push_back('{4});
    $display("package %p %0d", p::K::q, p::K::q[1][1]);
  end
endmodule"#,
        &[
            "inherited '{'{1, 2}, '{3}}",
            "this '{'{1, 2}, '{4, 5}}",
            "from a member '{'{5}, '{6, 7}}",
            "member to member '{'{5}, '{6, 7}}",
            "to itself '{'{5}, '{6, 7}} '{'{5}, '{6, 7}}",
            "module '{9, 1} '{'{8}, '{9, 1}} 9",
            "specializations '{'{1}, '{2, 2}, '{7}} '{'{1}, '{3, 3}, '{255}}",
            "package '{'{1}, '{2, 3}, '{4}} 3",
        ],
    );
}

#[test]
fn initializers_and_element_types() {
    check(
        r#"module t;
  typedef enum {RED, BLUE} col;
  class C;
    static int q[$][$] = '{'{1}, '{2,3}};
    static int d[][] = '{'{1,2}, '{3}};
    static int f[$][2] = '{'{1,2}, '{3,4}};
    static int rep[$][$] = '{2{'{1,2}}};
    static logic [3:0] u[$][$];
    static col e[$][$];
    static real r[$][$];
    static int one[$] = '{4,5};
    static function void go();
      $display("queue %p", q);
      $display("dynamic %p", d);
      $display("fixed %p", f);
      $display("replicated %p", rep);
      $display("one %p", one);
      f = '{'{5,6}}; $display("fixed again %p", f);
      u = '{'{15,1}}; u.push_back('{14}); $display("unsigned %0d %0d", u[0][0], u[1][0]);
      e = '{'{BLUE}, '{RED,BLUE}}; $display("enum %p", e);
      r = '{'{1.5}, '{2,2.5}}; $display("real %0.1f", r[1][1]);
    endfunction
  endclass
  initial C::go();
endmodule"#,
        &[
            "queue '{'{1}, '{2, 3}}",
            "dynamic '{'{1, 2}, '{3}}",
            "fixed '{'{1, 2}, '{3, 4}}",
            "replicated '{'{1, 2}, '{1, 2}}",
            "one '{4, 5}",
            "fixed again '{'{5, 6}}",
            "unsigned 15 14",
            "enum '{'{BLUE}, '{RED, BLUE}}",
            "real 2.5",
        ],
    );
}
