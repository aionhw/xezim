//! IEEE 1800-2017 §9.4.5, §10.4.2: `lhs <= #(d) rhs` evaluates the
//! right-hand side and the delay when it executes and updates `lhs` in the
//! NBA region `d` later; §3.14.3 rounds `d` to the module's precision and
//! §9.4.1 reads an x/z delay as zero. To a whole module variable the
//! statement compiles to bytecode (`NbaAssignDelayedReg`).
//!
//! The design re-arms an edge-triggered block from itself with a run-time
//! real delay, as an event-driven model schedules its next wake, and
//! covers a zero delay, precision rounding, two writes due at one time
//! (the later wins), a real target, a narrower signed source, and an x
//! delay. The compiled run must print exactly what the interpreter prints
//! (every line, in order) and the expected lines, which are the unmodified
//! build's.

use std::process::Command;

/// Run `src` (top `top`) and return its stdout and stderr.
fn run(src: &str, tag: &str, env: &[(&str, &str)]) -> (String, String) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_{}_{}_{}",
        tag,
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write design");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", "top", "--no-cache"]).arg(&path);
    for v in ["XEZIM_NBA_DELAY_BYTECODE", "XEZIM_REAL_MATH_BYTECODE", "XEZIM_PROC_FSM"] {
        cmd.env_remove(v);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "simulation failed:\n{stdout}\n{stderr}");
    (stdout, stderr)
}

/// The `CHECK` lines, in the order they were printed.
fn checks(stdout: &str) -> Vec<&str> {
    stdout.lines().filter(|l| l.starts_with("CHECK ")).collect()
}

/// The same design with both compiled forms turned off: the statements go
/// to the AST interpreter, as before they compiled.
const INTERPRETED: &[(&str, &str)] = &[
    ("XEZIM_NBA_DELAY_BYTECODE", "0"),
    ("XEZIM_REAL_MATH_BYTECODE", "0"),
    ("XEZIM_FALLBACK_SITES", "1"),
];

const SRC: &str = r#"`timescale 1ns/100ps
module top;
  int  wake = 0, gen = 10, n = 0;
  real dt = 1.25;
  int  a = 0, b = 0, c = 0;
  real r = 0.0;
  logic [7:0] v = 8'h00;
  logic signed [15:0] s = 0;
  logic [3:0] dx = 4'bx01x;
  // Self re-arming edge block: a delayed NBA to the variable it waits on.
  always @(wake) begin
    n = n + 1;
    $display("CHECK t=%0t wake=%0d n=%0d", $realtime, wake, n);
    gen = gen + 1;
    if (n < 6) wake <= #(dt * n) gen;
    dt = dt + 0.05;
  end
  initial begin
    #1 wake = 1;
    // Zero delay: this time step's NBA region, after the blocking write.
    a = 5;
    a <= #(0.0) 7;
    $display("CHECK t=%0t a(before nba)=%0d", $realtime, a);
    #0 $display("CHECK t=%0t a(#0)=%0d", $realtime, a);
    // Precision: 1.55 rounds to 1.6 in a 1ns/100ps module (§3.14.3).
    b <= #(1.55) 11;
    // Two delayed NBAs to one variable at one time: the later one wins.
    c <= #(2) 1;
    c <= #(2.0) 2;
    // A real target and a narrower signed source.
    r <= #(0.3) 2.5 * dt;
    s <= #(0.7) -8'sd3;
    v <= #(0.2) v + 8'd200;
    // An x delay is zero (§9.4.1).
    a <= #(dx) 9;
  end
  always @(a) $display("CHECK t=%0t a=%0d", $realtime, a);
  always @(b) $display("CHECK t=%0t b=%0d", $realtime, b);
  always @(c) $display("CHECK t=%0t c=%0d", $realtime, c);
  always @(r) $display("CHECK t=%0t r=%g", $realtime, r);
  always @(s) $display("CHECK t=%0t s=%0d", $realtime, s);
  always @(v) $display("CHECK t=%0t v=%0d", $realtime, v);
  initial #40 $display("CHECK done n=%0d gen=%0d", n, gen);
