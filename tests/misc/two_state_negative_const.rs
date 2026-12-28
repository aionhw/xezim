//! IEEE 1800-2023 §5.7.1, §11.8.1, §11.8.2: a negative signed constant
//! (`-1`, `-8'sd3`) lowers to the two-state executor. Before, any negative
//! signed literal kept its whole block on the four-state VM, so a reader
//! such as `r = r + (v > 0 ? 1 : -1)` never left it.
//!
//! The constant is the two's-complement pattern of its own width, tagged
//! signed: it is sign-extended where the expression is signed and wider
//! (§11.8.2), zero-extended where the expression is unsigned (§11.8.1), and
//! compared and shifted as signed. Each design must print exactly what it
//! prints with the two-state executor off.

use std::process::Command;

fn run(src: &str, env: &[(&str, &str)]) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_tsneg_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("design.sv");
    std::fs::write(&path, src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", "top", "--no-cache"])
        .arg(&path)
        .env("XEZIM_PROFILE_TIMING", "1");
    for v in [
        "XEZIM_JIT",
        "XEZIM_AOT",
        "XEZIM_TWO_STATE",
        "XEZIM_PROC_FSM",
    ] {
        cmd.env_remove(v);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

fn checks(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("CHECK ")).collect()
}

fn evals(text: &str) -> u64 {
    text.split("two_state_evals=")
        .nth(1)
        .and_then(|t| t.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// Runs `src` with and without the two-state executor and returns the
/// two-state run's output.
fn differential(src: &str) -> String {
    let ts = run(src, &[]);
    let off = run(src, &[("XEZIM_TWO_STATE", "0")]);
    let c = checks(&ts);
    assert!(!c.is_empty(), "no CHECK lines:\n{ts}");
    assert_eq!(
        c,
        checks(&off),
        "two-state vs four-state VM\n{ts}\n---\n{off}"
    );
    ts
}

/// The reader of the NBA fan-out benchmark that kept the four-state VM: the
/// only block here that can run two-state is the `always @(v)` reader.
const READER: &str = r#"`timescale 1ns/1ns
module top;
  int v = 1;
  int r7 = 0;
  always @(v) r7 = r7 + (v > 0 ? 1 : -1);
  initial begin
    repeat (200) begin
      #1 v = v * 1664525 + 1013904223;
      $display("CHECK v=%0d r7=%0d", v, r7);
    end
    $finish;
  end
endmodule
"#;

#[test]
fn negative_constant_reader_runs_two_state() {
    let ts = differential(READER);
    assert!(evals(&ts) >= 100, "reader stayed off two-state:\n{ts}");
}

/// Negative constants against every width and signedness context: a signed
/// sum at the constant's width and wider (sign extension), an unsigned
/// operand (zero extension, §11.8.1), a narrower signed variable, signed
/// compares, an arithmetic shift, bit-wise operators, a select between two
/// negative arms, and stores into wider and narrower targets.
const SHAPES: &str = r#"`timescale 1ns/1ns
module top;
  int v = 7;
  int a = 0, b = 0, c = 0, d = 0, e = 0;
  longint l = 0;
  bit [63:0] u64 = 0;
  logic [31:0] u32 = 0;
  logic [3:0] n4 = 0;
  logic signed [7:0] s8 = 8'sd3;
  logic signed [15:0] s16 = 0;
  bit lt = 0, gt = 0, slt = 0;
  always @(v) begin
    a = a + (v[0] ? -1 : -3);
    b = (b ^ -32'sd5) + (v & -16);
    c = (v + -100) >>> 2;
    d = d - (v < -1 ? -7 : 9);
    l = l + -3;
    l = l + (v > 0 ? 2 : -2);
    u64 = u64 + -1;
    u32 = u32 + -2;
    n4 = n4 + -1;
    s8 = s8 + -8'sd3;
    s16 = s16 + -8'sd1;
    lt = v < -5;
    gt = v > -32'sd5;
    slt = s8 < -8'sd2;
    e = -1;
    e = e * -3 + (v & 5);
  end
  initial begin
    repeat (40) begin
      #1 v = v * 69069 - 12345;
      $display("CHECK v=%0d a=%0d b=%0d c=%0d d=%0d e=%0d l=%0d u64=%0d u32=%0d n4=%0d s8=%0d s16=%0d lt=%0d gt=%0d slt=%0d",
               v, a, b, c, d, e, l, u64, u32, n4, s8, s16, lt, gt, slt);
    end
    $finish;
  end
endmodule
"#;

#[test]
fn negative_constant_widths_and_signedness_match_the_four_state_vm() {
    let ts = differential(SHAPES);
    assert!(evals(&ts) > 0, "block stayed off two-state:\n{ts}");
}

/// The same constants in clocked nonblocking updates, and a `case` with
/// negative items (equality against a negative constant operand).
const CLOCKED: &str = r#"`timescale 1ns/1ns
module top;
  bit clk = 0;
  int q = 0, k = 0, m = 0;
  byte sb = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    q <= q + (q[1] ? -5 : 3);
    sb <= sb - 8'sd7;
    case ((q & 7) - 4)
      -1, -3: k <= k + -1;
      -2: k <= k * -2;
      default: k <= k + 1;
    endcase
    m <= m ^ -1;
  end
  initial begin
    repeat (30) begin
      @(negedge clk);
      $display("CHECK q=%0d sb=%0d k=%0d m=%0d", q, sb, k, m);
    end
    $finish;
  end
endmodule
"#;

#[test]
fn negative_constants_in_clocked_updates_match() {
    let ts = differential(CLOCKED);
    assert!(evals(&ts) > 0, "clocked block stayed off two-state:\n{ts}");
}

/// §6.24.1, §10.7: a negative constant cut to fewer bits takes its sign from
/// its new top bit, not from the wider constant it was.
const CUT: &str = r#"
module leaf #(parameter int W = 8) (input logic signed [9:0] x, output longint o, p, output int q);
  typedef logic signed [W-1:0] t;
  assign o = t'(x);
  always_comb p = t'(x);
  assign q = t'(x);
endmodule
module top;
  longint o [6], p [6];
  int q [6];
  leaf #(8) u0 (10'h200, o[0], p[0], q[0]);  // the cut clears the sign: 0
  leaf #(8) u1 (10'h37f, o[1], p[1], q[1]);  // 127
  leaf #(8) u2 (10'h280, o[2], p[2], q[2]);  // the cut keeps it: -128
  leaf #(8) u3 (10'h080, o[3], p[3], q[3]);  // the cut sets it: -128
  leaf #(4) u4 (10'h3f7, o[4], p[4], q[4]);  // 7
  leaf #(4) u5 (10'h3ff, o[5], p[5], q[5]);  // -1
  initial begin
    #1 foreach (o[i]) $display("CHECK %0d: %0d %0d %0d", i, o[i], p[i], q[i]);
    $finish;
  end
endmodule
"#;

#[test]
fn a_cut_negative_constant_takes_its_new_sign() {
    let ts = differential(CUT);
    assert_eq!(
        checks(&ts),
        [
            "CHECK 0: 0 0 0",
            "CHECK 1: 127 127 127",
            "CHECK 2: -128 -128 -128",
            "CHECK 3: -128 -128 -128",
            "CHECK 4: 7 7 7",
            "CHECK 5: -1 -1 -1",
        ]
    );
}
