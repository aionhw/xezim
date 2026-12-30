//! §8.25: specializations of a class match when each value argument has the
//! same value, however it is written, after its conversion to the type of the
//! parameter (§6.20.2). Assigning between `C#(2 + 2)` and `C#(4)` handles was
//! rejected because the texts of the arguments differ.
use super::check_output::check;
use xezim::simulate;

/// `y = x` for `x` a `C#(a)` and `y` a `C#(b)`.
fn assign(params: &str, a: &str, b: &str) -> String {
    format!(
        r#"package pk; parameter N = 4; endpackage
module t;
  localparam LP = 4;
  localparam bit [3:0] NARROW = 20;
  class C #({params}); int n; endclass
  C#({a}) x; C#({b}) y;
  initial begin x = new; x.n = 5; y = x; $display("n %0d", y.n); end
endmodule"#
    )
}

#[test]
fn equal_values_are_one_type() {
    for (params, a, b) in [
        ("int V = 0", "2 + 2", "4"),
        ("int V = 0", "(4)", "4"),
        ("int V = 0", "3'd4", "4"),
        ("int V = 0", "8 / 2", "1 << 2"),
        ("int V = 0", "LP", "4"),
        ("int V = 0", "NARROW", "4"),
        ("int V = 0", "pk::N", "4"),
        ("int V = 0", "$clog2(16)", "4"),
        ("int V = 0", "4'shF", "-1"),
        ("int V = 0", ".V(4)", "4"),
        ("int V = 2 + 2", "", "4"),
        ("int V = 0, int W = 1", "4", "4, 1"),
        ("int V = 0, int W = V + 1", ".V(4)", "4, 5"),
        ("bit [3:0] V = 0", "20", "4"),
        ("byte V = 0", "200", "-56"),
        ("int W = 2, bit [W-1:0] V = 0", "4, 20", "4, 4"),
        ("V = 0", "2 + 2", "4"),
        ("V = 0", "LP", "4"),
    ] {
        check(&assign(params, a, b), &["n 5"]);
    }
}

#[test]
fn different_values_are_different_types() {
    for (params, a, b) in [
        ("int V = 0", "2 + 2", "5"),
        ("int V = 0", "LP", "5"),
        ("int V = 0", "NARROW", "20"),
        ("int V = 0", "", "4"),
        ("int V = 0, int W = 1", "4", "4, 2"),
        ("int V = 0, int W = 1", ".W(2)", "2"),
        ("bit [3:0] V = 0", "20", "5"),
        ("int W = 2, bit [W-1:0] V = 0", "6, 20", "6, 4"),
        ("V = 0", "LP", "5"),
        ("string S = \"\"", "\"a\"", "\"b\""),
        ("type T = int", "int", "string"),
    ] {
        let err = simulate(&assign(params, a, b), 10)
            .err()
            .unwrap_or_else(|| panic!("C#({a}) to C#({b}) of #({params}) was accepted"));
        assert!(err.contains("distinct specializations"), "C#({a}) to C#({b}): {err}");
    }
}

/// Elements of a queue and `ref` arguments follow the same rule (§6.22.2).
#[test]
fn collections_of_equal_specializations_match() {
    check(
        r#"module t;
  class C #(int V = 0); int n; endclass
  C#(2 + 2) q[$]; C#(4) r[$]; C#(4) x; C#(0) z[$]; C d[$];
  function automatic int size(ref C#(8 / 2) a[$]); return a.size(); endfunction
  initial begin
    x = new; x.n = 7; q.push_back(x); r = q; d = z;
    $display("%0d %0d %0d", r[0].n, size(q), d.size());
  end
endmodule"#,
        &["7 1 0"],
    );
}

/// The rule is the same for handles declared in a class or a package.
#[test]
fn handles_of_classes_and_packages_match() {
    for (params, a, b) in [
        ("int V = 0", "2 + 2", "4"),
        ("int V = 0", "LP", "LP"),
        ("int V = 0", "8'd4", "8'd4"),
        ("int V = 0", ".V(4)", ".V(4)"),
        ("bit [3:0] V = 0", "20", "4"),
        ("type T = int", ".T(int)", ".T(int)"),
    ] {
        check(
            &format!(
                r#"package pk;
  localparam LP = 4;
  class C #({params}); int n; endclass
  C#({a}) v;
  typedef C#({a}) c_t;
endpackage
module t;
  import pk::*;
  class K;
    C#({a}) p;
    function C#({a}) get(); return p; endfunction
    function int read(C#({a}) h); return h.n; endfunction
  endclass
  K k; c_t x; C#({b}) y;
  initial begin
    k = new; k.p = new; k.p.n = 1; y = k.p; $display("%0d", y.n);
    y = k.get(); $display("%0d %0d", y.n, k.read(y));
    v = new; v.n = 2; y = v; $display("%0d", y.n);
    x = new; x.n = 3; y = x; $display("%0d", y.n);
  end
endmodule"#
            ),
            &["1", "1 1", "2", "3"],
        );
    }
}

#[test]
fn handles_of_classes_keep_different_values_apart() {
    let src = r#"module t;
  class C #(int V = 0); int n; endclass
  class K; C#(2 + 2) p; endclass
  K k; C#(5) y;
  initial begin k = new; y = k.p; end
endmodule"#;
    let err = simulate(src, 10).err().expect("C#(4) to C#(5) was accepted");
    assert!(err.contains("distinct specializations"), "{err}");
}
