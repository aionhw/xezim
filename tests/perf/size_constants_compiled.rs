//! §20.6.2, §20.8.1: `$bits` of an operand whose type is fixed and `$clog2`
//! of a constant are constants, so a replication count or the width of an
//! indexed part-select made of them is one too (§11.4.12.1, §11.5.1). The
//! compiler sized only `$bits` of a plain name, and no constant expression
//! held either call, so the sign- and zero-extension idiom
//! `{{(W - $bits(x)){x[$bits(x) - 1]}}, x}` on an element or a member, and
//! `{$clog2(N){1'b1}}` or `a[i +: $clog2(M)]`, kept the whole statement in
//! the interpreter (`SystemCall_bits`, `Replication_nonconst_count`,
//! `RangeSelect_width_nonconst`).
//!
//! The selects with an index in range match the reference simulator. An index that is
//! x, z or out of range still has the element's width and reads an element of
//! x (§7.4.6, §11.5.1), as the interpreter has it; the `$clog2` values match
//! a second reference simulator, x bits included.

fn run(src: &str) -> String {
    run_env(src, &[])
}

fn run_env(src: &str, env: &[(&str, &str)]) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_size_constants_{}_{}",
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
        .env("XEZIM_FALLBACK_SITES", "1")
        .envs(env.iter().copied())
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

fn check_lines(text: &str, expected: &[&str]) {
    let got: Vec<&str> = text
        .lines()
        .filter(|l| {
            l.split_once(": ")
                .is_some_and(|(n, _)| n.parse::<u32>().is_ok())
        })
        .collect();
    assert_eq!(got, expected, "{text}");
}

/// `$bits` of an element of a packed array (an index that varies, is x, z or
/// out of range), of an unpacked array, of a bit, of a member of a packed
/// structure, of an enum literal at compilation-unit scope and of operator
/// expressions of those (§11.6.1); its value is a signed `integer`
/// (`$bits(x) - 20 < 0`). The extension idiom on signed and unsigned
/// elements and members, an element with x bits, a result the same block
/// reads back, and a module instantiated with two element widths.
#[test]
fn bits_of_selects_and_members_compile() {
    let text = run(DESIGN_BITS);
    check_lines(
        &text,
        &[
            "0: 8 8 8 8 16 5 5 1 1 6 1",
            "0: 0000000000000001 ffffffffffffffff xxxxxxxxxxxxxxxx fffffffffffffffd 0000000000001000 0000001 0001 0002",
            "0: 8 ffff 5 ffff ffffffffffffffX5",
            "1: 8 8 8 8 16 5 5 1 1 6 1",
            "1: 000000000000007f 0000000000000001 xxxxxxxxxxxxxxxx fffffffffffffffd 0000000000001001 0000001 007f 0080",
            "1: 8 0003 5 0003 00000000000000X5",
            "2: 8 8 8 8 16 5 5 1 1 6 1",
            "2: ffffffffffffffff ffffffffffffffe0 xxxxxxxxxxxxxxxx fffffffffffffffd 0000000000001002 0000001 ffff 0000",
            "2: 8 ffff 5 ffff ffffffffffffffX5",
            "3: 8 8 8 8 16 5 5 1 1 6 1",
            "3: ffffffffffffff80 000000000000001f xxxxxxxxxxxxxxxx fffffffffffffffd 0000000000001003 0000001 ff80 ff81",
            "3: 8 ffff 5 ffff 00000000000000X5",
            "4: 8 8 8 8 16 5 5 1 1 6 1",
            "4: xxxxxxxxxxxxxxxx xxxxxxxxxxxxxxxx xxxxxxxxxxxxxxxx fffffffffffffffd 000000000000xxxx 0000001 xxxx xxxx",
            "4: 8 ffff 5 ffff ffffffffffffffX5",
        ],
    );
    assert!(!text.contains("reason=SystemCall_bits"), "{text}");
    assert!(
        !text.contains("reason=Replication_nonconst_count"),
        "{text}"
    );
}

