//! §7.10.2, §13.5.1: `push_back`, `push_front` and `insert` on a queue of
//! arrays copy the row their argument names, as it was before the queue
//! changed. A row or a whole queue of a class object gave an empty row, and
//! `push_front(q[1])` read the rows after they had moved.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn a_row_of_an_object_is_copied() {
    check(
        r#"module t;
  int mq[$][$];
  class H; int hq[$][$]; endclass
  class C;
    int qq[$][$], dq[][$], one[$];
    int aq[string][$];
    string sq[$][$];
    H h = new;
    function void go();
      int l[$][$];
      qq = '{'{3,4}, '{1}};
      qq.push_back(qq[0]); $display("own %p", qq);
      qq.push_back(this.qq[$-1]); $display("last %p", qq);
      qq = '{'{3}}; one = '{6,7}; qq.push_back(one); $display("whole %p", qq);
      dq = new[1]; dq[0] = '{8,9}; qq.push_back(dq[0]); $display("dynamic %p", qq);
      aq["k"] = '{5}; qq.push_back(aq["k"]); $display("keyed %p", qq);
      h.hq = '{'{1,2}}; h.hq.push_back(h.hq[0]); h.hq.push_back(qq[0]);
      $display("other %p", h.hq);
      sq = '{'{"a","b"}}; sq.push_back(sq[0]); $display("string %p", sq);
      l.push_back(h.hq[0]); l.push_front(qq[0]); $display("local %p", l);
      qq = '{'{3,4}}; qq.push_back(qq[0]); qq[1][0] = 9; $display("copy %p", qq);
    endfunction
  endclass
  C c = new;
  initial begin
    c.go();
    mq.push_back(c.qq[1]); c.qq.push_back(c.qq[0]);
    $display("outside %p %p", mq, c.qq);
  end
endmodule"#,
        &[
            "own '{'{3, 4}, '{1}, '{3, 4}}",
            "last '{'{3, 4}, '{1}, '{3, 4}, '{1}}",
            "whole '{'{3}, '{6, 7}}",
            "dynamic '{'{3}, '{6, 7}, '{8, 9}}",
            "keyed '{'{3}, '{6, 7}, '{8, 9}, '{5}}",
            "other '{'{1, 2}, '{1, 2}, '{3}}",
            r#"string '{'{"a", "b"}, '{"a", "b"}}"#,
            "local '{'{3}, '{1, 2}}",
            "copy '{'{3, 4}, '{9, 4}}",
            "outside '{'{9, 4}} '{'{3, 4}, '{9, 4}, '{3, 4}}",
        ],
    );
}

#[test]
fn the_argument_is_read_before_the_rows_move() {
    check(
        r#"module t;
  int q[$][$], b[$:2][$];
  int f[$][2];
  int i;
  class C; int q[$][$]; int f[$][2]; endclass
  C c = new;
  initial begin
    q = '{'{3,4}, '{1}};
    q.push_front(q[1]); $display("front %p", q);
    q.insert(1, q[1]); $display("insert %p", q);
    q = '{'{3,4}, '{1}};
    q.push_front('{q[1][0], 7}); $display("pattern %p", q);
    q.push_front({q[1], q[2]}); $display("concatenation %p", q);
    q = '{'{3,4}, '{1}, '{2}};
    q.push_back(q.pop_front()); $display("rotate %p", q);
    q.push_front(q.pop_back()); $display("rotate back %p", q);
    q.push_back(q[0][0:0]); $display("slice %p", q);
    b = '{'{1}, '{2}, '{3,4}};
    b.push_front(b[2]); $display("bounded %p", b);
    f = '{'{1,2}, '{3,4}};
    f.push_back(f[0]); f.push_front(f[1]); $display("fixed %p", f);
    c.q = '{'{1}, '{2}};
    c.q.push_back(c.q[i++]); c.q.push_front(c.q[1]); $display("object %p %0d", c.q, i);
    c.q.push_back(c.q.pop_front()); $display("object rotate %p", c.q);
    c.f.push_back('{1,2}); c.f.push_back(c.f[0]); $display("object fixed %p", c.f);
  end
endmodule"#,
        &[
            "front '{'{1}, '{3, 4}, '{1}}",
            "insert '{'{1}, '{3, 4}, '{3, 4}, '{1}}",
            "pattern '{'{1, 7}, '{3, 4}, '{1}}",
            "concatenation '{'{3, 4, 1}, '{1, 7}, '{3, 4}, '{1}}",
            "rotate '{'{1}, '{2}, '{3, 4}}",
            "rotate back '{'{3, 4}, '{1}, '{2}}",
            "slice '{'{3, 4}, '{1}, '{2}, '{3}}",
            "bounded '{'{3, 4}, '{1}, '{2}}",
            "fixed '{'{3, 4}, '{1, 2}, '{3, 4}, '{1, 2}}",
            "object '{'{2}, '{1}, '{2}, '{1}} 1",
            "object rotate '{'{1}, '{2}, '{1}, '{2}}",
            "object fixed '{'{1, 2}, '{1, 2}}",
        ],
    );
}
