//! §6.16, §7.2: a `string` member of a struct in a collection of a class takes
//! the whole text of an assignment, whatever the length of its present text.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 100_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn blocking() {
    check(
        r#"module t;
  typedef struct { int i; string s; string a[2]; } st;
  typedef struct { st n; string s; } ot;
  class P #(type T = int); T q[$]; endclass
  class C;
    st q[$]; st d[]; ot o[$]; st aa[string]; static st sq[$]; static st sf[2];
    function void m(string x); q[0].s = x; sq[0].s = x; sf[0].a[0] = x; endfunction
  endclass
  C c; P#(st) p; st w; ot v; string x;
  initial begin
    w = '{1, "z", '{"p", "r"}}; v = '{w, "y"}; c = new; p = new;
    c.q.push_back(w); c.d = new[1]; c.d[0] = w; c.o.push_back(v); c.aa["k"] = w;
    C::sq.push_back(w); C::sf[0] = w; p.q.push_back(w);
    c.q[0].s = "abc"; c.d[0].s = "abc"; c.o[0].s = "abc"; c.o[0].n.s = "abc";
    C::sq[0].s = "abc"; C::sf[0].s = "abc"; p.q[0].s = "abc";
    $display("%s %s %s %s %s %s %s", c.q[0].s, c.d[0].s, c.o[0].s, c.o[0].n.s,
             C::sq[0].s, C::sf[0].s, p.q[0].s);
    c.q[0].a[1] = "abc"; c.o[0].n.a[1] = "abc"; c.aa["k"].a[1] = "abc";
    C::sq[0].a[1] = "abc"; C::sf[0].a[1] = "abc";
    $display("%s %s %s %s %s", c.q[0].a[1], c.o[0].n.a[1], c.aa["k"].a[1],
             C::sq[0].a[1], C::sf[0].a[1]);
    c.q[0].s = "hi"; C::sf[0].s = "";
    $display("%0d %0d %0d", c.q[0].s.len(), c.q[0].s == "hi", C::sf[0].s.len());
    c.m("method"); $display("%s %s %s", c.q[0].s, C::sq[0].s, C::sf[0].a[0]);
    c.q[0].s = {c.q[0].s, "+more"}; $sformat(C::sq[0].s, "%0d-%s", 12345, "xx");
    $display("%s %s", c.q[0].s, C::sq[0].s);
    x = {200{"q"}}; c.q[0].s = x; C::sq[0].s = x;
    $display("%0d %0d %0d", c.q[0].s.len(), C::sq[0].s.len(), c.q[0].i);
  end
endmodule"#,
        &[
            "abc abc abc abc abc abc abc",
            "abc abc abc abc abc",
            "2 1 0",
            "method method method",
            "method+more 12345-xx",
            "200 200 1",
        ],
    );
}

/// §10.4.2: the queued value keeps its length too, also for a variable of the
/// module.
#[test]
fn nonblocking() {
    check(
        r#"module t;
  typedef struct { int i; string s; string a[2]; } st;
  class C;
    st q[$]; st aa[string]; static st sq[$]; static st sf[2];
    task m(string x); q[0].s <= x; sq[0].a[0] <= x; #1; endtask
  endclass
  C c; st w; st maa[string]; string x;
  initial begin
    w = '{1, "z", '{"p", "r"}}; c = new; c.q.push_back(w); c.aa["k"] = w;
    C::sq.push_back(w); C::sf[0] = w; maa["k"] = w;
    c.q[0].s <= "abc"; c.aa["k"].s <= "abc"; C::sq[0].s <= "abc"; C::sf[0].s <= "abc";
    maa["k"].s <= "abc";
    #1 $display("%s %s %s %s %s", c.q[0].s, c.aa["k"].s, C::sq[0].s, C::sf[0].s, maa["k"].s);
    c.q[0].a[1] <= "abc"; c.aa["k"].a[1] <= "abc"; C::sq[0].a[1] <= "abc";
    C::sf[0].a[1] <= "abc"; maa["k"].a[1] <= "abc"; c.q[0].s <= #1 "delayed";
    #2 $display("%s %s %s %s %s %s", c.q[0].a[1], c.aa["k"].a[1], C::sq[0].a[1],
                C::sf[0].a[1], maa["k"].a[1], c.q[0].s);
    c.m("method"); $display("%s %s", c.q[0].s, C::sq[0].a[0]);
    x = {200{"q"}}; c.q[0].s <= x; maa["k"].s <= x; C::sq[0].s <= "hi";
    #1 $display("%0d %0d %0d", c.q[0].s.len(), maa["k"].s.len(), C::sq[0].s.len());
  end
endmodule"#,
        &[
            "abc abc abc abc abc",
            "abc abc abc abc abc delayed",
            "method method",
            "200 200 2",
        ],
    );
}

/// §10.7: a member or signal of another type that shares the name of a
/// `string` member is still cut to its declared width.
#[test]
fn same_name_other_type() {
    check(
        r#"module sub; logic [7:0] s; endmodule
module t;
  typedef struct { int i; string s; } st;
  typedef struct { bit [7:0] s; bit [3:0] n; } ns;
  class C; ns q[$]; static ns sq[$]; st t[$]; endclass
  sub u(); C c; ns n; st w;
  initial begin
    n = '{8'h11, 4'h1}; w = '{1, "z"}; c = new; c.q.push_back(n); C::sq.push_back(n);
    c.t.push_back(w);
    u.s = 16'habcd; c.q[0].s = 16'habcd; C::sq[0].s = 16'habcd; c.t[0].s = "text";
    $display("%h %h %h %s", u.s, c.q[0].s, C::sq[0].s, c.t[0].s);
    u.s <= 16'h1234; c.q[0].s <= 16'h1234; C::sq[0].n <= 8'hab;
    #1 $display("%h %h %h", u.s, c.q[0].s, C::sq[0].n);
  end
endmodule"#,
        &["cd cd cd text", "34 34 b"],
    );
}
