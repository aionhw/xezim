//! §7.4.1, §11.5.1: a store through a bit-select or a constant part-select
//! of a vector declared with an ascending range (`logic [0:15] a`) names
//! labels counted from the most significant bit. Such stores used to stay
//! on the AST interpreter, so every continuous assign into a part of a
//! `[0:N]` vector was an AST entry (`contassign_ast`) and every procedural
//! store a statement fallback (`blocking_sel_base_maps`,
//! `nba_sel_base_maps`). The values below match Icarus Verilog 13.0,
//! including the stores outside the vector and through an x index, which
//! write nothing. Icarus rejects or crashes on a few of the constant selects
//! outside the vector, and runs the continuous assigns that reach past its
//! right end only in procedural form; those values follow §11.5.1.

fn run(src: &str, env: (&str, &str)) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_ascending_stores_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write temporary design");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "top"])
        .arg(&path)
        .env(env.0, env.1)
        // Native code from the first wake, not after `XEZIM_JIT_HOT` wakes.
        .env("XEZIM_JIT_EAGER", "1")
        .output()
        .expect("run design");
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    text
}

/// `name=<n>` from the `[PROF] entry_hist` line; 0 when the kind is absent.
fn entry_hist(text: &str, kind: &str) -> u64 {
    let line = text
        .lines()
        .find(|l| l.starts_with("[PROF] entry_hist"))
        .unwrap_or_else(|| panic!("missing entry_hist:\n{text}"));
    line.split_whitespace()
        .find_map(|tok| tok.strip_prefix(&format!("{kind}=")))
        .map(|n| n.parse().expect("count"))
        .unwrap_or(0)
}

