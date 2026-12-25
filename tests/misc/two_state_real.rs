//! IEEE 1800-2017 §6.12, §11.4, §20.3, §20.8: event-driven blocks of real
//! arithmetic run on the two-state executor, a real living in its u64
//! register file as the IEEE 754 bits the four-state VM's `Value` holds.
//!
//! Every design must print exactly what it prints with the two-state
//! executor off (`XEZIM_TWO_STATE=0`, the four-state VM) and its blocks must
//! run on the two-state executor (`two_state_evals > 0`). The cases are the
//! places real semantics differ from integral ones: NaN and infinity in
//! compares (`!=` is `!(==)`), +0.0 and -0.0 as distinct stored values,
//! real-to-integral rounding (ties away from zero, wrap, NaN to 0),
//! integral-to-real conversion of signed and unsigned operands, `$realtime`
//! under two timescales, delayed nonblocking assignments with real delays,
//! `$sqrt(-1)`, a real read-modify-write followed by an x read that hands
//! the evaluation to the four-state re-run, constant-index real array
//! elements, and a forced real destination.

use std::process::Command;

fn run(src: &str, env: &[(&str, &str)]) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_tsreal_{}_{}",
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
        "XEZIM_NBA_DELAY_BYTECODE",
        "XEZIM_REAL_MATH_BYTECODE",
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

/// Runs `src` on the two-state executor and on the four-state VM, asserts
/// identical `CHECK` lines and two-state engagement, and returns the lines.
fn differential(src: &str) -> Vec<String> {
    let ts = run(src, &[]);
    let vm = run(src, &[("XEZIM_TWO_STATE", "0")]);
    let c = checks(&ts);
    assert!(!c.is_empty(), "no CHECK lines:\n{ts}");
    assert_eq!(c, checks(&vm), "two-state vs four-state VM\n{ts}\n---\n{vm}");
    assert!(evals(&ts) > 0, "the real block stayed off two-state:\n{ts}");
    c.iter().map(|s| s.to_string()).collect()
}

/// NaN and infinities through compares, `!=`, the conditional operator and
/// `if`; `$sqrt(-1)` is NaN.
const NAN_INF: &str = r#"module top;
  real a = 0.0, b = 0.0, nan, inf, r;
  int trig = 0;
  bit [7:0] lt, le, gt, ge, eq, ne, tr;
  always @(trig) begin
    nan = $sqrt(a - 1.0);
    inf = 1.0 / b;
    lt = {nan < 1.0, 1.0 < nan, inf < nan, -inf < inf, nan < nan, inf < inf, 1.0 < 2.0, 2.0 < 1.0};
    le = {nan <= 1.0, 1.0 <= nan, inf <= inf, -inf <= -inf, nan <= nan, 0.0 <= -0.0, 1.0 <= 2.0, 2.0 <= 1.0};
    gt = {nan > 1.0, 1.0 > nan, inf > nan, inf > -inf, nan > nan, inf > 1.0e308, 2.0 > 1.0, 1.0 > 2.0};
    ge = {nan >= 1.0, 1.0 >= nan, inf >= inf, -inf >= inf, nan >= nan, -0.0 >= 0.0, 2.0 >= 1.0, 1.0 >= 2.0};
    eq = {nan == nan, nan == 1.0, inf == inf, inf == -inf, 0.0 == -0.0, a == 0.0, 1.0 == 1.0, b == 1.0};
    ne = {nan != nan, nan != 1.0, inf != inf, inf != -inf, 0.0 != -0.0, a != 0.0, 1.0 != 1.0, b != 1.0};
    tr = {nan ? 1'b1 : 1'b0, -0.0 ? 1'b1 : 1'b0, inf ? 1'b1 : 1'b0, !nan, nan && 1'b1, (a - a) || 1'b0, 1'b0, 1'b0};
    r = (nan > 0.0) ? 1.0 : ((nan != nan) ? 2.0 : 3.0);
    if (nan) r = r + 10.0;
    if (nan < 0.0 || nan > 0.0) r = r + 100.0;
  end
  initial begin
    #1 trig = 1;
    #1 $display("CHECK lt=%b le=%b gt=%b ge=%b", lt, le, gt, ge);
    $display("CHECK eq=%b ne=%b tr=%b r=%g", eq, ne, tr, r);
    $display("CHECK nan=%g inf=%g -inf=%g bits=%h", nan, inf, -inf, $realtobits(nan));
  end
endmodule
"#;

#[test]
fn nan_and_infinity_compare_like_the_vm() {
    differential(NAN_INF);
}

