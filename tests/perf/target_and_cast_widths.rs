//! §11.5.1, §11.6.1: the bounds of a part-select target are constant
//! expressions, and the target's width is the context of the right-hand side.
//! Where the bytecode compiler cannot fold them (a size or type cast, a
//! parameter wider than 64 bits) the statement runs in the interpreter; it
//! compiled against a 32-bit guess, filling 32 bits of `'1` and cutting a
//! wider right-hand side to 32 bits.
//!
//! §6.24.1, §11.4.10, §11.8.2: a type cast is as wide as its target type, and
//! as the left operand of a shift it is extended to the shift's width by the
//! sign of the whole expression. The compiler had no width for the cast and
//! shifted it at 32 bits.

fn run_env(src: &str, env: &[(&str, &str)]) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_target_cast_widths_{}_{}",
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

fn lines_with<'t>(text: &'t str, prefix: &str) -> Vec<&'t str> {
    text.lines().filter(|l| l.starts_with(prefix)).collect()
}

/// `$clog2` beside a 70-bit parameter, a size cast and a typedef cast in the
/// bound of a target in an always_comb block, a continuous assignment, a
/// process loop and a class method. The values match the reference simulator, and
/// a second reference simulator for the z bits. A bound the compiler folds still compiles.
#[test]
fn unfolded_target_bounds_stay_in_the_interpreter() {
    for env in [
        &[][..],
        &[("XEZIM_TWO_STATE", "0")],
        &[("XEZIM_JIT", "1")],
        &[("XEZIM_COMPILE_METHODS", "0")],
    ] {
        let text = run_env(DESIGN_UNFOLDED_BOUNDS, env);
        assert_eq!(
            lines_with(&text, "0: ").concat(),
            "0: 000000000000000000000001ffffffff 000000000000000000000001ffffffff 00000000000000000000ba9876543210",
            "{env:?} {text}"
        );
        assert_eq!(
            lines_with(&text, "1: ").concat(),
            "1: 000000000000000000003fffffffffff 00000000000000000000009876543210 0000000000000000000000ffffffffff",
            "{env:?} {text}"
        );
        assert_eq!(
            lines_with(&text, "2: ").concat(),
            "2: zzzzzzzzzzzzzzzzzzzzba9876543210 zzzzzzzzzzzzzzzzzzzzzzzZffffffff 00000000000000000000ba9876543210",
            "{env:?} {text}"
        );
        let refused = text.matches("reason=lhs_range_unresolved").count();
        assert_eq!(refused, FALLBACKS_UNFOLDED, "{env:?} {text}");
    }
}

/// Casts of every kind as operands of shifts, divides, modulos, powers,
/// conditionals and concatenations, with three sets of values. Both designs
/// match both reference simulators in every row.
#[test]
fn casts_take_the_width_of_their_type() {
    for env in [
        &[][..],
        &[("XEZIM_TWO_STATE", "0")],
        &[("XEZIM_COMPILE_METHODS", "0")],
        &[("XEZIM_JIT", "1")],
    ] {
        for (src, expected) in [
            (DESIGN_CASTS, EXPECTED_CASTS),
            (DESIGN_CAST_SHIFTS, EXPECTED_CAST_SHIFTS),
        ] {
            let text = run_env(src, env);
            assert_eq!(lines_with(&text, "T|"), expected, "{env:?} {text}");
        }
    }
}

const FALLBACKS_UNFOLDED: usize = 4;

