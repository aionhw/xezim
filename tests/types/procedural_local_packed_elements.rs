//! §7.4.1, §11.5.1, §6.21: a packed multi-dimensional variable declared in
//! a procedural block (`always_comb begin logic [7:0][3:0] t; ... end`), a
//! task, or a nested block of a function selects whole elements: `t[2]` is
//! element 2, four bits, and `t[3:2]` and `t[i +: 2]` are two elements.
//! When such a block was compiled to bytecode the local had no element
//! width on file, so `t[2]` compiled as bit 2, and a part-select of any
//! register-backed local, a subroutine's included, took its bounds as bits.
//! That held in the top module and in every instance, generate-block copies
//! included. A function's local array of packed structs declared `[4:1]` had
//! its elements taken as if declared `[3:0]`.
//!
//! Expected values match Verilator. Every select is in range except one of
//! a 2-state local, which reads 0 for the missing element (§11.5.1);
//! Verilator reads 0 for a 4-state local too, where the LRM reads x.
use xezim::simulate;

const SRC: &str = r#"typedef struct packed { logic [1:0] p; logic [2:0] q; } s_t;
module m1 (input logic [7:0][3:0] a, output logic [3:0] y);
  always_comb begin
    logic [7:0][3:0] t;
    t = a; y = t[2];
  end
endmodule
module m (input logic [7:0][3:0] a, input logic [2:0] i,
          output logic [3:0] y_el, output logic [7:0] y_ps, output logic [3:0] y_var,
          output logic [31:0] y_wr, output logic [2:0] y3, output logic [11:0] y3row,
          output logic [2:0] ysq, output logic [4:0] yse,
          output logic [7:0] yfn, output logic [3:0] yt);
  function automatic logic [7:0] nib_pair(input logic [31:0] x, input int k);
    if (k >= 0) begin
      automatic logic [3:0][7:0] bytes;
      bytes = x;
      return bytes[k];
    end
    return '0;
  endfunction
  task automatic tpick(input logic [7:0][3:0] x, input int k, output logic [3:0] r);
    logic [7:0][3:0] c;
    c = x;
    r = c[k];
  endtask
  always_comb begin
    logic [7:0][3:0] t;
    t = a;
    y_el = t[2];
    y_ps = t[3:2];
    y_var = t[i];
    t[1] = 4'hf;
    y_wr = t;
  end
  always_comb begin : blk
    logic [1:0][3:0][2:0] t3;
    s_t [3:0] sa;
    t3 = {a, a[7:6]};
    y3 = t3[1][2];
    y3row = t3[1];
    sa = a[4:0];
    ysq = sa[1].q;
    yse = sa[2];
  end
  always_comb yfn = nib_pair(a, int'(i[1:0]));
  always_comb tpick(a, int'(i), yt);
endmodule
module top;
  logic [7:0][3:0] a; logic [2:0] i;
  logic [3:0] y1, y_el, y_var, yt, top_el; logic [7:0] y_ps, yfn, top_ps;
  logic [31:0] y_wr; logic [2:0] y3, ysq; logic [11:0] y3row; logic [4:0] yse;
  m1 u1(.a(a), .y(y1));
  m u(.a(a), .i(i), .y_el(y_el), .y_ps(y_ps), .y_var(y_var), .y_wr(y_wr), .y3(y3),
      .y3row(y3row), .ysq(ysq), .yse(yse), .yfn(yfn), .yt(yt));
  for (genvar g = 0; g < 2; g++) begin : gen
    logic [3:0] e;
    m1 u(.a(a), .y(e));
  end
  always_comb begin
    logic [7:0][3:0] t;
    t = a;
    top_el = t[2];
    top_ps = t[5:4];
  end
  logic [3:0] in_el; logic [7:0] in_ps;
  always_comb begin
    in_el = '0;
    in_ps = '0;
    begin : inner
      logic [7:0][3:0] u;
      u = a;
      in_el = u[6];
      in_ps = u[i +: 2];
    end
  end
  int nb, nbe, ns, ns2;
  always_comb begin : queries
    logic [7:0][3:0] t;
    t = a;
    nb = $bits(t);
    nbe = $bits(t[1]);
    ns = $size(t);
    ns2 = $size(t, 2);
  end
  task show;
    $display("m1 %h gen %h %h top %h %h", y1, gen[0].e, gen[1].e, top_el, top_ps);
    $display("m %h %h %h %h %h %h %h %h %h %h", y_el, y_ps, y_var, y_wr, y3, y3row, ysq, yse,
             yfn, yt);
    $display("q %0d %0d %0d %0d inner %h %h", nb, nbe, ns, ns2, in_el, in_ps);
  endtask
  initial begin
    a = 0; i = 0;
    #1 a = 32'h76543210; i = 3'd5;
    #1 show();
    a = 32'hfedcba98; i = 3'd2;
    #1 show();
    $finish;
  end
endmodule"#;

#[test]
fn procedural_locals_select_whole_elements() {
    let sim = simulate(SRC, 1_000).expect("simulate");
    let messages: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "m1 2 gen 2 2 top 2 54",
            "m 2 32 5 765432f0 4 321 0 0c 32 5",
            "q 32 4 8 4 inner 6 65",
            "m1 a gen a a top a dc",
            "m a ba a fedcbaf8 6 ba9 4 0e dc a",
            "q 32 4 8 4 inner e ba",
        ],
    );
}

