//! §7.2.1, §10.4.2: a nonblocking assignment of a whole unpacked struct with
//! queue, dynamic or associative array members reads every member when the
//! statement runs and updates them all together in the NBA region.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn between_variables() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; } st;
  typedef struct { int d[]; string s[$]; int m[string]; int g[][$]; st in; } all;
  st v, w, a[2], ff; all x, y; int i; logic clk = 0;
  function st mk(int n); st l; l.d = '{n,n+1}; l.k = n; return l; endfunction
  always @(posedge clk) ff <= v;
  initial begin
    v.d = '{1,2}; v.k = 5; w.d = '{4};
    w <= v; v.d.push_back(3); v.k = 6; $display("before %p", w);
    #1 $display("after %p", w);
    v <= w; w <= v; #1 $display("swap %p %p", v, w);
    w <= #2 v; v.d = '{9}; #1 $display("waiting %p", w.d); #2 $display("delayed %p", w.d);
    a[i] <= v; i = 1; #1 $display("element %p", a[0]);
    x.d = '{1}; x.s = '{"a"}; x.m["p"] = 1; x.g = '{'{1}, '{2,3}}; x.in.d = '{6}; x.in.k = 2;
    y.m["old"] = 1; y <= x; x.d = '{5,5}; x.g[0].push_back(9); x.m["n"] = 2;
    #1 $display("every kind %p %p %p %p %p", y.d, y.s, y.m, y.g, y.in);
    v <= mk(3); #1 $display("call %p", v);
    v <= '{'{7,8}, 9}; $display("pattern before %p", v); #1 $display("pattern after %p", v);
    v <= i ? w : a[0]; #1 $display("conditional %p", v);
    v.k <= 1; v <= w; v.k <= 7; #1 $display("in order %p", v);
    clk = 1; #1 $display("clocked %p", ff);
  end
endmodule"#,
        &[
            "before '{d:'{4}, k:0}",
            "after '{d:'{1, 2}, k:5}",
            "swap '{d:'{1, 2}, k:5} '{d:'{1, 2, 3}, k:6}",
            "waiting '{1, 2, 3}",
            "delayed '{1, 2}",
            "element '{d:'{9}, k:5}",
            "every kind '{1} '{\"a\"} '{\"p\":1} '{'{1}, '{2, 3}} '{d:'{6}, k:2}",
            "call '{d:'{3, 4}, k:3}",
            "pattern before '{d:'{3, 4}, k:3}",
            "pattern after '{d:'{7, 8}, k:9}",
            "conditional '{d:'{1, 2}, k:5}",
            "in order '{d:'{1, 2}, k:7}",
            "clocked '{d:'{1, 2}, k:7}",
        ],
    );
}

#[test]
fn from_and_to_an_object() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; } st;
  typedef struct { st in; int m[string]; } outer;
  class C;
    st a, b; outer o; st fa[2]; st q[$]; st dy[]; static st s;
    task go();
      a.d = '{1,2}; a.k = 5; b.d = '{9}; b.k = 1;
      b <= a; a.d.push_back(3); a.k = 6; $display("method before %p", b);
      #1 $display("method after %p", b);
      fa[1].d = '{7}; q.push_back(a); fa[0] <= fa[1]; q[0] <= fa[1];
      #1 $display("elements %p %p", fa[0].d, q[0].d);
    endtask
  endclass
  C c, other; st v; outer x;
  initial begin
    c = new; c.a.d = '{1,2}; c.a.k = 5; v.d = '{9,9,9};
    v <= c.a; c.a.d.push_back(3); #1 $display("from an object %p", v);
    other = c; c.b <= v; c = new; #1 $display("to an object %p %0d", other.b, c.b.d.size()); c = other;
    c.o.in.d = '{6}; c.o.in.k = 2; c.o.m["p"] = 1;
    v <= c.o.in; x <= c.o; #1 $display("nested %p %p", v, x);
    C::s <= v; #1 $display("static %p", C::s);
    c.a <= '{'{2,2}, 8}; #1 $display("pattern %p", c.a);
    c.dy = new[2]; c.dy[1] <= v; c.dy[0] = '{'{3}, 1}; #1 $display("dynamic array %p %p", c.dy[0], c.dy[1]);
    c.go();
  end
endmodule"#,
        &[
            "from an object '{d:'{1, 2}, k:5}",
            "to an object '{d:'{1, 2}, k:5} 0",
            "nested '{d:'{6}, k:2} '{in:'{d:'{6}, k:2}, m:'{\"p\":1}}",
            "static '{d:'{6}, k:2}",
            "pattern '{d:'{2, 2}, k:8}",
            "dynamic array '{d:'{3}, k:1} '{d:'{6}, k:2}",
            "method before '{d:'{9}, k:1}",
            "method after '{d:'{1, 2}, k:5}",
            "elements '{7} '{7}",
        ],
    );
}

#[test]
fn swap_captures_both_operands_before_mutation() {
    check(
        r#"module top;
  typedef struct {int q[$]; int tag;} st;
  st a,b,x,y;
  initial begin
    a.q='{2,3}; a.tag=1; b.q='{4,5,6}; b.tag=7;
    x=a; y=b;
    a<=b; b<=a;
    if (a!==x || b!==y) $fatal(1,"early NBA");
    a.q[0]=99; b.q.delete(); b.tag=0;
    #1;
    if (a!==y || b!==x || a.q[2]!==6 || b.q[0]!==2)
      $fatal(1,"NBA swap");
    $display("swap PASS");
  end
endmodule"#,
        &["swap PASS"],
    );
}