const DESIGN_UNFOLDED_BOUNDS: &str = r#"
module top;
  localparam logic [69:0] PW70 = 70'h20_0000_0000_0000_0005;
  localparam logic [32:0] P33 = 33'h1_0000_0005;
  typedef logic [5:0] u6_t;
  class C;
    static function logic [127:0] f(logic [127:0] s);
      logic [127:0] t;
      t = '0;
      t[12'(47):0] = s;
      return t;
    endfunction
  endclass
  logic [127:0] src = 128'h0123_4567_89ab_cdef_fedc_ba98_7654_3210;
  logic [127:0] w0, w1, w2, w3, w4, q, m;
  wire [127:0] c0, c1;
  always_comb begin
    w0 = '0; w0[$clog2(64'd1 << 40) - (PW70 >> 66):0] = '1;
    w1 = '0; w1[40 - (PW70 >> 66):0] = '1;
    w2 = '0; w2[12'(47):0] = src;
    w3 = '0; w3[u6_t'(P33) + 40:0] = '1;
    w4 = '0; w4[$clog2(256) + 31:0] = src;
  end
  assign c0[12'(47):0] = src;
  assign c1[40 - (PW70 >> 66):0] = '1;
  initial begin
    q = '0;
    for (int i = 0; i < 2; i++) q[12'(39):0] = '1;
    m = C::f(src);
    #1;
    $display("0: %h %h %h", w0, w1, w2);
    $display("1: %h %h %h", w3, w4, q);
    $display("2: %h %h %h", c0, c1, m);
  end
endmodule
"#;

const DESIGN_CASTS: &str = r#"
module top;
  typedef logic signed [5:0] s6; typedef logic [5:0] u6; typedef enum logic signed [3:0] {EA=-3, EB=2} e_t; typedef struct packed {logic signed [3:0] a; logic [3:0] b;} p_t;
  int i; logic [63:0] u; logic signed [63:0] s; logic [7:0] b; logic signed [7:0] sb; logic [63:0] r[24]; logic [95:0] w[6]; logic c;
  task sh(int t); $display("T|%0d", t); foreach (r[k]) $display("T|r%0d %h", k, r[k]); foreach (w[k]) $display("T|w%0d %h", k, w[k]); endtask
  always_comb begin
    r[0] = int'(b); r[1] = int'(sb); r[2] = int'(sb) + 64'd1; r[3] = int'(sb) + 64'sd1; r[4] = int'(sb) >> 1; r[5] = int'(sb) >>> 1; r[6] = s6'(b) + s; r[7] = s6'(b) + u; r[8] = u6'(sb) + s;
    r[9] = c ? int'(sb) : u; r[10] = c ? int'(sb) : s; r[11] = {int'(sb), 8'h1}; r[12] = -int'(sb); r[13] = ~u6'(sb); r[14] = int'(sb) == 64'shffff_ffff_ffff_ff80; r[15] = int'(sb) == 64'hffff_ffff_ffff_ff80;
    r[16] = int'(sb) < s; r[17] = int'(sb) < u; r[18] = e_t'(b[3:0]); r[19] = p_t'(b) + s; r[20] = signed'(b) + u; r[21] = signed'(b) + s; r[22] = 64'(int'(sb)); r[23] = longint'(int'(sb)) + 1;
    w[0] = longint'(s) + 96'd0; w[1] = longint'(s) + 96'sd0; w[2] = s6'(b) * int'(sb); w[3] = int'(sb) << 40; w[4] = byte'(sb) - u6'(b); w[5] = shortint'(sb) & 96'sh7f_ffff_ffff_ffff_ffff_ffff;
  end
  initial begin c=1; u=5; s=-5; b=8'h2b; sb=-8'sd128; #1 sh(1); c=0; b=8'h9d; sb=8'sd77; s=64'sh8000_0000_0000_0001; u='1; #1 sh(2); sb=-8'sd1; b='1; c=1; #1 sh(3); end
endmodule
"#;

