//! IEEE 1800-2023 §20.7: array queries of an element of a queue, dynamic or
//! associative array, and of a string array property of a class.
//!
//! * `$size(q[0])` of `logic [3:0][7:0] q[$]` was the element's 32 bits and
//!   `$size(q[0], 2)` was x, although `$size(q, 2)` was right.
//! * `$size(h.s)` of `string s[3]` was the length of a string, 0.

use xezim::simulate;

fn messages(src: &str) -> Vec<String> {
    let sim = simulate(src, 1_000).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn collection_element_has_its_declared_packed_dimensions() {
    let msgs = messages(
        r#"
module top;
  typedef logic [3:0][7:0] p_t;
  class C; p_t q[$]; p_t d[]; p_t a[int]; int i[$]; endclass
  C c; p_t q[$], d[], a[string]; p_t r[$][2]; logic [11:4] v[$]; logic [0:7] u[$];
  int i[$]; string s[$];
  initial begin
    c = new; c.q.push_back(0); c.d = new[1]; c.a[4] = 0; c.i.push_back(0);
    q.push_back(0); d = new[1]; a["k"] = 0; r.push_back('{0, 0});
    v.push_back(0); u.push_back(0); i.push_back(0); s.push_back("abcde");
    $display("%0d %0d %0d", $size(q[0]), $size(q[0], 2), $size(q[0], 3));
    $display("%0d %0d %0d %0d", $size(d[0]), $size(d[0], 2), $size(a["k"]), $size(a["k"], 2));
    $display("%0d %0d %0d %0d", $size(c.q[0]), $size(c.q[0], 2), $size(c.d[0], 2), $size(c.a[4]));
    $display("%0d %0d %0d %0d", $left(q[0]), $right(q[0]), $left(q[0], 2), $right(q[0], 2));
    $display("%0d %0d %0d", $left(v[0]), $right(v[0]), $increment(v[0]));
    $display("%0d %0d %0d", $left(u[0]), $right(u[0]), $increment(u[0]));
    $display("%0d %0d %0d %0d", $size(r[0]), $size(r[0], 2), $size(r[0][1]), $size(q[0][1]));
    $display("%0d %0d %0d", $size(i[0]), $size(c.i[0]), $size(s[0]));
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        msgs,
        [
            "4 8 x", "4 8 4 8", "4 8 8 4", "3 0 7 0", "11 4 1", "0 7 -1", "2 4 4 8", "32 32 5",
        ]
    );
}

#[test]
fn string_array_property_has_its_declared_range() {
    let msgs = messages(
        r#"
module top;
  class B;
    string s[3]; string m[2][3]; string up[2:5]; string dn[5:2]; string one; static string st[4];
    function int size_of(); return $size(this.s); endfunction
  endclass
  class C #(int N = 6) extends B; string p[N]; B kid; endclass
  C #() c; int n;
  initial begin
    c = new; c.kid = new; c.s[1] = "abcd"; c.one = "hello";
    $display("%0d %0d %0d %0d", $size(c.s), $left(c.s), $right(c.s), $increment(c.s));
    $display("%0d %0d %0d", $size(c.m), $size(c.m, 2), $size(c.m[1]));
    $display("%0d %0d %0d %0d", $left(c.up), $right(c.up), $left(c.dn), $right(c.dn));
    $display("%0d %0d %0d %0d", $size(c.p), $size(c.kid.s), $size(B::st), c.size_of());
    $display("%0d %0d", $size(c.one), $size(c.s[1]));
    for (int i = 0; i < $size(c.s); i++) n++;
    $display("%0d", n);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        msgs,
        ["3 0 2 -1", "2 3 3", "2 5 5 2", "6 3 4 3", "5 4", "3"]
    );
}