/// `$clog2` of a constant expression as a replication count and as the width
/// of `+:` and `-:` selects whose base varies, is x or runs past the vector,
/// and inside a loop over the elements of an unpacked array.
#[test]
fn clog2_counts_and_widths_compile() {
    let text = run(DESIGN_CLOG2);
    check_lines(
        &text,
        &[
            "0: 00011111 10 xx x0 0x 00 11100000 11000000",
            "1: 00011111 01 xx x0 01 00 11100000 11000000",
            "2: 00011111 10 xx x0 11 01 11100000 11000000",
            "3: 00011111 11 xx x0 10 11 11100000 11000000",
            "4: 00011111 01 xx x0 x0 01 11100000 11000000",
            "5: 00011111 10 xx x0 xx 11 11100000 11000000",
        ],
    );
    assert!(
        !text.contains("reason=Replication_nonconst_count"),
        "{text}"
    );
    assert!(
        !text.contains("reason=RangeSelect_width_nonconst"),
        "{text}"
    );
}

/// What stays in the interpreter: a select of a select, an element of a
/// string or a queue (sized at run time) and an index that calls a function.
#[test]
fn bits_operands_sized_at_run_time_stay_interpreted() {
    let text = run(DESIGN_REFUSED);
    check_lines(&text, &["0: 1 8 32 8", "1: 1 8 32 8"]);
    let sites = text
        .lines()
        .filter(|l| l.contains("reason=SystemCall_bits"))
        .count();
    assert_eq!(sites, 4, "{text}");
}

/// §11.6.1, §20.8.1: an operator expression under `$clog2` is evaluated
/// at its own width and read as unsigned: `(P + P) / 1` with a 3-bit `P` of
/// 5 is 10 (32 bits, from the literal), `P + P` is 2, `~P` is 2, a 4-bit 15
/// plus `5'd1` carries into 16, `8'hff + 9'h01` is 256, `64'd1 << 33` keeps
/// bit 33 and `N + 0` of an `int` -3 is read as 2**32 - 3; as an operand, a
/// replication count and the width of an indexed part-select.
#[test]
fn clog2_of_operator_expressions_is_self_determined() {
    let text = run(DESIGN_CLOG2_SELF);
    check_lines(&text, &["0: 4 1 1 4 8 33 32 00001111 00001100"]);
    assert!(!text.contains("[FALLBACK]"), "{text}");
}

/// §20.6.2, §23.6: `$bits` of a variable named through a selected scope
/// (`gb[1].u.v`), alone, in an operator expression and in a sum.
#[test]
fn bits_through_a_selected_scope_compile() {
    let text = run(DESIGN_SCOPE_MEMBER);
    check_lines(&text, &["0: 12 5 -8"]);
    assert!(!text.contains("reason=SystemCall_bits"), "{text}");
}

/// §11.3.1, §20.6.2, §23.6: an operand reached through a selected scope has
/// the type of the variable it names. A real, shortreal, realtime or
/// typedef-of-real variable, a real array element, a real member of an
/// unpacked structure and a real parameter keep `$bits` of the operator in
/// the interpreter, on either side and nested beside integral names; the
/// integral ones compile. A local that hides the generate block, unpacked or
/// packed, is sized by its own type; the block with the packed one goes
/// back whole, as before.
#[test]
fn bits_through_a_selected_scope_keeps_real_operands() {
    let text = run(DESIGN_SCOPE_REAL);
    check_lines(&text, &["0: 5 64 64 64 64 64 64 64 64 64 12 12 6409 2109"]);
    assert_eq!(
        text.matches("reason=SystemCall_bits").count(),
        FALLBACKS_SCOPE_REAL,
        "{text}"
    );
}

const DESIGN_CLOG2_SELF: &str = r#"
module top;
  localparam logic [2:0] P = 5;
  localparam logic [3:0] A = 15;
  localparam int N = -3;
  logic [15:0] q;
  logic [7:0] r1, r2;
  int o1, o2, o3, o4, o5, o6, o7;
  always_comb begin
    o1 = $clog2((P + P) / 1);
    o2 = $clog2(P + P);
    o3 = $clog2(~P);
    o4 = $clog2(A + 5'd1);
    o5 = $clog2(8'hff + 9'h01);
    o6 = $clog2(64'd1 << 33);
    o7 = $clog2(N + 0);
    r1 = 8'({$clog2((P + P) / 1){1'b1}});
    r2 = 8'(q[0 +: $clog2((P + P) / 1)]);
  end
  initial begin
    q = 16'hfedc;
    #1 $display("0: %0d %0d %0d %0d %0d %0d %0d %b %b", o1, o2, o3, o4, o5, o6, o7, r1, r2);
    $finish;
  end
