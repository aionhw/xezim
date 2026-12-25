//! §13.4, §6.21, §11.4.7: an event block's subroutine calls stay compiled
//! when a task's locals shadow other names and when a function has effects.
//!
//! The task `adv` declares locals named like a module variable (`m`), like
//! the calling block's own locals (`d`, `i`) and like a variable of another
//! module (`k`). The subroutine body is its own scope, so each name is the
//! local inside it. Before, the shadowing declaration (`VarDecl_shadows_signal`)
//! kept every call of the task on the interpreter.
//!
//! The function `crossing` writes module variables, calls a task and has an
//! unreachable `$error`. It inlines where its call runs exactly once:
//! - the left operand of an `if` condition, whose other operands read what
//!   it wrote;
//! - the right operand of `&&`, which runs only when the left allows it;
//! - the right-hand side of an assignment (`bump`).
//!
//! A call in an arm of a conditional stays on the interpreter. The expected
//! lines are the interpreter's (`XEZIM_COMPILE_METHODS=0` on the unchanged
//! tree).

use std::process::Command;

const SRC: &str = r#"`timescale 1ns/1ns
module child;
  int k = 5;                      // a name the parent's task locals reuse
endmodule
module top;
  child u_child();
  real x = 0.0, acc = 0.0, hit_t = 0.0, m = 7.0;
  int  calls = 0, evals = 0, n = 0;
  real tbl [0:3];
  // A task whose locals shadow a module variable (`m`), the event block's
  // own locals (`d`, `i`) and a variable of another module (`k`).
  task automatic adv(input real a, output real y);
    real d, m;
    int  i, k;
    d = a * 2.0;
    m = d + 1.0;
    y = 0.0;
    for (i = 0; i < 4; i = i + 1) begin
      k = i * 3;
      tbl[i] = tbl[i] + m * k;
      y = y + tbl[i];
    end
    acc = acc + m;
  endtask
  task automatic probe(input real t);
    evals = evals + 1;
    hit_t = t * 0.5;
  endtask
  // A function with effects: it writes module variables and calls a task,
  // and reports an impossible case with $error.
  function automatic bit crossing(input real lim);
    real v;
    calls = calls + 1;
    probe(lim);
    v = hit_t;
    if (lim < -1.0e9) begin
      $error("unreachable %g", lim);
      return 1'b0;
    end
    return v > 0.75;
  endfunction
  function automatic int bump(input int by);
    n = n + by;
    return n * 10;
  endfunction
  real y;
  int  r1, r2, r3;
  always @(x) begin : blk
    real d;
    int  i;
    d = x + 0.5;
    i = 3;
    adv(d, y);
    // The call runs first; the other operands read what it wrote.
    if (crossing(x) && hit_t > 0.5 && hit_t < 100.0)
      r1 = r1 + 1;
    // A short-circuited call runs only when the left operand allows it.
    if (x > 2.5 && crossing(x + 10.0))
      r2 = r2 + 1;
    r3 = bump(i);
    // A call in a conditional's arm stays on the interpreter.
    r3 = r3 + ((x > 1.5) ? bump(1) : 0);
    $display("C|%0g|%0g|%0g|%0g|%0d|%0d|%0d|%0d|%0d|%0d|%0d|%0g|%0d", x, d, y, acc, calls, evals, r1, r2, r3, n, i, m, u_child.k);
  end
  initial begin
    for (int j = 0; j < 4; j++) tbl[j] = 0.25 * j;
    repeat (5) #1 x = x + 0.75;
    #1 $display("R|%0g|%0g|%0d|%0d|%0d", acc, hit_t, calls, evals, n);
    $finish;
  end
endmodule
"#;

const EXPECTED: &[&str] = &[
    "C|0.75|1.25|64.5|3.5|1|1|0|0|30|3|3|7|5",
    "C|1.5|2|154.5|8.5|2|2|0|0|60|6|3|7|5",
    "C|2.25|2.75|271.5|15|3|3|1|0|190|10|3|7|5",
    "C|3|3.5|415.5|23|5|5|2|1|270|14|3|7|5",
    "C|3.75|4.25|586.5|32.5|7|7|3|2|350|18|3|7|5",
    "R|32.5|6.875|7|7|18",
];

fn run(envs: &[(&str, &str)]) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_impure_inline_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, SRC).expect("write design");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", "top", path.to_str().unwrap(), "--no-cache"]);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

fn result_lines(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| l.starts_with("C|") || l.starts_with("R|"))
        .collect()
}

#[test]
fn shadowing_locals_and_effectful_functions_inline() {
    let ast = run(&[("XEZIM_COMPILE_METHODS", "0")]);
    assert_eq!(result_lines(&ast), EXPECTED, "interpreter:\n{ast}");
    let compiled = run(&[("XEZIM_FALLBACK_SITES", "1"), ("XEZIM_PROBE_INLINE", "1")]);
    assert_eq!(result_lines(&compiled), EXPECTED, "compiled:\n{compiled}");
    for bad in [
        "[INLINE-FAIL] task",
        "VarDecl_shadows_signal",
        "[INLINE-FAIL] fn crossing",
    ] {
        assert!(!compiled.contains(bad), "`{bad}` in:\n{compiled}");
    }
    // Only the call in the conditional's arm stays on the interpreter.
    assert!(
        compiled
            .lines()
            .filter(|l| l.starts_with("[INLINE-FAIL]"))
            .all(|l| l.starts_with("[INLINE-FAIL] fn bump reason=impure")),
        "an effectful call left the compiled path:\n{compiled}"
    );
}
