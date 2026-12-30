//! §7.2.1, §13.5: an unpacked struct passed to a subroutine carries its queue,
//! dynamic and associative array members, in for `input`, back for `output`
//! and both ways for `inout` and `ref`.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn class_methods() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; } st;
  typedef struct { int d[]; string s[$]; int m[string]; int g[][$]; st in; } all;
  class C;
    st a;
    function int sum(st p); return p.d.size()*100 + p.d.sum() + p.k; endfunction
    static function int ssum(st p); return p.d.size()*100 + p.d.sum(); endfunction
    function void put(output st o); o.d = '{5,6}; o.k = 1; endfunction
    function void add(inout st o); o.d.push_back(7); o.k++; endfunction
    function void radd(ref st o); o.d.push_back(8); o.k++; endfunction
    function int own(st p); p.d.push_back(1); return p.d.size(); endfunction
    function void copy(input all i, output all o); o = i; endfunction
    function int pair(st p, st q); return p.d[0]*10 + q.d[0]; endfunction
    function st mk(int n); st l; l.d = '{n,n}; l.k = 0; return l; endfunction
    function int down(st p, int n);
      st q; q = p; q.d.push_back(n);
      return n == 0 ? p.d.size() : down(q, n-1)*10 + p.d.size();
    endfunction
    function int mine(); add(a); return sum(a); endfunction
  endclass
  C c; st v, p, q; all x, y;
  initial begin
    c = new; v.d = '{1,2}; v.k = 5; c.a.d = '{3,4,5};
    $display("input %0d %0d %0d", c.sum(v), C::ssum(v), c.sum(c.a));
    v.d = '{9}; c.put(v); $display("output %p", v);
    c.add(v); $display("inout %p", v);
    c.radd(v); $display("ref %p", v);
    $display("by value %0d %0d", c.own(v), v.d.size());
    c.put(c.a); $display("object %p", c.a);
    $display("own property %0d", c.mine());
    x.d = '{1}; x.s = '{"a","b"}; x.m["p"] = 1; x.g = '{'{1}, '{2,3}}; x.in.d = '{6,7};
    y.m["old"] = 1; c.copy(x, y); $display("every kind %p %p %p %p %p", y.d, y.s, y.m, y.g, y.in.d);
    p.d = '{1}; q.d = '{2}; $display("crossed names %0d", c.pair(q, p));
    $display("pattern %0d call %0d", c.sum('{'{1,1,2}, 0}), c.sum(c.mk(4)));
    v.d = '{1,2}; $display("recursive %0d", c.down(v, 2));
  end
endmodule"#,
        &[
            "input 208 203 312",
            "output '{d:'{5, 6}, k:1}",
            "inout '{d:'{5, 6, 7}, k:2}",
            "ref '{d:'{5, 6, 7, 8}, k:3}",
            "by value 5 4",
            "object '{d:'{5, 6}, k:1}",
            "own property 320",
            "every kind '{1} '{\"a\", \"b\"} '{\"p\":1} '{'{1}, '{2, 3}} '{6, 7}",
            "crossed names 21",
            "pattern 304 call 208",
            "recursive 432",
        ],
    );
}

#[test]
fn module_subroutines() {
    check(
        r#"module t;
  typedef struct { int d[$]; int k; } st;
  typedef struct { int m[string]; int g[][$]; st in; } all;
  class C; st s; all z; st fa[2]; endclass
  function automatic int sum(st p); return p.d.size()*100 + p.d.sum(); endfunction
  function automatic void put(output st o); o.d = '{5,6}; o.k = 1; endfunction
  function automatic void copy(input all i, output all o); o = i; endfunction
  task automatic late(inout st o); #1 o.d.push_back(7); endtask
  C c; all x, y;
  initial begin
    c = new; c.s.d = '{3,4,5}; c.fa[1].d = '{1,1};
    $display("input %0d %0d", sum(c.s), sum(c.fa[1]));
    put(c.z.in); $display("nested %p %0d", c.z.in.d, c.z.in.k);
    late(c.s); $display("task %p", c.s.d);
    x.m["p"] = 1; x.g = '{'{1}, '{2,3}}; copy(x, y); $display("kinds %p %p", y.m, y.g);
    $display("pattern %0d", sum('{'{1,1,2}, 0}));
  end
endmodule"#,
        &[
            "input 312 202",
            "nested '{5, 6} 1",
            "task '{3, 4, 5, 7}",
            "kinds '{\"p\":1} '{'{1}, '{2, 3}}",
            "pattern 304",
        ],
    );
}

/// §13.5, §23.9: a formal or local named like a module variable is its own
/// variable: the module's keeps its members.
#[test]
fn formals_named_like_a_module_variable() {
    check(
        r#"module t;
  typedef struct { int q[$]; } in_st;
  typedef struct { int d[$]; int y[]; string s[$]; int g[$][$]; in_st n; } st;
  class C;
    function int read(st v); return v.d.size()*10 + v.y.size(); endfunction
    function int grow(st v); repeat (90) v.d.push_back(1); return v.d.size(); endfunction
    function void clear(st v); v.d.delete(); v.s.delete(); endfunction
    static function int count(st v); return v.d.size(); endfunction
    function int local_named(); st v; v.d.push_back(9); return v.d.size(); endfunction
    function int down(st v, int n);
      if (n == 0) return v.d.size();
      v.d.push_back(n);
      return down(v, n-1)*10 + v.d.size();
    endfunction
  endclass
  function automatic int mread(st v); v.d.push_back(3); return v.d.size(); endfunction
  C c; st v, w; int size, total, r;
  always_comb size = v.d.size();
  always_comb total = v.d.sum();
  task show(string what);
    #1 $display("%s %0d: %p %0d %0d", what, r, v, size, total);
  endtask
  initial begin
    c = new;
    v.d = '{1,2}; v.y = '{3,4}; v.s = '{"a","b"}; v.g = '{'{1,2},'{3}}; v.n.q = '{4,5};
    w.d = '{7}; w.y = '{8}; w.s = '{"z"}; w.g = '{'{9}}; w.n.q = '{6};
    r = c.read(w); show("read");
    r = c.grow(w); show("grow");
    r = 0; c.clear(w); show("clear");
    r = C::count(w); show("static");
    r = c.local_named(); show("local");
    r = c.down(w, 2); show("recursive");
    r = mread(w); show("module");
    r = c.read(v); show("same");
    v.d.push_back(3); r = v.d.size(); $display("then %0d %p", r, v.d);
  end
endmodule"#,
        &["read 11", "grow 91", "clear 0", "static 1", "local 1", "recursive 332", "module 2", "same 22"]
            .iter()
            .map(|what| {
                format!(
                    "{what}: '{{d:'{{1, 2}}, y:'{{3, 4}}, s:'{{\"a\", \"b\"}}, \
                     g:'{{'{{1, 2}}, '{{3}}}}, n:'{{q:'{{4, 5}}}}}} 2 3"
                )
            })
            .chain(["then 3 '{1, 2, 3}".to_string()])
            .collect::<Vec<_>>()
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    );
}