endmodule
"#;

const EXPECTED: &[&str] = &[
    r#"CHECK t=10 a(before nba)=5"#,
    r#"CHECK t=10 a=5"#,
    r#"CHECK t=10 wake=1 n=1"#,
    r#"CHECK t=10 a(#0)=5"#,
    r#"CHECK t=10 a=9"#,
    r#"CHECK t=12 v=200"#,
    r#"CHECK t=13 r=3.25"#,
    r#"CHECK t=17 s=-3"#,
    r#"CHECK t=23 wake=11 n=2"#,
    r#"CHECK t=26 b=11"#,
    r#"CHECK t=30 c=2"#,
    r#"CHECK t=49 wake=12 n=3"#,
    r#"CHECK t=90 wake=13 n=4"#,
    r#"CHECK t=146 wake=14 n=5"#,
    r#"CHECK t=219 wake=15 n=6"#,
    r#"CHECK done n=6 gen=16"#,
];

#[test]
fn delayed_nba_rearm_compiles_and_matches_the_interpreter() {
    let (compiled, compiled_err) = run(SRC, "nba_delay_c", &[("XEZIM_FALLBACK_SITES", "1")]);
    let (interpreted, interpreted_err) = run(SRC, "nba_delay_i", INTERPRETED);
    assert_eq!(compiled, interpreted, "compiled and interpreted output differ");
    assert_eq!(checks(&compiled), EXPECTED, "full output:\n{compiled}");
    // Every delayed NBA here compiles; without the bytecode each one is an
    // interpreter fallback.
    assert!(
        !compiled_err.contains("reason=nba_intra_timing"),
        "a delayed NBA stayed on the interpreter:\n{compiled_err}"
    );
    assert!(
        interpreted_err.contains("reason=nba_intra_timing"),
        "the A/B run did not take the interpreter:\n{interpreted_err}"
    );
}

/// An event control in the assignment and a select target
/// keep the interpreter's arm.
#[test]
fn other_intra_assignment_forms_stay_interpreted() {
    let src = r#"
`timescale 1ns/1ns
module top;
  logic clk = 0;
  logic [7:0] v = 0, w = 0;
  int go = 0;
  always @(go) begin
    v[3:0] <= #(2) 4'hf;
    w <= @(posedge clk) 8'h5a;
  end
  initial begin
    #1 go = 1;
    #1 clk = 1;
    #3 $display("CHECK v=%h w=%h", v, w);
  end
endmodule
"#;
    let (compiled, err) = run(src, "nba_delay_other", &[("XEZIM_FALLBACK_SITES", "1")]);
    let (interpreted, _) = run(src, "nba_delay_other_i", INTERPRETED);
    assert_eq!(compiled, interpreted);
    assert_eq!(checks(&compiled), ["CHECK v=0f w=5a"], "{compiled}");
    assert_eq!(
        err.matches("reason=nba_intra_timing").count(),
        2,
        "want the select and the event-control forms on the interpreter:\n{err}"
    );
}

/// §9.4.1: a negative integral delay is read as the interpreter reads it;
/// a zero-delay whole write queued behind a partial NBA to the same
/// variable lands after it (§10.4.2); real math on a negative signed
/// integral operand (§20.8.2) converts it as the interpreter does.
#[test]
fn delayed_nba_edge_cases_and_signed_math_operands_match_the_interpreter() {
    let src = r#"`timescale 1ns/1ns
module top;
  int  d = -1;
  logic [7:0] p = 8'h00;
  int  neg = -4;
  real r1, r2, r3;
  int  go = 0;
  always @(go) begin
    // A negative integral delay is a huge unsigned count, as the interpreter reads it.
    p <= #(d) 8'h11;
    // A queued partial NBA to the same variable, then a zero-delay whole write.
    p[3:0] <= 4'ha;
    p <= #(0) 8'h5c;
    r1 = $sqrt(neg);
    r2 = $pow(neg, 2);
    r3 = $log2(-neg) + $pow(neg, 0.5);
  end
  initial begin
    #1 go = 1;
    // A NaN prints with a platform-dependent sign; print whether it is one.
    #1 $display("CHECK p=%h r1nan=%0d r2=%f r3nan=%0d", p, r1 != r1, r2, r3 != r3);
    #3 $display("CHECK p=%h", p);
  end
endmodule
"#;
    let (compiled, err) = run(src, "nba_delay_edges_c", &[("XEZIM_FALLBACK_SITES", "1")]);
    let (interpreted, _) = run(src, "nba_delay_edges_i", INTERPRETED);
    assert_eq!(compiled, interpreted, "compiled and interpreted output differ");
    assert_eq!(checks(&compiled), [
        r#"CHECK p=5c r1nan=1 r2=16.000000 r3nan=1"#,
        r#"CHECK p=5c"#,
    ], "{compiled}");
    assert!(!err.contains("reason=SystemCall_other"), "{err}");
}

