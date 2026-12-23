//! IEEE 1800-2017 §20.3.3, §20.8.2: `$realtime` read inside expressions
//! (an equality guard, an elapsed time, a comparison and a delay) and real
//! math functions in an edge-triggered block that re-arms itself with a
//! delayed nonblocking assignment, the shape of an event-driven exact
//! update. `$stime` and `$time` are read beside it in another process.
//!
//! The compiled run must print exactly what the interpreter prints (every
//! line, in order) and the expected lines, which are the unmodified
//! build's. Values are printed to 17 significant digits, so any change in
//! the real arithmetic shows.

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

const SRC: &str = r#"`timescale 1ns/1ps
module top;
  real t_last = 0.0, h = 0.0, fh = 2.5, acc = 0.0;
  int  wake = 0, k = 0, hits = 0, miss = 0;
  // An edge block that reads $realtime inside expressions, as an exact
  // update does: the guard, the elapsed time and the next wake.
  always @(wake) begin
    if ($realtime == t_last + fh) hits = hits + 1;
    else miss = miss + 1;
    h = ($realtime - t_last) * 1.0e-9;
    acc = acc + h * $exp(-h * 1.0e8) + ($realtime > 3.0 ? 1.0 : 0.0);
    t_last = $realtime;
    k = k + 1;
    $display("CHECK t=%0t k=%0d hits=%0d miss=%0d h=%0.17g acc=%0.17g", $realtime, k, hits, miss, h, acc);
    if (k < 8) wake <= #(fh) k;
    if (k == 4) fh = fh * 0.5 + $realtime * 0.001;
  end
  initial begin
    #2.5 wake = 100;
  end
  always @(k) if (k % 3 == 0) $display("CHECK k3 t=%0t k=%0d stime=%0d time=%0t", $realtime, k, $stime, $time);
endmodule
"#;

const EXPECTED: &[&str] = &[
    r#"CHECK t=2500 k=1 hits=1 miss=0 h=2.5000000000000001e-09 acc=1.9470019576785123e-09"#,
    r#"CHECK t=5000 k=2 hits=2 miss=0 h=2.5000000000000001e-09 acc=1.000000003894004"#,
    r#"CHECK t=7500 k=3 hits=3 miss=0 h=2.5000000000000001e-09 acc=2.0000000058410059"#,
    r#"CHECK k3 t=7500 k=3 stime=8 time=8000"#,
    r#"CHECK t=10000 k=4 hits=4 miss=0 h=2.5000000000000001e-09 acc=3.000000007788008"#,
    r#"CHECK t=12500 k=5 hits=4 miss=1 h=2.5000000000000001e-09 acc=4.0000000097350101"#,
    r#"CHECK t=13760 k=6 hits=5 miss=1 h=1.2599999999999998e-09 acc=5.0000000108458451"#,
    r#"CHECK k3 t=13760 k=6 stime=14 time=14000"#,
    r#"CHECK t=15020 k=7 hits=6 miss=1 h=1.2599999999999998e-09 acc=6.0000000119566801"#,
    r#"CHECK t=16280 k=8 hits=7 miss=1 h=1.2600000000000016e-09 acc=7.0000000130675151"#,
];

#[test]
fn realtime_in_expressions_compiles_and_matches_the_interpreter() {
    let (compiled, compiled_err) = run(SRC, "realtime_expr_c", &[("XEZIM_FALLBACK_SITES", "1")]);
    let (interpreted, interpreted_err) = run(SRC, "realtime_expr_i", INTERPRETED);
    assert_eq!(compiled, interpreted, "compiled and interpreted output differ");
    assert_eq!(checks(&compiled), EXPECTED, "full output:\n{compiled}");
    // Nothing but the `$display` calls is left to the interpreter.
    let left: Vec<&str> = compiled_err
        .lines()
        .filter(|l| l.starts_with("[FALLBACK]") && !l.contains("reason=Expr_display"))
        .collect();
    assert!(left.is_empty(), "a construct stayed on the interpreter:\n{}", left.join("\n"));
    assert!(
        interpreted_err.contains("reason=SystemCall_other"),
        "the A/B run did not take the interpreter:\n{interpreted_err}"
    );
}

/// §3.14.2.2, §20.3: a time read in a package function and a class method
/// declared under 1ns/1ps, called from a 1us/1ns module, reads in the
/// declaring scope's unit whether the method body is compiled or not.
#[test]
fn realtime_in_package_and_class_methods_uses_the_declaring_unit() {
    let src = r#"`timescale 1ns/1ps
package tp;
  function automatic real now_r();
    return $realtime;
  endfunction
  function automatic longint now_t();
    return $time;
  endfunction
  function automatic real scaled(input real k);
    return $realtime * k + 0.5;
  endfunction
endpackage
`timescale 1ns/1ps
class C;
  function real now();
    return $realtime;
  endfunction
endclass
`timescale 1us/1ns
module top;
  C c;
  real a, b;
  longint t;
  initial begin
    c = new;
    #1.2345;
    a = tp::now_r(); t = tp::now_t(); b = tp::scaled(2.0);
    $display("CHECK pkg realtime=%0.6f time=%0d scaled=%0.6f class=%0.6f mod=%0.6f", a, t, b, c.now(), $realtime);
    repeat (3) begin
      #0.5;
      $display("CHECK loop pkg=%0.6f class=%0.6f mod=%0.6f", tp::now_r(), c.now(), $realtime);
    end
  end
  always @(a) $display("CHECK edge pkg=%0.6f", tp::scaled(1.0));
endmodule
"#;
    let (compiled, _) = run(src, "realtime_methods_c", &[]);
    let (interpreted, _) = run(src, "realtime_methods_i", &[("XEZIM_COMPILE_METHODS", "0")]);
    assert_eq!(compiled, interpreted, "compiled and interpreted output differ");
    assert_eq!(checks(&compiled), [
        r#"CHECK pkg realtime=1235.000000 time=1235 scaled=2470.500000 class=1235.000000 mod=1.235000"#,
        r#"CHECK edge pkg=1235.500000"#,
        r#"CHECK loop pkg=1735.000000 class=1735.000000 mod=1.735000"#,
        r#"CHECK loop pkg=2235.000000 class=2235.000000 mod=2.235000"#,
        r#"CHECK loop pkg=2735.000000 class=2735.000000 mod=2.735000"#,
    ], "{compiled}");
}
