//! Fixed arrays in structures that a block, a subroutine or an object holds,
//! copied whole (§7.2, §7.4.2, §7.6).

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// Descending and ascending members pair with the source from the left.
#[test]
fn copied_left_to_right() {
    let got = lines(
        r#"
module top;
  typedef struct { int k; byte r[3:0]; byte u[4]; } s_t; byte w[3:0] = '{5, 6, 7, 8}, v[4]; class C; s_t s; endclass C c = new; s_t q[$];
  function automatic void f(); s_t s; s.r = w; s.u = w; $display("T|%0d %0d %0d %0d", s.r[3], s.r[0], s.u[0], s.u[3]); s.r = s.u; v = s.r; $display("T|%0d %0d", v[0], s.r[3]); endfunction
  initial begin
    s_t s, t;
    s.r = w; s.u = w; $display("T|%0d %0d %0d %0d", s.r[3], s.r[0], s.u[0], s.u[3]);
    t = s; s.r = '{4{0}}; s.r = t.u; v = s.r; $display("T|%0d %0d %0d", t.r[3], s.r[3], v[0]); s.r = '{4{0}}; s.r <= w; #1 $display("T|%0d %0d", s.r[3], s.r[0]);
    f(); c.s.r = w; c.s.u = c.s.r; $display("T|%0d %0d %0d", c.s.r[3], c.s.u[0], c.s.u[3]); v = c.s.r; $display("T|%0d %0d", v[0], v[3]);
    q.push_back(s); q[0].r = v; $display("T|%0d %0d", q[0].r[3], q[0].r[0]);
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            "5 8 5 8", "5 5 5", "5 8", "5 8 5 8", "5 5", "5 5 8", "5 8", "5 8",
        ]
    );
}

/// A pattern or a whole array is stored in, and read from, a multi-
/// dimensional member.
#[test]
fn several_dimensions() {
    let got = lines(
        r#"
module top;
  typedef byte b_t[2][2]; typedef struct { int k; byte n[1:0][2]; byte o[2][2]; byte z[2][2][2]; } s_t; b_t b = '{'{1, 2}, '{3, 4}}, r; class C; s_t s; endclass C c = new;
  function automatic void f(); s_t s; s.n = b; r = s.n; $display("T|%0d %0d %p", s.n[1][0], s.n[0][1], r); endfunction
  initial begin
    s_t s, t;
    s.n = '{'{1, 2}, '{3, 4}}; s.o = b; $display("T|%0d %0d %0d %0d", s.n[1][0], s.n[0][1], s.o[0][0], s.o[1][1]);
    r = s.n; $display("T|%p", r); t = s; $display("T|%0d %0d", t.n[1][1], t.o[1][0]);
    s.z = '{'{'{1, 2}, '{3, 4}}, '{'{5, 6}, '{7, 8}}}; $display("T|%0d %0d", s.z[0][1][0], s.z[1][1][1]);
    f(); c.s.n = b; r = '{default: 0}; r = c.s.n; $display("T|%0d %0d %p", c.s.n[1][0], c.s.n[0][1], r);
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            "1 4 1 4",
            "'{'{1, 2}, '{3, 4}}",
            "2 3",
            "3 8",
            "1 4 '{'{1, 2}, '{3, 4}}",
            "1 4 '{'{1, 2}, '{3, 4}}",
        ]
    );
}
