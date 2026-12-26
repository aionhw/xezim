fn check(src: &str, expected: &[&str]) {
    let result = xezim::simulate(src, 10_000).unwrap();
    let messages: Vec<_> = result.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(messages, expected);
}

/// IEEE 1800 §8.4, §11.4.11 (#2769).
#[test]
fn conditional_handles() {
    check(
        r#"
module top;
  class item; int id; function new(int id); this.id = id; endfunction endclass
  function automatic int rd(item b); return b == null ? -1 : b.id; endfunction
  class tab;
    item m [int], h;
    function int id_of(item b); return rd(b); endfunction
    function int assigned(int k); item b; b = m.exists(k) ? m[k] : null; return rd(b); endfunction
    function int initial_value(int k); item b = m.exists(k) ? m[k] : null; return rd(b); endfunction
    function int argument(int k); return id_of(m.exists(k) ? m[k] : null); endfunction
    function item result(int k); return m.exists(k) ? m[k] : m[0]; endfunction
    function int stored(int k); h = m.exists(k) ? m[k] : null; return rd(h); endfunction
  endclass
  tab t; int bad [5];
  initial begin
    t = new;
    for (int i = 0; i < 8; i++) t.m[i] = new(10 + i);
    for (int r = 0; r < 8; r++) for (int i = 0; i < 8; i++) begin
      bad[0] += t.assigned(i) != 10 + i;
      bad[1] += t.initial_value(i) != 10 + i;
      bad[2] += t.argument(i) != 10 + i;
      bad[3] += rd(t.result(i)) != 10 + i;
      bad[4] += t.stored(i) != 10 + i;
    end
    $display("%0d %0d %0d %0d %0d", bad[0], bad[1], bad[2], bad[3], bad[4]);
    $display("%s", bad.sum() == 0 ? "PASS" : "FAIL");
  end
endmodule
"#,
        &["0 0 0 0 0", "PASS"],
    );
}

/// IEEE 1800 §6.16, §11.4.11 (#2770).
#[test]
fn conditional_strings() {
    check(
        r#"
module top;
  class tab;
    string m [int];
    function string name(int k); return m.exists(k) ? m[k] : "none"; endfunction
    function string copy(int k); string s; s = k < 2 ? m[k] : m[0]; return s; endfunction
  endclass
  tab t; int bad = 0;
  initial begin
    t = new; t.m[0] = "first"; t.m[1] = "second";
    for (int r = 0; r < 48; r++)
      if (t.name(1) != "second" || t.name(7) != "none" || t.copy(1) != "second") bad++;
    $display("%s %s %s", t.name(1), t.name(7), t.copy(1));
    $display("%s", bad == 0 ? "PASS" : "FAIL");
  end
endmodule
"#,
        &["second none second", "PASS"],
    );
}

/// IEEE 1800 §8.25, §11.6.1 (#2771).
#[test]
fn specialized_elements() {
    check(
        r#"
module top;
  class pool #(type T = int); T q [$]; endclass
  class tab;
    pool #(int) p;
    function bit same(int i, int j); return p.q[i] == p.q[j]; endfunction
    function bit less(int i, int j); return p.q[i] < p.q[j]; endfunction
    function bit is_34(int i); return p.q[i] == 8'h34; endfunction
    function int marked(bit c); return {c ? p.q[0] : p.q[1], 4'h5}; endfunction
  endclass
  tab t; int bad = 0;
  initial begin
    t = new; t.p = new;
    t.p.q.push_back(32'h1234); t.p.q.push_back(32'h2234);
    for (int r = 0; r < 48; r++)
      if (t.same(0, 1) || !t.less(0, 1) || t.is_34(0) || t.marked(1) != 32'h12345) bad++;
    $display("%b %b %b %0h", t.same(0, 1), t.less(0, 1), t.is_34(0), t.marked(1));
    $display("%s", bad == 0 ? "PASS" : "FAIL");
  end
endmodule
"#,
        &["0 1 0 12345", "PASS"],
    );
}

/// §8.25, §11.6.1: the distinguishing bit is above a machine word (#2771).
#[test]
fn specialized_associative_elements() {
    check(
        r#"
module top;
  class pool #(type T = bit); T q [int]; endclass
  class tab;
    pool #(bit [64:0]) p;
    function bit same(int i, int j); return p.q[i] === p.q[j]; endfunction
    function bit less(int i, int j); return p.q[i] < p.q[j]; endfunction
    function bit different(int i,int j); return p.q[i] != p.q[j]; endfunction
  endclass
  tab t; int bad = 0;
  initial begin
    t = new; t.p = new;
    t.p.q[0]=65'h34; t.p.q[1]=65'h1_0000_0000_0000_0034;
    for (int r = 0; r < 48; r++)
      if (t.same(0, 1) || !t.less(0, 1) || !t.different(0,1)) bad++;
    $display("bad %0d", bad);
  end
endmodule
"#,
        &["bad 0"],
    );
}
