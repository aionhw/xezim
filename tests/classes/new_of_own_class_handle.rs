//! §8.7, §8.12: `new(h)` runs the constructor, also where `h` is a handle of
//! the class it builds; only `new h` copies. A declaration initializer took the
//! first for the second.

use xezim::simulate;

fn lines(body: &str) -> Vec<String> {
    let src = format!(
        r#"
module top;
  class node;
    static int made;
    node nx; int v;
    function new(node n = null); made++; nx = n; v = made; endfunction
    function node wrap; node r = new(this); return r; endfunction
    function node dup; node r = new this; return r; endfunction
  endclass
  class holder;
    node m; node q[$];
    function node of_member; node r = new(m); return r; endfunction
    function node of_element; automatic node r = new(q[0]); return r; endfunction
  endclass
  class item; string s; function new(int n); s = $sformatf("i%0d", n); endfunction endclass
  item k;
  function automatic node of_formal(node a); node r = new(a); return r; endfunction
  function void show(node n, node src); $display("T|%0d %0d", n.v, n.nx == src); endfunction
  initial begin
    automatic node a = new;
    automatic node b = new(a);
    automatic holder h = new;
    node e; node arr[2];
    h.m = a; h.q.push_back(b);
    {body}
  end
endmodule
"#
    );
    let sim = simulate(&src, 1000).expect("simulate failed");
    let out = sim.output.iter().map(|o| o.message.clone());
    out.filter(|l| l.starts_with("T|")).collect()
}

#[test]
fn parentheses_construct() {
    for body in [
        "begin automatic node z = new(a); show(z, a); end",
        "begin automatic node z = new(h.m); show(z, a); end",
        "arr[0] = a; begin automatic node z = new(arr[0]); show(z, a); end",
        "#1; begin automatic node z = new(a); #1 show(z, a); end",
        "e = new(a); show(e, a);",
        "arr[1] = new(a); show(arr[1], a);",
        "h.q[0] = new(a); show(h.q[0], a);",
        "h.m = new(h.m); show(h.m, a);",
        "e = a.wrap(); show(e, a);",
        "e = h.of_member(); show(e, a);",
        "e = h.of_element(); show(e, b);",
        "e = of_formal(a); show(e, a);",
    ] {
        assert_eq!(lines(body), ["T|3 1"], "{body}");
    }
}

#[test]
fn no_parentheses_copy() {
    for body in [
        "begin automatic node z = new b; show(z, a); end",
        "begin automatic node z = new h.q[0]; show(z, a); end",
        "e = new b; show(e, a);",
        "arr[0] = new b; show(arr[0], a);",
        "e = b.dup(); show(e, a);",
    ] {
        assert_eq!(lines(body), ["T|2 1"], "{body}");
    }
}

/// §12.7.1: `k` is the loop's `int`, not the module's handle.
#[test]
fn an_int_that_hides_a_handle_is_passed_by_value() {
    for wait in ["", "#1"] {
        let out = lines(&format!(
            r#"k = new(12);
               for (int k = 0; k < 8; k++) begin {wait};
                 begin automatic item j = new(k); $display("T|%s", j.s); end
               end"#
        ));
        let want: Vec<String> = (0..8).map(|i| format!("T|i{i}")).collect();
        assert_eq!(out, want, "wait `{wait}`");
    }
}