endmodule
"#;

const DESIGN_SCOPE_MEMBER: &str = r#"
module leaf;
  logic [11:0] v;
  logic [4:0] w;
endmodule
module top;
  for (genvar g = 0; g < 2; g++) begin : gb
    leaf u();
  end
  logic [3:0] x;
  int d1, d2, d3;
  always_comb begin
    d1 = $bits(gb[1].u.v);
    d2 = $bits(gb[0].u.w ^ x);
    d3 = $bits(gb[1].u.v) - 20;
  end
  initial begin
    x = 4'd3;
    #1 $display("0: %0d %0d %0d", d1, d2, d3);
    $finish;
  end
endmodule
"#;

const FALLBACKS_SCOPE_REAL: usize = 10;

const DESIGN_SCOPE_REAL: &str = r#"
module leaf;
  logic [11:0] v;
  logic [4:0] w;
  real r;
  localparam real RP = 2.5;
endmodule
module top;
  typedef real real_t;
  typedef struct { real r; logic [6:0] b; } us_t;
  typedef struct { real w; logic [8:0] r; } hs_t;
  typedef struct { hs_t u; } hg_t;
  typedef struct packed { logic [20:0] w; logic [8:0] r; } hps_t;
  typedef struct packed { hps_t u; } hpg_t;
  for (genvar g = 0; g < 2; g++) begin : gb
    leaf u();
    real r;
    shortreal sr;
    realtime rt;
    real_t tr;
    real ra [2];
    us_t s;
    localparam real RP = 1.5;
  end
  logic [3:0] x;
  hg_t lg [2];
  hpg_t [1:0] lp;
  int k1, k2, k3, k4, k5, k6, k7, k8, k9, k10, k11, k12, m1, m2;
  always_comb begin
    k1 = $bits(gb[0].u.w ^ x);
    k2 = $bits(gb[0].r + x);
    k3 = $bits(gb[0].sr + x);
    k4 = $bits(gb[0].rt * x);
    k5 = $bits(gb[0].tr - x);
    k6 = $bits(gb[0].ra[1] + x);
    k7 = $bits(gb[0].s.r + x);
    k8 = $bits(gb[1].u.RP * x);
    k9 = $bits(x + gb[1].u.r);
    k10 = $bits((gb[0].u.w ^ x) + gb[0].u.r);
    k11 = $bits(gb[0].u.w + gb[1].u.v);
    k12 = $bits((gb[0].u.w ^ x) - gb[1].u.v);
  end
  always_comb begin : hid
    hg_t gb [2];
    gb = lg;
    m1 = $bits(gb[1].u.w + x) * 100 + $bits(gb[1].u.r + x);
  end
  always_comb begin : hidp
    hpg_t [1:0] gb;
    gb = lp;
    m2 = $bits(gb[1].u.w + x) * 100 + $bits(gb[1].u.r + x);
  end
  initial begin
    x = 4'd3;
    #1 $display("0: %0d %0d %0d %0d %0d %0d %0d %0d %0d %0d %0d %0d %0d %0d", k1, k2, k3, k4, k5, k6, k7, k8, k9, k10, k11, k12, m1, m2);
    $finish;
  end
endmodule
"#;

/// §11.6.1, §20.6.2: `$bits` is an `int`, so an operator over it is at least
/// 32 bits wide, while a shift amount under it stays self-determined:
/// `$bits(v) << (3'd7 + 3'd1)` with a 4-bit `v` shifts by 0 (the 3-bit sum
/// wraps) and is 4, as a replication count, the width of an indexed
/// part-select of a variable and of a local, a bound, an index and a loop
/// bound; `$bits(v) + (3'd7 + 3'd2)` is 13 and `$clog2($bits(v))` is 2. These
/// compile. A size cast in the shift amount (`4'(3'd7 + 3'd1)` is 8, §6.24.1)
/// is not modelled at its own width, so that statement stays in the
/// interpreter and counts 1024 ones. The values match the reference simulator and
/// a second reference simulator.
#[test]
fn bits_under_an_operator_is_self_determined() {
    let text = run(DESIGN_BITS_OPERATOR);
    check_lines(
        &text,
        &[
            "0: 000f 0000 1fff 0084 0010 0001 ffff 0003 0000 000f",
            "1: 000f 0008 1fff 0084 0010 0001 ffff 0003 0008 000f",
            "2: 000f 0004 1fff 0084 0010 0001 ffff 0003 0004 000f",
        ],
    );
    assert_eq!(text.matches("[FALLBACK]").count(), 1, "{text}");
    assert!(text.contains("reason=Replication_nonconst_count"), "{text}");
}

