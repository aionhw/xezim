//! §7.2.1, §10.9, §13.5: a struct used as an item of an assignment pattern
//! argument brings its queue, dynamic and associative array members, and a
//! struct argument has them on every call.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn pattern_arguments() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; } st;
  typedef struct { int a; string s; } pl;
  st v, w, sq[$]; pl p; int n;
  function automatic st mk(int a); st r; n++; r.d.push_back(a); r.k = a; return r; endfunction
  function automatic void q(string t, st z[$]); $display("%s %p", t, z); z[0].d.push_back(99); endfunction
  function void dy(string t, st y[]); $display("%s %p", t, y); endfunction
  function void pq(string t, pl x[$]); $display("%s %p", t, x); endfunction
  task tq(string t, st u[$]); #1; $display("%s %p", t, u); endtask
  class C; st h[$];
    function new(st i[$] = '{}); h = i; endfunction
    function void m(string t, st j[$]); h = j; $display("%s %p", t, h); endfunction
  endclass
  C c;
  initial begin
    v.d = '{1,2}; v.k = 3; w.d = '{4}; w.k = 5; p = '{1,"ab"}; sq = '{w};
    q("queue", '{v, w}); $display("source kept %p", v);
    q("other names", '{sq[0], 1 ? v : w}); q("nested pattern", '{'{'{8}, 8}, v});
    q("calls", '{mk(6), mk(7)}); $display("called %0d", n);
    dy("dynamic", '{v, w}); pq("plain struct", '{p, '{3,"c"}}); tq("task", '{w, v});
    c = new('{v, w}); $display("constructor %p", c.h); c.m("method", '{w});
  end
endmodule"#,
        &[
            "queue '{'{d:'{1, 2}, k:3}, '{d:'{4}, k:5}}",
            "source kept '{d:'{1, 2}, k:3}",
            "other names '{'{d:'{4}, k:5}, '{d:'{1, 2}, k:3}}",
            "nested pattern '{'{d:'{8}, k:8}, '{d:'{1, 2}, k:3}}",
            "calls '{'{d:'{6}, k:6}, '{d:'{7}, k:7}}",
            "called 2",
            "dynamic '{'{d:'{1, 2}, k:3}, '{d:'{4}, k:5}}",
            "plain struct '{'{a:1, s:\"ab\"}, '{a:3, s:\"c\"}}",
            "task '{'{d:'{4}, k:5}, '{d:'{1, 2}, k:3}}",
            "constructor '{'{d:'{1, 2}, k:3}, '{d:'{4}, k:5}}",
            "method '{'{d:'{4}, k:5}}",
        ],
    );
}

#[test]
fn typedef_of_a_struct_array() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; } st;
  typedef st stq[$]; typedef st stf[2];
  st v, w; stq sq; stf f;
  function void a(string t, stq z); $display("%s %0d %p", t, z.size(), z); endfunction
  function void g(string t, stf y); $display("%s %p %p", t, y[0], y[1]); endfunction
  class C; function void m(string t, stq x); $display("%s %0d %p", t, x.size(), x); endfunction endclass
  C c;
  initial begin
    c = new; v.d = '{1,2}; v.k = 3; w.d = '{4}; w.k = 5; sq.push_back(v); f = '{w, v};
    a("queue", sq); a("queue pattern", '{v, w}); g("fixed", f); g("fixed pattern", '{v, w});
    c.m("method", sq); c.m("method pattern", '{w, v});
  end
endmodule"#,
        &[
            "queue 1 '{'{d:'{1, 2}, k:3}}",
            "queue pattern 2 '{'{d:'{1, 2}, k:3}, '{d:'{4}, k:5}}",
            "fixed '{d:'{4}, k:5} '{d:'{1, 2}, k:3}",
            "fixed pattern '{d:'{1, 2}, k:3} '{d:'{4}, k:5}",
            "method 1 '{'{d:'{1, 2}, k:3}}",
            "method pattern 2 '{'{d:'{4}, k:5}, '{d:'{1, 2}, k:3}}",
        ],
    );
}

#[test]
fn repeated_calls() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; } st;
  st v; int n;
  function automatic int f(st z);
    n = 0; foreach (z.d[i]) n += z.d[i];
    z.d.push_back(5); z.d.push_front(6); return n * 100 + z.d.size() * 10 + z.d[$];
  endfunction
  function void h(st y); $display("%p %p", y.d, y); endfunction
  initial begin
    v.d = '{1,2}; v.k = 3;
    repeat (3) $display("%0d", f(v));
    repeat (2) h(v);
  end
endmodule"#,
        &[
            "345",
            "345",
            "345",
            "'{1, 2} '{d:'{1, 2}, k:3}",
            "'{1, 2} '{d:'{1, 2}, k:3}",
        ],
    );
}
