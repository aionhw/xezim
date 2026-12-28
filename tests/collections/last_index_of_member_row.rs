//! §7.10.1: `$` in a select is the last index of the collection it selects
//! from. In a nested collection of a class object, named without `this`
//! (`q[$][1]`, `q[0][$]`, `obj.q[$]`), it had no value, so the read missed.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn elements_of_the_last_row() {
    check(
        r#"module t;
  class H; int hq[$][$]; endclass
  class C;
    int q[$][$], qd[$][], dq[][$], two[2][$], deep[$][$][$], ix[$];
    int aq[string][$];
    H h = new;
    int i;
    function int inc(); i++; return 0; endfunction
    function void go();
      q = '{'{3,4}, '{1,2,7}};
      $display("row %0d %0d", q[$][1], q[$-1][1]);
      $display("element %0d %0d", q[0][$], q[1][$-1]);
      $display("both %0d %0d", q[$][$], q[$-1][$]);
      $display("once %0d %0d", q[$][$+inc()], i);
      ix = '{0,1};
      $display("inner %0d %0d", q[ix[$]][$], q[$][ix[$]]);
      qd.push_back('{4,5}); qd.push_back('{6,7});
      dq = new[2]; dq[1] = '{2,3};
      two[1] = '{5,6};
      aq["k"] = '{8,9};
      deep = '{'{'{1}, '{2,3}}, '{'{4,5,6}}};
      $display("kinds %0d %0d %0d %0d", qd[$][1], dq[1][$], two[1][$], aq["k"][$]);
      $display("deep %0d %0d", deep[$][$][$], deep[0][$][$]);
      h.hq = '{'{1}, '{2,3}};
      q.push_back('{});
      $display("empty %0d %0d", q[$][$], q[$].size());
      void'(q.pop_back());
    endfunction
  endclass
  C c = new;
  initial begin
    c.go();
    $display("outside %0d %0d %0d", c.q[$][$], c.h.hq[$][$], c.deep[$][$][$]);
  end
endmodule"#,
        &[
            "row 2 4",
            "element 4 2",
            "both 7 4",
            "once 7 1",
            "inner 7 2",
            "kinds 7 3 6 9",
            "deep 6 3",
            "empty 0 0",
            "outside 7 3 6",
        ],
    );
}

#[test]
fn the_whole_last_row() {
    check(
        r#"module t;
  class C;
    int q[$][$], qd[$][], deep[$][$][$];
    function int sum(int x[$]); return x.sum(); endfunction
    function void go();
      int l[$], d[];
      q = '{'{3,4}, '{1,2,7}};
      l = q[$]; $display("assign %p", l);
      l = q[$-1]; $display("before last %p", l);
      l = q[$][1:$]; $display("slice %p", l);
      $display("print %p", q[$]);
      $display("argument %0d", sum(q[$]));
      $display("size %0d", $size(q[$]));
      qd.push_back('{4,5}); qd.push_back('{6,7});
      d = qd[$]; $display("dynamic %p", d);
      deep = '{'{'{1}, '{2,3}}, '{'{4,5,6}}};
      l = deep[$][$]; $display("deep %p", l);
      q[0] = q[$]; $display("row to row %p", q);
    endfunction
  endclass
  C c = new;
  int r[$];
  initial begin
    c.go();
    r = c.q[$]; $display("outside %p", r);
  end
endmodule"#,
        &[
            "assign '{1, 2, 7}",
            "before last '{3, 4}",
            "slice '{2, 7}",
            "print '{1, 2, 7}",
            "argument 10",
            "size 3",
            "dynamic '{6, 7}",
            "deep '{4, 5, 6}",
            "row to row '{'{1, 2, 7}, '{1, 2, 7}}",
            "outside '{1, 2, 7}",
        ],
    );
}
