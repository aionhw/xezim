//! §10.4.1, §10.9.1: the items of an assignment pattern are read before its
//! target is written. A pattern that read its own queue, dynamic or
//! associative array lost the members of unpacked struct elements (every
//! member read 0) and left a collection of arrays unchanged.
use xezim::simulate;

fn messages(src: &str) -> Vec<String> {
    let sim = simulate(src, 1_000).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

const TYPES: &str = r#"
  typedef struct { int a; string s; } st_t;
  typedef struct { int a; int l[$]; } dy_t;
  typedef int row_t[2];
  function automatic string sh(st_t x); return $sformatf("%0d%s", x.a, x.s); endfunction
  function automatic st_t mk(int a); st_t r; r.a = a; r.s = "m"; return r; endfunction
"#;

#[test]
fn struct_elements_are_read_before_the_target_is_written() {
    let msgs = messages(&format!(
        r#"module t;{TYPES}
  st_t q[$], d[], aa[string], v;
  dy_t dq[$];
  int i;
  task automatic loc();
    st_t l[$];
    l = '{{'{{1,"a"}}, '{{2,"b"}}}}; l = '{{l[1], l[0]}}; $display("local %s%s", sh(l[0]), sh(l[1]));
  endtask
  initial begin
    q = '{{'{{1,"a"}}, '{{2,"b"}}}}; q = '{{q[1], q[0]}}; $display("queue %s%s", sh(q[0]), sh(q[1]));
    q = '{{q[1], '{{3,"c"}}, q[0]}}; $display("mixed %s%s%s", sh(q[0]), sh(q[1]), sh(q[2]));
    q = #1 '{{q[2], q[0]}}; $display("delayed %s%s", sh(q[0]), sh(q[1]));
    q = '{{2{{q[1]}}}}; $display("replicated %s%s", sh(q[0]), sh(q[1]));
    v = '{{7,"v"}}; q = '{{v, q[0]}}; $display("variable %s%s", sh(q[0]), sh(q[1]));
    q = '{{mk(4), q[1]}}; $display("call %s%s", sh(q[0]), sh(q[1]));
    q = '{{(i == 0) ? q[1] : q[0], q[0]}}; $display("conditional %s%s", sh(q[0]), sh(q[1]));
    q = '{{q.pop_back(), q[0]}}; $display("pop %s%s", sh(q[0]), sh(q[1]));
    q = '{{q[i++], q[i++]}}; $display("effect %s%s %0d", sh(q[0]), sh(q[1]), i);
    d = '{{'{{1,"a"}}, '{{2,"b"}}}}; d = '{{d[1], d[0]}}; $display("dynamic %s%s", sh(d[0]), sh(d[1]));
    aa["x"] = '{{1,"a"}}; aa["y"] = '{{2,"b"}}; aa = '{{"x":aa["y"], "y":aa["x"]}};
    $display("associative %s%s", sh(aa["x"]), sh(aa["y"]));
    dq = '{{'{{1,'{{10}}}}, '{{2,'{{20,21}}}}}}; dq = '{{dq[1], dq[0]}};
    $display("members %0d%0d %0d%0d", dq[0].a, dq[0].l.size(), dq[1].a, dq[1].l.size());
    loc();
  end
endmodule"#
    ));
    assert_eq!(
        msgs,
        [
            "queue 2b1a",
            "mixed 1a3c2b",
            "delayed 2b1a",
            "replicated 1a1a",
            "variable 7v1a",
            "call 4m1a",
            "conditional 1a4m",
            "pop 4m1a",
            "effect 4m1a 2",
            "dynamic 2b1a",
            "associative 2b1a",
            "members 22 11",
            "local 2b1a",
        ]
    );
}

#[test]
fn array_elements_are_read_before_the_target_is_written() {
    let msgs = messages(&format!(
        r#"module t;{TYPES}
  row_t rows[$];
  int down[$][3:1], qq[$][$], dd[][], ka[$][string];
  int fq[2][$];
  string sq[$][$];
  initial begin
    rows = '{{'{{1,2}}, '{{3,4}}}}; rows = '{{rows[$], rows[0]}}; $display("rows %p", rows);
    down = '{{'{{1,2,3}}, '{{4,5,6}}}}; down = '{{down[1], down[0]}}; $display("down %0d%0d", down[0][3], down[1][1]);
    qq = '{{'{{1,2}}, '{{3}}}}; qq = '{{qq[1], '{{}}, qq[0]}}; $display("queues %p", qq);
    dd = '{{'{{1,2}}, '{{3}}}}; dd = '{{dd[1], dd[0]}}; $display("dynamic %p", dd);
    sq = '{{'{{"a","b"}}, '{{"c"}}}}; sq = '{{sq[1], sq[0]}}; $display("strings %s %s%s", sq[0][0], sq[1][0], sq[1][1]);
    fq = '{{'{{1,2}}, '{{3}}}}; fq = '{{fq[1], fq[0]}}; $display("fixed %0d%0d", fq[0].size(), fq[1].size());
    ka = '{{'{{"x":1}}, '{{"y":2, "z":3}}}}; ka = '{{ka[1], ka[0]}}; $display("keyed %0d%0d %0d", ka[0].num(), ka[1].num(), ka[0]["z"]);
  end
endmodule"#
    ));
    assert_eq!(
        msgs,
        [
            "rows '{'{3, 4}, '{1, 2}}",
            "down 43",
            "queues '{'{3}, '{}, '{1, 2}}",
            "dynamic '{'{3}, '{1, 2}}",
            "strings c ab",
            "fixed 12",
            "keyed 21 3",
        ]
    );
}

/// §8.4, §23.9: a class property is read and written, not the module's
/// variable of the same name; §7.10.1: `$` and `size()` select an element
/// of the queue the item names, whichever queue the pattern is stored to.
#[test]
fn class_properties_and_last_elements_are_read_first() {
    let msgs = messages(&format!(
        r#"module t;{TYPES}
  st_t q[$], o[$];
  int aa[string];
  logic [3:0] a4 = 15, b4 = 1;
  class C;
    st_t q[$];
    function void go();
      q = '{{'{{1,"a"}}, '{{2,"b"}}}}; q = '{{q[$], q[0]}}; $display("method %s%s", sh(q[0]), sh(q[1]));
    endfunction
  endclass
  C c = new;
  initial begin
    q = '{{'{{8,"m"}}, '{{9,"n"}}}};
    c.go();
    c.q = '{{q[1], c.q[0]}}; $display("handle %s%s", sh(c.q[0]), sh(c.q[1]));
    o = '{{q[$], q[$-1]}}; $display("last %s%s", sh(o[0]), sh(o[1]));
    o = '{{q[q.size()-1], q[0]}}; $display("size %s%s", sh(o[0]), sh(o[1]));
    aa["x"] = 5; aa = '{{"y":a4 + b4, "z":aa["x"]}}; $display("width %0d %0d", aa["y"], aa["z"]);
  end
endmodule"#
    ));
    assert_eq!(
        msgs,
        [
            "method 2b1a",
            "handle 9n2b",
            "last 9n8m",
            "size 9n8m",
            "width 16 5"
        ]
    );
}