const PARTS: &str = r#"typedef struct packed { logic [1:0] p; logic [2:0] q; } s_t;
typedef logic [3:0] nib_t;
module top;
  logic [7:0][3:0] a; logic [2:0] i, j;
  logic [7:0] r1, r2, r3, r4, r5, b1, n1, k1; logic [11:0] r6; logic [5:0] r7;
  logic [31:0] w1, w2, w3, w4; logic [3:0] u1; logic [7:0] u2; logic [15:0] f1;
  logic [9:0] s1, s3; logic [1:0] s2; logic [4:0] s4;
  function automatic logic [15:0] fpick(input logic [31:0] x, input int k);
    logic [3:0][7:0] b;
    b = x;
    return {b[k +: 1], b[2:1]};
  endfunction
  task automatic tpick(input logic [31:0] x, input int k, output logic [7:0] r);
    nib_t [7:0] c;
    c = x;
    r = c[k +: 2];
  endtask
  always_comb begin
    logic [7:0][3:0] t;
    t = a;
    r1 = t[3:2];
    r2 = t[i +: 2];
    r3 = t[i -: 2];
    r4 = t[4 +: 2];
    r5 = t[6 -: 2];
  end
  always_comb begin
    logic [1:0][3:0][2:0] t3;
    t3 = {a, a[7:6]};
    r6 = t3[1][3:0];
    r7 = t3[0][2:1];
  end
  always_comb begin
    logic [7:0][3:0] t;
    t = a;
    t[3:2] = 8'h5a;
    w1 = t;
  end
  always_comb begin
    logic [7:0][3:0] t;
    t = a;
    t[i +: 2] = 8'hc3;
    w2 = t;
  end
  always_comb begin
    logic [7:0][3:0] t;
    t = a;
    t[2][1:0] = 2'b11;
    t[5] = 4'h0;
    t[i] = 4'h9;
    w3 = t;
  end
  always_comb begin
    logic [8:1][3:0] t;
    t = a;
    u1 = t[3];
    u2 = t[5:4];
    t[8] = 4'h1;
    w4 = t;
  end
  always_comb begin
    bit [7:0][3:0] t;
    t = a;
    b1 = t[j +: 2];
  end
  always_comb begin
    s_t [3:0] sa;
    s_t [1:0][3:0] sb;
    sa = a[4:0];
    sb = {a, a[1:0]};
    s1 = sa[2:1];
    s2 = sa[2][1:0];
    s3 = sb[1][2:1];
    s4 = sb[0][i[1:0]];
  end
  always_comb begin
    nib_t [7:0] t;
    t = a;
    n1 = t[5:4];
  end
  always_comb tpick(a, int'(i), k1);
  always_comb f1 = fpick(a, int'(i[1:0]));
  task show;
    $display("%h %h %h %h %h %h %h", r1, r2, r3, r4, r5, r6, r7);
    $display("%h %h %h %h %h %h", w1, w2, w3, w4, u1, u2);
    $display("%h %h %h %h %h %h %h %h", b1, s1, s2, s3, s4, n1, k1, f1);
  endtask
  initial begin
    a = 32'h76543210; i = 3'd5; j = 3'd7;
    #1 show();
    a = 32'hfedcba98; i = 3'd2; j = 3'd1;
    #1 show();
    $finish;
  end
endmodule"#;

#[test]
fn part_selects_of_procedural_locals_select_elements() {
    let sim = simulate(PARTS, 1_000).expect("simulate");
    let messages: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "32 65 54 54 65 321 0e",
            "76545a10 7c343210 76943310 16543210 2 43",
            "07 190 0 32a 00 54 65 5432",
            "ba ba a9 dc ed ba9 1f",
            "fedc5a98 fedcc398 fe0cb998 1edcba98 a cb",
            "a9 1d4 2 36e 06 dc ba dcba",
        ],
    );
}

