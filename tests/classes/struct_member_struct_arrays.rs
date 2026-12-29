//! §7.2.1, §7.6: an array, queue or associative array of unpacked structs that
//! is a member of a class object's struct keeps the dynamic members of each
//! element.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn fixed_arrays() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; } st;
  typedef struct { int e[]; int m[string]; int g[][$]; st in; } all;
  typedef struct { st arr[2]; all big[2]; st mat[2][2]; } top;
  class C;
    top z; static top s;
    function void go(int i);
      z.arr[i].d = '{1,2}; z.arr[i].d.push_back(3); this.z.arr[0].d = '{4};
      $display("method %p %p", z.arr[1].d, z.arr[0].d);
    endfunction
  endclass
  function automatic st mk(int a); st l; l.d = '{a,a+1}; l.k = a; return l; endfunction
  C c, c2; top x; st v; int i, n;
  initial begin
    c = new; c2 = new;
    c.z.arr[1].d = '{8,9}; c.z.arr[1].k = 3; c2.z.arr[1].d = '{2};
    $display("assign %p %0d %0d %p", c.z.arr[1].d, c.z.arr[1].d.size(), c.z.arr[0].d.size(), c2.z.arr[1].d);
    i = 1; c.z.arr[i].d.push_back(7); c.z.arr[1].d[0] = 5; $display("elements %p %0d", c.z.arr[1].d, c.z.arr[i].d[2]);
    $display("pop %0d sum %0d", c.z.arr[1].d.pop_front(), c.z.arr[1].d.sum());
    foreach (c.z.arr[1].d[j]) n += c.z.arr[1].d[j]; $display("foreach %0d", n);
    v = c.z.arr[1]; $display("read %p", v); v.d = '{6}; c.z.arr[0] = v; $display("write %p", c.z.arr[0]);
    c.z.arr[0] <= '{'{3}, 1}; #1 $display("nonblocking %p", c.z.arr[0]);
    c.z.arr[0] = mk(5); $display("call %p", c.z.arr[0]);
    c.z.arr[0] = '{'{1,2}, 4}; $display("pattern %p", c.z.arr[0]);
    c.z.big[1].e = new[2]; c.z.big[1].e[1] = 4; c.z.big[1].m["p"] = 6; c.z.big[1].g = '{'{1},'{2,3}}; c.z.big[1].in.d = '{7,7};
    $display("kinds %p %p %p %p", c.z.big[1].e, c.z.big[1].m, c.z.big[1].g, c.z.big[1].in.d);
    c.z.mat[1][0].d = '{3,3}; $display("two dimensions %p %0d", c.z.mat[1][0].d, c.z.mat[0][1].d.size());
    x = c.z; $display("copy out %p %p %p", x.arr[1].d, x.big[1].e, x.mat[1][0].d);
    x.arr[1].d = '{1}; c2.z = x; $display("copy in %p %p", c2.z.arr[1].d, c.z.arr[1].d);
    C::s.arr[1].d = '{2,1}; $display("static %p", C::s.arr[1].d);
    c.z.arr[1].d.delete(); $display("delete %0d %0d", c.z.arr[1].d.size(), c.z.arr[0].d.size());
    c.go(1);
  end
endmodule"#,
        &[
            "assign '{8, 9} 2 0 '{2}",
            "elements '{5, 9, 7} 7",
            "pop 5 sum 16",
            "foreach 16",
            "read '{d:'{9, 7}, k:3}",
            "write '{d:'{6}, k:3}",
            "nonblocking '{d:'{3}, k:1}",
            "call '{d:'{5, 6}, k:5}",
            "pattern '{d:'{1, 2}, k:4}",
            "kinds '{0, 4} '{\"p\":6} '{'{1}, '{2, 3}} '{7, 7}",
            "two dimensions '{3, 3} 0",
            "copy out '{9, 7} '{0, 4} '{3, 3}",
            "copy in '{1} '{9, 7}",
            "static '{2, 1}",
            "delete 0 2",
            "method '{1, 2, 3} '{4}",
        ],
    );
}

#[test]
fn queues_and_associative_arrays() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; } st;
  typedef struct { st q[$]; st dy[]; st as[string]; } top;
  class C;
    top y;
    function void go(); st l; l.d = '{5,6}; y.q.push_back(l); y.q[$].d.push_back(7); $display("method %p", y.q[$].d); endfunction
  endclass
  C c, c2; top w, w2; st v, u;
  initial begin
    c = new; c2 = new; v.d = '{1,2}; v.k = 7;
    c.y.q.push_back(v); $display("push %p %0d", c.y.q[0].d, c.y.q[0].k);
    c.y.q[0].k = 8; c.y.q[0].d.push_back(3); u = c.y.q[0]; $display("element %p", u);
    v.d = '{9}; c.y.q.push_front(v); $display("push front %p %p", c.y.q[0].d, c.y.q[1].d);
    c.y.q[1] = '{'{4,5}, 1}; u = c.y.q.pop_front(); $display("pop %p left %p", u, c.y.q[0]);
    c.y.dy = new[2]; c.y.dy[1].d = '{6,6}; $display("dynamic %p %0d", c.y.dy[1].d, c.y.dy[0].d.size());
    c.y.as["a"] = v; c.y.as["a"].d.push_back(2); $display("associative %p", c.y.as["a"].d);
    w = c.y; $display("copy out %p %p %p", w.q[0].d, w.dy[1].d, w.as["a"].d);
    w.q[0].d.push_back(8); w2 = w; $display("variables %p %p", w2.q[0].d, c.y.q[0].d);
    c2.y = w; $display("copy in %p %p %p", c2.y.q[0].d, c2.y.dy[1].d, c2.y.as["a"].d);
    c.go();
  end
endmodule"#,
        &[
            "push '{1, 2} 7",
            "element '{d:'{1, 2, 3}, k:8}",
            "push front '{9} '{1, 2, 3}",
            "pop '{d:'{9}, k:7} left '{d:'{4, 5}, k:1}",
            "dynamic '{6, 6} 0",
            "associative '{9, 2}",
            "copy out '{4, 5} '{6, 6} '{9, 2}",
            "variables '{4, 5, 8} '{4, 5}",
            "copy in '{4, 5, 8} '{6, 6} '{9, 2}",
            "method '{5, 6, 7}",
        ],
    );
}

#[test]
fn nested_argument_copy_and_comparison() {
    check(
        r#"module top;
  typedef struct {int q[$]; int tag;} row;
  typedef struct {row items[2];} packet;
  class C;
    packet data;
    function void modify(input row arg);
      arg.q.push_back(9);
      data.items[1]=arg;
    endfunction
  endclass
  C c;
  packet saved;
  row r;
  initial begin
    c=new;
    r.q='{1,2}; r.tag=7;
    c.data.items[0]=r; c.modify(r);
    saved=c.data;
    if (saved !== c.data || r.q.size()!=2 || c.data.items[1].q.size()!=3)
      $fatal(1,"argument copy");
    c.data.items[1].q[0]=4;
    if (saved === c.data || saved.items[1].q[0]!==1 ||
        saved.items[1].q[2]!==9 || saved.items[0].tag!==7 ||
        c.data.items[0].q[0]!==1) $fatal(1,"nested copy");
    $display("copy PASS");
  end
endmodule"#,
        &["copy PASS"],
    );
}
