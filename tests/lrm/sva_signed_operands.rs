//! §11.8.1, §16.5.1: an assertion reads a design signal, a local variable
//! (§16.10) or an operand kept from the tick (§16.9.3) through a marker, and
//! a signed one is extended by its sign next to a wider operand, as in an
//! `always` block. The value-change functions `$rose`, `$fell`, `$stable`
//! and `$changed` are 1-bit unsigned, so they make the expression around
//! them unsigned, and a size cast has its operand's sign and a cast to a
//! type that type's sign (§6.24.1). Each assertion below has a twin in an
//! `always` block that reads the same values: a one-tick-old copy stands for
//! `$past`, a local variable or an operand kept for a future value, and a
//! comparison of a bit with its old copy for a value-change function; a
//! module instantiated three times reads `$sampled` of a signed port in
//! `disable iff` and in its pass action. Their pass and fail counts must
//! agree in every mode: with the booleans compiled, interpreted
//! (`XEZIM_PURE_EXPRS=0`), checked at every evaluation
//! (`XEZIM_PURE_VERIFY=1`), with four-state values, without compiled methods
//! and with the JIT. The interpreter extended such operands the other way,
//! and the compiled booleans' audit then turned the compiled ones off.
use std::path::PathBuf;
use std::process::Command;

const DESIGN: &str = r#"
`timescale 1ns/1ns
// The same boolean in each instance, with `$sampled` of a signed port in
// `disable iff` and in the pass action, next to its twin.
module inst(input logic clk, input logic signed [2:0] a, input logic [3:0] u,
            input logic signed [4:0] b);
  int p = 0, f = 0, s = 0, pe = 0, fe = 0, se = 0;
  x: assert property (@(posedge clk) disable iff ($sampled(a) < b - 5'sd8) (-a) > u)
    begin p++; s += $sampled(a) < b; end
  else f++;
  always @(posedge clk)
    if (!(a < b - 5'sd8)) begin
      if ((-a) > u) begin pe++; se += a < b; end
      else fe++;
    end
endmodule
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  global clocking gc @(posedge clk); endclocking
  logic [31:0] r = 32'h1234_5679;
  logic signed [2:0] sa = 0, sa_d = 0;
  logic signed [4:0] sb = 0;
  logic [3:0] u = 0;
  logic [7:0] w = 0;
  int n = 0;
  localparam int W = 6;
  typedef logic [5:0] u6_t;
  int pa [20], fa [20], pe [20], fe [20];
  logic [7:0] p19 = 0;
  logic [4:0] c8, c9, c10, c11, p8, p9, p10, p11;
  // Counts falling edges, so that `disable iff` reads the value the
  // `always` block reads at the rising edge.
  int m = 0;
  always @(negedge clk) m <= m + 1;
  always @(negedge clk) begin
    r = {r[30:0], r[31] ^ r[21] ^ r[1] ^ r[0]};
    {sa, sb, u, w} <= r[19:0];
  end
  inst i0 (.clk(clk), .a(sa), .u(u), .b(sb));
  inst i1 (.clk(clk), .a(r[24:22]), .u(r[28:25]), .b(r[31:27]));
  inst i2 (.clk(clk), .a(w[2:0]), .u(w[7:4]), .b(sb));
  // One tick: a signed signal next to a wider unsigned or signed operand.
  a0: assert property (@(posedge clk) (-sa) > u) pa[0]++; else fa[0]++;
  a1: assert property (@(posedge clk) sa + w > 8'd100) pa[1]++; else fa[1]++;
  a2: assert property (@(posedge clk) (sa ? sb : u) == w[4:0]) pa[2]++; else fa[2]++;
  a3: assert property (@(posedge clk) sa < sb + 5'sd1) pa[3]++; else fa[3]++;
  // $past (§16.9.3) of a signed signal.
  a4: assert property (@(posedge clk) $past(sa) < sb) pa[4]++; else fa[4]++;
  // A signed local variable (§16.10).
  property lv_neg;
    logic signed [2:0] v;
    (1, v = sa) |=> (-v) > u;
  endproperty
  property lv_cmp;
    logic signed [2:0] v;
    (1, v = sa) |=> v < sb;
  endproperty
  a5: assert property (@(posedge clk) lv_neg) pa[5]++; else fa[5]++;
  a6: assert property (@(posedge clk) lv_cmp) pa[6]++; else fa[6]++;
  // An operand kept from the tick next to a future value.
  a7: assert property (@(posedge clk) $future_gclk(sb) > sa) pa[7]++; else fa[7]++;
  // $past of a value-change function (§16.9.3), a 1-bit unsigned value that
  // makes the expression around it unsigned, next to signed operands of
  // other widths: `sa` is extended with zeros (§11.8.2).
  a8: assert property (@(posedge clk) disable iff (m < 2)
    $past(u[1] ? $rose(sa[0]) : (u[0] ? sb : sa)) > 5'd7) pa[8]++; else fa[8]++;
  a9: assert property (@(posedge clk) disable iff (m < 2)
    $past(u[1] ? $fell(sa[0]) : (u[0] ? sb : sa)) > 5'd7) pa[9]++; else fa[9]++;
  a10: assert property (@(posedge clk) disable iff (m < 2)
    $past(u[1] ? $stable(sa[0]) : (u[0] ? sb : sa)) > 5'd7) pa[10]++; else fa[10]++;
  a11: assert property (@(posedge clk) disable iff (m < 2)
    $past(u[1] ? $changed(sa[0]) : (u[0] ? sb : sa)) > 5'd7) pa[11]++; else fa[11]++;
  // Casts (§6.24.1): a size cast keeps its operand's sign, a type cast has
  // its type's, and an unsigned one makes the signed operands next to it
  // extend with zeros; nested, under `?:`, beside a shift and in `$past`.
  a12: assert property (@(posedge clk) 12'(u) >= (sa & sb)) pa[12]++; else fa[12]++;
  a13: assert property (@(posedge clk) W'(w) < (sa + sb)) pa[13]++; else fa[13]++;
  a14: assert property (@(posedge clk) byte'(u) > (sa - 5'sd1)) pa[14]++; else fa[14]++;
  a15: assert property (@(posedge clk) u6_t'(sa) > sb) pa[15]++; else fa[15]++;
  a16: assert property (@(posedge clk) 5'(u6_t'(w)) > (sa ^ sb)) pa[16]++; else fa[16]++;
  a17: assert property (@(posedge clk) (w[0] ? 6'(u) : sb) > sa) pa[17]++; else fa[17]++;
  a18: assert property (@(posedge clk) (sb >>> 2'(u)) > (sa + 4'(w))) pa[18]++; else fa[18]++;
  a19: assert property (@(posedge clk) disable iff (m < 2)
    $past(8'(u) + sa) > sb) pa[19]++; else fa[19]++;
  always @(posedge clk) begin
    if ((-sa) > u) pe[0]++; else fe[0]++;
    if (sa + w > 8'd100) pe[1]++; else fe[1]++;
    if ((sa ? sb : u) == w[4:0]) pe[2]++; else fe[2]++;
    if (sa < sb + 5'sd1) pe[3]++; else fe[3]++;
    if (sa_d < sb) pe[4]++; else fe[4]++;
    if (n > 0) begin
      if ((-sa_d) > u) pe[5]++; else fe[5]++;
      if (sa_d < sb) pe[6]++; else fe[6]++;
      if (sb > sa_d) pe[7]++; else fe[7]++;
    end
    c8 = u[1] ? (sa[0] && !sa_d[0]) : (u[0] ? sb : sa);
    c9 = u[1] ? (!sa[0] && sa_d[0]) : (u[0] ? sb : sa);
    c10 = u[1] ? (sa[0] == sa_d[0]) : (u[0] ? sb : sa);
    c11 = u[1] ? (sa[0] != sa_d[0]) : (u[0] ? sb : sa);
    if (m > 1) begin
      if (p8 > 5'd7) pe[8]++; else fe[8]++;
      if (p9 > 5'd7) pe[9]++; else fe[9]++;
      if (p10 > 5'd7) pe[10]++; else fe[10]++;
      if (p11 > 5'd7) pe[11]++; else fe[11]++;
    end
    if (12'(u) >= (sa & sb)) pe[12]++; else fe[12]++;
    if (W'(w) < (sa + sb)) pe[13]++; else fe[13]++;
    if (byte'(u) > (sa - 5'sd1)) pe[14]++; else fe[14]++;
    if (u6_t'(sa) > sb) pe[15]++; else fe[15]++;
    if (5'(u6_t'(w)) > (sa ^ sb)) pe[16]++; else fe[16]++;
    if ((w[0] ? 6'(u) : sb) > sa) pe[17]++; else fe[17]++;
    if ((sb >>> 2'(u)) > (sa + 4'(w))) pe[18]++; else fe[18]++;
    if (m > 1) begin
      if (p19 > sb) pe[19]++; else fe[19]++;
    end
    p19 <= 8'(u) + sa;
    p8 <= c8;
    p9 <= c9;
    p10 <= c10;
    p11 <= c11;
    sa_d <= sa;
    n <= n + 1;
  end
  initial #20003 begin
    foreach (pa[k]) $display("T %0d pass %0d fail %0d always %0d %0d", k, pa[k], fa[k], pe[k], fe[k]);
    $display("T i0 pass %0d fail %0d always %0d %0d sampled %0d %0d", i0.p, i0.f, i0.pe, i0.fe, i0.s, i0.se);
    $display("T i1 pass %0d fail %0d always %0d %0d sampled %0d %0d", i1.p, i1.f, i1.pe, i1.fe, i1.s, i1.se);
    $display("T i2 pass %0d fail %0d always %0d %0d sampled %0d %0d", i2.p, i2.f, i2.pe, i2.fe, i2.s, i2.se);
    $finish;
  end
endmodule
"#;

/// The modes every count must hold in.
const MODES: [&[(&str, &str)]; 6] = [
    &[("XEZIM_PROFILE_TIMING", "1")],
    &[("XEZIM_PURE_EXPRS", "0")],
    &[("XEZIM_PURE_VERIFY", "1")],
    &[("XEZIM_TWO_STATE", "0")],
    &[("XEZIM_COMPILE_METHODS", "0")],
    &[("XEZIM_JIT", "1")],
];

/// The `T` lines: each assertion's passes and failures, then its twin's;
/// for each instance also the sum of `$sampled(a) < b` over the passes.
const EXPECTED: [&str; 23] = [
    "T 0 pass 1331 fail 669 always 1331 669",
    "T 1 pass 1225 fail 775 always 1225 775",
    "T 2 pass 62 fail 1938 always 62 1938",
    "T 3 pass 963 fail 1037 always 963 1037",
    "T 4 pass 969 fail 1031 always 969 1031",
    "T 5 pass 1341 fail 658 always 1341 658",
    "T 6 pass 969 fail 1030 always 969 1030",
    "T 7 pass 969 fail 1030 always 969 1030",
    "T 8 pass 383 fail 1615 always 383 1615",
    "T 9 pass 383 fail 1615 always 383 1615",
    "T 10 pass 383 fail 1615 always 383 1615",
    "T 11 pass 383 fail 1615 always 383 1615",
    "T 12 pass 1798 fail 202 always 1798 202",
    "T 13 pass 568 fail 1432 always 568 1432",
    "T 14 pass 1917 fail 83 always 1917 83",
    "T 15 pass 1048 fail 952 always 1048 952",
    "T 16 pass 972 fail 1028 always 972 1028",
    "T 17 pass 1563 fail 437 always 1563 437",
    "T 18 pass 493 fail 1507 always 493 1507",
    "T 19 pass 676 fail 1322 always 676 1322",
    "T i0 pass 693 fail 340 always 693 340 sampled 326 326",
    "T i1 pass 684 fail 334 always 684 334 sampled 318 318",
    "T i2 pass 699 fail 328 always 699 328 sampled 346 346",
];

/// Simulate `DESIGN` with `env` set; its stdout and stderr.
fn run(env: &[(&str, &str)]) -> String {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("xezim_sva_signed_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    std::fs::write(dir.join("design.sv"), DESIGN).expect("write design");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.current_dir(&dir)
        .args(["--simulate", "-s", "top", "design.sv", "--no-cache"]);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

/// Every assertion counts what its `always` twin counts, the same in every
/// mode, and no compiled boolean disagrees with the interpreter.
#[test]
fn signed_operands_in_assertions_extend_by_their_sign() {
    for env in MODES {
        let text = run(env);
        let t: Vec<&str> = text.lines().filter(|l| l.starts_with("T ")).collect();
        assert_eq!(t, EXPECTED, "{env:?}:\n{text}");
        assert!(!text.contains("[PURE-DIVERGE]"), "{env:?}:\n{text}");
        for l in &t {
            let n: Vec<&str> = l.split_whitespace().collect();
            assert_eq!((n[3], n[5]), (n[7], n[8]), "{env:?}: {l}");
            if n.len() > 9 {
                assert_eq!(n[10], n[11], "{env:?}: {l}");
            }
        }
    }
}