/// §11.3.1, §20.6.2: an operator with a real, realtime or shortreal operand
/// (a variable, a parameter, a literal or an element of a real array) gives
/// a real, 64 bits, whatever the width of its integral operand:
/// `$bits(r + wide)` with a 128-bit `wide` is 64, not 128. Those stay in the
/// interpreter; `$bits` of a real or a shortreal on its own and of an
/// integral operator compile. The values match the reference simulator (a second reference simulator
/// sizes a real as one bit).
#[test]
fn bits_of_an_operator_with_a_real_operand_is_real() {
    let text = run(DESIGN_BITS_REAL);
    check_lines(
        &text,
        &[
            "0: 67 67 67 67 67 67 67 11 67 67 67 4",
            "1: 68 68 68 68 68 68 68 12 68 68 68 5",
        ],
    );
    assert_eq!(text.matches("reason=SystemCall_bits").count(), 9, "{text}");
}

/// §11.5.1, §20.8.1: a bound of a continuous assignment's target over
/// `$clog2` beside a parameter wider than 64 bits (`W66 + $clog2(256) - 1`)
/// still folds, and one over `$bits` (`unsigned'($clog2(65536)) + LU - 1 :
/// $bits(v)`) folds at its own width; a bound that does not fold sizes the
/// target as 32 bits and writes the wrong bits. Bits nothing drives stay z.
/// In the default, four-state and JIT modes; the values match a second reference simulator
/// (the reference simulator is two-state and reads the z bits as 0).
#[test]
fn bounds_of_continuous_assignment_targets_fold() {
    for env in [&[][..], &[("XEZIM_TWO_STATE", "0")], &[("XEZIM_JIT", "1")]] {
        let text = run_env(DESIGN_ASSIGN_BOUNDS, env);
        check_lines(
            &text,
            &[
                "0: zzdcba9876543210 zzba9876543210zz",
                "1: zz23456789abcdef zz456789abcdefzz",
            ],
        );
    }
}

const DESIGN_BITS: &str = r#"
typedef enum logic { WR_L2 = 1'b0, WR_L3 = 1'b1 } wc_t;
module sub #(parameter int W = 8) (input logic [1:0] i, output logic [7:0] o, output logic [15:0] e);
  logic [3:0][W-1:0] v;
  always_comb begin
    v = '1;
    v[1] = W'(3);
    o = $bits(v[i]);
    e = (((16-$bits(v[i])) == 0) ? v[i] : { {(16-$bits(v[i])){v[i][$bits(v[i])-1]}}, v[i] });
  end
