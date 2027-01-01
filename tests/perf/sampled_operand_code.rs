//! §16.9.3: the operand and the `$past` gate of a sampled-value function
//! are compiled to bytecode at the first tick of their clock and kept
//! (`pure_code`, kind `sampled_operand`). Each one must give what the
//! interpreter gives, with the operand's own width, sign and x and z bits,
//! since its sample is kept in the function's history: `$past` with a
//! number of ticks, a gate and its own clock; the first ticks, which read
//! the operand's default value; x and z bits, and `$rose` and `$fell`, which
//! look at the least significant bit; a signed operand next to a wider
//! unsigned one; a package variable and an element behind a variable select;
//! two clocks in one time slot and `disable iff` with a sampled-value
//! function (§16.12); an operand written in its clock's time slot, which
//! counts by its Preponed value; the same text in two instances, two
//! generate scopes, a bound checker and the top; and the functions of an
//! action block and of a procedure. The design's counts are checked in
//! every mode, with every evaluation checked against the interpreter
//! (`XEZIM_PURE_VERIFY=1`), with nothing compiled (`XEZIM_PURE_EXPRS=0`),
//! and after a checkpoint restore in the middle of the histories, which
//! builds the programs again. A program the audit sends back to the
//! interpreter would show as `[PURE-DIVERGE]` and in `audit_off` of
//! `[PROF] pure_exprs` (`XEZIM_PROFILE_TIMING=1`); both must stay empty.
//! The booleans that read the functions are compiled too, each function's
//! value read off its watch's history and handed to the program, and so is
//! an operand that is itself a sampled-value function (`$stable($past(x))`,
//! `$past($past(x, 2), 3)`, `$changed($past(x, 1, en))`), from the first
//! ticks on: the same
//! design's booleans are counted under `sva_leaf`, and only a real and a
//! string, which the compiler refuses anywhere, and the operands that can
//! have an effect (a call, an object's property) stay with the interpreter.
//! Operands the compiler leaves to the interpreter (a call with a side
//! effect, a class member, a queue method, a real, a string, and every
//! function whose clock no concurrent assertion gives: one with a clocking
//! argument, and one in a procedure or an action block's gate) are counted
//! by reason, with their evaluations.
//!
//! xezim gave the same counts before the operands were compiled.
use std::path::{Path, PathBuf};
use std::process::Command;

const SAMPLED: &str = include_str!("sampled_operand_code.sv");

/// The modes every expected value holds in.
pub(super) const MODES: [&[(&str, &str)]; 5] = [
    &[("XEZIM_PROFILE_TIMING", "1")],
    &[("XEZIM_COMPILE_METHODS", "0")],
    &[("XEZIM_TWO_STATE", "0")],
    &[("XEZIM_JIT", "1")],
    &[("XEZIM_JIT", "1"), ("XEZIM_TWO_STATE", "0")],
];

/// The counts of `SAMPLED`, the same in every mode and before the operands
/// were compiled.
const EXPECTED: [&str; 20] = [
    "T 0 pass 10 fail 9",
    "T 1 pass 7 fail 12",
    "T 10 pass 19 fail 0",
    "T 11 pass 11 fail 0",
    "T 12 pass 17 fail 2",
    "T 13 pass 15 fail 4",
    "T 2 pass 8 fail 11",
    "T 3 pass 15 fail 4",
    "T 4 pass 0 fail 3",
    "T 5 pass 19 fail 0",
    "T 6 pass 18 fail 1",
    "T 7 pass 19 fail 0",
    "T 8 pass 19 fail 0",
    "T 9 pass 19 fail 0",
    "T chk pass 4 fail 2",
    "T nest 0 pass 10 fail 9",
    "T nest 1 pass 10 fail 9",
    "T nest 2 pass 12 fail 7",
    "T proc 5 action 7 calls 21",
    "T sub pass 19 14 fail 0 0",
];

