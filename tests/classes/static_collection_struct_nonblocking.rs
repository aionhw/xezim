//! §8.9, §10.4.2: a nonblocking assignment of a whole unpacked struct to an
//! element of a static queue, dynamic or associative array of a class.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 100_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn with_no_object() {
    check(
        r#"module t;
  typedef struct { int x; int y[2]; } in_t;
  typedef struct { int i; string s; real r; in_t n; } e_t;
  typedef struct { int i; int d[$]; } st;
  class C;
    static e_t q[$]; static e_t d[]; static e_t a[string]; static st sd[];
    static function e_t mk(int n); e_t v; v.i = n; v.s = "made"; return v; endfunction
  endclass
  e_t v, w; st u; int n;
  initial begin
    v.i = 6; v.s = "abc"; v.r = 2.5; v.n.x = 7; v.n.y[1] = 8; w.i = 1; w.s = "z";
    u.i = 5; u.d = '{1,2,3};
    C::q.push_back(w); C::q.push_back(w); C::d = new[2]; C::a["k"] = w; C::sd = new[2];
    C::q[0] <= v; C::d[1] <= v; C::a["k"] <= v; C::a["new"] <= v; C::sd[1] <= u;
    v.i = 99; v.s = "later"; u.d.push_back(4);
    $display("before %0d %s %0d", C::q[0].i, C::q[0].s, C::sd[1].d.size());
    #1 $display("queue %0d %s %0.1f %0d %0d", C::q[0].i, C::q[0].s, C::q[0].r, C::q[0].n.x, C::q[0].n.y[1]);
    $display("dynamic %0d %s %0d", C::d[1].i, C::d[1].s, C::d[1].n.y[1]);
    $display("associative %0d %s %0d %s", C::a["k"].i, C::a["k"].s, C::a["new"].i, C::a["new"].s);
    $display("with a queue %0d %p", C::sd[1].i, C::sd[1].d);
    C::q[0] <= C::q[1]; C::q[1] <= C::q[0];
    #1 $display("swap %0d %s %0d %s", C::q[0].i, C::q[0].s, C::q[1].i, C::q[1].s);
    C::q[n] <= #2 C::mk(3); n = 1; #1 $display("waiting %0d", C::q[0].i);
    #2 $display("delayed %0d %s %0d", C::q[0].i, C::q[0].s, C::q[1].i);
    C::q[1] <= v; C::q[1].i <= 4; #1 $display("in order %0d %s", C::q[1].i, C::q[1].s);
    C::q[5] <= v; C::d[9] <= v; C::sd[4] <= u;
    #1 $display("outside %0d %0d %0d", C::q.size(), C::d.size(), C::sd.size());
    C::sd[0] = '{6, '{7,8}}; $display("pattern %0d %p", C::sd[0].i, C::sd[0].d);
  end
endmodule"#,
        &[
            "before 1 z 0",
            "queue 6 abc 2.5 7 8",
            "dynamic 6 abc 8",
            "associative 6 abc 6 abc",
            "with a queue 5 '{1, 2, 3}",
            "swap 1 z 6 abc",
            "waiting 1",
            "delayed 3 made 6",
            "in order 4 later",
            "outside 2 2 2",
            "pattern 6 '{7, 8}",
        ],
    );
}

#[test]
fn in_methods_and_specializations() {
    check(
        r#"module t;
  typedef struct { int i; string s; } e_t;
  class B; static e_t q[$];
    static task put(int k, e_t v); q[k] <= v; v.i = 0; endtask
    task local_put(int k); e_t l; l.i = 70 + k; l.s = "local"; q[k] <= l; l.i = 0; endtask
  endclass
  class D extends B; task kid(e_t v); q[0] <= v; endtask endclass
  class P #(int N = 1); static e_t q[$]; static task put(e_t v); q[0] <= v; endtask endclass
  B b; D d; e_t v;
  initial begin
    repeat (2) begin B::q.push_back('{1, "z"}); P#(1)::q.push_back('{1, "z"}); P#(2)::q.push_back('{1, "z"}); end
    v = '{6, "abc"}; b = new; d = new;
    B::put(0, v); b.local_put(1);
    #1 $display("methods %0d %s %0d %s", B::q[0].i, B::q[0].s, B::q[1].i, B::q[1].s);
    d.kid('{7, "kid"}); b.q[1] <= v; #1 $display("handles %0d %s %0d %s", d.q[0].i, d.q[0].s, D::q[1].i, D::q[1].s);
    P#(1)::q[0] <= v; P#(2)::put('{8, "two"});
    #1 $display("specializations %0d %s %0d %s", P#(1)::q[0].i, P#(1)::q[0].s, P#(2)::q[0].i, P#(2)::q[0].s);
    for (int n = 0; n < 3000; n++) begin v.i = n; B::put(n % 2, v); #1; if (B::q[n % 2].i != n) $display("lost %0d", n); end
    $display("repeated %0d %0d", B::q[0].i, B::q[1].i);
  end
endmodule"#,
        &[
            "methods 6 abc 71 local",
            "handles 7 kid 6 abc",
            "specializations 6 abc 8 two",
            "repeated 2998 2999",
        ],
    );
}
