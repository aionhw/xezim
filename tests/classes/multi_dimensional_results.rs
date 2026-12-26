//! Functions that return multi-dimensional fixed arrays (§13.4.1, §7.4.5).

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// Elements written under a loop to the variable named like the function are
/// returned.
#[test]
fn filled_through_the_function_name() {
    let got = lines(
        r#"
module top;
  typedef int a2_t[2][3]; typedef logic [7:0] a3_t[2][2][2];
  function automatic a2_t f2(); foreach (f2[i, j]) f2[i][j] = i * 10 + j; endfunction
  function a2_t s2(int k); for (int i = 0; i < 2; i++) s2[i][k] = i + k; endfunction
  function automatic a3_t f3(); foreach (f3[i, j, k]) f3[i][j][k] = 8'(i * 4 + j * 2 + k); endfunction
  class C; static function a2_t g(); foreach (g[i, j]) g[i][j] = i + j; endfunction function a3_t h(); foreach (h[i, j, k]) h[i][j][k] = 8'(i + j + k); endfunction endclass
  a2_t m; a3_t n; C c = new;
  initial begin
    m = f2(); $display("T|%p", m); m = s2(1); $display("T|%0d %0d", m[0][1], m[1][1]);
    n = f3(); $display("T|%0d %0d", n[1][0][1], n[1][1][1]); m = C::g(); $display("T|%0d", m[1][2]); n = c.h(); $display("T|%0d", n[1][1][1]);
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        ["'{'{0, 1, 2}, '{10, 11, 12}}", "1 2", "5 7", "3", "3",]
    );
}

/// A result is indexed in every dimension, and passed to a formal of its
/// type.
#[test]
fn indexed_and_passed_on() {
    let got = lines(
        r#"
module top;
  typedef int a2_t[2][3]; typedef int d2_t[1:0][3:1]; typedef int iq_t[$]; typedef struct { int a; int b[2]; } s_t; typedef s_t sa_t[2];
  int calls = 0;
  function automatic a2_t f2(); a2_t r; calls++; foreach (r[i, j]) r[i][j] = i * 10 + j; return r; endfunction
  function automatic d2_t g2(); return '{'{1, 2, 3}, '{4, 5, 6}}; endfunction
  function automatic sa_t sa(); return '{'{1, '{2, 3}}, '{4, '{5, 6}}}; endfunction
  function automatic int at(a2_t a, int i, int j); return a[i][j]; endfunction
  function automatic int atd(d2_t a, int i, int j); return a[i][j]; endfunction
  class C; function a2_t h(); return '{'{1, 2, 3}, '{4, 5, 6}}; endfunction endclass C c = new;
  initial begin
    $display("T|%0d %0d %0d", f2()[1][1], f2()[0][2], calls); $display("T|%0d %0d", at(f2(), 1, 2), at(f2(), 0, 1));
    $display("T|%0d %0d %0d", g2()[1][3], g2()[0][1], atd(g2(), 1, 1)); $display("T|%0d %0d", c.h()[1][0], at(c.h(), 0, 2));
    $display("T|%0d %0d", sa()[1].a, sa()[0].b[1]);
  end
endmodule
"#,
    );
    assert_eq!(got, ["11 2 2", "12 1", "1 6 3", "4 3", "4 3",]);
}