/// Operands and gates of `SAMPLED` compiled, and those left to the
/// interpreter by reason with their evaluations.
const COMPILED: u64 = 30;
const REFUSED: [(&str, u64, u64); 5] = [
    ("no_site", 4, 61),
    ("other_name", 1, 19),
    ("real", 1, 19),
    ("shape", 2, 38),
    ("string", 1, 19),
];

/// Booleans of `SAMPLED` compiled, and those left to the interpreter by
/// reason with their evaluations: every boolean with a sampled-value
/// function compiles but those with a real or a string literal and those
/// whose operand calls a function or a method or reads an object's property
/// (`$past(bump())`, `$past(dq.size())`, `$stable(bx.f)`; `sampled_value`).
const LEAF_COMPILED: u64 = 17;
const LEAF_REFUSED: [(&str, u64, u64); 3] =
    [("real", 1, 19), ("sampled_value", 3, 57), ("string", 1, 19)];

/// A fresh directory holding `design.sv`.
pub(super) fn design_dir(tag: &str, design: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xezim_sampled_op_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    std::fs::write(dir.join("design.sv"), design).expect("write design");
    dir
}

/// Simulate `design.sv` in `dir` with `env` set and `args` added; its stdout
/// and stderr.
pub(super) fn run_in(dir: &Path, env: &[(&str, &str)], args: &[&str]) -> String {
    let (ok, text) = try_run_in(dir, env, args);
    assert!(ok, "simulation failed:\n{text}");
    text
}

/// `run_in` for a simulation that may fail, and whether it succeeded.
pub(super) fn try_run_in(dir: &Path, env: &[(&str, &str)], args: &[&str]) -> (bool, String) {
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
    (out.status.success(), text)
}

/// The `T` lines of `text`, sorted (the bound checker prints its own).
pub(super) fn t_lines(text: &str) -> Vec<&str> {
    let mut out: Vec<&str> = text.lines().filter(|l| l.starts_with("T ")).collect();
    out.sort_unstable();
    out
}

/// The counter `key` of the `[PROF] pure_exprs <kind>` line.
pub(super) fn counter_of(text: &str, kind: &str, key: &str) -> u64 {
    let head = format!("[PROF] pure_exprs {kind} ");
    let l = text
        .lines()
        .find(|l| l.starts_with(&head))
        .unwrap_or_else(|| panic!("missing {head}:\n{text}"));
    l.split_whitespace()
        .find_map(|w| w.strip_prefix(key))
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("missing {key} in {l}"))
}

/// The counter `key` of the `[PROF] pure_exprs sampled_operand` line.
fn counter(text: &str, key: &str) -> u64 {
    counter_of(text, "sampled_operand", key)
}

/// The operands left to the interpreter and their evaluations, by reason,
/// from the `[PROF] pure_refused sampled_operand <why>=<n> evals=<n>` lines.
fn refused(text: &str) -> Vec<(String, u64, u64)> {
    refused_of(text, "sampled_operand")
}

