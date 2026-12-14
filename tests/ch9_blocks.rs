//! IEEE 1800-2023 §9.3 block statements — legality of declarations inside a
//! `begin ... end` / `fork ... join` block (#1716).
//!
//! A block may not declare the same variable twice, and neither a loop
//! variable nor a re-declared name may shadow a block item. The reference
//! simulator rejects a duplicate block-local declaration ("x already
//! declared in this scope"); xezim does the same under the default strict
//! checks, and drops back to a warning under XEZIM_RELAX_DUPLICATE_DECLS.
//!
//! Expected diagnostics validated byte-for-byte against the reference
//! simulator.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_ch9_blocks_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run_expect_err(tag: &str, src: &str) -> String {
    let d = scratch(tag);
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    assert!(
        !out.status.success(),
        "expected xezim to reject the design, but it succeeded\nstdout:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8_lossy(&out.stderr).to_string()
}

#[test]
fn duplicate_block_local_variable_is_rejected() {
    // §3.13 / §9.3.1: declaring a variable twice in the same block is illegal.
    // A begin block and a fork block both report it.
    let src = r#"
module top;
  initial begin
    int x = 1;
    int x = 2;
    $display("never");
  end
endmodule
"#;
    let e = run_expect_err("begin_dup", src);
    assert!(
        e.contains("'x' is already declared in this block"),
        "stderr: {e}"
    );

    let src = r#"
module top;
  initial begin
    fork
      int x = 1;
      int x = 2;
    join
  end
endmodule
"#;
    let e = run_expect_err("fork_dup", src);
    assert!(
        e.contains("'x' is already declared in this block"),
        "stderr: {e}"
    );
}

#[test]
fn distinct_block_locals_are_allowed() {
    // Different names, or the same name in two unrelated blocks, are legal.
    let src = r#"
module top;
  initial begin
    int a = 1;
    begin
      int b = 2;
      $display("R| inner b=%0d", b);
    end
    $display("R| outer a=%0d", a);
    $finish;
  end
endmodule
"#;
    let d = scratch("distinct");
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("R| inner b=2") && stdout.contains("R| outer a=1"),
        "stdout:\n{stdout}"
    );
}

#[test]
fn duplicate_sibling_block_label_is_rejected() {
    // §3.13 / §9.3.1: two sibling blocks may not share a label. The
    // reference simulator rejects the second `begin : dup` with "'dup'
    // already exists; must not be redefined as a named block"; xezim matches.
    let src = r#"
module top;
  initial begin
    begin : dup
      int a = 1;
    end
    begin : dup
      int b = 2;
    end
    $display("never");
  end
endmodule
"#;
    let e = run_expect_err("sibling_label", src);
    assert!(
        e.contains("'dup' already exists; must not be redefined as a named block"),
        "stderr: {e}"
    );
}

#[test]
fn block_label_colliding_with_visible_name_is_rejected() {
    // §9.3.1: a named block label may not shadow any name already visible in
    // its enclosing scope — here a module variable `c`. The reference rejects
    // with "'c' already exists; must not be redefined as a named block".
    let src = r#"
module top;
  int c;
  initial begin
    begin : c
      int a = 1;
    end
    $display("never");
  end
endmodule
"#;
    let e = run_expect_err("alg_block_var", src);
    assert!(
        e.contains("'c' already exists; must not be redefined as a named block"),
        "stderr: {e}"
    );
}

#[test]
fn variable_shadowing_outer_variable_still_legal() {
    // A block-local variable with the same name as an enclosing variable is
    // ordinary shadowing and stays legal — only labelled-block collisions are
    // rejected. Guards the analyser against false positives.
    let src = r#"
module top;
  int value = 5;
  initial begin
    for (int i = 0; i < 1; i++) begin
      int value = 7;
      $display("R| shadow %0d %0d", value, top.value);
      while (0) begin
        int value = 3;
        $display("unused");
      end
    end
    $finish;
  end
endmodule
"#;
    let d = scratch("legal_shadow");
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("R| shadow 7 5"),
        "expected legal shadowing to run; stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn ref_formal_used_in_fork_join_any_none_is_rejected() {
    // §9.3.2: a `ref` formal may not be used inside a `fork..join_any` or
    // `fork..join_none` block (the fork may outlive the call frame, leaving
    // the reference dangling). The reference simulator rejects this with
    // vlog-13219; xezim matches.
    let src = r#"
module top;
  task automatic t(ref int x);
    fork #1 x = 5; join_none
  endtask
  initial begin
    int v = 1;
    t(v);
    #2;
    $display("never");
  end
endmodule
"#;
    let e = run_expect_err("ref_join_none", src);
    assert!(
        e.contains("cannot be used within a fork-join_any or fork_join_none block"),
        "stderr: {e}"
    );

    // Also caught with join_any.
    let src = r#"
module top;
  task automatic t(ref int x);
    fork #1 x = 5; join_any
  endtask
  initial begin
    int v = 1;
    t(v);
    #2;
    $display("never");
  end
endmodule
"#;
    let e = run_expect_err("ref_join_any", src);
    assert!(
        e.contains("cannot be used within a fork-join_any or fork_join_none block"),
        "stderr: {e}"
    );
}

#[test]
fn ref_formal_in_plain_join_or_no_fork_still_legal() {
    // The prohibition is specific to join_any/join_none: a `ref` formal used
    // inside a plain `fork..join`, or anywhere outside a fork, stays legal.
    let src = r#"
module top;
  task automatic t(ref int x);
    fork #1 x = 5; join
    $display("R| join %0d", x);
  endtask
  task automatic u(ref int x);
    x = 7;
  endtask
  initial begin
    int a = 1, b = 1;
    t(a);
    u(b);
    $display("R| final %0d %0d", a, b);
    $finish;
  end
endmodule
"#;
    let d = scratch("ref_legal");
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("R| join 5") && stdout.contains("R| final 5 7"),
        "expected legal ref usage to run; stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn ref_formal_in_static_task_or_function_is_rejected() {
    // A `ref` formal requires an automatic subroutine: a static task or
    // function with a `ref` argument is rejected (the reference simulator
    // reports vlog-13300 "The task or function 'X' with ref argument 'Y'
    // must be automatic"). An explicit `automatic` subroutine stays legal.
    let src = r#"
module top;
  task t(ref int x);
    x = 5;
  endtask
  function int f(ref int x);
    x = x * 2;
    return x;
  endfunction
  initial begin
    int v = 1;
    t(v);
    $display("never");
  end
endmodule
"#;
    let e = run_expect_err("static_ref_task", src);
    assert!(
        e.contains("must be automatic"),
        "expected static ref task/function rejection; stderr: {e}"
    );

    // Explicitly automatic subroutines with a `ref` formal are legal.
    let src = r#"
module top;
  task automatic t(ref int x);
    x = 5;
  endtask
  initial begin
    int v = 1;
    t(v);
    $display("R| auto-ref %0d", v);
    $finish;
  end
endmodule
"#;
    let d = scratch("auto_ref_legal");
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("R| auto-ref 5"),
        "expected automatic ref task to run; stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}