/// +0.0 and -0.0 are different stored values (the write path compares bit
/// patterns), so each flip wakes `@(z)`; NaN stored over the same NaN does
/// not.
const SIGNED_ZERO: &str = r#"module top;
  real z = 0.0, q = 0.0;
  real one = 1.0;
  int trig = 0, wakes = 0, qwakes = 0;
  always @(trig) begin
    if (trig[0]) z = -(one - one); else z = one - one;
    q = $sqrt(-one);
  end
  always @(z) wakes = wakes + 1;
  always @(q) qwakes = qwakes + 1;
  initial begin
    repeat (6) #1 trig = trig + 1;
    #1 $display("CHECK wakes=%0d qwakes=%0d z=%h q_nan=%0d", wakes, qwakes, $realtobits(z), q != q);
  end
endmodule
"#;

#[test]
fn signed_zero_stores_wake_readers() {
    let c = differential(SIGNED_ZERO);
    assert_eq!(c, ["CHECK wakes=6 qwakes=1 z=0000000000000000 q_nan=1"]);
}

/// §6.12.2 real to integral: nearest, ties away from zero, two's
/// complement wrapped to the width, NaN and infinity to 0. Integral to
/// real: signed operands sign-extend, unsigned ones do not.
const CONVERT: &str = r#"module top;
  real r = 0.0, s;
  int trig = 0;
  int i_tie_p, i_tie_n, i_neg, i_small;
  byte b_wrap, b_neg;
  bit [7:0] u_wrap;
  longint l_big, l_huge, l_nan, l_inf;
  logic [3:0] n4;
  real f_u8, f_s8, f_s4, f_u32, f_i, f_mix, f_l;
  bit [7:0] u8 = 8'd200;
  byte s8 = -8'sd56;
  logic signed [3:0] s4 = -4'sd3;
  bit [31:0] u32 = 32'hffff_fff0;
  int iv = -7;
  longint lv = -64'sd9007199254740993;
  always @(trig) begin
    s = r + 2.5;   i_tie_p = s;
    s = r - 2.5;   i_tie_n = s;
    s = r - 7.49;  i_neg = s;
    s = r + 0.5e-3; i_small = s;
    s = r + 300.0; b_wrap = s;  u_wrap = s;
    s = r - 129.5; b_neg = s;
    s = r + 1.0e19; l_big = s;
    s = r - 1.0e30; l_huge = s;
    s = $sqrt(r - 1.0); l_nan = s; n4 = s;
    s = 1.0 / r;   l_inf = s;
    f_u8 = u8 * 1.0; f_s8 = s8 + r; f_s4 = r - s4; f_u32 = u32 / 2.0;
    f_i = iv; f_mix = iv + u8 + 0.25; f_l = lv;
  end
  initial begin
    #1 trig = 1;
    #1 $display("CHECK %0d %0d %0d %0d %0d %0d %0d", i_tie_p, i_tie_n, i_neg, i_small, b_wrap, u_wrap, b_neg);
    $display("CHECK %0d %0d %0d %0d %0d", l_big, l_huge, l_nan, l_inf, n4);
    $display("CHECK %g %g %g %g %g %g %.17g", f_u8, f_s8, f_s4, f_u32, f_i, f_mix, f_l);
  end
endmodule
"#;

#[test]
fn real_integral_conversions_match_the_vm() {
    differential(CONVERT);
}

/// §20.3.3: `$realtime` in the executing module's unit; `$time` and
/// `$stime` too. Two modules with different timescales.
const TIMESCALES: &str = r#"`timescale 1ns/1ps
module sub(input int trig);
  real t_r, last = 0.0, dt;
  longint t_i;
  int t_s;
  always @(trig) begin
    t_r = $realtime;
    dt = t_r - last;
    last = t_r;
    t_i = $time;
    t_s = $stime;
  end
