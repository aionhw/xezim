//! §16.7: the booleans of a concurrent assertion's sequences are compiled
//! to bytecode at their first evaluation and kept (`pure_code`). Each one
//! must give what the interpreter gives: x and z through `===`, `!==`,
//! `==?`, `&&`, `||`, `->`, `<->`, `?:` and `$isunknown` (§11.4, §20.9);
//! package enum constants and parameters; array elements behind constant
//! and variable selects and members of packed structures; the same names in
//! two generate scopes, two instances and the top; a local variable named
//! like a design signal (§16.10); a sequence that changes clock (§16.13);
//! and `disable iff` (§16.12). The design's counts are checked in every
//! mode, with every evaluation checked against the interpreter
//! (`XEZIM_PURE_VERIFY=1`) and with nothing compiled
//! (`XEZIM_PURE_EXPRS=0`), and after a checkpoint restore, which builds the
//! programs again. A boolean the audit sends back to the interpreter would
//! show as `[PURE-DIVERGE]` and in `audit_off` of `[PROF] pure_exprs`
//! (`XEZIM_PROFILE_TIMING=1`); both must stay empty. The booleans the
//! compiler leaves to the interpreter (a local variable, a sampled-value
//! function, another system function, a rooted name) are counted by reason,
//! with their evaluations. The copies of the booleans that a property with a
//! future sampled-value function makes at every tick (§16.9.3) are not
//! compiled, and a boolean over an array of the packed memory arena is
//! refused as one.
//!
//! Booleans that mix signed and unsigned operands of different widths
//! (§11.8.1) are checked against the same expressions in an `always` block.
//! A signed literal that `===` or `!==` compares with a wider operand not
//! known to be signed, which the interpreter extends by its sign, stays with
//! the interpreter; the forms both readings agree on compile. So do a fill
//! literal that a cast, a sign conversion or a replication gives its own
//! width (§5.7.1), a select with a constant index out of the range or one
//! wider than 32 bits, one whose declared width or sign the compiler does
//! not find, and any other select at the ticks where its index has x bits or
//! is out of the range (§11.5.1).
//!
//! xezim gave the same counts before the booleans were compiled.
use std::path::{Path, PathBuf};
use std::process::Command;