/// §9.2: two edge processes drive one variable, one by a delayed NBA. The
/// plainly-assigning process's inputs stay unchanged across clock edges
/// while the delayed write lands between them, so it may not skip an edge
/// as if it were the variable's only driver.
#[test]
fn delayed_nba_counts_as_a_second_driver() {
    let src = r#"`timescale 1ns/1ns
module top;
  logic clk = 0, en = 0;
  int  q = 0, go = 0, n = 0;
  real dly = 2.5;
  // Two edge processes drive q (§9.2): one by a delayed NBA, one plainly.
  always @(go) q <= #(dly) q + 100;
  always @(posedge clk) if (en) q <= q + 1;
  always @(q) begin n = n + 1; $display("CHECK t=%0t q=%0d n=%0d", $time, q, n); end
  initial begin
    #1 en = 1;
    #1 clk = 1; #1 clk = 0;
    #1 go = 1;
    // en and clk's other inputs stay unchanged across these edges while
    // the delayed write lands between them.
    #1 clk = 1; #1 clk = 0;
    #1 clk = 1; #1 clk = 0;
    #1 clk = 1; #1 clk = 0;
    #2 $display("CHECK end q=%0d n=%0d", q, n);
  end
endmodule
"#;
    let (compiled, err) = run(src, "nba_delay_census_c", &[("XEZIM_FALLBACK_SITES", "1")]);
    let (interpreted, _) = run(src, "nba_delay_census_i", INTERPRETED);
    assert_eq!(compiled, interpreted, "compiled and interpreted output differ");
    assert_eq!(checks(&compiled), [
        r#"CHECK t=2 q=1 n=1"#,
        r#"CHECK t=5 q=2 n=2"#,
        r#"CHECK t=7 q=3 n=3"#,
        r#"CHECK t=9 q=4 n=4"#,
        r#"CHECK end q=4 n=4"#,
    ], "{compiled}");
    assert!(!err.contains("reason=nba_intra_timing"), "{err}");
}

/// §9.4.1 and §10.4.2: 1step is one precision tick. A zero-delay
/// whole write must leave a later partial NBA in control of its bits.
#[test]
fn one_step_and_zero_delay_keep_distinct_update_times() {
    let src = r#"
`timescale 1ns/1ps
module top;
  bit go;
  logic [7:0] v=0, w=0;
  always @(posedge go) begin
    v <= #1step 8'h42;
    w <= #(0) 8'hc3;
    w[3:0] <= 4'h5;
  end
  initial begin
    #1 go=1;
    #0 $display("CHECK now=%h %h",v,w);
    #0.002 $display("CHECK later=%h %h",v,w);
    $finish;
  end
  always @(v) $display("CHECK v=%h at %0t",v,$realtime);
endmodule
"#;
    let (compiled, err) = run(src, "nba_step_c", &[("XEZIM_FALLBACK_SITES", "1")]);
    let (interpreted, _) = run(src, "nba_step_i", INTERPRETED);
    assert_eq!(compiled, interpreted);
    assert_eq!(
        checks(&compiled),
        ["CHECK now=00 00", "CHECK v=42 at 1001", "CHECK later=42 c5"]
    );
    assert_eq!(err.matches("reason=nba_intra_timing").count(), 1, "{err}");
}