const STRUCTS: &str = r#"typedef struct packed { logic [1:0] p; logic [2:0] q; } s_t;
module top;
  logic [19:0] a; logic [1:0] i;
  logic [4:0] y1, y2, y3, y4, y5; logic [9:0] y6;
  function automatic logic [4:0] fsel(input logic [19:0] x, input int k);
    s_t [4:1] fa;
    fa = x;
    return fa[k];
  endfunction
  always_comb begin
    s_t [4:1] sa;
    sa = a;
    y1 = sa[2];
    y2 = sa[i + 1];
    y6 = sa[3:2];
  end
  always_comb begin
    s_t [0:3] sd;
    sd = a;
    y3 = sd[1];
    y4 = sd[i];
  end
  always_comb y5 = fsel(a, int'(i) + 1);
  initial begin
    a = 20'h43210; i = 2'd2;
    #1 $display("%h %h %h %h %h %h", y1, y2, y3, y4, y5, y6);
    a = 20'hfedcb; i = 2'd0;
    #1 $display("%h %h %h %h %h %h", y1, y2, y3, y4, y5, y6);
    $finish;
  end
endmodule"#;

#[test]
fn struct_array_locals_keep_their_outer_dimension() {
    let sim = simulate(STRUCTS, 1_000).expect("simulate");
    let messages: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(messages, ["10 0c 0c 10 0c 190", "0e 0b 1b 1f 0b 36e"]);
}

const WIDTHS: &str = r#"module top;
  logic [7:0][3:0] a; logic [2:0] i;
  logic [7:0] p1, p2, p3, p4, p5, p6, p9; logic [3:0] q1, q2; logic [15:0] p7;
  logic [5:0] p8; int b1, b2, b3, b4;
  task automatic tk(input logic [31:0] x, input int k, output logic [7:0] r);
    logic [3:0][7:0] c;
    c = x;
    r = {c[k +: 1] ** 1} + {~c[1]};
  endtask
  always_comb begin
    logic [7:0][3:0] t;
    logic [1:0][3:0][2:0] t3;
    t = a;
    t3 = {a, a[7:6]};
    p1 = {t[3:2] ** 2};
    p2 = {t[i +: 2] ** 2};
    p3 = {~t[6 -: 2]};
    p4 = {~t[2]};
    p5 = {~t3[1][2]};
    p6 = {t3[1][2:1] ** 1} + 8'd0;
    q1 = t[3:2] >> 4;
    q2 = t[i -: 2] >> 4;
    p7 = {t[3:2], t[1:0]};
    p8 = {~t3[1][2:1]};
  end
  always_comb begin
    logic [7:0][3:0] t;
    logic [1:0][3:0][2:0] t3;
    t = a;
    t3 = {a, a[7:6]};
    b1 = $bits(t[3:2]);
    b2 = $bits(t[i +: 2]);
    b3 = $bits(t3[1][2:1]);
    b4 = $bits(t3[1][2]);
  end
  always_comb tk(a, int'(i[1:0]), p9);
  initial begin
    a = 32'h76543210; i = 3'd5;
    #1 $display("%h %h %h %h %h %h %h %h %h %h %h | %0d %0d %0d %0d | %h", p1, p2, p3, p4, p5, p6, q1, q2, p7, p8, p9, b1, b2, b3, b4, i);
    a = 32'hfedcba98; i = 3'd2;
    #1 $display("%h %h %h %h %h %h %h %h %h %h %h | %0d %0d %0d %0d | %h", p1, p2, p3, p4, p5, p6, q1, q2, p7, p8, p9, b1, b2, b3, b4, i);
    $finish;
  end
endmodule"#;

/// §11.6.1, §7.4.1: an element or a part-select of a packed local is as
/// wide as the elements it selects, in an expression too. Sized as bits,
/// `t[3:2]` was two bits wide where it is an operand, so `{t[3:2] ** 2}`
/// and `t[3:2] >> 4` cut its high bits first and read 0. Expected values
/// match Verilator.
#[test]
fn local_selects_are_as_wide_as_their_elements() {
    let sim = simulate(WIDTHS, 1_000).expect("simulate");
    let messages: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "c4 d9 9a 0d 03 24 3 5 3210 1b ff | 8 8 6 3 | 5",
            "24 24 12 05 01 35 b a ba98 0a 21 | 8 8 6 3 | 2",
        ],
    );
}