const LEAVES: &str = r#"
// Booleans of every shape the compiler takes, and of each kind it leaves to
// the interpreter, each in an assertion whose action counts its passes and
// failures. The clock rises at 5, 15, ..., 195; ck2 at 7, 21, ....
`timescale 1ps/1ps
package pk;
  typedef enum logic [1:0] {IDLE, RUN, DONE, ERR} st_e;
  parameter int LIM = 5;
endpackage

typedef struct packed { logic [3:0] hi; logic [3:0] lo; } pair_t;

// The same names in two instances: each one's boolean reads its own cells.
module leaf_sub(input logic clk, input logic [7:0] i);
  logic [3:0] cnt = 0;
  int sp = 0, sf = 0;
  always @(posedge clk) cnt <= cnt + 1;
  a_sub: assert property (@(posedge clk) cnt != i[3:0]) sp++; else sf++;
endmodule

module top;
  import pk::*;
  localparam int P = 3;
  logic clk = 0, ck2 = 0;
  initial forever #5 clk = ~clk;
  initial forever #7 ck2 = ~ck2;
  int pc [14], fc [14];
  logic [7:0] v = 0, xv = 8'bx;
  logic a = 0, b = 0, xa = 1'bz;
  pair_t s = 0;
  st_e st = IDLE;
  logic [3:0] cnt = 4'h7;
  logic [7:0] mem [0:3];
  int j = 0;

  leaf_sub u1 (.clk(clk), .i(v));
  leaf_sub u2 (.clk(ck2), .i(xv));

  // The same name in two generate scopes and at the top.
  for (genvar g = 0; g < 2; g++) begin : gb
    logic [3:0] cnt = 0;
    always @(posedge clk) cnt <= cnt + g + 1;
    a_g: assert property (@(posedge clk) cnt != 4'd5 && cnt != top.cnt) pc[12+g]++; else fc[12+g]++;
  end

  // x and z through the 4-state operators (§11.4.5, §11.4.6, §11.4.7,
  // §11.4.11) and $isunknown (§20.9).
  a0: assert property (@(posedge clk) (xv === 8'bx) || (v == 8'h5a)) pc[0]++; else fc[0]++;
  a1: assert property (@(posedge clk) (xv ==? 8'b1x0x_xxxx) -> (xa !== 1'bz)) pc[1]++; else fc[1]++;
  a2: assert property (@(posedge clk) $isunknown(xv) <-> !a) pc[2]++; else fc[2]++;
  a3: assert property (@(posedge clk) (a ? (xv != 0) : (s.hi < 4'd8)) && (xa || b || !a)) pc[3]++; else fc[3]++;
  // Package enum constants and parameters, a sequence over two ticks.
  a4: assert property (@(posedge clk) (st == RUN) |-> ##1 (v < LIM || cnt != P)) pc[4]++; else fc[4]++;
  // Array elements behind a constant and a variable select, a member bit.
  a5: assert property (@(posedge clk) mem[j] != mem[1] || s.lo[2]) pc[5]++; else fc[5]++;
  // A local variable named like a design signal (§16.10): `v` in the
  // property is the local, not the module's `v`.
  property lp;
    logic [7:0] v;
    (a, v = s) |=> (v == s) || b;
  endproperty
  a6: assert property (@(posedge clk) lp) pc[6]++; else fc[6]++;
  // A sequence that changes clock (§16.13).
  a7: assert property (@(posedge clk) a ##1 @(posedge ck2) (v != 0 && xa !== 1'bx)) pc[7]++; else fc[7]++;
  // disable iff (§16.12) next to x and z.
  a8: assert property (@(posedge clk) disable iff (b) (a && v[0]) |=> (xv !== v)) pc[8]++; else fc[8]++;
  // Left to the interpreter: a sampled-value function (§16.9.3), another
  // system function and a rooted name.
  a9: assert property (@(posedge clk) $rose(a) |-> (v != 0)) pc[9]++; else fc[9]++;
  a10: assert property (@(posedge clk) $onehot0(s) || a) pc[10]++; else fc[10]++;
  a11: assert property (@(posedge clk) $root.top.cnt != 4'd0) pc[11]++; else fc[11]++;

  initial begin
    foreach (mem[i]) mem[i] = i;
    #12 a = 1; v = 8'h5a; s = 8'h93;
    #10 xv = 8'b1x0z_01xz; xa = 1'b1; st = RUN;
    #10 j = 1; mem[1] = 8'h01; cnt = 4'h3;
    #10 a = 0; xv = 8'h11; s = 8'h0f;
    #10 b = 1; v = 8'h03; st = DONE;
    #10 b = 0; a = 1; xa = 1'bx; v = 8'h00;
    #10 xv = 8'bz; s.lo = 4'bx0z1; cnt = 4'h0;
    #10 a = 0; v = 8'h04; st = RUN; xa = 1'b0;
    #10 xv = 8'h04; mem[j] = 8'hxz; s = 8'h21;
    #10 a = 1; b = 1; v = 8'h05; cnt = 4'h5;
    #10 b = 0; xv = 8'bx; st = IDLE; j = 3;
    #10 a = 0; s = 8'hc4; xa = 1'bz;
    #10 v = 8'h81; mem[3] = 8'h81; cnt = 4'h9;
    #10 a = 1; xv = 8'h80; st = ERR;
    #10 a = 0; v = 8'h00;
    #43 foreach (pc[i]) $display("T %0d pass %0d fail %0d", i, pc[i], fc[i]);
    $display("T sub pass %0d %0d fail %0d %0d", u1.sp, u2.sp, u1.sf, u2.sf);
    $finish;
  end
endmodule
"#;

/// The modes every expected value holds in.
pub(super) const MODES: [&[(&str, &str)]; 5] = [
    &[("XEZIM_PROFILE_TIMING", "1")],
    &[("XEZIM_COMPILE_METHODS", "0")],
    &[("XEZIM_TWO_STATE", "0")],
    &[("XEZIM_JIT", "1")],
    &[("XEZIM_JIT", "1"), ("XEZIM_TWO_STATE", "0")],
];

/// The counts of `LEAVES`, the same in every mode.
const EXPECTED: [&str; 15] = [
    "T 0 pass 8 fail 11",
    "T 1 pass 10 fail 9",
    "T 2 pass 7 fail 12",
    "T 3 pass 8 fail 11",
    "T 4 pass 4 fail 2",
    "T 5 pass 13 fail 6",
    "T 6 pass 4 fail 4",
    "T 7 pass 6 fail 13",
    "T 8 pass 2 fail 0",
    "T 9 pass 3 fail 1",
    "T 10 pass 10 fail 9",
    "T 11 pass 16 fail 3",
    "T 12 pass 17 fail 2",
    "T 13 pass 18 fail 1",
    "T sub pass 17 8 fail 2 6",
];

/// Booleans of `LEAVES` compiled, and those left to the interpreter by
/// reason with their evaluations.
const COMPILED: u64 = 17;
const REFUSED: [(&str, u64, u64); 4] = [
    ("BinaryOp_other", 1, 19),
    ("sampled_value", 1, 19),
    ("sequence_local", 1, 8),
    ("system_call", 1, 19),
];

const FOLDED: &str = r#"
// A property with a future sampled-value function, whose automaton is copied
// at every tick of the global clock, and a boolean over an array of the
// packed memory arena. The clock rises at 5, 15, ..., the global clock at
// every odd picosecond.
`timescale 1ps/1ps
module top;
  logic clk = 0, gclk = 0;
  logic [7:0] a = 0;
  logic [7:0] big [0:131071];
  int pc = 0, fc = 0;
  global clocking gc @(posedge gclk); endclocking
  always #5 clk = ~clk;
  always #1 gclk = ~gclk;
  always @(negedge clk) a <= a + 7;
  initial begin
    big[2] = 8'd9;
    big[9] = 8'd9;
  end
  for (genvar g = 0; g < 2; g++) begin : gb
    x: assert property (@(posedge gclk) $rising_gclk(clk) |-> ((a[2] || a != 8'd9) && (a[3:0] + a[7:4] != g)))
      pc++;
    else fc++;
  end
  y: assert property (@(posedge clk) big[a[3:0]] != 8'd9) pc++; else fc++;
  initial #400 begin
    $display("T pass %0d fail %0d", pc, fc);
    $finish;
  end
endmodule
"#;

/// `FOLDED`'s counts, the same in xezim before the booleans were compiled.
const FOLDED_EXPECTED: [&str; 1] = ["T pass 79 fail 41"];

/// Booleans of `FOLDED` compiled, and those left to the interpreter by
/// reason with their evaluations: the per-tick copies count under `folded`
/// with no refused boolean.
const FOLDED_COMPILED: u64 = 0;
const FOLDED_REFUSED: [(&str, u64, u64); 2] = [("arena_array", 1, 40), ("folded", 0, 478)];

const MIXED: &str = r#"
// Booleans that mix signed and unsigned operands of different widths, each
// next to the same expression in an always block (§11.8.1). The clock rises
// at 5, 15, ..., 1995.
`timescale 1ns/1ns
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [31:0] r = 32'h1234_5679;
  logic signed [2:0] sa = 0;
  logic signed [4:0] sb = 0;
  logic [3:0] u = 0;
  logic [7:0] w = 0;
  logic [2:0] q = 0;
  logic i = 0;
  logic signed [3:0][3:0] sr = 0;
  logic signed [3:0] su [0:3] = '{default: 0};
  struct packed { logic signed [3:0] a; logic u; } ss = 0;
  logic [1:0] k = 0;
  int p [20], e [20];
  always @(negedge clk) begin
    r = {r[30:0], r[31] ^ r[21] ^ r[1] ^ r[0]};
    {i, q, sa, u, sb, w} <= r[23:0];
    {k, sr, ss} <= r[30:8];
    foreach (su[j]) su[j] <= r[4 * j + 9 +: 4];
  end
  m0: assert property (@(posedge clk) (sa | u) < w) p[0]++;
  m1: assert property (@(posedge clk) sa + w > 8'd100) p[1]++;
  m2: assert property (@(posedge clk) (sa >>> 1) < w) p[2]++;
  m3: assert property (@(posedge clk) (-sa) > u) p[3]++;
  m4: assert property (@(posedge clk) (sa ? sb : u) == w[4:0]) p[4]++;
  m5: assert property (@(posedge clk) sa < sb + 0) p[5]++;
  m6: assert property (@(posedge clk) (~sa ^ 1'b0) > w) p[6]++;
  m7: assert property (@(posedge clk) (i ? sa : u) + q > 4'd7) p[7]++;
  m8: assert property (@(posedge clk) (sa + sb) > $signed(w)) p[8]++;
  m9: assert property (@(posedge clk) ((sb ^ sa) & 8'hff) > 8'd20) p[9]++;
  // Selects (§7.4.1, §11.8.1): a row of a signed packed array and a part
  // select are unsigned, also over the full width; an element of an unpacked
  // array and a member have their type's sign.
  m10: assert property (@(posedge clk) sr[k] < sb) p[10]++;
  m11: assert property (@(posedge clk) su[k] < sb) p[11]++;
  m12: assert property (@(posedge clk) (su[k] >>> 1) < sb) p[12]++;
  m13: assert property (@(posedge clk) su[k] / 3'sd2 < sb) p[13]++;
  m14: assert property (@(posedge clk) su[k] === sb) p[14]++;
  m15: assert property (@(posedge clk) ss.a < sb) p[15]++;
  m16: assert property (@(posedge clk) ss.a[3:0] < sb) p[16]++;
  m17: assert property (@(posedge clk) sb[4:0] < su[k]) p[17]++;
  m18: assert property (@(posedge clk) (sr[k][3:1] >>> 1) + sa < sb) p[18]++;
  m19: assert property (@(posedge clk) {su[k]} + sa < sb) p[19]++;
  always @(posedge clk) begin
    if ((sa | u) < w) e[0]++;
    if (sa + w > 8'd100) e[1]++;
    if ((sa >>> 1) < w) e[2]++;
    if ((-sa) > u) e[3]++;
    if ((sa ? sb : u) == w[4:0]) e[4]++;
    if (sa < sb + 0) e[5]++;
    if ((~sa ^ 1'b0) > w) e[6]++;
    if ((i ? sa : u) + q > 4'd7) e[7]++;
    if ((sa + sb) > $signed(w)) e[8]++;
    if (((sb ^ sa) & 8'hff) > 8'd20) e[9]++;
    if (sr[k] < sb) e[10]++;
    if (su[k] < sb) e[11]++;
    if ((su[k] >>> 1) < sb) e[12]++;
    if (su[k] / 3'sd2 < sb) e[13]++;
    if (su[k] === sb) e[14]++;
    if (ss.a < sb) e[15]++;
    if (ss.a[3:0] < sb) e[16]++;
    if (sb[4:0] < su[k]) e[17]++;
    if ((sr[k][3:1] >>> 1) + sa < sb) e[18]++;
    if ({su[k]} + sa < sb) e[19]++;
  end
  initial #2003 begin
    foreach (p[k]) $display("T %0d pass %0d always %0d", k, p[k], e[k]);
    $finish;
  end
endmodule
"#;

/// The passes of `MIXED`'s assertions and of their `always` twins.
const MIXED_EXPECTED: [&str; 20] = [
    "T 0 pass 192 always 192",
    "T 1 pass 129 always 129",
    "T 2 pass 199 always 199",
    "T 3 pass 143 always 143",
    "T 4 pass 5 always 5",
    "T 5 pass 94 always 94",
    "T 6 pass 200 always 200",
    "T 7 pass 92 always 92",
    "T 8 pass 103 always 103",
    "T 9 pass 66 always 66",
    "T 10 pass 151 always 151",
    "T 11 pass 98 always 98",
    "T 12 pass 95 always 95",
    "T 13 pass 93 always 93",
    "T 14 pass 9 always 9",
    "T 15 pass 93 always 93",
    "T 16 pass 194 always 194",
    "T 17 pass 31 always 31",
    "T 18 pass 165 always 165",
    "T 19 pass 125 always 125",
];

/// Booleans of `MIXED` compiled; none is left to the interpreter.
const MIXED_COMPILED: u64 = 20;

const LITERALS: &str = r#"
// Signed literals compared by `===`, `!==` and `==?`, each next to the same
// comparison in an always block. The first four keep the interpreter's
// reading, which extends the literal by its sign (2'sd3 is 3'b111 next to
// u3), and an always block does not share it. The clock rises at 5, 15,
// ..., 395.
`timescale 1ns/1ns
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int n = 0;
  logic [2:0] u3 = 0;
  logic [7:0] u8 = 0;
  logic [63:0] w = 0;
  logic [3:0] x4 = 0;
  logic signed [2:0] s3 = 0;
  int p [11], e [11];
  always @(negedge clk) begin
    n <= n + 1;
    u3 <= n[2:0];
    s3 <= n[4:2];
    w <= n[0] ? '1 : 64'hff;
    case (n[2:0])
      0, 2, 5: u8 <= 8'hf8;
      1, 6: u8 <= 8'h08;
      3: u8 <= 8'hff;
      default: u8 <= 8'h00;
    endcase
    case (n[1:0])
      0, 2: x4 <= 4'b0x01;
      1: x4 <= 4'bxx01;
      3: x4 <= 4'b0101;
    endcase
  end
  l0: assert property (@(posedge clk) 2'sd3 !== u3) p[0]++;
  l1: assert property (@(posedge clk) w === 8'shff) p[1]++;
  l2: assert property (@(posedge clk) x4 !== 3'sbx01) p[2]++;
  l3: assert property (@(posedge clk) -4'sd8 === u8) p[3]++;
  l4: assert property (@(posedge clk) u8 === 0) p[4]++;
  l5: assert property (@(posedge clk) u3 !== 1) p[5]++;
  l6: assert property (@(posedge clk) -4'd1 === u8) p[6]++;
  l7: assert property (@(posedge clk) -1 === w) p[7]++;
  l8: assert property (@(posedge clk) s3 === 2'sd3) p[8]++;
  l9: assert property (@(posedge clk) 2'sd3 === u3[1:0]) p[9]++;
  l10: assert property (@(posedge clk) u3 ==? 2'sb1?) p[10]++;
  always @(posedge clk) begin
    if (2'sd3 !== u3) e[0]++;
    if (w === 8'shff) e[1]++;
    if (x4 !== 3'sbx01) e[2]++;
    if (-4'sd8 === u8) e[3]++;
    if (u8 === 0) e[4]++;
    if (u3 !== 1) e[5]++;
    if (-4'd1 === u8) e[6]++;
    if (-1 === w) e[7]++;
    if (s3 === 2'sd3) e[8]++;
    if (2'sd3 === u3[1:0]) e[9]++;
    if (u3 ==? 2'sb1?) e[10]++;
  end
  initial #403 begin
    foreach (p[k]) $display("T %0d pass %0d always %0d", k, p[k], e[k]);
    $finish;
  end
endmodule
"#;

/// The passes of `LITERALS`' assertions and of their `always` twins.
const LITERALS_EXPECTED: [&str; 11] = [
    "T 0 pass 36 always 35",
    "T 1 pass 19 always 20",
    "T 2 pass 30 always 20",
    "T 3 pass 10 always 15",
    "T 4 pass 10 always 10",
    "T 5 pass 35 always 35",
    "T 6 pass 5 always 5",
    "T 7 pass 19 always 19",
    "T 8 pass 4 always 4",
    "T 9 pass 9 always 9",
    "T 10 pass 9 always 9",
];

/// `LITERALS`' booleans compiled, and those left to the interpreter: the
/// first four and the `==?`, at each of their 40 evaluations.
const LITERALS_COMPILED: u64 = 6;
const LITERALS_REFUSED: [(&str, u64, u64); 2] =
    [("BinaryOp_other", 1, 40), ("signed_literal", 4, 160)];

const NEG_INDEX: &str = r#"
// An element read through a narrow signed index (§7.4.6, §11.8.1): `3'(s)`
// keeps the sign of `s`, so the index runs 0 to 3, then -4 to -1, and again.
// It first leaves `mem` at the fifth tick, and a read outside it is x. The
// clock rises at 5, 15, ..., 195.
`timescale 1ps/1ps
module top;
  logic clk = 0;
  initial forever #5 clk = ~clk;
  logic [7:0] mem [8];
  logic signed [15:0] s = 0;
  int p = 0, f = 0, e = 0, g = 0;
  initial foreach (mem[i]) mem[i] = 8'(i + 1);
  always @(negedge clk) s <= s + 1;
  a: assert property (@(posedge clk) mem[3'(s)] != 8'h00) p++; else f++;
  always @(posedge clk) if (mem[3'(s)] != 8'h00) e++; else g++;
  initial #200 begin
    $display("T pass %0d fail %0d always %0d %0d", p, f, e, g);
    $finish;
  end
endmodule
"#;

/// `NEG_INDEX`'s counts: elements 0 to 3 at 12 ticks, x at the other 8.
const NEG_EXPECTED: [&str; 1] = ["T pass 12 fail 8 always 12 8"];

/// Booleans of `NEG_INDEX` compiled.
const NEG_COMPILED: u64 = 1;

const FILLS: &str = r#"
// Fill literals (§5.7.1) in places that give them their own width, one bit
// (§6.24.1, §11.4.12, §11.6.1), and beside an operand whose width they take.
// `v` is 0 at the first 6 ticks, 1 at 4, 8'hff at 7 and 2 at 3, so a fill that
// kept growing would first show after the audited evaluations. So are the
// elements of `un`, and then only the one with the label 1 is above 3. The
// clock rises at 5, 15, ..., 195.
`timescale 1ps/1ps
module top;
  logic clk = 0;
  initial forever #5 clk = ~clk;
  logic [7:0] v = 0;
  logic [2:0] un [-1:2] = '{default: 0};
  logic d = 1;
  int n = 0, p [20];
  always @(negedge clk) begin
    n++;
    v <= n < 6 ? 8'h00 : n < 10 ? 8'h01 : n < 17 ? 8'hff : 8'h02;
    if (n == 6) un <= '{1, 2, 7, 3};
  end
  // An untyped formal's default keeps its own width (§16.8).
  property q(x = '1);
    @(posedge clk) v == x;
  endproperty
  a0: assert property (q()) p[0]++;
  a1: assert property (@(posedge clk) v == {1{'1}}) p[1]++;
  a2: assert property (@(posedge clk) v == bit'('1)) p[2]++;
  a3: assert property (@(posedge clk) v == logic'(d ? '1 : '0)) p[3]++;
  a4: assert property (@(posedge clk) v == signed'(~'0)) p[4]++;
  a5: assert property (@(posedge clk) v == $unsigned(d ? '1 : 'x)) p[5]++;
  a6: assert property (@(posedge clk) v == 1'('1 << d)) p[6]++;
  // These compile.
  a7: assert property (@(posedge clk) v == '1) p[7]++;
  a8: assert property (@(posedge clk) v == {'1}) p[8]++;
  a9: assert property (@(posedge clk) v == (d ? '1 : 8'h02)) p[9]++;
  a10: assert property (@(posedge clk) (v & bit'('1 & d)) != '0) p[10]++;
  a11: assert property (@(posedge clk) (v ^ '1) == {2{4'hf}}) p[11]++;
  // An index and a bound are self-determined: these name label 1 (a12 to
  // a14), 0 (a15, a16), 1 and 0 (a17), and 2 and 1 (a18).
  a12: assert property (@(posedge clk) un['1] > 3) p[12]++;
  a13: assert property (@(posedge clk) un[(d ? '1 : '0)] > 3) p[13]++;
  a14: assert property (@(posedge clk) v[~'0]) p[14]++;
  a15: assert property (@(posedge clk) v['1 + 1'b1]) p[15]++;
  a16: assert property (@(posedge clk) v['1 << d]) p[16]++;
  a17: assert property (@(posedge clk) v['1:0] == 2) p[17]++;
  a18: assert property (@(posedge clk) v[(d ? '1 : '0) +: 2] == 1) p[18]++;
  // This one compiles: its fill is beside the select.
  a19: assert property (@(posedge clk) v != '1 && un[1'b1] > 3) p[19]++;
  initial #200 begin
    foreach (p[k]) $display("T %0d pass %0d", k, p[k]);
    $finish;
  end
endmodule
"#;

/// The passes of `FILLS`' assertions.
const FILLS_EXPECTED: [&str; 20] = [
    "T 0 pass 4",
    "T 1 pass 4",
    "T 2 pass 4",
    "T 3 pass 4",
    "T 4 pass 4",
    "T 5 pass 4",
    "T 6 pass 6",
    "T 7 pass 7",
    "T 8 pass 4",
    "T 9 pass 7",
    "T 10 pass 11",
    "T 11 pass 6",
    "T 12 pass 14",
    "T 13 pass 14",
    "T 14 pass 10",
    "T 15 pass 11",
    "T 16 pass 11",
    "T 17 pass 3",
    "T 18 pass 3",
    "T 19 pass 7",
];

/// `FILLS`' booleans compiled, and those left to the interpreter: a0 to a6
/// and a12 to a18, at each of their 20 evaluations.
const FILLS_COMPILED: u64 = 6;
const FILLS_REFUSED: [(&str, u64, u64); 1] = [("fill_literal", 14, 280)];

const SELECTS: &str = r#"
// Selects with a variable index (§11.5.1). `i` and `k` are in every range at
// the first 5 ticks, past those the audit checks; then `i` is out of a 4-bit
// range at 11 ticks of 15, and `k` below 0 or above 31 at each. `xi` is in the
// range at the first 14 ticks and has x bits at the last 6. `i3` counts from
// 0 to 7. These values are 0, so a 2-state select is 0 at all 20 ticks. `on` is
// 1 from the sixth tick, so a constant index out of the range is first read
// there. `u` is 1 at the first 8 ticks and 0 at the ninth and two later ones:
// `u - 1` is unsigned (§11.8.1), so it is 32'hffff_ffff there and names no bit
// of `o` or `g`, whose bits are all 1. So does the 64-bit `ul - 1` with the
// elements of `ng`. `s1`, `sb` and `t` are 2 at the first 5 ticks and name a
// row of `rn`; then `s1` and `sb` are -1, so `s1 >> 1` is 32'h7fff_ffff, `t`
// is 32'h8000_0000, and in 32 bits 4 times a slot that far out is an offset
// inside `rn` or `ra[1]`. The clock rises at 5, 15, ..., 195.
`timescale 1ps/1ps
module top;
  logic clk = 0;
  initial forever #5 clk = ~clk;
  typedef bit [7:4] high_t;
  typedef enum bit [2:0] {E0, E1, E5 = 5} code_t;
  typedef struct packed { bit [3:0] f; logic [3:0] l; int w; } mixed_t;
  typedef struct packed { bit [3:0] f; bit [1:0] g; } pair_t;
  bit [3:0] v = 0;
  high_t h = 0;
  bit [1:0][3:0] pk = 0;
  code_t e = E0;
  int iv = 0;
  byte unsigned bu = 0;
  pair_t s = 0;
  mixed_t mx = 0, ma [0:3] = '{default: 0};
  bit [3:0] m [0:3] = '{default: 0};
  logic [3:0] l = 0;
  bit [7:0] v8 = 0;
  logic [7:0] o = '1;
  logic [3:-2] g = '1;
  logic [3:0] ng [3:-2] = '{default: '1};
  logic [1:0][3:0] rw = '1;
  logic [3:0] i = 0;
  logic [2:0] xi = 0;
  bit [2:0] i3 = 0;
  bit [1:0] u = 1;
  longint unsigned ul = 1;
  logic [3:-2][3:0] rn = '1;
  logic [2:0][3:0] ra [0:1] = '{default: '1};
  int s1 = 2, t = 2, sh = 1;
  byte sb = 2;
  int k = 0, n = 0, p [46];
  bit on = 0;
  always @(negedge clk) begin
    n++;
    i <= n < 5 ? 4'd1 : 4'd4 + n[3:0];
    k <= n < 5 ? 1 : n[0] ? -n : 32 + n;
    xi <= n < 14 ? 3'd1 : 3'bx01;
    i3 <= n[2:0];
    u <= n < 5 ? 2'd1 : n[1:0];
    ul <= n < 5 ? 64'd1 : n[1:0];
    s1 <= n < 5 ? 2 : -1;
    sb <= n < 5 ? 2 : -1;
    t <= n < 5 ? 2 : 32'sh8000_0000;
    on <= n >= 5;
  end
  // 2-state values, which are 0 out of the range, and indices that wrap.
  a0: assert property (@(posedge clk) !v[i]) p[0]++;
  a1: assert property (@(posedge clk) !v[xi]) p[1]++;
  a2: assert property (@(posedge clk) !h[i + 4]) p[2]++;
  a3: assert property (@(posedge clk) pk[i] == 0) p[3]++;
  a4: assert property (@(posedge clk) !pk[1][k]) p[4]++;
  a5: assert property (@(posedge clk) !e[i]) p[5]++;
  a6: assert property (@(posedge clk) !iv[k]) p[6]++;
  a7: assert property (@(posedge clk) !bu[k]) p[7]++;
  a8: assert property (@(posedge clk) !s.f[i]) p[8]++;
  a9: assert property (@(posedge clk) !mx.f[i]) p[9]++;
  a10: assert property (@(posedge clk) !mx.w[k]) p[10]++;
  a11: assert property (@(posedge clk) ma[i].f == 0) p[11]++;
  a12: assert property (@(posedge clk) v[i] === 1'b0) p[12]++;
  a13: assert property (@(posedge clk) {v[xi], 1'b0} == 0) p[13]++;
  a14: assert property (@(posedge clk) on -> !v[5]) p[14]++;
  a15: assert property (@(posedge clk) on -> !h[3]) p[15]++;
  a16: assert property (@(posedge clk) on -> !v[-1]) p[16]++;
  a17: assert property (@(posedge clk) !v[i3]) p[17]++;
  a18: assert property (@(posedge clk) pk[1][i +: 2] == 0) p[18]++;
  a19: assert property (@(posedge clk) on -> $isunknown(rw[1:-1])) p[19]++;
  a20: assert property (@(posedge clk) !mx.l[i]) p[20]++;
  a21: assert property (@(posedge clk) |o[u - 1 +: 2]) p[21]++;
  a22: assert property (@(posedge clk) g[u - 1]) p[22]++;
  a23: assert property (@(posedge clk) ng[ul - 1] == 4'hf) p[23]++;
  // An index that stays in the range, an element of an unpacked array, and
  // 4-state values, which are x out of the range.
  a24: assert property (@(posedge clk) !v8[i3] && !v[3]) p[24]++;
  a25: assert property (@(posedge clk) m[i] == 0 && m[xi] == 0) p[25]++;
  a26: assert property (@(posedge clk) !l[i]) p[26]++;
  a27: assert property (@(posedge clk) !l[xi]) p[27]++;
  a28: assert property (@(posedge clk) o[u - 1]) p[28]++;
  a29: assert property (@(posedge clk) &o[u * 2 +: 2]) p[29]++;
  a30: assert property (@(posedge clk) g[u]) p[30]++;
  // Rows whose bit offset can wrap in 32 bits.
  a31: assert property (@(posedge clk) on == $isunknown(rn[s1 >> 1 +: 1])) p[31]++;
  a32: assert property (@(posedge clk) on == $isunknown(rn[s1 >> sh -: 1])) p[32]++;
  a33: assert property (@(posedge clk) on == $isunknown(rn[-(s1 >> 1) +: 1])) p[33]++;
  a34: assert property (@(posedge clk) on == $isunknown(rn[(s1 >> 1) - 1 +: 1])) p[34]++;
  a35: assert property (@(posedge clk) on == $isunknown(rn[t >>> 1 +: 1])) p[35]++;
  a36: assert property (@(posedge clk) on == $isunknown(rn[int'(sb) >> 1 +: 1])) p[36]++;
  a37: assert property (@(posedge clk) on == $isunknown(rn[(on ? s1 >> 1 : 0) +: 1])) p[37]++;
  a38: assert property (@(posedge clk) on == $isunknown(ra[1][(s1 >> 1) + 1 +: 1])) p[38]++;
  a39: assert property (@(posedge clk) on == $isunknown(rn[t +: 1])) p[39]++;
  a40: assert property (@(posedge clk) on -> $isunknown(rn[32'sh4000_0000 +: 1])) p[40]++;
  a41: assert property (@(posedge clk) on -> $isunknown(rn[32'sh4000_0001:32'sh4000_0000])) p[41]++;
  // Rows with a narrow index, one row, and a part select of bits.
  a42: assert property (@(posedge clk) rn[sb +: 1] === 4'hf) p[42]++;
  a43: assert property (@(posedge clk) ra[1][i3 -: 1] === 4'hf) p[43]++;
  a44: assert property (@(posedge clk) on == $isunknown(rn[s1 >> 1])) p[44]++;
  a45: assert property (@(posedge clk) on == $isunknown(o[s1 >> 1 +: 2])) p[45]++;
  initial #200 begin
    foreach (p[k]) $display("T %0d pass %0d", k, p[k]);
    $finish;
  end
endmodule
"#;

/// The passes of `SELECTS`' assertions: all 20 for a 2-state value, and for a
/// 4-state one the ticks at which its index is in the range (`a19` and those
/// with `$isunknown` from `a31` on pass when what is out of it is x).
const SELECTS_EXPECTED: [&str; 46] = [
    "T 0 pass 20",
    "T 1 pass 20",
    "T 2 pass 20",
    "T 3 pass 20",
    "T 4 pass 20",
    "T 5 pass 20",
    "T 6 pass 20",
    "T 7 pass 20",
    "T 8 pass 20",
    "T 9 pass 20",
    "T 10 pass 20",
    "T 11 pass 20",
    "T 12 pass 20",
    "T 13 pass 20",
    "T 14 pass 20",
    "T 15 pass 20",
    "T 16 pass 20",
    "T 17 pass 20",
    "T 18 pass 20",
    "T 19 pass 20",
    "T 20 pass 9",
    "T 21 pass 17",
    "T 22 pass 17",
    "T 23 pass 17",
    "T 24 pass 20",
    "T 25 pass 20",
    "T 26 pass 9",
    "T 27 pass 14",
    "T 28 pass 17",
    "T 29 pass 20",
    "T 30 pass 20",
    "T 31 pass 20",
    "T 32 pass 20",
    "T 33 pass 20",
    "T 34 pass 20",
    "T 35 pass 20",
    "T 36 pass 20",
    "T 37 pass 20",
    "T 38 pass 20",
    "T 39 pass 20",
    "T 40 pass 20",
    "T 41 pass 20",
    "T 42 pass 20",
    "T 43 pass 9",
    "T 44 pass 20",
    "T 45 pass 20",
];

/// `SELECTS`' booleans compiled, those left to the interpreter with their
/// evaluations, and the evaluations left to it for the value of an index. The
/// compiler takes no member of a packed structure that mixes 2-state and
/// 4-state members (`ident_lookup`, `Expr_MemberAccess`).
const SELECTS_COMPILED: u64 = 35;
const SELECTS_REFUSED: [(&str, u64, u64); 5] = [
    ("Expr_MemberAccess", 1, 20),
    ("ident_lookup", 3, 60),
    ("index_range", 6, 120),
    ("index_value", 0, 361),
    ("index_width", 1, 20),
];

const INDEX_VALUES: &str = r#"
// Indices that become unknown or leave the range after the evaluations the
// audit checks (§11.5.1). `j` and `q` name an element at the first 8 ticks and
// at the last 4; `j` has x bits at 4 ticks and is out of the range at the next
// 4, `q` first is out of it and then has x bits. A row of a packed structure
// in an array is x as a whole then, and one of a 2-state structure 0. `ia`,
// `pr` and `st.r` hold 1 in every element, and an element out of the range is
// 0 or x, so `o[ia[q]]`, whose outer index looks valid at each tick, reads
// `o[1]` or `o[0]`. `wide` is beyond 64 bits at 4 ticks and -1 at the next 4.
// `c` and `i4` make `(c ? i4 : 0) - 1` and `i4 - 1` 32'hffff_ffff at 8 ticks:
// both are unsigned (§11.8.1). `late` is x at the first 10 ticks, as before a
// reset. `ln` is 0 and then -3, both labels of `nb`. A row of `q3` is 4'b1110,
// which is true as 4 bits (§11.6.1). The clock rises at 5, 15, ..., 195.
`timescale 1ps/1ps
module top;
  logic clk = 0;
  initial forever #5 clk = ~clk;
  typedef struct packed { logic [2:0][3:0] g; logic [7:0] b; } rec_t;
  typedef struct packed { bit [2:0][3:0] g; bit [7:0] b; } two_t;
  rec_t ms [0:2] = '{default: '1};
  rec_t [2:0] ps = '1;
  two_t mt [0:2] = '{default: '1};
  bit signed [3:0] sg [0:2] = '{default: -1};
  logic [2:0][3:0] rw = '1;
  logic [7:0] o = 8'h02;
  logic [3:0] ar [0:2] = '{default: '1};
  int ia [0:3] = '{default: 1};
  bit [3:0][2:0] pr = {4{3'd1}};
  struct packed { logic signed [3:0][3:0] r; logic p; } st = {{4{4'sd1}}, 1'b0};
  logic [4:-3] nb = 8'b0000_1001;
  logic [1:0][2:0][3:0] q3 = {6{4'b1110}};
  typedef logic signed [3:0] nib_t;
  nib_t [1:0] sp [0:2] = '{default: '1};
  logic [1:0] j = 1, late;
  logic [2:0] q = 1;
  logic signed [79:0] wide = 1;
  longint ln = 0;
  bit c = 1;
  bit [3:0] i4 = 2;
  int n = 0, p [21];
  always @(negedge clk) begin
    n++;
    case (n)
      8: begin j <= 2'b0x; q <= 5; wide <= 80'd1 << 70; c <= 0; i4 <= 0; ln <= -3; end
      10: late <= 1;
      12: begin j <= 3; q <= 3'bx01; wide <= -80'sd1; c <= 1; end
      16: begin j <= 2; q <= 1; wide <= 2; i4 <= 3; end
      default: ;
    endcase
  end
  b0: assert property (@(posedge clk) ms[0].g[j] === 4'bxxxx) p[0]++;
  b1: assert property (@(posedge clk) ms[j].g[j] === 4'bxxxx) p[1]++;
  b2: assert property (@(posedge clk) ps[j].g[1] === 4'bxxxx) p[2]++;
  b3: assert property (@(posedge clk) ps[2].g[j] === 4'bxxxx) p[3]++;
  b4: assert property (@(posedge clk) {ms[0].g[j], 1'b1} === 5'bxxxx1) p[4]++;
  b5: assert property (@(posedge clk) mt[1].g[j] == 0) p[5]++;
  b6: assert property (@(posedge clk) sg[j] < 0) p[6]++;
  b7: assert property (@(posedge clk) mt[j].b[j] === 1'b1) p[7]++;
  b8: assert property (@(posedge clk) o[ia[q]]) p[8]++;
  b9: assert property (@(posedge clk) !o[pr[q]]) p[9]++;
  b10: assert property (@(posedge clk) o[st.r[q]]) p[10]++;
  b11: assert property (@(posedge clk) ar[ar[j][0] + 1] == 4'hf) p[11]++;
  b12: assert property (@(posedge clk) o[(c ? i4 : 0) - 1]) p[12]++;
  b13: assert property (@(posedge clk) o[i4 - 1] === 1'b1) p[13]++;
  b14: assert property (@(posedge clk) rw[late] == 4'hf) p[14]++;
  b15: assert property (@(posedge clk) rw[late][j] && nb[-3 + j]) p[15]++;
  // Left to the interpreter: an index wider than 32 bits.
  b16: assert property (@(posedge clk) $isunknown(ar[wide])) p[16]++;
  b17: assert property (@(posedge clk) $isunknown(rw[wide])) p[17]++;
  b18: assert property (@(posedge clk) nb[ln]) p[18]++;
  // Left to the interpreter: a select the compiler takes for one bit, and one
  // whose sign, that of `nib_t` (§7.4.1), it does not know.
  b19: assert property (@(posedge clk) n < 8 ? 1'b1 : q3[1][2]) p[19]++;
  b20: assert property (@(posedge clk) sp[1][1] === 4'hf) p[20]++;
  initial #200 begin
    foreach (p[k]) $display("T %0d pass %0d", k, p[k]);
    $finish;
  end
endmodule
"#;

/// The passes of `INDEX_VALUES`' assertions: 8 for one that wants an unknown
/// or outside index and 12 for one that wants an element, but 10 for the
/// ticks at which `late` is known, and 4 of these at which `-3 + j`, which is
/// unsigned, is a label of `nb` (0).
const INDEX_VALUES_EXPECTED: [&str; 21] = [
    "T 0 pass 8",
    "T 1 pass 8",
    "T 2 pass 8",
    "T 3 pass 8",
    "T 4 pass 8",
    "T 5 pass 8",
    "T 6 pass 12",
    "T 7 pass 12",
    "T 8 pass 12",
    "T 9 pass 8",
    "T 10 pass 12",
    "T 11 pass 12",
    "T 12 pass 8",
    "T 13 pass 8",
    "T 14 pass 10",
    "T 15 pass 4",
    "T 16 pass 8",
    "T 17 pass 8",
    "T 18 pass 20",
    "T 19 pass 20",
    "T 20 pass 20",
];
const INDEX_VALUES_COMPILED: u64 = 16;
const INDEX_VALUES_REFUSED: [(&str, u64, u64); 4] = [
    ("index_value", 0, 138),
    ("index_width", 3, 60),
    ("select_sign", 1, 20),
    ("select_width", 1, 20),
];

/// A fresh directory holding `design.sv`.
pub(super) fn design_dir(tag: &str, design: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xezim_sva_leaf_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    std::fs::write(dir.join("design.sv"), design).expect("write design");
    dir
}

/// Simulate `design.sv` in `dir` with `env` set and `args` added; its stdout
/// and stderr.
pub(super) fn run_in(dir: &Path, env: &[(&str, &str)], args: &[&str]) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.current_dir(dir)
        .args([
            "--simulate",
            "-s",
            "top",
            "design.sv",
            "--no-cache",
            "--relax-use-before-decl",
        ])
        .args(args)
        .env("XEZIM_PROFILE_TIMING", "1");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

/// The `T` lines of `text`.
pub(super) fn t_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("T ")).collect()
}

/// The counter `key` of the `[PROF] pure_exprs sva_leaf` line.
pub(super) fn counter(text: &str, key: &str) -> u64 {
    let l = text
        .lines()
        .find(|l| l.starts_with("[PROF] pure_exprs sva_leaf "))
        .unwrap_or_else(|| panic!("missing [PROF] pure_exprs sva_leaf:\n{text}"));
    l.split_whitespace()
        .find_map(|w| w.strip_prefix(key))
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("missing {key} in {l}"))
}

/// The booleans left to the interpreter and their evaluations, by reason,
/// from the `[PROF] pure_refused sva_leaf <why>=<booleans> evals=<n>` lines.
pub(super) fn refused(text: &str) -> Vec<(String, u64, u64)> {
    let mut out: Vec<(String, u64, u64)> = text
        .lines()
        .filter_map(|l| l.strip_prefix("[PROF] pure_refused sva_leaf "))
        .filter_map(|r| {
            let (head, evals) = r.split_once(" evals=")?;
            let (why, n) = head.split_once('=')?;
            Some((why.to_string(), n.parse().ok()?, evals.trim().parse().ok()?))
        })
        .collect();
    out.sort();
    out
}

/// The reasons' evaluations add up to `evals_interpreted`.
pub(super) fn assert_evals_add_up(text: &str, what: &str) {
    let sum: u64 = refused(text).iter().map(|r| r.2).sum();
    assert_eq!(sum, counter(text, "evals_interpreted="), "{what}:\n{text}");
}

/// No compiled boolean disagreed with the interpreter.
pub(super) fn assert_no_divergence(text: &str, what: &str) {
    assert!(!text.contains("[PURE-DIVERGE]"), "{what}:\n{text}");
    assert_eq!(counter(text, "audit_off="), 0, "{what}:\n{text}");
}

/// Every boolean of every shape gives the interpreter's counts in every
/// mode, with the first evaluations or every evaluation checked.
#[test]
fn compiled_booleans_give_the_interpreters_counts() {
    let dir = design_dir("modes", LEAVES);
    let want: Vec<(String, u64, u64)> = REFUSED
        .iter()
        .map(|&(w, n, e)| (w.to_string(), n, e))
        .collect();
    for env in MODES {
        for verify in [false, true] {
            let mut env = env.to_vec();
            if verify {
                env.push(("XEZIM_PURE_VERIFY", "1"));
            }
            let text = run_in(&dir, &env, &[]);
            assert_eq!(t_lines(&text), EXPECTED, "{env:?}:\n{text}");
            assert_no_divergence(&text, &format!("{env:?}"));
            assert_eq!(counter(&text, "compiled="), COMPILED, "{env:?}:\n{text}");
            assert_eq!(refused(&text), want, "{env:?}:\n{text}");
            assert_evals_add_up(&text, &format!("{env:?}"));
            assert!(counter(&text, "evals_compiled=") > 0, "{env:?}:\n{text}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The copies a property with a future sampled-value function makes at
/// every tick are evaluated by the interpreter without being compiled (each
/// copy is evaluated once), and count as `folded` evaluations, not as
/// refused booleans. Before, every copy compiled its booleans again, so
/// `compiled` grew with the ticks. A boolean over an arena array is refused
/// as `arena_array`.
#[test]
fn folded_copies_and_arena_arrays_stay_with_the_interpreter() {
    let dir = design_dir("folded", FOLDED);
    let want: Vec<(String, u64, u64)> = FOLDED_REFUSED
        .iter()
        .map(|&(w, n, e)| (w.to_string(), n, e))
        .collect();
    for env in MODES {
        let text = run_in(&dir, env, &[]);
        assert_eq!(t_lines(&text), FOLDED_EXPECTED, "{env:?}:\n{text}");
        assert_no_divergence(&text, &format!("{env:?}"));
        assert_eq!(
            counter(&text, "compiled="),
            FOLDED_COMPILED,
            "{env:?}:\n{text}"
        );
        assert_eq!(refused(&text), want, "{env:?}:\n{text}");
        assert_evals_add_up(&text, &format!("{env:?}"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// With nothing compiled the counts are the same.
#[test]
fn without_compiling_the_counts_are_the_same() {
    let dir = design_dir("off", LEAVES);
    let text = run_in(&dir, &[("XEZIM_PURE_EXPRS", "0")], &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(t_lines(&text), EXPECTED, "{text}");
    assert_eq!(counter(&text, "compiled="), 0, "{text}");
    assert_eq!(counter(&text, "evals_compiled="), 0, "{text}");
}

/// A restored run builds the programs again (they are not saved) and ends
/// with the same counts.
#[test]
fn a_restored_run_builds_the_programs_again() {
    let dir = design_dir("ckpt", LEAVES);
    let saved = run_in(&dir, MODES[0], &["--save-at", "97ps,leaves.ckpt"]);
    assert_eq!(t_lines(&saved), EXPECTED, "{saved}");
    let restored = run_in(&dir, MODES[0], &["--restore", "leaves.ckpt"]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(restored.contains("restored"), "{restored}");
    assert_eq!(t_lines(&restored), EXPECTED, "{restored}");
    assert_no_divergence(&restored, "restored");
    assert!(counter(&restored, "compiled=") > 0, "{restored}");
}

/// Booleans that mix signed and unsigned operands of different widths
/// count what the same expressions count in an `always` block, in every
/// mode and with every evaluation checked: the interpreter extends a signed
/// signal by its sign, as the compiled boolean does, so the audit keeps the
/// compiled one.
#[test]
fn mixed_signs_count_as_in_an_always_block() {
    let dir = design_dir("mixed", MIXED);
    for env in MODES {
        for verify in [false, true] {
            let mut env = env.to_vec();
            if verify {
                env.push(("XEZIM_PURE_VERIFY", "1"));
            }
            let text = run_in(&dir, &env, &[]);
            assert_eq!(t_lines(&text), MIXED_EXPECTED, "{env:?}:\n{text}");
            for l in t_lines(&text) {
                let n: Vec<&str> = l.split_whitespace().collect();
                assert_eq!(n[3], n[5], "{env:?}: {l}");
            }
            assert_no_divergence(&text, &format!("{env:?}"));
            assert_eq!(
                counter(&text, "compiled="),
                MIXED_COMPILED,
                "{env:?}:\n{text}"
            );
            assert_eq!(counter(&text, "evals_interpreted="), 0, "{env:?}:\n{text}");
        }
    }
    let interpreted = run_in(&dir, &[("XEZIM_PURE_EXPRS", "0")], &[]);
    assert_eq!(t_lines(&interpreted), MIXED_EXPECTED, "{interpreted}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A signed literal that `===` or `!==` compares with a wider operand not
/// known to be signed stays with the interpreter, which extends it by its
/// sign where a compiled boolean would extend it with zeros, and counts
/// under `signed_literal`: a top bit of 1 or x, and a sign in front of a
/// signed number. A literal with 0 on top, an unsigned number under a sign,
/// a signed other operand and one as wide as the literal compile and count
/// what their `always` twins count; so does `==?`, which stays with the
/// interpreter because compiled code has no wildcard equality (it counts
/// under `BinaryOp_other`). The counts are the same in every
/// mode, with every evaluation checked and with nothing compiled. Before,
/// the first four compiled, and their audit turned them off or they counted
/// as the `always` block.
#[test]
fn a_signed_literal_the_interpreter_extends_by_its_sign_stays_there() {
    let dir = design_dir("literals", LITERALS);
    let want: Vec<(String, u64, u64)> = LITERALS_REFUSED
        .iter()
        .map(|&(w, n, e)| (w.to_string(), n, e))
        .collect();
    for env in MODES {
        for verify in [false, true] {
            let mut env = env.to_vec();
            if verify {
                env.push(("XEZIM_PURE_VERIFY", "1"));
            }
            let text = run_in(&dir, &env, &[]);
            assert_eq!(t_lines(&text), LITERALS_EXPECTED, "{env:?}:\n{text}");
            assert_no_divergence(&text, &format!("{env:?}"));
            assert_eq!(
                counter(&text, "compiled="),
                LITERALS_COMPILED,
                "{env:?}:\n{text}"
            );
            assert_eq!(refused(&text), want, "{env:?}:\n{text}");
            assert_evals_add_up(&text, &format!("{env:?}"));
        }
    }
    for l in &LITERALS_EXPECTED[4..] {
        let n: Vec<&str> = l.split_whitespace().collect();
        assert_eq!(n[3], n[5], "{l}");
    }
    let interpreted = run_in(&dir, &[("XEZIM_PURE_EXPRS", "0")], &[]);
    assert_eq!(t_lines(&interpreted), LITERALS_EXPECTED, "{interpreted}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A fill literal that a cast, `$signed`, `$unsigned`, a replication or a
/// select's index gives its own width stays with the interpreter, which gives
/// it one bit there; one that takes the width of the operand beside it
/// compiles. The counts are
/// the same in every mode, with every evaluation checked and with nothing
/// compiled.
#[test]
fn a_fill_literal_with_its_own_width_stays_with_the_interpreter() {
    let dir = design_dir("fills", FILLS);
    let want: Vec<(String, u64, u64)> = FILLS_REFUSED
        .iter()
        .map(|&(w, n, e)| (w.to_string(), n, e))
        .collect();
    for env in MODES {
        for verify in [false, true] {
            let mut env = env.to_vec();
            if verify {
                env.push(("XEZIM_PURE_VERIFY", "1"));
            }
            let text = run_in(&dir, &env, &[]);
            assert_eq!(t_lines(&text), FILLS_EXPECTED, "{env:?}:\n{text}");
            assert_no_divergence(&text, &format!("{env:?}"));
            assert_eq!(
                counter(&text, "compiled="),
                FILLS_COMPILED,
                "{env:?}:\n{text}"
            );
            assert_eq!(refused(&text), want, "{env:?}:\n{text}");
            assert_evals_add_up(&text, &format!("{env:?}"));
        }
    }
    let interpreted = run_in(&dir, &[("XEZIM_PURE_EXPRS", "0")], &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(t_lines(&interpreted), FILLS_EXPECTED, "{interpreted}");
}

/// A select goes to the interpreter at the ticks where its index is out of
/// the range or has x bits, for a 2-state value, which is 0 there, for a
/// part select, a range with negative labels and rows, whose index or bit
/// offset can wrap, and for any other. The indices do so only after the
/// evaluations the audit checks by default. A constant index out of the
/// range leaves the boolean to the interpreter. The counts are the same in
/// every mode, with every evaluation checked and with nothing compiled.
#[test]
fn a_select_out_of_range_goes_to_the_interpreter() {
    let dir = design_dir("selects", SELECTS);
    let want: Vec<(String, u64, u64)> = SELECTS_REFUSED
        .iter()
        .map(|&(w, n, e)| (w.to_string(), n, e))
        .collect();
    for env in MODES {
        for verify in [false, true] {
            let mut env = env.to_vec();
            if verify {
                env.push(("XEZIM_PURE_VERIFY", "1"));
            }
            let text = run_in(&dir, &env, &[]);
            assert_eq!(t_lines(&text), SELECTS_EXPECTED, "{env:?}:\n{text}");
            assert_no_divergence(&text, &format!("{env:?}"));
            assert_eq!(
                counter(&text, "compiled="),
                SELECTS_COMPILED,
                "{env:?}:\n{text}"
            );
            assert_eq!(refused(&text), want, "{env:?}:\n{text}");
            assert_evals_add_up(&text, &format!("{env:?}"));
        }
    }
    let interpreted = run_in(&dir, &[("XEZIM_PURE_EXPRS", "0")], &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(t_lines(&interpreted), SELECTS_EXPECTED, "{interpreted}");
}

/// An index that is unknown or out of the range for some ticks sends the
/// boolean to the interpreter at these ticks only, also when it is an
/// expression or the index of another index. The counts are the same in every
/// mode, with every evaluation checked, with nothing compiled and after a
/// restore.
#[test]
fn an_index_with_x_bits_goes_to_the_interpreter() {
    let dir = design_dir("index_values", INDEX_VALUES);
    let want: Vec<(String, u64, u64)> = INDEX_VALUES_REFUSED
        .iter()
        .map(|&(w, n, e)| (w.to_string(), n, e))
        .collect();
    for env in MODES {
        for verify in [false, true] {
            let mut env = env.to_vec();
            if verify {
                env.push(("XEZIM_PURE_VERIFY", "1"));
            }
            let text = run_in(&dir, &env, &[]);
            assert_eq!(t_lines(&text), INDEX_VALUES_EXPECTED, "{env:?}:\n{text}");
            assert_no_divergence(&text, &format!("{env:?}"));
            assert_eq!(
                counter(&text, "compiled="),
                INDEX_VALUES_COMPILED,
                "{env:?}:\n{text}"
            );
            assert_eq!(refused(&text), want, "{env:?}:\n{text}");
            assert_evals_add_up(&text, &format!("{env:?}"));
        }
    }
    let interpreted = run_in(&dir, &[("XEZIM_PURE_EXPRS", "0")], &[]);
    assert_eq!(
        t_lines(&interpreted),
        INDEX_VALUES_EXPECTED,
        "{interpreted}"
    );
    run_in(&dir, MODES[0], &["--save-at", "97ps,index.ckpt"]);
    let restored = run_in(&dir, MODES[0], &["--restore", "index.ckpt"]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(restored.contains("restored"), "{restored}");
    assert_eq!(t_lines(&restored), INDEX_VALUES_EXPECTED, "{restored}");
    assert_no_divergence(&restored, "restored");
}

/// A narrow signed index turns negative at the fifth tick, after the
/// evaluations the audit checks by default: the compiled boolean reads x
/// outside the array there, as the interpreter and the `always` block do.
#[test]
fn a_narrow_signed_index_turns_negative_after_the_audit() {
    let dir = design_dir("negidx", NEG_INDEX);
    for env in MODES {
        for verify in [false, true] {
            let mut env = env.to_vec();
            if verify {
                env.push(("XEZIM_PURE_VERIFY", "1"));
            }
            let text = run_in(&dir, &env, &[]);
            assert_eq!(t_lines(&text), NEG_EXPECTED, "{env:?}:\n{text}");
            assert_no_divergence(&text, &format!("{env:?}"));
            assert_eq!(
                counter(&text, "compiled="),
                NEG_COMPILED,
                "{env:?}:\n{text}"
            );
        }
    }
    let interpreted = run_in(&dir, &[("XEZIM_PURE_EXPRS", "0")], &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(t_lines(&interpreted), NEG_EXPECTED, "{interpreted}");
}

/// `n` assertions of two booleans each over 1-bit and 8-bit names, at 20
/// clock edges.
fn bulk(n: usize) -> String {
    let mut s = String::from(
        "`timescale 1ps/1ps\nmodule top;\n  logic clk = 0;\n  initial forever #5 clk = ~clk;\n  \
         logic [63:0] r = 64'h9e37_79b9_7f4a_7c15;\n  int pc = 0, fc = 0;\n  \
         always @(negedge clk) r <= {r[62:0], r[63] ^ r[62] ^ r[60] ^ r[59]};\n",
    );
    for i in 0..n {
        s.push_str(&format!(
            "  a{i}: assert property (@(posedge clk) r[{}] && !r[{}] |-> ##1 (r[{} +: 8] != 8'd{})) pc++; else fc++;\n",
            i % 64,
            (i + 7) % 64,
            i % 56,
            (i * 37) % 256
        ));
    }
    s.push_str(
        "  initial begin #200 $display(\"T pass %0d fail %0d\", pc, fc); $finish; end\nendmodule\n",
    );
    s
}

/// Each boolean is compiled once, at its first evaluation, and every later
/// evaluation runs its program: 64 assertions are 128 programs, and the
/// interpreter evaluates none of their booleans. Before, the interpreter
/// evaluated every one at every tick.
#[test]
fn each_boolean_is_compiled_once() {
    let dir = design_dir("bulk", &bulk(64));
    let text = run_in(&dir, &[], &[]);
    let off = run_in(&dir, &[("XEZIM_PURE_EXPRS", "0")], &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(t_lines(&text), t_lines(&off), "{text}\n{off}");
    assert_no_divergence(&text, "bulk");
    assert_eq!(counter(&text, "compiled="), 128, "{text}");
    assert_eq!(counter(&text, "evals_interpreted="), 0, "{text}");
    let evals = counter(&text, "evals_compiled=");
    assert_eq!(evals, counter(&off, "evals_interpreted="), "{text}\n{off}");
    assert!(evals >= 64 * 20, "{evals} evaluations:\n{text}");
}