endmodule
`timescale 1us/1ns
module top;
  int trig = 0;
  real t_r, dt, last = 0.0;
  longint t_i;
  sub u(.trig(trig));
  always @(trig) begin
    t_r = $realtime;
    dt = t_r - last;
    last = t_r;
    t_i = $time;
  end
  initial begin
    #0.0015 trig = 1;
    #1.25 trig = 2;
    #2.0005 trig = 3;
    #1 $display("CHECK top %g %g %0d", t_r, dt, t_i);
    $display("CHECK sub %g %g %0d %0d", u.t_r, u.dt, u.t_i, u.t_s);
  end
endmodule
"#;

#[test]
fn realtime_reads_in_two_timescales() {
    differential(TIMESCALES);
}

/// §9.4.5: delayed nonblocking assignments with zero, fractional and
/// integral delays; a real value and a real target.
const DELAYED: &str = r#"`timescale 1ns/10ps
module top;
  int wake = 0, gen = 0, n = 0;
  real x = 0.0, y = 0.0, h = 0.25;
  always @(wake) begin
    n = n + 1;
    $display("CHECK t=%0t wake=%0d x=%g y=%g", $realtime, wake, x, y);
    gen = gen + 1;
    h = h * 1.5;
    y <= #0 x + 1.0;
    x <= #(h) x + h;
    if (n < 10) wake <= #(h * 2.0) gen;
  end
  initial begin
    #1 wake = 100;
    #200 $display("CHECK end n=%0d x=%g y=%g", n, x, y);
  end
endmodule
"#;

#[test]
fn delayed_nba_with_real_delays() {
    differential(DELAYED);
}

/// `s = s * k + u` reads and writes `s` (a real read-modify-write saved
/// before the block runs); `sel` is x for the first wakes, so the run bails
/// after the store and the four-state re-run must start from the saved `s`.
const HAZARD: &str = r#"module top;
  real s = 1.0, u = 0.5;
  logic [3:0] sel;
  int trig = 0, n = 0, pick = 0;
  always @(trig) begin
    n = n + 1;
    s = s * 1.25 + u;
    if (sel == 4'd3) pick = pick + 1;
  end
  initial begin
    repeat (4) #1 trig = trig + 1;
    sel = 4'd3;
    repeat (4) #1 trig = trig + 1;
    #1 $display("CHECK n=%0d pick=%0d s=%.17g", n, pick, s);
  end
endmodule
"#;

#[test]
fn real_hazard_then_x_bail_reruns_from_the_saved_value() {
    differential(HAZARD);
}

/// Constant-index elements of a real array, read and written.
const ARRAY: &str = r#"module top;
  real arr [0:3];
  int trig = 0;
  always @(trig) begin
    arr[0] = arr[3] + 1.5;
    arr[1] = arr[0] * 2.0;
    arr[2] = arr[1] - arr[0];
    arr[3] = arr[2] / 4.0;
  end
  initial begin
    repeat (5) #1 trig = trig + 1;
    #1 $display("CHECK %g %g %g %g", arr[0], arr[1], arr[2], arr[3]);
  end
endmodule
"#;

#[test]
fn constant_index_real_array_elements() {
    differential(ARRAY);
}

/// §10.6.2: a forced real keeps its forced value; the block writing it
/// leaves the two-state executor while the force is on.
const FORCED: &str = r#"module top;
  real y = 0.0, acc = 0.0;
  int trig = 0;
  always @(trig) begin
    acc = acc + 0.5;
    y = acc * 2.0;
  end
  initial begin
    #1 trig = 1;
    #1 force y = 42.5;
    #1 trig = 2;
    #1 $display("CHECK forced y=%g acc=%g", y, acc);
    release y;
    #1 trig = 3;
    #1 $display("CHECK released y=%g acc=%g", y, acc);
  end
endmodule
"#;

#[test]
fn forced_real_destination() {
    differential(FORCED);
}

/// §7.4, §7.4.6: a constant-index store into an array that the block also
/// reads at a run-time index is a store into that array. When the run-time
/// read named the same element and an x read later bails the two-state run,
/// the four-state re-run must read the element as it was, not as the
/// partial run left it (it read the stored value, so `a[3]` grew twice).
const FOLDED_ELEMENT_HAZARD: &str = r#"module top;
  real a [0:7];
  int i = 3, cnt = 0, tick = 0;
  real s;
  logic [3:0] xv = 4'd0;
  initial for (int k = 0; k < 8; k++) a[k] = k;
  always @(tick) begin
    s = a[i];
    a[3] = s + 10.0;
    if (xv == 4'd1) cnt = cnt + 1;
  end
  initial begin
    #1 tick = 1;
    #1 xv = 4'bx; tick = 2;
    #1 xv = 4'd1; tick = 3;
    #1 $display("CHECK a3=%g s=%g cnt=%0d", a[3], s, cnt);
  end
endmodule
"#;

#[test]
fn constant_index_store_after_run_time_read_reruns_from_the_saved_element() {
    let c = differential(FOLDED_ELEMENT_HAZARD);
    assert_eq!(c, ["CHECK a3=33 s=23 cnt=1"]);
}
