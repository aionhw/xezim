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

#[test]
fn forward_reference_to_let_declaration_is_rejected() {
    // §23.11.1: a `let` construct is visible only from its declaration point
    // onward — it may NOT be forward-referenced (unlike a function or task,
    // which may). The reference simulator rejects a forward let-to-let
    // reference with "Forward reference to let declaration 'B' is illegal".
    // A backward reference (declared before use) stays legal.
    let src = r#"
module top;
  let A = B(3);
  let B(x) = x * 2;
  initial begin
    $display("R| %0d", A);
    $finish;
  end
endmodule
"#;
    let e = run_expect_err("let_let_fwd", src);
    assert!(
        e.contains("Forward reference to let declaration 'B'"),
        "stderr: {e}"
    );

    // A let in a procedural block referencing a module-level let declared
    // LATER is likewise a forward reference (module lets are visible from
    // their declaration point in the module).
    let src = r#"
module top;
  initial begin
    int v = M(5);
    $display("R| %0d", v);
  end
  let M(x) = x + 1;
endmodule
"#;
    let e = run_expect_err("let_nested_fwd", src);
    assert!(
        e.contains("Forward reference to let declaration 'M'"),
        "stderr: {e}"
    );

    // Backward order is legal and runs.
    let src = r#"
module top;
  let B(x) = x * 2;
  let A = B(3);
  initial begin
    $display("R| %0d", A);
    $finish;
  end
endmodule
"#;
    let d = scratch("let_let_bwd");
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("R| 6"),
        "expected legal backward let reference to run; stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn end_label_on_unnamed_block_is_rejected() {
    // §9.3.4: a begin/fork end-label requires a NAMED block; `end : X` on an
    // unnamed block is illegal (the reference simulator reports "End label 'X'
    // not allowed with an unnamed block"). A matching label on a named block
    // is legal.
    let src = r#"
module top;
  initial begin
    begin
      $display("never");
    end : blk
  end
endmodule
"#;
    let e = run_expect_err("endlbl_unnamed", src);
    assert!(
        e.contains("end label 'blk' on an unnamed block"),
        "stderr: {e}"
    );

    // Matching label on a named block runs.
    let src = r#"
module top;
  initial begin
    begin : blk
      $display("R| named");
    end : blk
    $finish;
  end
endmodule
"#;
    let d = scratch("endlbl_named");
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("R| named"),
        "expected legal named-block end label to run; stdout:\n{stdout}",
    );
}

#[test]
fn hierarchical_reference_to_automatic_var_is_rejected() {
    // §23.8: a hierarchical reference may not reach DATA inside an automatic
    // subroutine's frame (an automatic variable has no stable identity across
    // calls). The reference simulator rejects `top.t.loc` where `t` is
    // `task automatic t` with "Hierarchical access to item loc in automatic
    // task (t) not allowed". Calling it (`top.t()`) and referencing a STATIC
    // subroutine local (`top.s.loc`, `task s`) both stay legal.
    let src = r#"
module top;
  task automatic t();
    int loc;
    loc = 3;
  endtask
  initial begin
    $display("R| %0d", top.t.loc);
    $finish;
  end
endmodule
"#;
    let e = run_expect_err("hier_auto", src);
    assert!(
        e.contains("in automatic task 't'"),
        "stderr: {e}"
    );

    // An automatic function local is rejected the same way.
    let src = r#"
module top;
  function automatic int f();
    int loc;
    loc = 42;
    return loc;
  endfunction
  initial begin
    $display("R| %0d", top.f.loc);
    $finish;
  end
endmodule
"#;
    let e = run_expect_err("hier_auto_fn", src);
    assert!(
        e.contains("in automatic function 'f'"),
        "stderr: {e}"
    );

    // A STATIC subroutine local is hierarchical-referenceable and runs.
    let src = r#"
module top;
  task s();
    int loc;
    loc = 3;
  endtask
  initial begin
    s;
    $display("R| %0d", top.s.loc);
    $finish;
  end
endmodule
"#;
    let d = scratch("hier_static_legal");
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("R| 3"),
        "expected legal static subroutine-local reference to run; stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}