/// Continuous assigns into constant bit-, part- and indexed part-selects
/// of ascending vectors, one starting at 0 and one at 3, beside the same
/// shapes on descending vectors. All of them compile.
#[test]
fn continuous_assigns_into_ascending_selects_compile() {
    let text = run(
        r#"
module top;
  logic [7:0] src = 8'hA5;
  wire [0:15] a;
  assign a[0:3] = src[7:4];
  assign a[4] = src[0];
  assign a[5 +: 3] = src[3:1];
  assign a[8:11] = 4'b1001;
  assign a[15 -: 4] = src[3:0];
  wire [3:10] b;
  assign b[3:6] = src[7:4];
  assign b[7] = src[1];
  assign b[8 +: 3] = 3'b011;
  wire [15:0] d;
  assign d[15:12] = src[7:4];
  assign d[11] = src[0];
  assign d[8 +: 3] = src[3:1];
  assign d[7:4] = 4'b1001;
  assign d[3 -: 4] = src[3:0];
  wire [10:3] e;
  assign e[10:7] = src[7:4];
  assign e[6] = src[1];
  assign e[3 +: 3] = 3'b011;
  wire [0:7] g;
  for (genvar k = 0; k < 8; k++) begin : gl
    assign g[k] = src[k];
  end
  wire [0:7] w [1:2];
  assign w[1] = 8'h0F;
  assign w[2] = src;
  int i = 4;
  logic [3:0] xi = 4'bx;
  initial begin
    #1 $display("a=%b b=%b d=%b e=%b g=%b", a, b, d, e, g);
    src = 8'h3C;
    #1 $display("a=%b b=%b d=%b e=%b g=%b", a, b, d, e, g);
    $display("w %b %b", w[1], w[2]);
    $display("rd %b %b %b %b %b", a[0:3], a[14:15], b[3], b[10], a[i]);
    i = 20;
    $display("oob %b %b %b", a[i], b[i], a[xi]);
  end
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    for want in [
        "a=1010101010010101 b=10100011 d=1010101010010101 e=10100011 g=10100101",
        "a=0011011010011100 b=00110011 d=0011011010011100 e=00110011 g=00111100",
        "w 00001111 00111100",
        "rd 0011 00 0 1 0",
        "oob x x x",
    ] {
        assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    }
    assert_eq!(entry_hist(&text, "contassign_ast"), 0, "{text}");
    assert!(entry_hist(&text, "contassign_c") > 0, "{text}");
}

/// Blocking and nonblocking stores in compiled `always` blocks: constant,
/// run-time, out-of-range, x and negative indices, part-selects partly
/// outside the vector, and whole elements of an unpacked array of
/// ascending vectors. None of them falls back to the interpreter.
#[test]
fn procedural_stores_into_ascending_selects_compile() {
    let text = run(
        r#"
module top;
  logic clk = 0;
  int step = 0;
  logic [0:7] p = '0, n = '0;
  logic [2:9] r = '0;
  logic [7:0] s = '0;
  logic [0:3] arr [1:2];
  int i, j = 7, k = 12, i2 = 2;
  logic [3:0] xi = 4'bx;
  logic signed [2:0] si = -1;
  localparam int HI = 6;
  always @(posedge clk) begin
    case (step)
      0: begin
        p[0] = 1'b1;
        i = 2;
        p[i] = 1'b1;
        i = 9;
        p[i] = 1'b1;
        p[xi] = 1'b1;
        p[si] = 1'b1;
        p[HI +: 4] = 4'b1011;
        s[3] = 1'b1;
        arr[1] = 4'b0011;
        arr[i2] = 4'b1000;
      end
      1: begin
        p = '0;
        p[4:7] = 4'b1100;
        p[1 +: 2] = 2'b11;
        p[3 -: 1] = 1'b1;
        s[6:5] = 2'b11;
      end
      2: begin
        r[2] = 1'b1;
        r[9] = 1'b1;
        r[4:6] = 3'b101;
        i = 1;
        r[i] = 1'b1;
        i = 8;
        r[i] = 1'b1;
      end
    endcase
  end
  always @(posedge clk) begin
    if (step == 1) begin
      n[1] <= 1'b1;
      n[5:6] <= 2'b10;
      n[j] <= 1'b1;
      n[k] <= 1'b1;
      n[xi] <= 1'b1;
      arr[i2] <= 4'b0110;
    end
  end
  initial begin
    repeat (3) begin
      #1 clk = 1;
      #1 clk = 0;
      $display("step%0d p=%b r=%b n=%b s=%b arr=%b,%b", step, p, r, n, s, arr[1], arr[2]);
      step++;
    end
    $finish;
  end
endmodule
"#,
        ("XEZIM_FALLBACK_SITES", "1"),
    );
    for want in [
        "step0 p=10100010 r=00000000 n=00000000 s=00001000 arr=0011,1000",
        "step1 p=01111100 r=00000000 n=01000101 s=01101000 arr=0011,0110",
        "step2 p=01111100 r=10101011 n=01000101 s=01101000 arr=0011,0110",
    ] {
        assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    }
    assert!(!text.contains("_sel_base_maps"), "{text}");
    assert!(!text.contains("nba_range_base_maps"), "{text}");
}

/// A multidimensional packed vector with mixed directions keeps its
/// element-aware store, on ascending and descending dimensions alike.
#[test]
fn mixed_direction_packed_stores() {
    let text = run(
        r#"
module top;
  logic [0:1][3:0] m;
  logic [1:0][0:3] m2;
  wire [0:1][3:0] w;
  assign w[0] = 4'hA;
  assign w[1][2] = 1'b1;
  assign w[1][3] = 1'b0;
  assign w[1][1:0] = 2'b00;
  initial begin
    m = '0;
    m[0] = 4'hA;
    m[1][2] = 1'b1;
    m2 = '0;
    m2[1][0] = 1'b1;
    m2[0][1:2] = 2'b11;
    #1 $display("m=%b m2=%b w=%b", m, m2, w);
  end
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    assert!(
        text.lines()
            .any(|l| l == "m=10100100 m2=10000110 w=10100100"),
        "{text}"
    );
}

/// §11.5.1, §11.6.1: a constant index or part-select bound is
/// self-determined, so it is taken at its own width and sign: `P7 + 3'd1`
/// with a 3-bit `P7` of 7 wraps to label 0, `-3'd1` is label 7, `3'sb111`
/// is -1 and `33'h1_0000_0003` is past the vector. Folding in 64-bit
/// integers or cutting a literal to 32 bits stored those through the wrong
/// label or not at all, in blocking, nonblocking and continuous stores.
#[test]
fn constant_indices_take_their_own_width() {
    let text = run(
        r#"
module top;
  localparam logic [2:0] PU = 3'd1;
  localparam logic [2:0] P7 = 3'd7;
  localparam bit [63:0] PW = 64'h1_0000_0003;
  logic clk = 0;
  logic [0:7] a0 = '0, a1 = '0, a2 = '0, a3 = '0, a4 = '0, a5 = '0, a6 = '0, a7 = '0;
  logic [0:7] n0 = '0, n1 = '0, n2 = '0, n3 = '0;
  wire [0:7] w0, w1, w2, w3;
  assign w0[P7 + 3'd1] = 1'b1;
  assign w1[-3'd1] = 1'b1;
  assign w2[P7 + 3'd1 +: 2] = 2'b10;
  assign w3[3'sb111] = 1'b1;
  always @(posedge clk) begin
    a0[P7 + 3'd1] = 1'b1;
    a1[-3'd1] = 1'b1;
    a2[PU - 3'd3] = 1'b1;
    a3[3'sb111] = 1'b1;
    a4[33'h1_0000_0003] = 1'b1;
    a5[PW] = 1'b1;
    a6[P7 + 3'd1 +: 2] = 2'b11;
    a7[~3'd1 : 3'd7] = 2'b01;
    n0[P7 + 3'd1] <= 1'b1;
    n1[-3'd1] <= 1'b1;
    n2[P7 * P7] <= 1'b1;
    n3[PU - 3'd2 -: 2] <= 2'b11;
  end
  initial begin
    #1 clk = 1;
    #1 $display("k1 %b %b %b %b %b %b %b %b", a0, a1, a2, a3, a4, a5, a6, a7);
    $display("k2 %b %b %b %b", n0, n1, n2, n3);
    $display("k3 %b %b %b %b", w0, w1, w2, w3);
    $finish;
  end
endmodule
"#,
        ("XEZIM_FALLBACK_SITES", "1"),
    );
    for want in [
        "k1 10000000 00000001 00000010 00000000 00000000 00000000 11000000 00000001",
        "k2 10000000 00000001 01000000 00000011",
        "k3 1zzzzzzz zzzzzzz1 10zzzzzz zzzzzzzz",
    ] {
        assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    }
    assert!(!text.contains("[FALLBACK]"), "{text}");
}

/// §11.6.1: the bounds and the width of a part-select are self-determined
/// too, so `(3'd7 + 3'd2) : 3'd7` is `1:7`. The value was sized by bounds
/// folded in 64 bits (`9:7`, three bits), so a continuous assign and a
/// store in `always_comb` lost the upper bits, and a descending vector
/// (`dn`, `dw`) was also written at the wrong bits. An indexed
/// part-select's `(2'd3 + 2'd3)` is a width of 2, not 6. The values match
/// the reference simulator.
#[test]
fn part_select_bounds_take_their_own_width() {
    let text = run(
        r#"
module top;
  logic clk = 0;
  logic [6:0] r = 7'h7f;
  logic [0:7] b, n = '0, u = '0, c = '0;
  logic [7:0] db, dn = '0, iu = '0, id;
  logic [4:0] ru, rd;
  logic [0:3] x = '0;
  wire [0:7] w;
  wire [7:0] dw;
  assign w[(3'd7 + 3'd2) : 3'd7] = r;
  assign dw[3'd7 : (3'd7 + 3'd2)] = r;
  always_comb begin
    b = '0;
    b[(3'd7 + 3'd2) : 3'd7] = r;
    db = '0;
    db[3'd7 : (3'd7 + 3'd2)] = r;
    id = '0;
    id[6 -: (2'd3 + 2'd3)] = r;
    ru = r[1 +: (2'd3 + 2'd3)] + r[0];
    rd = r[5 -: (2'd3 + 2'd3)];
  end
  always @(posedge clk) begin
    n[(3'd7 + 3'd2) : 3'd7] <= r;
    dn[3'd7 : (3'd7 + 3'd2)] <= r;
    u[1 +: (2'd3 + 2'd3)] <= r;
    iu[1 +: (2'd3 + 2'd3)] <= r;
    {x, c[(3'd7 + 3'd2) : 3'd7]} <= 11'h5ff;
  end
  initial begin
    #1 clk = 1;
    #1 $display("asc %b %b %b %b %b", b, n, u, x, c);
    $display("desc %b %b", db, dn);
    $display("wire %b %b", w[1:7], dw[7:1]);
    $display("width %b %b %b %b", iu, id, ru, rd);
    $finish;
  end
endmodule
"#,
        ("XEZIM_FALLBACK_SITES", "1"),
    );
    for want in [
        "asc 01111111 01111111 01100000 1011 01111111",
        "desc 11111110 11111110",
        "wire 1111111 1111111",
        "width 00000110 01100000 00100 00011",
    ] {
        assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    }
    assert!(!text.contains("[FALLBACK]"), "{text}");
}

/// §11.6.1, §11.8.1: inside a longer constant expression a narrow sum takes
/// the width of the whole: with a 3-bit `P` of 5, `(P + P) / 1` is 10, not
/// 2. An element of an unpacked array (`n`), a packed 2-D vector (`p`, `y`)
/// and a function's local (`f`) took the sum at 3 bits, in stores and in
/// reads, and a constant part-select of a packed element took it at 32
/// (`e`). A signed parameter compares as signed beside a `$bits` (`k`), a
/// signed member of a struct parameter keeps its sign (`h`), and a
/// reduction, a cast, a power and such a member fold too (`g`). A constant
/// index wraps at its own width and reads x outside the vector (`i`). The
/// values match Verilator 5.046, and Icarus Verilog 13.0 for the x.
#[test]
fn narrow_sums_inside_longer_widths() {
    let text = run(
        r#"
module dut #(
  parameter P = 3'd5,
  parameter signed [2:0] S = -3
) (input logic clk, input int b);
  typedef struct packed {logic [3:0] w; logic [2:0] v; logic signed [2:0] s;} st_t;
  localparam st_t C = '{w: 10, v: 5, s: -3};
  logic [31:0] n [3], m [3], d = 32'h89abcdef;
  logic [2:0][31:0] p = '0, q = '0;
  logic [1:0][31:0] e = '0, h = '0;
  logic [15:0] x, y, z;
  logic [31:0] k, g0, g1, g2, g3, g4;
  logic [7:0] i0, i1;
  wire [31:0] f;
  function automatic logic [31:0] fn(logic [15:0] v);
    logic [31:0] l;
    l = '0;
    l[5 +: (P + P) / 1] = v;
    l[((P + P) & 4'hf) + 16 : 16] = v;
    return l;
  endfunction
  assign f = fn(16'hffff);
  always_comb begin
    x = p[1][4 +: (P + P) / 1];
    y = {q[1][b -: (P + P) & 4'hf], 1'b1};
    z = n[2][4 +: (P + P + 4'd0) >> 1];
    k = '0;
    k[((S == 5 ? S : $bits(d)) & 63) - 16 : 0] = 32'hffffffff;
    g0 = '0;
    g0[0 +: (P + P) + (^P) - 0] = 16'hffff;
    g1 = '0;
    g1[0 +: (P + P) + int'(C.v) - 5] = 16'hffff;
    g2 = '0;
    g2[0 +: (P + P) + 2 ** 1 - 2] = 16'hffff;
    g3 = '0;
    g3[0 +: (P + P) + C.w - 10] = 16'hffff;
    g4 = '0;
    g4[0 +: byte'(P + P) + 1] = 16'hffff;
    i0 = d[(4'd9 + 4'd7)] + 8'd1;
    i1 = d[33'h1_0000_0000] + 8'd1;
  end
  always @(posedge clk) begin
    n[2][4 +: (P + P) / 1] <= 16'hffff;
    m[1][b +: P * P % 4'd15] <= 16'hffff;
    p[1][4 +: (P + P) / 1] = 16'hffff;
    q[1][b -: (P + P) & 4'hf] = 16'hffff;
    e[1][((4'd9 * 4'd9) % 2'd3 | 4'd8) : 0] = 16'hffff;
    h[1][((integer'(C.s) / 2'd3) & 3'd7 | 4'd8) : 0] = 16'hffff;
  end
  initial begin
    n[2] = '0;
    m[1] = '0;
    #3 $display("elem %h %h", n[2], m[1]);
    $display("packed %h %h", p, q);
    $display("const %h %h", e, h);
    $display("local %h", f);
    $display("read %h %h %h", x, y, z);
    $display("signed %h", k);
    $display("fold %h %h %h %h %h", g0, g1, g2, g3, g4);
    $display("index %h %h", i0, i1);
  end
endmodule
module top;
  logic clk = 0;
  int b = 12;
  dut u (.*);
  initial begin
    #1 clk = 1;
    #9 $finish;
  end
endmodule
"#,
        ("XEZIM_FALLBACK_SITES", "1"),
    );
    for want in [
        "elem 00003ff0 001ff000",
        "packed 0000000000003ff000000000 0000000000001ff800000000",
        "const 000003ff00000000 00001fff00000000",
        "local 07ff7fe0",
        "read 03ff 07ff 001f",
        "signed 0001ffff",
        "fold 000003ff 000003ff 000003ff 000003ff 000007ff",
        "index 02 xx",
    ] {
        assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    }
}

/// §11.5.1: an index that is x writes nothing, whether it is a literal or
/// a parameter whose value is x (`localparam logic [3:0] PX = 4'bx`), and
/// so does an index computed from one. Reading the parameter's x bits as 0
/// stored through label 0 or 1.
#[test]
fn x_valued_parameter_indices_write_nothing() {
    let text = run(
        r#"
module top;
  localparam logic [3:0] PX = 4'bx;
  localparam int PB = 2;
  logic clk = 0;
  logic [0:7] a = '0, b = '0, c = '0, d = '0, e = '0, f = '0, g = '0;
  wire [0:7] w;
  assign w[PX] = 1'b1;
  assign w[PB] = 1'b0;
  always @(posedge clk) begin
    a[PX] = 1'b1;
    b[PX] <= 1'b1;
    c[PX + 1] = 1'b1;
    d[PX + 1] <= 1'b1;
    e[PX +: 2] = 2'b11;
    f[PX -: 2] <= 2'b11;
    g[PB] = 1'b1;
  end
  initial begin
    #1 clk = 1;
    #1 $display("x1 %b %b %b %b %b %b %b", a, b, c, d, e, f, g);
    $display("x2 %b", w);
    $finish;
  end
endmodule
"#,
        ("XEZIM_FALLBACK_SITES", "1"),
    );
    for want in [
        "x1 00000000 00000000 00000000 00000000 00000000 00000000 00100000",
        "x2 zz0zzzzz",
    ] {
        assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    }
}

/// §10.7, §11.5.1: a value is extended to the width of the select before
/// the bits past the vector's right end are dropped, so a narrower signed
/// value fills the bits that stay inside with its sign. The nonblocking
/// store dropped the bits first, which left those labels 0.
#[test]
fn narrow_signed_values_past_the_right_end() {
    let text = run(
        r#"
module top;
  logic clk = 0;
  logic signed [1:0] s2 = -2;
  logic signed [2:0] s3 = 3'sb101;
  logic [0:7] c = '0, d = '0, e = '0, f = '0, g = '0, h = '0;
  wire [0:7] w0, w1;
  assign w0[6 +: 6] = s2;
  assign w1[7:10] = s2;
  always @(posedge clk) begin
    c[6 +: 6] <= s2;
    d[7:10] <= s2;
    e[6 +: 6] = s2;
    f[7:10] = s2;
    g[5 +: 4] <= s3;
    h[6 +: 4] <= '1;
  end
  initial begin
    #1 clk = 1;
    #1 $display("e1 %b %b %b %b %b %b", c, d, e, f, g, h);
    $display("e2 %b %b", w0, w1);
    $finish;
  end
endmodule
"#,
        ("XEZIM_FALLBACK_SITES", "1"),
    );
    for want in [
        "e1 00000011 00000001 00000011 00000001 00000110 00000011",
        "e2 zzzzzz11 zzzzzzz1",
    ] {
        assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    }
    assert!(!text.contains("[FALLBACK]"), "{text}");
}

/// §7.4.1, §11.5.1: a run-time index into a vector whose bounds are
/// negative (`logic [-10:-3] v`) maps its label at the index's own width.
/// Under a `longint` index the bound was taken as an unsigned 32-bit
/// constant and the store wrote nothing; an unsigned 32-bit index of
/// 2^32 - 9 wrapped onto label -9.
#[test]
fn wide_run_time_indices_with_negative_bounds() {
    let text = run(
        r#"
module top;
  logic clk = 0;
  longint li = -9;
  longint lu = -2;
  int ii = -9;
  logic [31:0] big = 32'hFFFF_FFF7;
  logic [-10:-3] v = '0, nv = '0, iv = '0, bv = '0;
  logic [-3:4] u = '0, nu = '0;
  always @(posedge clk) begin
    v[li] = 1'b1;
    nv[li] <= 1'b1;
    iv[ii] = 1'b1;
    bv[big] = 1'b1;
    u[lu] = 1'b1;
    nu[lu] <= 1'b1;
  end
  initial begin
    #1 clk = 1;
    #1 $display("i1 %b %b %b %b", v, nv, iv, bv);
    $display("i2 %b %b", u, nu);
    $finish;
  end
endmodule
"#,
        ("XEZIM_FALLBACK_SITES", "1"),
    );
    for want in [
        "i1 01000000 01000000 01000000 00000000",
        "i2 01000000 01000000",
    ] {
        assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    }
    assert!(!text.contains("[FALLBACK]"), "{text}");
}

/// §7.4.1, §11.5.1: an unsigned run-time index is never negative, so on a
/// vector with negative labels a large one writes nothing. Taken at the
/// index's own width, `R - i` wrapped onto a negative label when only the
/// left bound was negative: `32'hffff_fff7` stored to label -9 of
/// `[-10:20]`, `33'h1_ffff_fffe` and `3'd2 - 32'd4` to label -2 of `[-4:3]`.
#[test]
fn unsigned_indices_on_vectors_with_negative_labels() {
    let text = run(
        r#"
module top;
  localparam logic [31:0] P4 = 32'd4;
  logic clk = 0;
  logic [31:0] k = 32'hffff_fff7;
  logic [31:0] kp = 32'd5;
  logic [32:0] u = 33'h1_ffff_fffe;
  logic [2:0] k3 = 3'd2;
  logic [-10:20] v = '0, nv = '0, pv = '0;
  logic [-4:3] c = '0, nc = '0, d = '0, nd = '0;
  always @(posedge clk) begin
    v[k] = 1'b1;
    nv[k] <= 1'b1;
    pv[kp] <= 1'b1;
    c[u] = 1'b1;
    nc[u] <= 1'b1;
    d[k3 - P4] = 1'b1;
    nd[k3 - P4] <= 1'b1;
  end
  initial begin
    #1 clk = 1;
    #1 $display("n1 %b %b %b", v, nv, pv);
    $display("n2 %b %b %b %b", c, nc, d, nd);
    $finish;
  end
endmodule
"#,
        ("XEZIM_FALLBACK_SITES", "1"),
    );
    for want in [
        "n1 0000000000000000000000000000000 0000000000000000000000000000000 \
         0000000000000001000000000000000",
        "n2 00000000 00000000 00000000 00000000",
    ] {
        assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    }
    assert!(!text.contains("[FALLBACK]"), "{text}");
}

/// §11.5.1: under the JIT a blocking store through a bit index past 32
/// bits writes nothing, as in the interpreter. The range bridge it goes
/// through once cut its bounds to 32 bits, so `w[big]` on `logic [-10:20] w`
/// with `big` 32'hffff_fff7, a 64-bit slot of 2^32 + 1, wrote bit 1, and
/// `c[u]` with a 33-bit `u` and `d[k3 - P4]` wrote too. The values match
/// the reference simulator.
#[cfg(feature = "jit")]
#[test]
fn jit_bit_stores_past_32_bit_indices_write_nothing() {
    let text = run(
        r#"
module top;
  localparam logic [31:0] P4 = 32'd4;
  logic clk = 0;
  longint li = -9;
  logic [31:0] big = 32'hffff_fff7;
  logic [32:0] u = 33'h1_ffff_fffe;
  logic [2:0] k3 = 3'd2;
  logic [-10:-3] v = '0, bv = '0;
  logic [-10:20] w = '0;
  logic [-4:3] c = '0, d = '0;
  always @(posedge clk) begin
    v[li] = 1'b1;
    bv[big] = 1'b1;
    w[big] = 1'b1;
    c[u] = 1'b1;
    d[k3 - P4] = 1'b1;
  end
  initial begin
    #1 clk = 1;
    #1 $display("J %b %b %b %b %b", v, bv, w, c, d);
    $finish;
  end
endmodule
"#,
        ("XEZIM_JIT", "1"),
    );
    assert!(!text.contains("init failed"), "{text}");
    let want = "J 01000000 00000000 0000000000000000000000000000000 00000000 00000000";
    assert!(text.lines().any(|l| l == want), "{text}");
}

/// §11.6.1, §11.8.2: an index is as wide as its widest operand, so a sum,
/// difference or product that wraps at that width names the bit it wraps
/// to. A native register holds 64 bits; each result is cut to its width
/// before the check for an index past 32 bits, which drops only `big`. The
/// values match the reference simulator.
#[cfg(feature = "jit")]
#[test]
fn jit_bit_stores_through_wrapped_indices_write_their_bit() {
    let text = run(
        r#"
module top;
  logic clk = 0;
  logic [31:0] i = 32'hffff_fffe, i2 = 32'd5, j = 32'd3;
  logic [15:0] k = 16'hffff;
  logic [7:0] m = 8'hff;
  logic sel = 1;
  logic [39:0] big = 40'h1_0000_0001;
  logic [7:0] a = '0, b = '0, c = '0, d = '0, e = '0, f = '0, g = '0;
  logic [0:7] p = '0;
  always @(posedge clk) begin
    a[i + j] = 1'b1;
    b[j - 32'd2] = 1'b1;
    c[i * 32'd3 + 32'd8] = 1'b1;
    d[k + 16'd2] = 1'b1;
    e[m + 8'd3] = 1'b1;
    f[(sel ? i : i2) + j] = 1'b1;
    p[i + j] = 1'b1;
    g[big] = 1'b1;
  end
  initial begin
    #1 clk = 1;
    #1 $display("W %b %b %b %b %b %b %b %b", a, b, c, d, e, f, p, g);
    $finish;
  end
endmodule
"#,
        ("XEZIM_JIT", "1"),
    );
    assert!(!text.contains("init failed"), "{text}");
    let want = "W 00000010 00000010 00000100 00000010 00000100 00000010 01000000 00000000";
    assert!(text.lines().any(|l| l == want), "{text}");
}
