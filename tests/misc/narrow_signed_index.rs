//! A negative signed index narrower than 32 bits selects nothing (IEEE
//! 1800-2023 §7.4.6, §11.5.1): a read gives x and a store changes nothing,
//! except where the range has that negative label. Compiled code read the
//! index as its unsigned value, so `k = -1` of `logic signed [1:0] k`
//! addressed label 3, and the interpreter's stores did the same. Each
//! program runs in the default mode, with XEZIM_COMPILE_METHODS=0, with
//! XEZIM_TWO_STATE=0 and with XEZIM_JIT=1 (the JIT in a `--features jit`
//! build), except the last, which runs with the rustc backend. Each test
//! says where its expected lines come from.

const MODES: &[(&str, &str)] = &[
    ("", ""),
    ("XEZIM_COMPILE_METHODS", "0"),
    ("XEZIM_TWO_STATE", "0"),
    ("XEZIM_JIT", "1"),
];

/// Runs `src` (top `t`) in every mode and checks its `T|` lines.
fn check(tag: &str, src: &str, want: &[&str]) {
    let dir =
        std::env::temp_dir().join(format!("xezim_narrow_signed_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tb.sv"), src).unwrap();
    for &(key, val) in MODES {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"));
        cmd.current_dir(&dir)
            .args(["--no-cache", "tb.sv", "-s", "t"]);
        if !key.is_empty() {
            cmd.env(key, val);
        }
        let out = cmd.output().expect("spawn xezim");
        let text = String::from_utf8_lossy(&out.stdout);
        let got: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
        assert_eq!(got, want, "mode {key}={val}\n{text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Reads in a clocked block, an always_comb and continuous assignments,
/// with the index negative from the fifth edge on: a 1-D element and a
/// select of one, `[4:7]` and `[7:4]` arrays with a 3-bit index (whose
/// negative values read as 4 to 7), both dimensions of a 2-D array, a size
/// cast and `$signed`. Every read from the fifth edge on is x. Values from
/// the LRM: the same index as an `int`.
#[test]
fn negative_narrow_index_reads_x() {
    check(
        "rd",
        r#"
module t;
  logic [7:0] mem [0:3];
  logic [7:0] hi4 [4:7];
  logic [7:0] dsc [7:4];
  logic [7:0] m2 [0:1][0:3];
  logic signed [1:0] k;
  logic signed [2:0] k3;
  logic signed [0:0] b1;
  logic signed [5:0] s;
  logic [1:0] u2;
  logic clk = 0;
  logic [7:0] q1, q2, q3, q4, q7, c1, c2, a1, a2, a3;
  logic [3:0] q5;
  logic q6;
  always @(posedge clk) begin
    q1 <= mem[k];
    q2 <= hi4[k3];
    q3 <= m2[1][k];
    q4 <= m2[b1][1];
    q5 <= mem[k][3:0];
    q6 <= mem[k][0];
    q7 <= dsc[k3];
  end
  always_comb c1 = mem[2'(s)];
  always_comb c2 = m2[1][k];
  assign a1 = mem[k];
  assign a2 = hi4[k3];
  assign a3 = mem[$signed(u2)];
  initial begin
    for (int i = 0; i < 4; i++) begin
      mem[i] = 8'h10 + i;
      m2[0][i] = 8'h60 + i;
      m2[1][i] = 8'h64 + i;
    end
    for (int i = 4; i < 8; i++) begin
      hi4[i] = 8'h40 + i;
      dsc[i] = 8'h50 + i;
    end
    for (int n = 0; n < 6; n++) begin
      k = n < 4 ? 2'(1 - n % 2) : 2'(3 - n);
      k3 = n < 4 ? 3'(n) : 3'(n == 4 ? -4 : -1);
      b1 = n < 4 ? 1'b0 : 1'b1;
      u2 = 2'(k);
      s = n < 4 ? 6'(5 - n % 2) : 6'(11 - n);
      #1 clk = 1;
      #1 clk = 0;
      #1 $display("T|%0d %h %h %h %h %h %b %h %h %h %h %h %h", n, q1, q2, q3, q4, q5, q6, q7, c1, c2, a1, a2, a3);
    end
  end
endmodule
"#,
        &[
            "T|0 11 xx 65 61 1 1 xx 11 65 11 xx 11",
            "T|1 10 xx 64 61 0 0 xx 10 64 10 xx 10",
            "T|2 11 xx 65 61 1 1 xx 11 65 11 xx 11",
            "T|3 10 xx 64 61 0 0 xx 10 64 10 xx 10",
            "T|4 xx xx xx xx x x xx xx xx xx xx xx",
            "T|5 xx xx xx xx x x xx xx xx xx xx xx",
        ],
    );
}

/// Stores with an index that turns negative on the third edge: blocking
/// and nonblocking element stores, each alone in a clocked block (the
/// two-state path), a nonblocking 2-D store, bit stores into `[3:0]`,
/// `[0:3]`, `[7:4]` (3-bit index) and `[2:-1]` vectors, `+:` and `-:` stores,
/// and element, bit and dynamic-array stores in a loop. A negative index
/// changes nothing, except bit -1 of `[2:-1]` and the bits of a part select
/// that fall in the vector. Icarus Verilog 13.0 prints the same lines.
#[test]
fn negative_narrow_index_stores_nothing() {
    check(
        "st",
        r#"
module t;
  logic [7:0] m2 [0:1][0:3];
  logic [3:0] v;
  logic [7:4] w;
  logic [3:0] pv;
  logic [7:0] dn;
  logic [2:-1] ng;
  logic [7:0] lm [0:3];
  logic [3:0] lv;
  logic [7:0] ld [];
  logic [7:0] ma [0:3];
  logic [7:0] na [0:3];
  logic [0:3] av;
  logic signed [1:0] k;
  logic signed [2:0] k3;
  int n;
  logic clk = 0;
  always @(posedge clk) begin
    m2[1][k] <= 8'hc0 + 8'(n);
    v[k] = 1'b1;
    w[k3] <= 1'b1;
    pv[k +: 2] = 2'b10;
    dn[k3 -: 2] = 2'b11;
    ng[k] = 1'b1;
    av[k] = 1'b1;
  end
  always @(posedge clk) ma[k] = 8'ha0 + 8'(n);
  always @(posedge clk) na[k] <= 8'hb0 + 8'(n);
  initial begin
    for (int i = 0; i < 4; i++) begin
      m2[1][i] = 8'h64 + i;
      lm[i] = 8'h30 + i;
      ma[i] = 8'h50 + i;
      na[i] = 8'h70 + i;
    end
    ld = new[4];
    foreach (ld[i]) ld[i] = 8'h40 + i;
    v = '0; av = '0; w = '0; pv = '0; dn = '0; ng = '0; lv = '0;
    for (n = 0; n < 4; n++) begin
      k = 2'(1 - n);
      k3 = n < 2 ? 3'(3 - 3 * n) : 3'(n == 2 ? -4 : -1);
      #1 clk = 1;
      #1 clk = 0;
      for (int j = 0; j < 1; j++) begin
        lm[k] = 8'he0 + 8'(n);
        lv[k] = 1'b1;
        ld[k] = 8'hf0 + 8'(n);
      end
      #1 $display("T|%0d %h %h %h %h %b %b %b %b %b", n,
        m2[1][0], m2[1][1], m2[1][2], m2[1][3], v, w, pv, dn, ng);
      $display("T|%0d %h %h %h %h %b %h %h %h %h", n, lm[0], lm[1], lm[2], lm[3], lv, ld[0], ld[1], ld[2], ld[3]);
      $display("T|%0d %h %h %h %h %h %h %h %h %b", n, ma[0], ma[1], ma[2], ma[3], na[0], na[1], na[2], na[3], av);
    end
  end
endmodule
"#,
        &[
            "T|0 64 c0 66 67 0010 0000 0100 00001100 0100",
            "T|0 30 e0 32 33 0010 40 f0 42 43",
            "T|0 50 a0 52 53 70 b0 72 73 0100",
            "T|1 c1 c0 66 67 0011 0000 0110 00001101 0110",
            "T|1 e1 e0 32 33 0011 f1 f0 42 43",
            "T|1 a1 a0 52 53 b1 b0 72 73 1100",
            "T|2 c1 c0 66 67 0011 0000 0111 00001101 0111",
            "T|2 e1 e0 32 33 0011 f1 f0 42 43",
            "T|2 a1 a0 52 53 b1 b0 72 73 1100",
            "T|3 c1 c0 66 67 0011 0000 0111 00001101 0111",
            "T|3 e1 e0 32 33 0011 f1 f0 42 43",
            "T|3 a1 a0 52 53 b1 b0 72 73 1100",
        ],
    );
}

/// The interpreter's stores: straight-line element, bit and dynamic-array
/// stores in an initial block, stores in a function, and a store to an
/// automatic local array. A negative index changes nothing. Icarus Verilog
/// 13.0 prints the same lines.
#[test]
fn negative_narrow_index_interpreted_stores_nothing() {
    check(
        "in",
        r#"
module t;
  logic [7:0] mem [0:3];
  logic [3:0] v;
  logic [7:0] d [];
  logic signed [1:0] k;
  function automatic logic [7:0] lf(logic signed [1:0] x);
    logic [7:0] la [0:3];
    for (int z = 0; z < 4; z++) la[z] = 8'h30 + z;
    la[x] = 8'h99;
    return la[3] ^ la[2];
  endfunction
  function automatic void gs(logic signed [1:0] x);
    mem[x] = 8'h77;
    v[x] = 1'b1;
  endfunction
  initial begin
    for (int i = 0; i < 4; i++) mem[i] = 8'h10 + i;
    d = new[4];
    foreach (d[i]) d[i] = 8'h20 + i;
    v = '0;
    k = 1;
    mem[k] = 8'ha1; v[k] = 1'b1; d[k] = 8'hd1;
    $display("T|a %h %h %h %h %b %h %h %h %h %h", mem[0], mem[1], mem[2], mem[3], v, d[0], d[1], d[2], d[3], lf(k));
    k = -1;
    mem[k] = 8'ha2; v[k] = 1'b1; d[k] = 8'hd2;
    $display("T|b %h %h %h %h %b %h %h %h %h %h", mem[0], mem[1], mem[2], mem[3], v, d[0], d[1], d[2], d[3], lf(k));
    k = -2;
    mem[k] = 8'ha3; v[k] = 1'b1; d[k] = 8'hd3;
    gs(k);
    $display("T|c %h %h %h %h %b %h %h %h %h %h", mem[0], mem[1], mem[2], mem[3], v, d[0], d[1], d[2], d[3], lf(k));
  end
endmodule
"#,
        &[
            "T|a 10 a1 12 13 0010 20 d1 22 23 01",
            "T|b 10 a1 12 13 0010 20 d1 22 23 01",
            "T|c 10 a1 12 13 0010 20 d1 22 23 01",
        ],
    );
}

/// Stores from class methods to the class's fixed arrays with a range below
/// 0 (`int g[-2:2]`, `int h[2:-2]`, `bit [7:0] b[-2:1]`) and to a dynamic
/// array, with an `int` index and with a 3-bit one. Each method is called
/// 100 times, so it runs compiled. Every element of the fixed arrays holds
/// its last write, and a negative index changes no element of the dynamic
/// array. Values from the LRM: the same index as an `int`.
#[test]
fn class_arrays_below_zero_keep_negative_labels() {
    check(
        "cl",
        r#"
class C;
  int g[-2:2];
  int h[2:-2];
  bit [7:0] b[-2:1];
  int d[];
  function new();
    d = new[4];
  endfunction
  function void w(int i, int v);
    g[i] = v;
    h[i] = v + 1;
    if (i < 2) b[i] = 8'(v);
    d[i] = v + 2;
  endfunction
  function void n(logic signed [2:0] i, int v);
    g[i] = v;
    h[i] = v + 1;
    if (i < 2) b[i] = 8'(v);
    d[i] = v + 2;
  endfunction
endclass
module t;
  C o;
  task show(string tag);
    $write("T|%s", tag);
    for (int i = -2; i <= 2; i++) $write(" %0d", o.g[i]);
    for (int i = 2; i >= -2; i--) $write(" %0d", o.h[i]);
    for (int i = -2; i <= 1; i++) $write(" %0d", o.b[i]);
    for (int i = 0; i < 4; i++) $write(" %0d", o.d[i]);
    $write("\n");
  endtask
  initial begin
    o = new;
    for (int k = 0; k < 100; k++) o.w(k % 5 - 2, k);
    show("w");
    for (int k = 0; k < 100; k++) o.n(3'(k % 5 - 2), k + 100);
    show("n");
  end
endmodule
"#,
        &[
            "T|w 95 96 97 98 99 100 99 98 97 96 95 96 97 98 99 100 101 0",
            "T|n 195 196 197 198 199 200 199 198 197 196 195 196 197 198 199 200 201 0",
        ],
    );
}

/// Bit reads and stores on vectors whose labels are all or partly negative
/// (`[-1:-5]`, `[-5:-1]`, `[1:-3]`), blocking and nonblocking, with a 3-bit
/// index that runs through every value and with a 3-bit constant. Stores to
/// `[-1:-5]` and the negative labels of `[1:-3]` were lost: rebased in
/// 32-bit arithmetic, the narrow index read as its unsigned value. Values
/// from the LRM: the same index as an `int`. Icarus Verilog 13.0 prints the
/// same lines.
#[test]
fn negative_labels_take_a_narrow_signed_index() {
    check(
        "nl",
        r#"
module t;
  logic [-1:-5] a, an, ca;
  logic [-5:-1] b, bn, cb;
  logic [1:-3] c, cn, cc;
  logic [-1:-5] pa = 5'b10110;
  logic [-5:-1] pb = 5'b01101;
  logic [1:-3] pc = 5'b11010;
  logic signed [2:0] k;
  localparam logic signed [2:0] KC = -3;
  int seq[8] = '{0, -4, -1, 1, -3, 3, -2, 2};
  logic clk = 0;
  logic qa, qb, qc, ra, rb, rc;
  always @(posedge clk) begin
    a[k] = 1'b1;
    b[k] = 1'b1;
    c[k] = 1'b1;
    an[k] <= 1'b1;
    bn[k] <= 1'b1;
    cn[k] <= 1'b1;
    qa <= pa[k];
    qb <= pb[k];
    qc <= pc[k];
  end
  always_comb ra = pa[k];
  always_comb rb = pb[k];
  assign rc = pc[k];
  initial begin
    a = '0; b = '0; c = '0; an = '0; bn = '0; cn = '0; ca = '0; cb = '0; cc = '0;
    ca[KC] = 1'b1;
    cb[KC] = 1'b1;
    cc[KC] = 1'b1;
    $display("T|c %b %b %b %b%b%b", ca, cb, cc, pa[KC], pb[KC], pc[KC]);
    for (int j = 0; j < 8; j++) begin
      k = 3'(seq[j]);
      #1 clk = 1;
      #1 clk = 0;
      #1 $display("T|%0d %b %b %b %b %b %b %b%b%b %b%b%b", k, a, b, c, an, bn, cn, qa, qb, qc, ra, rb, rc);
    end
  end
endmodule
"#,
        &[
            "T|c 00100 00100 00001 110",
            "T|0 00000 00000 01000 00000 00000 01000 xx1 xx1",
            "T|-4 00010 01000 01000 00010 01000 01000 11x 11x",
            "T|-1 10010 01001 01100 10010 01001 01100 110 110",
            "T|1 10010 01001 11100 10010 01001 11100 xx1 xx1",
            "T|-3 10110 01101 11101 10110 01101 11101 110 110",
            "T|3 10110 01101 11101 10110 01101 11101 xxx xxx",
            "T|-2 11110 01111 11111 11110 01111 11111 001 001",
            "T|2 11110 01111 11111 11110 01111 11111 xxx xxx",
        ],
    );
}

/// An index that is a size cast of an `int`. The cast keeps the sign of its
/// operand (§6.24.1), so `3'(i)` is -4 for `i = 4` and selects nothing
/// (§7.4.6), and `3'(unsigned'(i))` indexes with the bits. Reads in an
/// `always_comb`, stores in an `initial` loop, an `always_comb` and a
/// function, into `[0:7]` and `[7:0]` arrays and bits of a vector, with and
/// without an operator inside the cast. Values from the LRM: the same index
/// as an `int`. Icarus Verilog 13.0 prints the same lines.
#[test]
fn size_cast_of_an_int_index_keeps_its_sign() {
    check(
        "sc",
        r#"
module t;
  logic [7:0] ma [0:7], md [7:0];
  logic [7:0] v = 8'b1011_0010;
  logic [7:0] r [0:7][0:7];
  logic [7:0] rb [0:3];
  logic [7:0] a0 [0:7], a1 [0:7], a2 [0:7], a3 [0:7];
  logic [7:0] d0 [7:0], d1 [7:0], d2 [7:0], d3 [7:0];
  logic [7:0] b0, b1, b2, b3, c0, c1, c2, c3;
  logic [7:0] e0 [0:7], e1 [0:7], e2 [0:7], e3 [0:7];
  logic [7:0] g0, g1, g2, g3;
  int n;
  function automatic void st(int x);
    e0[3'(x)] = 8'h50 + x;
    e1[3'(unsigned'(x))] = 8'h50 + x;
    e2[3'(x + 1)] = 8'h50 + x;
    e3[3'(unsigned'(x) + 1)] = 8'h50 + x;
    g0[3'(x)] = 1'b1;
    g1[3'(unsigned'(x))] = 1'b1;
    g2[3'(x + 1)] = 1'b1;
    g3[3'(unsigned'(x) + 1)] = 1'b1;
  endfunction
  always_comb
    for (int i = 0; i < 8; i++) begin
      r[0][i] = ma[3'(i)];
      r[1][i] = ma[3'(unsigned'(i))];
      r[2][i] = ma[3'(i + 1)];
      r[3][i] = ma[3'(unsigned'(i) + 1)];
      r[4][i] = md[3'(i)];
      r[5][i] = md[3'(unsigned'(i))];
      r[6][i] = md[3'(i + 1)];
      r[7][i] = md[3'(unsigned'(i) + 1)];
      rb[0][i] = v[3'(i)];
      rb[1][i] = v[3'(unsigned'(i))];
      rb[2][i] = v[3'(i + 1)];
      rb[3][i] = v[3'(unsigned'(i) + 1)];
    end
  always_comb
    for (int i = 0; i < 8; i++) begin
      c0[3'(i)] = 1'b1;
      c1[3'(unsigned'(i))] = 1'b1;
      c2[3'(i + 1)] = 1'b1;
      c3[3'(unsigned'(i) + 1)] = 1'b1;
    end
  initial begin
    for (int i = 0; i < 8; i++) begin
      ma[i] = 8'h10 + i;
      md[i] = 8'h20 + i;
      a0[i] = 0; a1[i] = 0; a2[i] = 0; a3[i] = 0;
      d0[i] = 0; d1[i] = 0; d2[i] = 0; d3[i] = 0;
      e0[i] = 0; e1[i] = 0; e2[i] = 0; e3[i] = 0;
    end
    b0 = 0; b1 = 0; b2 = 0; b3 = 0; g0 = 0; g1 = 0; g2 = 0; g3 = 0;
    #1;
    for (n = 0; n < 8; n++) begin
      a0[3'(n)] = 8'h30 + n;
      a1[3'(unsigned'(n))] = 8'h30 + n;
      a2[3'(n + 1)] = 8'h30 + n;
      a3[3'(unsigned'(n) + 1)] = 8'h30 + n;
      d0[3'(n)] = 8'h40 + n;
      d1[3'(unsigned'(n))] = 8'h40 + n;
      d2[3'(n + 1)] = 8'h40 + n;
      d3[3'(unsigned'(n) + 1)] = 8'h40 + n;
      b0[3'(n)] = 1'b1;
      b1[3'(unsigned'(n))] = 1'b1;
      b2[3'(n + 1)] = 1'b1;
      b3[3'(unsigned'(n) + 1)] = 1'b1;
      st(n);
    end
    for (int j = 0; j < 8; j++) begin
      $write("T|r%0d", j);
      for (int i = 0; i < 8; i++) $write(" %h", r[j][i]);
      $write("\n");
    end
    $display("T|b %b %b %b %b", rb[0], rb[1], rb[2], rb[3]);
    $write("T|a");
    for (int i = 0; i < 8; i++) $write(" %h%h%h%h", a0[i], a1[i], a2[i], a3[i]);
    $write("\nT|d");
    for (int i = 0; i < 8; i++) $write(" %h%h%h%h", d0[i], d1[i], d2[i], d3[i]);
    $write("\n");
    $display("T|v %b %b %b %b", b0, b1, b2, b3);
    $display("T|c %b %b %b %b", c0, c1, c2, c3);
    $write("T|e");
    for (int i = 0; i < 8; i++) $write(" %h%h%h%h", e0[i], e1[i], e2[i], e3[i]);
    $write("\n");
    $display("T|g %b %b %b %b", g0, g1, g2, g3);
  end
endmodule
"#,
        &[
            "T|r0 10 11 12 13 xx xx xx xx",
            "T|r1 10 11 12 13 14 15 16 17",
            "T|r2 11 12 13 xx xx xx xx 10",
            "T|r3 11 12 13 14 15 16 17 10",
            "T|r4 20 21 22 23 xx xx xx xx",
            "T|r5 20 21 22 23 24 25 26 27",
            "T|r6 21 22 23 xx xx xx xx 20",
            "T|r7 21 22 23 24 25 26 27 20",
            "T|b xxxx0010 10110010 0xxxx001 01011001",
            "T|a 30303737 31313030 32323131 33333232 00340033 00350034 00360035 00370036",
            "T|d 40404747 41414040 42424141 43434242 00440043 00450044 00460045 00470046",
            "T|v 00001111 11111111 00001111 11111111",
            "T|c xxxx1111 11111111 xxxx1111 11111111",
            "T|e 50505757 51515050 52525151 53535252 00540053 00550054 00560055 00570056",
            "T|g 00001111 11111111 00001111 11111111",
        ],
    );
}

/// `+:` stores that run past either end of a vector write the bits inside
/// (IEEE 1800-2023 §11.5.1): 4-bit and 79-bit vectors with low label -1 and
/// 0, a narrow signed base and an `int` one, blocking and nonblocking, alone
/// in a block and after a read of an x. The read `src[k +: 2]` gives x for
/// the bits outside. The two-state executor dropped a store that starts below
/// the low label, the executor that carries on after an x read dropped every
/// store that is only partly inside, and an `int` base below a low label of
/// -1 was rebased as an unsigned number. Icarus Verilog 13.0 prints the same
/// lines.
#[test]
fn part_stores_past_either_end_write_the_bits_inside() {
    let src = r#"
module t;
  localparam L = -1;
  logic signed [2:0] k;
  logic signed [7:0] kw;
  logic [L+3:L] v, vn, vx, vnx, src, r, rx;
  logic [L+78:L] w, wn, wx, wnx;
  logic [3:0] u, q1, q2, q3, q4, q5;
  logic clk = 0;
  always @(posedge clk) v[k +: 2] = 2'b10;
  always @(posedge clk) vn[k +: 2] <= 2'b11;
  always @(posedge clk) begin q1 = u; vx[k +: 2] = 2'b10; end
  always @(posedge clk) begin q2 <= u; vnx[k +: 2] <= 2'b11; end
  always @(posedge clk) w[kw +: 3] = 3'b101;
  always @(posedge clk) wn[kw +: 3] <= 3'b111;
  always @(posedge clk) begin q3 = u; wx[kw +: 3] = 3'b101; end
  always @(posedge clk) begin q4 <= u; wnx[kw +: 3] <= 3'b111; end
  always @(posedge clk) r = {2'b0, src[k +: 2]};
  always @(posedge clk) begin q5 = u; rx = {2'b0, src[k +: 2]}; end
  initial begin
    src = 4'b0110;
    for (int j = -4; j < 4; j++) begin
      {v, vn, vx, vnx} = '0;
      {w, wn, wx, wnx} = '0;
      k = 3'(j);
      kw = 8'(j < 0 ? j : 75 + L + j);
      #1 clk = 1;
      #1 clk = 0;
      #1 $display("T|%0d %b %b %b %b, read %b %b", k, v, vn, vx, vnx, r, rx);
      $display("T|%0d %b %b %b %b", kw, {w[L+78:L+76], w[L+2:L]}, {wn[L+78:L+76], wn[L+2:L]},
               {wx[L+78:L+76], wx[L+2:L]}, {wnx[L+78:L+76], wnx[L+2:L]});
    end
  end
endmodule
"#;
    let low = [
        "T|-4 0000 0000 0000 0000, read 00xx 00xx",
        "T|-4 000000 000000 000000 000000",
        "T|-3 0000 0000 0000 0000, read 00xx 00xx",
        "T|-3 000001 000001 000001 000001",
        "T|-2 0001 0001 0001 0001, read 000x 000x",
        "T|-2 000010 000011 000010 000011",
        "T|-1 0010 0011 0010 0011, read 0010 0010",
        "T|-1 000101 000111 000101 000111",
        "T|0 0100 0110 0100 0110, read 0011 0011",
        "T|74 010000 011000 010000 011000",
        "T|1 1000 1100 1000 1100, read 0001 0001",
        "T|75 101000 111000 101000 111000",
        "T|2 0000 1000 0000 1000, read 00x0 00x0",
        "T|76 010000 110000 010000 110000",
        "T|3 0000 0000 0000 0000, read 00xx 00xx",
        "T|77 100000 100000 100000 100000",
    ];
    let zero = [
        "T|-4 0000 0000 0000 0000, read 00xx 00xx",
        "T|-4 000000 000000 000000 000000",
        "T|-3 0000 0000 0000 0000, read 00xx 00xx",
        "T|-3 000000 000000 000000 000000",
        "T|-2 0000 0000 0000 0000, read 00xx 00xx",
        "T|-2 000001 000001 000001 000001",
        "T|-1 0001 0001 0001 0001, read 000x 000x",
        "T|-1 000010 000011 000010 000011",
        "T|0 0010 0011 0010 0011, read 0010 0010",
        "T|75 010000 011000 010000 011000",
        "T|1 0100 0110 0100 0110, read 0011 0011",
        "T|76 101000 111000 101000 111000",
        "T|2 1000 1100 1000 1100, read 0001 0001",
        "T|77 010000 110000 010000 110000",
        "T|3 0000 1000 0000 1000, read 00x0 00x0",
        "T|78 100000 100000 100000 100000",
    ];
    let int = |s: &str| {
        s.replace("logic signed [2:0] k;", "int k;")
            .replace("logic signed [7:0] kw;", "int kw;")
    };
    let src0 = src.replace("L = -1", "L = 0");
    check("ends", src, &low);
    check("ends_int", &int(src), &low);
    check("ends0", &src0, &zero);
    check("ends0_int", &int(&src0), &zero);
}

/// `+:` stores into `logic [2:-1]` vectors with a base that runs through
/// every value of `logic signed [2:0] k`, blocking and nonblocking, in
/// blocks compiled by the rustc backend (XEZIM_JIT=1 XEZIM_AOT=1, in a
/// `--features jit` build). With `k = -2` a store names bits -1 and -2 and
/// writes only bit -1. The base is widened to 64 bits, and the native range
/// store took the bounds 0 and -1 as unsigned 32-bit numbers: it dropped the
/// blocking store and read -1 of the nonblocking one as 2**32 - 1. A clocked
/// counter shows that the backend compiled blocks. Values from the LRM;
/// Icarus Verilog 13.0 prints the same lines.
#[cfg(feature = "jit")]
#[test]
fn native_part_stores_below_the_low_label() {
    let dir = std::env::temp_dir().join(format!("xezim_narrow_signed_aot_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("tb.sv"),
        r#"
module t;
  logic signed [2:0] k;
  logic [2:-1] v, vn;
  logic clk = 0;
  int n = 0;
  always @(posedge clk) v[k +: 2] = 2'b10;
  always @(posedge clk) vn[k +: 2] <= 2'b11;
  always @(negedge clk) n <= n + 1;
  initial begin
    for (int j = -4; j < 4; j++) begin
      v = '0;
      vn = '0;
      k = 3'(j);
      #1 clk = 1;
      #1 clk = 0;
      #1 $display("T|%0d %b %b", k, v, vn);
    end
    $display("T|n %0d", n);
  end
endmodule
"#,
    )
    .unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--no-cache", "--verbose", "tb.sv", "-s", "t"])
        .env("XEZIM_JIT", "1")
        .env("XEZIM_AOT", "1")
        .env("XEZIM_AOT_OPT", "0")
        .env("XEZIM_NO_NATIVE_CACHE", "1")
        .output()
        .expect("spawn xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let compiled: u32 = text
        .lines()
        .find_map(|l| l.strip_prefix("[AOT] edge blocks compiled "))
        .and_then(|r| r.split('/').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    assert!(compiled > 0, "no block compiled natively\n{text}");
    let got: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
    assert_eq!(
        got,
        [
            "T|-4 0000 0000",
            "T|-3 0000 0000",
            "T|-2 0001 0001",
            "T|-1 0010 0011",
            "T|0 0100 0110",
            "T|1 1000 1100",
            "T|2 0000 1000",
            "T|3 0000 0000",
            "T|n 8",
        ],
        "{text}"
    );
}