endmodule
module top;
  typedef struct packed { logic [2:0] a; logic signed [4:0] b; } s_t;
  logic [3:0][7:0] p2;
  logic signed [3:0][5:0] sp;
  logic [15:0] u [0:3];
  logic [7:0] w8;
  s_t s;
  int idx;
  logic [1:0] ix, iz;
  logic [7:0] n0, n1, n2, n3, n4, n5, n6, n7, n8, n9;
  logic n10;
  logic [63:0] sx0, sx1, sx2, sx3, zx0;
  logic [6:0] z7;
  logic [15:0] t1, t2;
  logic [1:0][7:0] pa;
  logic [63:0] sxp;
  logic [1:0] si;
  logic [7:0] o8, o5;
  logic [15:0] e8, e5;
  sub #(.W(8)) u8 (.i(si), .o(o8), .e(e8));
  sub #(.W(5)) u5 (.i(si), .o(o5), .e(e5));
  always_comb begin
    n0 = $bits(p2[idx]);
    n1 = $bits(p2[ix]);
    n2 = $bits(p2[iz]);
    n3 = $bits(p2[7]);
    n4 = $bits(u[idx]);
    n5 = $bits(s.b);
    n6 = $bits(s.a & s.b);
    n7 = $bits(w8[idx]);
    n8 = $bits(WR_L3);
    n9 = $bits(sp[idx] + 2'b1);
    n10 = $bits(p2[idx]) - 20 < 0;
    sx0 = (((64-$bits(p2[idx])) == 0) ? p2[idx] : { {(64-$bits(p2[idx])){p2[idx][$bits(p2[idx])-1]}}, p2[idx] });
    sx1 = (((64-$bits(sp[idx])) == 0) ? sp[idx] : { {(64-$bits(sp[idx])){sp[idx][$bits(sp[idx])-1]}}, sp[idx] });
    sx2 = (((64-$bits(p2[ix])) == 0) ? p2[ix] : { {(64-$bits(p2[ix])){p2[ix][$bits(p2[ix])-1]}}, p2[ix] });
    sx3 = (((64-$bits(s.b)) == 0) ? s.b : { {(64-$bits(s.b)){s.b[$bits(s.b)-1]}}, s.b });
    zx0 = (((64-$bits(u[idx])) == 0) ? u[idx] : { {(64-$bits(u[idx])){1'b0}}, u[idx] });
    z7 = (((7-$bits(WR_L3)) == 0) ? WR_L3 : { {(7-$bits(WR_L3)){1'b0}}, WR_L3 });
    t1 = (((16-$bits(p2[idx])) == 0) ? p2[idx] : { {(16-$bits(p2[idx])){p2[idx][$bits(p2[idx])-1]}}, p2[idx] });
    t2 = t1 + 16'd1;
    sxp = (((64-$bits(pa[idx[0]])) == 0) ? pa[idx[0]] : { {(64-$bits(pa[idx[0]])){pa[idx[0]][$bits(pa[idx[0]])-1]}}, pa[idx[0]] });
  end
  initial begin
    p2 = 32'h80ff_7f01; sp = {6'sd31, -6'sd32, 6'sd1, -6'sd1}; s = {3'd5, -5'sd3}; w8 = 8'h5a; pa = {8'b0x0z_0101, 8'b1x0z_0101};
    for (int q = 0; q < 4; q++) u[q] = 16'h1000 + q;
    ix = 2'bx1; iz = 2'bz0;
    for (idx = 0; idx < 5; idx++) begin
      si = idx;
      #1;
      $display("%0d: %0d %0d %0d %0d %0d %0d %0d %0d %0d %0d %0d", idx, n0, n1, n2, n3, n4, n5, n6, n7, n8, n9, n10);
      $display("%0d: %h %h %h %h %h %b %h %h", idx, sx0, sx1, sx2, sx3, zx0, z7, t1, t2);
      $display("%0d: %0d %h %0d %h %h", idx, o8, e8, o5, e5, sxp);
    end
    $finish;
  end
endmodule
"#;

const DESIGN_CLOG2: &str = r#"
module top;
  logic [7:0] w8;
  logic [31:0] pc [0:1];
  int idx;
  logic [1:0] ix;
  logic [7:0] rep;
  logic [1:0] a0, a1, a2, a3, a4;
  logic [7:0] en [0:1];
  always_comb begin
    rep = {$clog2(256/8){1'b1}};
    a0 = w8[idx +: $clog2(512/128)];
    a1 = w8[ix +: $clog2(16/4)];
    a2 = w8[7 +: $clog2(4)];
    a3 = w8[idx*2 -: $clog2(1+3)];
    a4 = pc[idx[0]][idx +: $clog2(2*2)];
    for (int i = 0; i < 2; i++)
      en[i] = { (256/32) {1'b1} } << pc[i][2 +: $clog2(256/32)];
  end
  initial begin
    w8 = 8'h5a; pc[0] = 32'h0000_0014; pc[1] = 32'hffff_fff8; ix = 2'b1x;
    for (idx = 0; idx < 6; idx++) begin
      #1 $display("%0d: %b %b %b %b %b %b %b %b", idx, rep, a0, a1, a2, a3, a4, en[0], en[1]);
    end
    $finish;
  end
endmodule
"#;

const DESIGN_REFUSED: &str = r#"
module top;
  logic [3:0][7:0] p2;
  string str;
  int q[$];
  int cnt;
  int idx;
  logic [7:0] r0, r1, r2, r3;
  function automatic int f(input int a);
    cnt = cnt + 1;
    return a;
  endfunction
  always_comb begin
    r0 = $bits(p2[idx][3]);
    r1 = $bits(str[idx]);
    r2 = $bits(q[idx]);
    r3 = $bits(p2[f(idx)]);
  end
  initial begin
    str = "abc"; q = '{1, 2, 3}; p2 = '0;
    for (idx = 0; idx < 2; idx++) #1 $display("%0d: %0d %0d %0d %0d", idx, r0, r1, r2, r3);
    $finish;
  end
endmodule
"#;

const DESIGN_BITS_OPERATOR: &str = r#"
module top;
  logic [3:0] v;
  logic [127:0] wide;
  logic [15:0] h;
  int idx;
  localparam logic [2:0] P = 7;
  logic [15:0] a, b, c, d, e, f, g, k, m;
  always_comb begin
    a = 16'({($bits(v) << (3'd7 + 3'd1)){1'b1}});
    b = 16'(wide[idx +: ($bits(v) << (P + 3'd1))]);
    c = 16'({($bits(v) + (3'd7 + 3'd2)){1'b1}});
    d = 16'(wide[($bits(v) >> (P + 3'd2)) +: 8]);
    e = 16'(wide[($bits(v) << (3'd7 + 3'd1)) + 3 : 0]);
    f = 16'(wide[$bits(v) << (3'd7 + 3'd1)]);
    g = 16'({($bits(v) << 4'(3'd7 + 3'd1)){1'b1}});
    k = 16'({($clog2($bits(v)) << (P + 3'd1)){1'b1}});
    begin
      logic [127:0] t;
      t = wide;
      m = 16'(t[idx +: ($bits(v) << (3'd7 + 3'd1))]);
    end
    h = '0;
    for (int i = 0; i < ($bits(v) << (3'd7 + 3'd1)); i++) h[i] = 1'b1;
  end
  initial begin
    wide = 128'h0123_4567_89ab_cdef_fedc_ba98_7654_3210; v = 4'h5;
    for (idx = 0; idx < 3; idx++) begin
      #1 $display("%0d: %h %h %h %h %h %h %h %h %h %h", idx, a, b, c, d, e, f, g, k, m, h);
    end
    $finish;
  end
endmodule
"#;

const DESIGN_BITS_REAL: &str = r#"
module top;
  real r;
  realtime rt;
  shortreal sr;
  real ra [2];
  logic [127:0] wide;
  logic [3:0] v;
  logic [7:0] n;
  localparam real PR = 2.5;
  int d0, d1, d2, d3, d4, d5, d6, d7, d8, d9, d10, d11;
  always_comb begin
    d0 = $bits(r + wide) + n;
    d1 = $bits(PR * wide) + n;
    d2 = $bits(rt - wide) + n;
    d3 = $bits(ra[0] / wide) + n;
    d4 = $bits(1.5 + wide) + n;
    d5 = $bits(-r) + n;
    d6 = $bits(r) + n;
    d7 = $bits(n + v) + n;
    d8 = $bits(wide ** r) + n;
    d9 = $bits(sr + wide) + n;
    d10 = $bits(sr) + n;
    d11 = $bits(r < wide) + n;
  end
  initial begin
    r = 1.5; rt = 2.0; sr = 1.0; ra[0] = 0.5; ra[1] = 1.0;
    wide = 128'h0123_4567_89ab_cdef_fedc_ba98_7654_3210; v = 4'h5;
    for (int i = 0; i < 2; i++) begin
      n = 8'(i + 3);
      #1 $display("%0d: %0d %0d %0d %0d %0d %0d %0d %0d %0d %0d %0d %0d", i, d0, d1, d2, d3, d4, d5, d6, d7, d8, d9, d10, d11);
    end
    $finish;
  end
endmodule
"#;

const DESIGN_ASSIGN_BOUNDS: &str = r#"
module top;
  logic [63:0] d;
  logic [7:0] v;
  localparam logic [65:0] W66 = 66'd48;
  localparam longint unsigned LU = 40;
  wire [63:0] w1, w2;
  assign w1[W66 + $clog2(256) - 1 : 0] = d[55:0];
  assign w2[unsigned'($clog2(65536)) + LU - 1 : $bits(v)] = d[47:0];
  initial begin
    d = 64'hfedc_ba98_7654_3210; v = 3;
    #1 $display("0: %h %h", w1, w2);
    d = 64'h0123_4567_89ab_cdef;
    #1 $display("1: %h %h", w1, w2);
    $finish;
  end
endmodule
"#;