/// The expressions of `kind` left to the interpreter and their evaluations,
/// by reason, from the `[PROF] pure_refused <kind> <why>=<n> evals=<n>`
/// lines.
pub(super) fn refused_of(text: &str, kind: &str) -> Vec<(String, u64, u64)> {
    let head = format!("[PROF] pure_refused {kind} ");
    let mut out: Vec<(String, u64, u64)> = text
        .lines()
        .filter_map(|l| l.strip_prefix(head.as_str()))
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

/// No compiled operand, gate or boolean disagreed with the interpreter.
pub(super) fn assert_no_divergence(text: &str, what: &str) {
    assert!(!text.contains("[PURE-DIVERGE]"), "{what}:\n{text}");
    assert_eq!(counter(text, "audit_off="), 0, "{what}:\n{text}");
    assert_eq!(
        counter_of(text, "sva_leaf", "audit_off="),
        0,
        "{what}:\n{text}"
    );
}

/// Every operand and gate gives the interpreter's counts in every mode,
/// with the first evaluations or every evaluation checked.
#[test]
fn compiled_operands_give_the_interpreters_counts() {
    let dir = design_dir("modes", SAMPLED);
    let want: Vec<(String, u64, u64)> = REFUSED
        .iter()
        .map(|&(w, n, e)| (w.to_string(), n, e))
        .collect();
    let want_leaf: Vec<(String, u64, u64)> = LEAF_REFUSED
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
            assert_eq!(
                counter_of(&text, "sva_leaf", "compiled="),
                LEAF_COMPILED,
                "{env:?}:\n{text}"
            );
            assert_eq!(refused_of(&text, "sva_leaf"), want_leaf, "{env:?}:\n{text}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// With nothing compiled the counts are the same.
#[test]
fn without_compiling_the_operands_the_counts_are_the_same() {
    let dir = design_dir("off", SAMPLED);
    let text = run_in(&dir, &[("XEZIM_PURE_EXPRS", "0")], &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(t_lines(&text), EXPECTED, "{text}");
    assert_eq!(counter(&text, "compiled="), 0, "{text}");
    assert_eq!(counter(&text, "evals_compiled="), 0, "{text}");
    assert_eq!(counter_of(&text, "sva_leaf", "compiled="), 0, "{text}");
}

/// §16.9.3: `$past` has the type of its operand, also before the operand
/// has the history it asks for. An operand that is a `$past` with its own
/// clock, of another such `$past` of a signed expression, reads the inner
/// one at ticks where it has no history yet, in each of two instances; the
/// compiled operand gives that default value signed, and the interpreter
/// must too, or the audit, which compares whole values, prints
/// `[PURE-DIVERGE]` in the default mode for a design with nothing wrong.
/// The bits are the same, so the counts are the same either way.
const PAST_DEFAULT_SIGN: &str = "`timescale 1ps/1ps
module unit (input logic clk, input logic ck2);
  logic signed [3:0] s;
  logic signed [12:0] w = 13'sd5;
  int pc [3], fc [3];
  always @(negedge clk) w <= w - 13'sd11;
  a0: assert property (@(posedge clk) $rose($past($past(s, 1, , @(posedge ck2)), 1, , @(posedge ck2))))
    pc[0]++; else fc[0]++;
  a1: assert property (@(posedge clk) $stable($past($past(w, 1, , @(posedge ck2)), 1, , @(posedge ck2))))
    pc[1]++; else fc[1]++;
  a2: assert property (@(posedge clk) $past($past(16'shdd54), 1, , @(posedge ck2)) != 16'sd0)
    pc[2]++; else fc[2]++;
  final for (int i = 0; i < 3; i++) $display(\"T %m %0d pass %0d fail %0d\", i, pc[i], fc[i]);
endmodule
module top;
  logic clk = 0, ck2 = 0;
  always #5 clk = ~clk;
  always #7 ck2 = ~ck2;
  unit u0(.clk(clk), .ck2(ck2));
  unit u1(.clk(clk), .ck2(ck2));
  initial #205 $finish;
endmodule
";

#[test]
fn a_past_before_its_history_has_its_operands_sign() {
    let dir = design_dir("past_default", PAST_DEFAULT_SIGN);
    let on = run_in(&dir, &[], &[]);
    let verify = run_in(&dir, &[("XEZIM_PURE_VERIFY", "1")], &[]);
    let off = run_in(&dir, &[("XEZIM_PURE_EXPRS", "0")], &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(t_lines(&on).len(), 6, "{on}");
    assert_eq!(t_lines(&on), t_lines(&off), "{on}\n{off}");
    assert_eq!(t_lines(&verify), t_lines(&off), "{verify}\n{off}");
    assert_no_divergence(&on, "default mode");
    assert_no_divergence(&verify, "every evaluation checked");
    assert!(counter(&on, "compiled=") >= 4, "{on}");
}

/// Selects whose index is worked out from a `$past` (§11.5.1, §16.9.3), with
/// the counts of the ticks at which they are x. `s`, `u` and `k` are 0, 1 and 0
/// at the first six ticks, past those the audit checks. Then `s` is
/// 32'h4000_0000 at every other tick, where 4 times the first row of
/// `r[$past(s) - b +: 2]` is 0 again in 32 bits; `u` is 0 at every third, where
/// `$past(u) - c` is 32'hffff_ffff and names no bit of `o`; and `k` counts from
/// 0 to 3, one more than the rows of `r`. `a0` to `a4` compile, and the
/// interpreter evaluates them at these ticks; so does the operand `r[k]` of
/// `a4`. In `a5` to `a8` the index is a fill literal, which is one bit there
/// (§5.7.1) and names label 1: only that element of `e` is above 3, and only
/// that element of `g` changes.
const PAST_INDEX: &str = "`timescale 1ps/1ps
module top;
  logic clk = 0;
  initial forever #5 clk = ~clk;
  logic [2:0][3:0] r = 12'h5a3;
  logic [3:-4] o = 8'h5a;
  logic signed [31:0] s = 0;
  logic [31:0] u = 1;
  logic [1:0] k = 0;
  logic b = 0, c = 1;
  logic [2:0] e [-1:2] = '{default: 0}, g [-1:2] = '{default: 0};
  int n = 0;
  int pc [9], fc [9];
  always @(negedge clk) begin
    n <= n + 1;
    if (n >= 5) begin
      s <= n % 2 != 0 ? 32'h4000_0000 : 1;
      u <= n % 3 == 0 ? 0 : 2;
      k <= n;
      e <= '{1, 2, 7, 3};
      g <= '{0, 0, 3'(n), 0};
    end
  end
  a0: assert property (@(posedge clk) $isunknown(r[$past(s) - b +: 2])) pc[0]++; else fc[0]++;
  a1: assert property (@(posedge clk) $isunknown(o[$past(u) - c])) pc[1]++; else fc[1]++;
  a2: assert property (@(posedge clk) $isunknown(r[$past(k)])) pc[2]++; else fc[2]++;
  a3: assert property (@(posedge clk) $isunknown(o[$past(k, 2)])) pc[3]++; else fc[3]++;
  a4: assert property (@(posedge clk) $isunknown($past(r[k]))) pc[4]++; else fc[4]++;
  a5: assert property (@(posedge clk) e[$past('1)] > 3) pc[5]++; else fc[5]++;
  a6: assert property (@(posedge clk) $past(g['1]) > 3) pc[6]++; else fc[6]++;
  a7: assert property (@(posedge clk) $rose(g['1])) pc[7]++; else fc[7]++;
  a8: assert property (@(posedge clk) $stable(g['1])) pc[8]++; else fc[8]++;
  initial #198 begin
    for (int i = 0; i < 9; i++) $display(\"T %0d pass %0d fail %0d\", i, pc[i], fc[i]);
    $finish;
  end
endmodule
";

/// Before its history `$past` is the variable's initial value, so `a3`, whose
/// index names a bit of `o` at every tick, is never x.
const PAST_INDEX_EXPECTED: [&str; 9] = [
    "T 0 pass 7 fail 13",
    "T 1 pass 4 fail 16",
    "T 2 pass 3 fail 17",
    "T 3 pass 0 fail 20",
    "T 4 pass 3 fail 17",
    "T 5 pass 14 fail 6",
    "T 6 pass 7 fail 13",
    "T 7 pass 7 fail 13",
    "T 8 pass 6 fail 14",
];

/// An index that reads `$past` is looked at with the value the boolean
/// reads, in its width and sign, and the index in an operand of `$past`
/// with the samples of its tick: where one is out of the range, the
/// interpreter evaluates the boolean or the operand (§11.5.1). A select
/// with a fill literal in its index (§5.7.1), or `$past` of one, stays there.
#[test]
fn a_past_index_out_of_range_goes_to_the_interpreter() {
    let dir = design_dir("past_index", PAST_INDEX);
    for env in MODES {
        for verify in [false, true] {
            let mut env = env.to_vec();
            if verify {
                env.push(("XEZIM_PURE_VERIFY", "1"));
            }
            let text = run_in(&dir, &env, &[]);
            assert_eq!(t_lines(&text), PAST_INDEX_EXPECTED, "{env:?}:\n{text}");
            assert_no_divergence(&text, &format!("{env:?}"));
            assert_eq!(
                refused_of(&text, "sva_leaf"),
                [
                    ("fill_literal".to_string(), 1, 20),
                    ("index_value".to_string(), 0, 14)
                ],
                "{env:?}:\n{text}"
            );
            assert_eq!(
                refused_of(&text, "sampled_operand"),
                [
                    ("fill_literal".to_string(), 3, 60),
                    ("index_value".to_string(), 0, 3)
                ],
                "{env:?}:\n{text}"
            );
        }
    }
    let interpreted = run_in(&dir, &[("XEZIM_PURE_EXPRS", "0")], &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(t_lines(&interpreted), PAST_INDEX_EXPECTED, "{interpreted}");
}

/// `lines` without `a0`'s.
fn but_a0(lines: Vec<&str>) -> Vec<&str> {
    lines
        .into_iter()
        .filter(|l| !l.starts_with("T 0 "))
        .collect()
}

/// A run restored in the middle of the `$past` histories builds the
/// programs again (they are not saved) and ends with the same counts. The
/// counts of `a0`, whose `$past` has a clocking argument and stays with the
/// interpreter, are left out: a restored run loses that history whether or
/// not the operands are compiled, a separate defect.
#[test]
fn a_restored_run_builds_the_operands_again() {
    let dir = design_dir("ckpt", SAMPLED);
    let saved = run_in(&dir, MODES[0], &["--save-at", "97ps,sampled.ckpt"]);
    assert_eq!(t_lines(&saved), EXPECTED, "{saved}");
    let restored = run_in(&dir, MODES[0], &["--restore", "sampled.ckpt"]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(restored.contains("restored"), "{restored}");
    assert_eq!(
        but_a0(t_lines(&restored)),
        but_a0(EXPECTED.to_vec()),
        "{restored}"
    );
    assert_no_divergence(&restored, "restored");
    assert!(counter(&restored, "compiled=") > 0, "{restored}");
}

/// `n` assertions, each with a `$past` of an expression, a gated `$past`
/// and a `$rose`, at 20 clock edges.
fn bulk(n: usize) -> String {
    let mut s = String::from(
        "`timescale 1ps/1ps\nmodule top;\n  logic clk = 0;\n  initial forever #5 clk = ~clk;\n  \
         logic [63:0] r = 64'h9e37_79b9_7f4a_7c15;\n  int pc = 0, fc = 0;\n  \
         always @(negedge clk) r <= {r[62:0], r[63] ^ r[62] ^ r[60] ^ r[59]};\n",
    );
    for i in 0..n {
        s.push_str(&format!(
            "  a{i}: assert property (@(posedge clk) $past(r[{a} +: 8] ^ r[{b} +: 8]) != 8'd{c} || \
             $past(r[{d}], 2, r[{e}]) || $rose(r[{f}])) pc++; else fc++;\n",
            a = i % 56,
            b = (i * 5) % 56,
            c = (i * 37) % 256,
            d = (i + 3) % 64,
            e = (i + 11) % 64,
            f = (i + 7) % 64,
        ));
    }
    s.push_str(
        "  initial begin #200 $display(\"T pass %0d fail %0d\", pc, fc); $finish; end\nendmodule\n",
    );
    s
}

/// Each operand and gate is compiled once, at its first tick, and every
/// later tick runs its program: 64 assertions are 256 programs (three
/// operands and a gate each), and the interpreter evaluates none of them.
/// Each assertion's boolean, which reads the three functions, is one more
/// program, and the interpreter evaluates none of those either. Before,
/// the interpreter evaluated every operand and boolean at every tick.
#[test]
fn each_operand_is_compiled_once() {
    let dir = design_dir("bulk", &bulk(64));
    let text = run_in(&dir, &[], &[]);
    let off = run_in(&dir, &[("XEZIM_PURE_EXPRS", "0")], &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(t_lines(&text), t_lines(&off), "{text}\n{off}");
    assert_no_divergence(&text, "bulk");
    assert_eq!(counter(&text, "compiled="), 256, "{text}");
    assert_eq!(counter(&text, "evals_interpreted="), 0, "{text}");
    let evals = counter(&text, "evals_compiled=");
    assert_eq!(evals, counter(&off, "evals_interpreted="), "{text}\n{off}");
    assert!(evals >= 64 * 3 * 20, "{evals} evaluations:\n{text}");
    assert_eq!(counter_of(&text, "sva_leaf", "compiled="), 64, "{text}");
    assert_eq!(
        counter_of(&text, "sva_leaf", "evals_interpreted="),
        0,
        "{text}"
    );
    let leaf_evals = counter_of(&text, "sva_leaf", "evals_compiled=");
    assert_eq!(
        leaf_evals,
        counter_of(&off, "sva_leaf", "evals_interpreted="),
        "{text}\n{off}"
    );
}

/// Named properties used twice in one scope with different `$past` gates
/// (§16.9.3), and `a8`, whose `$past` is written out. The two uses share one
/// history, and each evaluation of the call sets the gate of the next sample.
/// That is not what §16.9.3 asks for, where each use has a gate of its own; it
/// is what the interpreter does, and the compiled booleans and gates must do
/// the same. The enable of the second use is off at some ticks, so either gate
/// can be the last one set: `a1`'s by its antecedent, and `a6`'s and `a7`'s by
/// the `&&` that then never gets to the `$past`. The gate is the formal itself
/// in `gated` and `skipped`; `!gg` in `inverted` and `gg & 1'b1` in `masked`
/// have the same span in both uses but other contents.
const SHARED_GATES: &str = "`timescale 1ps/1ps
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [7:0] a = 0;
  logic e1 = 0, e2 = 0, g = 0;
  int pc [9], fc [9];
  always @(negedge clk) begin
    a <= a + 1;
    e1 <= a[0];
    e2 <= a[1];
    g <= a[2];
  end
  property gated(x, gg, en); @(posedge clk) en |-> $past(x, 1, gg) + 8'd3 > a; endproperty
  property inverted(gg, d, en); @(posedge clk) en |-> $past(a, 1, !gg) + d > a; endproperty
  property masked(gg, d, en); @(posedge clk) en |-> $past(a, 1, gg & 1'b1) + d > a; endproperty
  property skipped(en, gg); @(posedge clk) !(en && $past(a, 1, gg) + 8'd3 > a); endproperty
  a0: assert property (gated(a, e1, 1'b1)) pc[0]++; else fc[0]++;
  a1: assert property (gated(a, e2, g)) pc[1]++; else fc[1]++;
  a2: assert property (inverted(e1, 8'd2, 1'b1)) pc[2]++; else fc[2]++;
  a3: assert property (inverted(g, 8'd3, e2)) pc[3]++; else fc[3]++;
  a4: assert property (masked(e2, 8'd2, 1'b1)) pc[4]++; else fc[4]++;
  a5: assert property (masked(g, 8'd4, a[1])) pc[5]++; else fc[5]++;
  a6: assert property (skipped(e1, e2)) pc[6]++; else fc[6]++;
  a7: assert property (skipped(a[3], g)) pc[7]++; else fc[7]++;
  a8: assert property (@(posedge clk) $past(a, 2, e1) + 8'd4 > a) pc[8]++; else fc[8]++;
  initial #1998 begin
    for (int i = 0; i < 9; i++) $display(\"T %0d pass %0d fail %0d\", i, pc[i], fc[i]);
    $finish;
  end
endmodule
";

/// Two more ways in which the uses of a named property meet in one history.
/// The operand of `nested` is itself a `$past` with a gate. It is read at the
/// ticks where the outer gate is off, which sets the inner gate, but not at
/// those where `en` is 0: the interpreter doesn't get to it then. In `signs`
/// the history holds the signed samples of `s` for both uses, so 2 and 3
/// index as -2 and -1 (§6.24.1) in `a3` too, whose own operand is unsigned.
/// Both operands of `signs` are 0 at the first eight ticks, past those the
/// audit checks.
const SHARED_HISTORIES: &str = "`timescale 1ps/1ps
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic signed [7:0] s = 0;
  logic [7:0] u = 0;
  logic [7:0] a = 0;
  logic e1 = 0, e2 = 0, g = 0;
  logic [7:0] m [4] = '{10, 20, 30, 40};
  int pc [4], fc [4];
  always @(negedge clk) begin
    a <= a + 1;
    e1 <= a[0];
    e2 <= a[1];
    g <= a[2];
    if (a > 7) begin
      s <= a;
      u <= a;
    end
  end
  property nested(en, gg); @(posedge clk) !(en && $past($past(a, 1, gg), 1, e1) + 8'd4 > a); endproperty
  property signs(x); @(posedge clk) m[2'($past(x))] < 100; endproperty
  a0: assert property (nested(1'b1, g)) pc[0]++; else fc[0]++;
  a1: assert property (nested(e2, a[3])) pc[1]++; else fc[1]++;
  a2: assert property (signs(s)) pc[2]++; else fc[2]++;
  a3: assert property (signs(u)) pc[3]++; else fc[3]++;
  initial #1998 begin
    for (int i = 0; i < 4; i++) $display(\"T %0d pass %0d fail %0d\", i, pc[i], fc[i]);
    $finish;
  end
endmodule
";

/// Runs `design`, whose uses of named properties share histories, in every
/// mode: it gives the counts of the run that compiles nothing, one line for
/// each of its `rows` assertions. No operand or gate is compiled more than
/// once, so there are at most `most` of them, each written `$past` having its
/// own; there are fewer while two uses share a history. A boolean stays with
/// the interpreter only for what the uses share (`gate_changed`,
/// `other_operand`; none would if each use had a history of its own) and at a
/// tick where an index is out of its range (`index_value`).
fn assert_shared_as_interpreted(tag: &str, design: &str, rows: usize, most: u64) {
    let dir = design_dir(tag, design);
    for env in MODES {
        let mut off = env.to_vec();
        off.push(("XEZIM_PURE_EXPRS", "0"));
        let off = run_in(&dir, &off, &[]);
        let want = t_lines(&off);
        assert_eq!(want.len(), rows, "{env:?}:\n{off}");
        assert!(want.iter().any(|l| !l.contains(" pass 0 ")), "{off}");
        assert!(want.iter().any(|l| !l.ends_with(" fail 0")), "{off}");
        for verify in [false, true] {
            let mut env = env.to_vec();
            if verify {
                env.push(("XEZIM_PURE_VERIFY", "1"));
            }
            let text = run_in(&dir, &env, &[]);
            assert_eq!(t_lines(&text), want, "{env:?}:\n{text}");
            assert_no_divergence(&text, &format!("{env:?}"));
            let compiled = counter(&text, "compiled=");
            assert!((1..=most).contains(&compiled), "{env:?}:\n{text}");
            for kind in ["sampled_operand", "sva_leaf"] {
                assert!(
                    counter_of(&text, kind, "evals_compiled=") > 0,
                    "{env:?}:\n{text}"
                );
                for (why, ..) in refused_of(&text, kind) {
                    assert!(
                        ["gate_changed", "other_operand", "index_value"].contains(&why.as_str()),
                        "{env:?}:\n{text}"
                    );
                }
            }
            assert_evals_add_up(&text, &format!("{env:?}"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A `$past` gate that changes from one use to the next.
#[test]
fn a_gate_that_changes_between_uses_is_the_interpreters() {
    assert_shared_as_interpreted("shared_gates", SHARED_GATES, 9, 18);
}

/// The gate of a `$past` in another's operand, and a history with samples of
/// another sign than the operand's.
#[test]
fn a_history_of_another_use_is_read_as_the_interpreter_reads_it() {
    assert_shared_as_interpreted("shared_histories", SHARED_HISTORIES, 4, 10);
}
