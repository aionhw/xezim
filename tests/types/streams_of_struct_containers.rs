//! IEEE 1800-2023 §11.4.14, §6.24.3: an unpacked structure streams member by
//! member, also when an array, a queue or an object holds it.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// Elements and whole containers on the right.
#[test]
fn operands() {
    let got = lines(
        r#"
module top;
  typedef struct {byte a; byte b;} s_t;
  class C; s_t sa[2]; s_t q[$]; s_t one; endclass
  s_t sa[2], sq[$], aa[string]; C c = new; bit [15:0] v, x, y; bit [31:0] w;
  initial begin
    sa[0] = '{8'h11, 8'h22}; sa[1] = '{8'h31, 8'h42};
    sq.push_back('{8'h61, 8'h72}); aa["k"] = '{8'h0a, 8'h0b};
    c.sa[1] = '{8'h13, 8'h24}; c.q.push_back('{8'h15, 8'h26}); c.one = '{8'h17, 8'h28};
    v = {>>{sa[1]}}; w = {>>{sa}}; $display("T|%h %h", v, w);
    v = {>>{sq[0]}}; x = {>>{sq}}; $display("T|%h %h", v, x);
    v = {>>{aa["k"]}}; $display("T|%h", v);
    v = {>>{c.sa[1]}}; x = {>>{c.q[0]}}; y = {>>{c.one}}; $display("T|%h %h %h", v, x, y);
    w = {<<8{sa}}; $display("T|%h", w);
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            "3142 11223142",
            "6172 6172",
            "0a0b",
            "1324 1526 1728",
            "42312211",
        ]
    );
}

/// Containers and class properties on the left, and an assignment of a stream
/// to them.
#[test]
fn targets() {
    let got = lines(
        r#"
module top;
  typedef struct {byte a; byte b;} s_t;
  class C; s_t st; endclass
  s_t sa[2], sq[$], sd[]; C c = new;
  initial begin
    {>>{sa}} = 32'ha1b2c3d4; $display("T|%h %h %h %h", sa[0].a, sa[0].b, sa[1].a, sa[1].b);
    sq = {>>{32'h01020304}}; $display("T|%0d %h %h %h %h", sq.size(), sq[0].a, sq[0].b, sq[1].a, sq[1].b);
    sd = {>>{32'h05060708}}; $display("T|%0d %h %h %h %h", sd.size(), sd[0].a, sd[0].b, sd[1].a, sd[1].b);
    {>>{c.st}} = 16'h7788; $display("T|%h %h", c.st.a, c.st.b);
    c.st = {>>{16'h99aa}}; $display("T|%h %h", c.st.a, c.st.b);
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            "a1 b2 c3 d4",
            "2 01 02 03 04",
            "2 05 06 07 08",
            "77 88",
            "99 aa",
        ]
    );
}

/// A bit-stream cast from and to an unpacked structure.
#[test]
fn casts() {
    let got = lines(
        r#"
module top;
  typedef struct {byte a; byte b;} s_t;
  typedef bit [15:0] w_t; typedef byte b2_t [2];
  s_t st = '{8'h12, 8'h34}, s2; w_t v; b2_t f;
  initial begin
    v = w_t'(st); s2 = s_t'(16'h5678); f = b2_t'(st);
    $display("T|%h %h %h %h %h", v, s2.a, s2.b, f[0], f[1]);
  end
endmodule
"#,
    );
    assert_eq!(got, ["1234 56 78 12 34"]);
}