const EXPECTED_CASTS: &[&str] = &[
    "T|1",
    "T|r0 000000000000002b",
    "T|r1 ffffffffffffff80",
    "T|r2 00000000ffffff81",
    "T|r3 ffffffffffffff81",
    "T|r4 7fffffffffffffc0",
    "T|r5 ffffffffffffffc0",
    "T|r6 ffffffffffffffe6",
    "T|r7 0000000000000030",
    "T|r8 fffffffffffffffb",
    "T|r9 00000000ffffff80",
    "T|r10 ffffffffffffff80",
    "T|r11 000000ffffff8001",
    "T|r12 0000000000000080",
    "T|r13 ffffffffffffffff",
    "T|r14 0000000000000001",
    "T|r15 0000000000000000",
    "T|r16 0000000000000001",
    "T|r17 0000000000000000",
    "T|r18 fffffffffffffffb",
    "T|r19 0000000000000026",
    "T|r20 0000000000000030",
    "T|r21 0000000000000026",
    "T|r22 ffffffffffffff80",
    "T|r23 ffffffffffffff81",
    "T|w0 00000000fffffffffffffffb",
    "T|w1 fffffffffffffffffffffffb",
    "T|w2 000000000000000000000a80",
    "T|w3 ffffffffffff800000000000",
    "T|w4 000000000000000000000055",
    "T|w5 007fffffffffffffffffff80",
    "T|2",
    "T|r0 000000000000009d",
    "T|r1 000000000000004d",
    "T|r2 000000000000004e",
    "T|r3 000000000000004e",
    "T|r4 0000000000000026",
    "T|r5 0000000000000026",
    "T|r6 800000000000001e",
    "T|r7 000000000000001c",
    "T|r8 800000000000000e",
    "T|r9 ffffffffffffffff",
    "T|r10 8000000000000001",
    "T|r11 0000000000004d01",
    "T|r12 ffffffffffffffb3",
    "T|r13 fffffffffffffff2",
    "T|r14 0000000000000000",
    "T|r15 0000000000000000",
    "T|r16 0000000000000000",
    "T|r17 0000000000000001",
    "T|r18 fffffffffffffffd",
    "T|r19 800000000000009e",
    "T|r20 000000000000009c",
    "T|r21 7fffffffffffff9e",
    "T|r22 000000000000004d",
    "T|r23 000000000000004e",
    "T|w0 000000008000000000000001",
    "T|w1 ffffffff8000000000000001",
    "T|w2 0000000000000000000008b9",
    "T|w3 0000000000004d0000000000",
    "T|w4 000000000000000000000030",
    "T|w5 00000000000000000000004d",
    "T|3",
    "T|r0 00000000000000ff",
    "T|r1 ffffffffffffffff",
    "T|r2 0000000100000000",
    "T|r3 0000000000000000",
    "T|r4 7fffffffffffffff",
    "T|r5 ffffffffffffffff",
    "T|r6 8000000000000000",
    "T|r7 000000000000003e",
    "T|r8 8000000000000040",
    "T|r9 00000000ffffffff",
    "T|r10 ffffffffffffffff",
    "T|r11 000000ffffffff01",
    "T|r12 0000000000000001",
    "T|r13 ffffffffffffffc0",
    "T|r14 0000000000000000",
    "T|r15 0000000000000000",
    "T|r16 0000000000000000",
    "T|r17 0000000000000001",
    "T|r18 ffffffffffffffff",
    "T|r19 8000000000000100",
    "T|r20 00000000000000fe",
    "T|r21 8000000000000000",
    "T|r22 ffffffffffffffff",
    "T|r23 0000000000000000",
    "T|w0 000000008000000000000001",
    "T|w1 ffffffff8000000000000001",
    "T|w2 000000000000000000000001",
    "T|w3 ffffffffffffff0000000000",
    "T|w4 0000000000000000000000c0",
    "T|w5 007fffffffffffffffffffff",
];

