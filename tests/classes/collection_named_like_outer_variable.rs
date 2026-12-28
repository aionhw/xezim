//! §8.6, §8.9, §23.9: in a method, a class's own collection hides a variable
//! of the same name outside the class. Element accesses to a nested class
//! collection, and every access to a static one, used the outer variable's
//! storage: the method read its values and overwrote them.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn an_instance_collection_hides_the_module_variable() {
    check(
        r#"module t;
  typedef struct { int a; string s; } st_t;
  int qq[$][$] = '{'{7}, '{7,7,7}};
  int dq[][$] = '{'{7}, '{7,7,7}};
  int aq[int][$];
  st_t st[$] = '{'{7,"m"}, '{7,"m"}};
  int only[$][$] = '{'{4,5}};
  class C;
    int qq[$][$];
    int dq[][$];
    int aq[int][$];
    st_t st[$];
    function void go();
      qq = '{'{3}, '{1,2}};
      qq[0][0] = 5; qq[0].push_back(qq[1][1]);
      $display("qq %p %0d %0d", qq, qq[0].size(), qq[0][1]);
      dq = '{'{3}, '{1,2}};
      dq[1][0] = 6; $display("dq %p %0d", dq, dq[1][0]);
      aq[2].push_back(8); aq[2].push_back(9);
      $display("aq %0d %0d", aq[2].size(), aq[2][1]);
      st = '{'{3,"c"}, '{1,"a"}};
      st[0].a = 5; $display("st %0d%s %0d", st[0].a, st[0].s, st[1].a);
      only[0][1] = 6; $display("outer %0d", only[0][1]);
    endfunction
    function void loc();
      int qq[$][$];
      qq = '{'{1,2}};
      $display("local %0d %0d", qq[0][0], this.qq[0][0]);
    endfunction
    function void arg(int qq[$][$]);
      $display("argument %0d %0d", qq[0][0], this.qq[0][0]);
    endfunction
  endclass
  class D extends C;
    function void sub(); qq = '{'{8,9}}; $display("derived %0d", qq[0][1]); endfunction
  endclass
  C c = new; D d = new;
  initial begin
    c.go(); c.loc(); c.arg(qq); d.sub();
    $display("module %p %p %0d %0d %0d", qq, dq, aq.num(), st[0].a, only[0][1]);
  end
endmodule"#,
        &[
            "qq '{'{5, 2}, '{1, 2}} 2 2",
            "dq '{'{3}, '{6, 2}} 6",
            "aq 2 9",
            "st 5c 1",
            "outer 6",
            "local 1 5",
            "argument 7 5",
            "derived 9",
            "module '{'{7}, '{7, 7, 7}} '{'{7}, '{7, 7, 7}} 0 7 6",
        ],
    );
}

#[test]
fn a_static_collection_hides_the_outer_variable() {
    check(
        r#"package pk; int ps[$] = '{9,9,9}; int pa[string]; endpackage
module t;
  int q[$] = '{7,7,7};
  class C;
    static int q[$];
    static int ps[$];
    static int pa[string];
    function void go();
      q = '{3,1}; q[0] = 5; q.push_back(2);
      $display("q %0d %0d %0d", q.size(), q[0], q[2]);
      ps = '{6}; pa["x"] = 3;
      $display("package %0d %0d %0d", ps.size(), ps[0], pa["x"]);
    endfunction
    static function void sg();
      q[1] = 8; ps.push_back(1);
      $display("static %0d %0d", q[1], ps.size());
    endfunction
  endclass
  C c = new;
  initial begin
    c.go(); C::sg();
    C::q[0] = 10;
    $display("scope %0d %0d %0d", C::q[0], C::q.size(), $size(C::q));
    $display("outer %p %0d %0d", q, pk::ps.size(), pk::pa.num());
  end
endmodule"#,
        &[
            "q 3 5 2",
            "package 1 6 3",
            "static 8 2",
            "scope 10 3 3",
            "outer '{7, 7, 7} 3 0",
        ],
    );
}

#[test]
fn a_collection_reached_through_a_handle_is_the_objects() {
    check(
        r#"module t;
  string s[$] = '{"m"};
  int d[] = '{7,7,7};
  int dd[][] = '{'{7}, '{7,7,7}};
  class C; string s[$]; int d[]; int dd[][]; endclass
  class O; C c = new; endclass
  C c = new; O o = new;
  initial begin
    c.s.push_back("a"); c.s[1] = "b"; c.s[0] = "c";
    c.d = new[2]; c.d[1] = 4;
    c.dd = new[2]; c.dd[1] = new[2]; c.dd[1][1] = 8;
    $display("object %p %p %p", c.s, c.d, c.dd);
    o.c.s.push_back("x"); o.c.s[1] = "y"; o.c.d = new[1];
    $display("chain %p %p", o.c.s, o.c.d);
    $display("module %p %p %p", s, d, dd);
  end
endmodule"#,
        &[
            r#"object '{"c", "b"} '{0, 4} '{'{}, '{0, 8}}"#,
            r#"chain '{"x", "y"} '{0}"#,
            r#"module '{"m"} '{7, 7, 7} '{'{7}, '{7, 7, 7}}"#,
        ],
    );
}

#[test]
fn a_class_in_a_submodule_keeps_its_own_collections() {
    check(
        r#"module sub;
  int q[$] = '{7,7,7};
  int st[$] = '{7,7,7};
  int aa[int][$];
  class C;
    int q[$];
    static int st[$];
    int aa[int][$];
    function void go();
      q = '{1,2}; q[0] = 5;
      st = '{4}; st[0] = 6; st.push_back(8);
      aa[3].push_back(11); aa[3].push_back(12);
      $display("class %0d %0d %0d %0d %0d", q.size(), q[0], st.size(), st[0], aa[3][1]);
    endfunction
  endclass
  C c = new;
  initial begin #1 c.go(); $display("module %p %p %0d", q, st, aa.num()); end
endmodule
module t; sub s(); endmodule"#,
        &["class 2 5 2 6 12", "module '{7, 7, 7} '{7, 7, 7} 0"],
    );
}