const INDICES: &str = r#"typedef struct packed { logic [1:0] p; logic [2:0] q; } s_t;
typedef struct packed { bit [1:0] p; bit [2:0] q; } s2_t;
module top;
  logic [7:0][3:0] a;
  logic [31:0] i; logic signed [2:0] k; int s; logic [63:0] w;
  logic [7:0] r1, r2, r3, r4, z1, z2, z3; logic [3:0] e1, e2, y1; logic [4:0] g1, g2, g3;
  logic [31:0] wr;
  always_comb begin
    logic [7:0][3:0] t;
    t = a;
    r1 = t[i +: 2];
    r2 = t[i -: 2];
    r3 = t[s +: 2];
    r4 = t[w +: 2];
    e1 = t[k];
    e2 = t[i];
  end
  always_comb begin
    bit [7:0][3:0] t;
    t = a;
    z1 = t[i +: 2];
    z2 = t[i -: 2];
    z3 = t[s +: 2];
    y1 = t[k];
  end
  always_comb begin
    s_t [1:0][3:0] sb;
    s2_t [1:0][3:0] sc;
    s_t [1:0][7:0] sd;
    sb = {a, a[1:0]};
    sc = {a, a[1:0]};
    sd = {a, a, a[3:0]};
    g1 = sb[1][k];
    g2 = sc[1][k];
    g3 = sd[1][k];
  end
  always_comb begin
    logic [7:0][3:0] t;
    t = a;
    t[k] = 4'hf;
    wr = t;
  end
  task show;
    $display("%h %h %h %h %h %h | %h %h %h %h | %h %h %h | %h", r1, r2, r3, r4, e1, e2, z1, z2, z3, y1, g1, g2, g3, wr);
  endtask
  initial begin
    a = 32'h76543210;
    i = 32'h40000000; k = -1; s = -1; w = 64'h4000_0000_0000_0001;
    #1 show();
    i = 32'h3fffffff; k = -3; s = 7; w = 64'hffff_ffff_ffff_ffff;
    #1 show();
    i = 32'd5; k = 3; s = 3; w = 64'd2;
    #1 show();
    $finish;
  end
endmodule"#;

/// §11.5.1, §7.4.6: an index of a packed local that leaves the declared
/// range selects nothing: a read gives x, or 0 for a 2-state local, and a
/// write is ignored. A 32-bit index whose bit offset wrapped (`i * 4` for
/// `i = 32'h40000000`) read `t[1:0]`, a 64-bit index read the elements its
/// low bits named, and a negative index held in a narrow signed variable
/// (`logic signed [2:0] k = -1`) read and wrote element 7. The in-range
/// values match Verilator; the others follow the LRM, since Verilator
/// truncates the index to the bits the range needs.
#[test]
fn local_selects_out_of_range_select_nothing() {
    let sim = simulate(INDICES, 1_000).expect("simulate");
    let messages: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "xx xx 0x xx x x | 00 00 00 0 | xx 00 xx | 76543210",
            "xx xx x7 xx x x | 00 00 07 0 | xx 00 xx | 76543210",
            "65 54 43 32 3 5 | 65 54 43 3 | 0e 0e 04 | 7654f210",
        ],
    );
}