const DESIGN_CAST_SHIFTS: &str = r#"
module top;
  typedef logic signed [5:0] s6; typedef logic [5:0] u6; typedef enum logic signed [3:0] {EA=-3, EB=2} e_t; typedef struct packed {logic signed [3:0] a; logic [3:0] b;} p_t;
  logic [7:0] b; logic signed [7:0] sb; logic [3:0] n; logic [63:0] r[20]; logic [95:0] w[8];
  task sh(int t); $display("T|%0d", t); foreach (r[k]) $display("T|r%0d %h", k, r[k]); foreach (w[k]) $display("T|w%0d %h", k, w[k]); endtask
  always_comb begin
    r[0] = signed'(b) >> 1; r[1] = signed'(b) >>> 1; r[2] = unsigned'(sb) >>> 1; r[3] = u6'(sb) >> 1; r[4] = s6'(b) >>> 1;
    r[5] = 8'(sb) >>> 1; r[6] = e_t'(b[3:0]) >>> 1; r[7] = p_t'(b) >>> 1; r[8] = {sb, b} >> 1; r[9] = (int'(sb) >> 1) + 64'd1;
    r[10] = int'(sb) >>> n; r[11] = int'(sb) % 64'sd7; r[12] = int'(sb) / 64'sd3; r[13] = int'(sb) ** 2; r[14] = {2{int'(sb)}} >> 4;
    r[15] = shortint'(sb) >>> 1; r[16] = longint'(sb) >> 1; r[17] = byte'(b) >>> 1; r[18] = int'(sb) >> 1 == 64'h7fff_ffff_ffff_ffc0; r[19] = (int'(sb) >> 1) + 64'sd1;
    w[0] = signed'(b) << 40; w[1] = s6'(b) << 70; w[2] = int'(sb) <<< n; w[3] = 16'(sb) << 50; w[4] = (int'(sb) << 40) >> 8; w[5] = int'(sb) / 96'd3;
    w[6] = (int'(sb) % 96'sd5) << 1; w[7] = (int'(b) << 70) | 96'd1;
  end
  initial begin b=8'h2b; sb=-8'sd128; n=4'd3; #1 sh(1); b=8'h9d; sb=8'sd77; n=4'd9; #1 sh(2); sb=-8'sd1; b='1; n=4'd0; #1 sh(3); end
endmodule
"#;

const EXPECTED_CAST_SHIFTS: &[&str] = &[
    "T|1",
    "T|r0 0000000000000015",
    "T|r1 0000000000000015",
    "T|r2 0000000000000040",
    "T|r3 0000000000000000",
    "T|r4 fffffffffffffff5",
    "T|r5 ffffffffffffffc0",
    "T|r6 fffffffffffffffd",
    "T|r7 0000000000000015",
    "T|r8 0000000000004015",
    "T|r9 000000007fffffc1",
    "T|r10 fffffffffffffff0",
    "T|r11 fffffffffffffffe",
    "T|r12 ffffffffffffffd6",
    "T|r13 0000000000004000",
    "T|r14 0ffffff80ffffff8",
    "T|r15 ffffffffffffffc0",
    "T|r16 7fffffffffffffc0",
    "T|r17 0000000000000015",
    "T|r18 0000000000000000",
    "T|r19 7fffffffffffffc1",
    "T|w0 0000000000002b0000000000",
    "T|w1 fffffac00000000000000000",
    "T|w2 fffffffffffffffffffffc00",
    "T|w3 fffffffffe00000000000000",
    "T|w4 00ffffffffffff8000000000",
    "T|w5 00000000000000005555552a",
    "T|w6 fffffffffffffffffffffffa",
    "T|w7 00000ac00000000000000001",
    "T|2",
    "T|r0 7fffffffffffffce",
    "T|r1 ffffffffffffffce",
    "T|r2 0000000000000026",
    "T|r3 0000000000000006",
    "T|r4 000000000000000e",
    "T|r5 0000000000000026",
    "T|r6 fffffffffffffffe",
    "T|r7 000000000000004e",
    "T|r8 00000000000026ce",
    "T|r9 0000000000000027",
    "T|r10 0000000000000000",
    "T|r11 0000000000000000",
    "T|r12 0000000000000019",
    "T|r13 0000000000001729",
    "T|r14 00000004d0000004",
    "T|r15 0000000000000026",
    "T|r16 0000000000000026",
    "T|r17 ffffffffffffffce",
    "T|r18 0000000000000000",
    "T|r19 0000000000000027",
    "T|w0 ffffffffffff9d0000000000",
    "T|w1 000007400000000000000000",
    "T|w2 000000000000000000009a00",
    "T|w3 000000000134000000000000",
    "T|w4 000000000000004d00000000",
    "T|w5 000000000000000000000019",
    "T|w6 000000000000000000000004",
    "T|w7 000027400000000000000001",
    "T|3",
    "T|r0 7fffffffffffffff",
    "T|r1 ffffffffffffffff",
    "T|r2 000000000000007f",
    "T|r3 000000000000001f",
    "T|r4 ffffffffffffffff",
    "T|r5 ffffffffffffffff",
    "T|r6 ffffffffffffffff",
    "T|r7 000000000000007f",
    "T|r8 0000000000007fff",
    "T|r9 0000000080000000",
    "T|r10 ffffffffffffffff",
    "T|r11 ffffffffffffffff",
    "T|r12 0000000000000000",
    "T|r13 0000000000000001",
    "T|r14 0fffffffffffffff",
    "T|r15 ffffffffffffffff",
    "T|r16 7fffffffffffffff",
    "T|r17 ffffffffffffffff",
    "T|r18 0000000000000000",
    "T|r19 8000000000000000",
    "T|w0 ffffffffffffff0000000000",
    "T|w1 ffffffc00000000000000000",
    "T|w2 ffffffffffffffffffffffff",
    "T|w3 fffffffffffc000000000000",
    "T|w4 00ffffffffffffff00000000",
    "T|w5 000000000000000055555555",
    "T|w6 fffffffffffffffffffffffe",
    "T|w7 00003fc00000000000000001",
];
