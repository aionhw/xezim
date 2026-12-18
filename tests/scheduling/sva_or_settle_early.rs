//! `--sva-or-settle-early` (§16.12.4, §16.14.8): a property `or` holds when
//! either operand holds, and it is nonvacuous if either operand's evaluation
//! is. When one operand holds vacuously while the other is still pending, an
//! attempt waits by default for the pending operand, whose result decides the
//! vacuity, so an attempt whose pending operand never completes is never
//! reported. With the option the attempt settles at once: a nonvacuous
//! success if the pending operand's evaluation is already known to be
//! nonvacuous, else a vacuous one. `XEZIM_SVA_OR_SETTLE_EARLY=1` does the
//! same.

use std::path::PathBuf;
use std::process::Command;

const SRC: &str = r#"
module t;
  logic clk = 0, a = 1, c = 0, never = 0;
  always #5 clk = ~clk;  // rising edges at 5, 15, 25, 35
  // `never |-> 1` holds vacuously at every edge. Where `a` is 1 the other
  // operand is still pending there. In `later` its antecedent `a ##1 c`
  // matches at the next edge (from 5) or fails (from 25).
  property later; @(posedge clk) (never |-> 1) or ((a ##1 c) |-> 1); endproperty
  // In `open` its antecedent never completes.
  property open; @(posedge clk) (never |-> 1) or ((a ##[1:$] never) |-> 1); endproperty
  // In `known` its consequent is queued for the next edge, and the
  // evaluation of a sequence is always nonvacuous.
  property known; @(posedge clk) (a |=> 1) or (never |-> 1); endproperty
  // `nv_*` run the pass action on a nonvacuous success, `all_*` on every
  // success. A cover counts nonvacuous successes.
  nv_later: assert property (later) $display("T|nv_later|%0t", $time); else $display("T|fail|%m");
  all_later: assert property (later) $display("T|all_later|%0t", $time); else $display("T|fail|%m");
  c_later: cover property (later) $display("T|c_later|%0t", $time);
  nv_open: assert property (open) $display("T|nv_open|%0t", $time); else $display("T|fail|%m");
  all_open: assert property (open) $display("T|all_open|%0t", $time); else $display("T|fail|%m");
  nv_known: assert property (known) $display("T|nv_known|%0t", $time); else $display("T|fail|%m");
  all_known: assert property (known) $display("T|all_known|%0t", $time); else $display("T|fail|%m");
  c_known: cover property (known) $display("T|c_known|%0t", $time);
  initial begin
    $assertvacuousoff;
    $assertpasson(0, all_later);
    $assertpasson(0, all_open);
    $assertpasson(0, all_known);
  end
  // a at the edges: 1 0 1 0; c: 0 1 0 0
  initial begin
    @(negedge clk) begin a = 0; c = 1; end
    @(negedge clk) begin a = 1; c = 0; end
    @(negedge clk) a = 0;
    @(negedge clk) $finish;
  end
endmodule
"#;

/// The sorted `T|` lines of a run with the extra command-line `flags` and
/// environment `env`.
fn run(name: &str, flags: &[&str], env: &[(&str, &str)]) -> Vec<String> {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("sva_or_settle_early");
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join(format!("{name}.sv"));
    std::fs::write(&sv, SRC).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "t", "--no-cache", sv.to_str().unwrap()])
        .args(flags)
        .env_remove("XEZIM_SVA_OR_SETTLE_EARLY")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "run failed:\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let mut lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.starts_with("T|"))
        .map(str::to_string)
        .collect();
    lines.sort();
    lines
}

/// The sorted lines for `(assertion, times of its pass actions)`.
fn want(runs: &[(&str, &[u32])]) -> Vec<String> {
    let mut want: Vec<String> = runs
        .iter()
        .flat_map(|(name, times)| times.iter().map(move |t| format!("T|{name}|{t}")))
        .collect();
    want.sort();
    want
}

/// By default each attempt from an edge where `a` is 1 waits for the
/// pending operand: in `later` it succeeds nonvacuously at 15 (from 5) and
/// vacuously at 35 (from 25), in `known` nonvacuously at the next edge, and
/// in `open` it is never reported. The attempts from 15 and 35 are vacuous
/// at once.
#[test]
fn or_waits_for_a_pending_operand_by_default() {
    assert_eq!(
        run("off", &[], &[]),
        want(&[
            ("nv_later", &[15]),
            ("all_later", &[15, 15, 35, 35]),
            ("c_later", &[15]),
            ("all_open", &[15, 35]),
            ("nv_known", &[15, 35]),
            ("all_known", &[15, 15, 35, 35]),
            ("c_known", &[15, 35]),
        ])
    );
}

/// With the option every attempt settles at its first edge: in `later` and
/// `open` as a vacuous success, as the pending antecedent has not matched,
/// so `later` has no nonvacuous success left; in `known` as a nonvacuous
/// one, as the antecedent has matched.
#[test]
fn or_settles_beside_a_pending_operand_with_the_option() {
    let want = want(&[
        ("all_later", &[5, 15, 25, 35]),
        ("all_open", &[5, 15, 25, 35]),
        ("nv_known", &[5, 25]),
        ("all_known", &[5, 15, 25, 35]),
        ("c_known", &[5, 25]),
    ]);
    assert_eq!(run("flag", &["--sva-or-settle-early"], &[]), want);
    assert_eq!(run("env", &[], &[("XEZIM_SVA_OR_SETTLE_EARLY", "1")]), want);
}
