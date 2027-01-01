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
    // Two tests may use one tag at the same time.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("xezim_ch9_blocks_{tag}_{}_{n}", std::process::id()));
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

/// §9.3.4, §23.9: a named block is a scope of its own, and so is an unnamed
/// block that declares something, so a label inside one may repeat a name of
/// an enclosing scope, the block's own label included.
#[test]
fn nested_scope_may_reuse_an_enclosing_name() {
    let src = r#"
module top;
  int c, n;
  int arr[2];
  integer i;
  initial begin
    begin : a
      int q;
      q = 1;
      begin : a
        int q;
        q = 5;
      end
      $display("R|label %0d", q);
    end
    begin : mux
      for (i = 0; i < 3; i = i + 1) begin : mux
        n = n + 1;
      end
      $display("R|loop %0d", n);
    end
    begin : v
      int v;
      v = 3;
      $display("R|variable %0d", v);
    end
    begin : outer
      begin : c
        int z;
        z = 2;
        $display("R|module variable %0d", z);
      end
    end
    for (int k = 0; k < 1; k++) begin : c
      $display("R|for %0d", k);
    end
    foreach (arr[k]) begin : c
      n = n + 1;
    end
    $display("R|foreach %0d", n);
    begin
      typedef logic [3:0] nibble;
      begin : c
        nibble z;
        z = 6;
        $display("R|typedef %0d", z);
      end
    end
    begin : f
      fork : f
        #1;
      join
      $display("R|fork %0t", $time);
    end
  end
  initial begin
    int local_decl;
    #2;
    begin : c
      local_decl = 4;
    end
    $display("R|declaring block %0d", local_decl);
  end
endmodule
"#;
    let d = scratch("nested_scope_label");
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["--no-cache", "-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let trace: Vec<&str> = stdout.lines().filter(|l| l.starts_with("R|")).collect();
    assert_eq!(
        trace,
        [
            "R|label 1",
            "R|loop 3",
            "R|variable 3",
            "R|module variable 2",
            "R|for 0",
            "R|foreach 5",
            "R|typedef 6",
            "R|fork 1",
            "R|declaring block 4",
        ]
    );
}

/// A label still may not repeat a name of the scope it is declared in, which
/// for a block that declares nothing is the enclosing one.
#[test]
fn label_repeating_a_name_of_its_own_scope_is_rejected() {
    for (tag, body, name) in [
        ("named_siblings", "begin : t begin : d int z; end begin : d int y; end end", "d"),
        ("local_variable", "begin : t int d; begin : d int z; end end", "d"),
        ("module_variable", "begin : c int z; end", "c"),
        ("loop_variable", "foreach (a[k]) begin : k int z; end", "k"),
        ("local_type", "begin typedef int d; begin : d int z; end end", "d"),
        // §9.3.4: an unnamed block or loop that declares nothing is no scope.
        ("unnamed_block", "begin : d begin begin : d end end begin : d end end", "d"),
        ("unnamed_fork", "begin fork begin : d end join begin : d end end", "d"),
        ("loops", "begin repeat (1) begin : d end while (c) begin : d end end", "d"),
        ("for_loop", "begin for (c = 0; c < 1; c++) begin : d end begin : d end end", "d"),
    ] {
        let src = format!("module top;\n  int c, a[2];\n  initial {body}\nendmodule\n");
        let e = run_expect_err(tag, &src);
        assert!(
            e.contains(&format!(
                "'{name}' already exists; must not be redefined as a named block"
            )),
            "{tag}: {e}"
        );
    }
}

/// The `R|` lines of a run of `src`.
fn trace(tag: &str, src: &str) -> Vec<String> {
    let d = scratch(tag);
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["--no-cache", "-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let text = String::from_utf8_lossy(&out.stdout);
    let lines = text.lines().filter_map(|l| l.strip_prefix("R|"));
    lines.map(str::to_string).collect()
}

/// §9.6.2, §23.8: a `disable` in the block it names, with no other block of
/// that label in between, ends that block. Where it would end the wrong one
/// of two nested blocks of one label it is refused, as that would go
/// unnoticed.
#[test]
fn disable_of_a_repeated_label() {
    let nested = r#"
module top;
  initial begin
    begin : a
      begin : a
        #1 $display("R|inner"); INNER
        $display("R|inner end");
      end
      $display("R|middle"); MIDDLE
      $display("R|outer end");
    end
    $display("R|after");
  end
  REST
endmodule
"#;
    let src = |inner: &str, middle: &str, rest: &str| {
        nested.replace("INNER", inner).replace("MIDDLE", middle).replace("REST", rest)
    };
    let ends_inner = ["inner", "middle", "outer end", "after"];
    let ends_outer = ["inner", "inner end", "middle", "after"];
    for (tag, inner, middle, want) in [
        ("inner_by_name", "disable a;", "", ends_inner),
        ("inner_by_path", "disable top.a.a;", "", ends_inner),
        ("outer_after_inner", "", "disable top.a;", ends_outer),
    ] {
        assert_eq!(trace(tag, &src(inner, middle, "")), want, "{tag}");
    }
    for (tag, inner, middle, rest) in [
        ("outer_by_path", "disable top.a;", "", ""),
        ("randcase", "randcase 1: disable top.a; endcase", "", ""),
        ("in_a_fork", "fork disable a; join", "", ""),
        ("class_method", "", "", "class c; task t; disable top.a; endtask endclass"),
        ("beside_the_inner", "", "disable a;", ""),
        ("other_process", "", "", "initial disable a;"),
        ("task", "", "", "task t; disable a; endtask"),
        ("instance", "", "", "sub u();"),
    ] {
        let sub = if tag == "instance" { "disable top.a" } else { "" };
        let src = format!("module sub; initial {sub}; endmodule\n{}", src(inner, middle, rest));
        let e = run_expect_err(tag, &src);
        assert!(e.contains("`disable` of 'a' is not supported here"), "{tag}: {e}");
    }
}

/// §27.5, §23.8: the branches of a conditional generate may share a label, and
/// a module may have instances in several others: every block a path may lead
/// to counts.
#[test]
fn disable_that_may_reach_a_repeated_label() {
    let one = "begin : b initial begin : a #5; end end";
    let two = "begin : b initial begin : a begin : a #5; end end end";
    for (tag, src) in [
        ("branches", format!("module top; if (0) {one} else {two} initial #1 disable b.a; endmodule")),
        (
            "parents",
            format!(
                "module leaf; initial #1 disable b.a; endmodule\n\
                 module p; if (1) {one} leaf l(); endmodule\n\
                 module q; if (1) {two} leaf l(); endmodule\n\
                 module top; p p(); q q(); endmodule"
            ),
        ),
    ] {
        let e = run_expect_err(tag, &src);
        assert!(e.contains("`disable` of 'a' is not supported here"), "{tag}: {e}");
    }
}

/// §23.8: nested blocks of one label elsewhere leave a `disable` of another
/// block of that label alone.
#[test]
fn disable_beside_unrelated_repeated_labels() {
    for (tag, body) in [
        ("named_block", "initial begin : b begin : a #1; disable top.b.a; $display(\"R|no\"); end end"),
        ("relative", "initial begin : b begin : a #1; disable b.a; $display(\"R|no\"); end end"),
        ("by_name", "initial begin : b begin : a #1; disable a; $display(\"R|no\"); end end"),
        ("task", "task t; begin : a #1; disable a; $display(\"R|no\"); end endtask initial t;"),
        ("instance", "leaf b();"),
        ("generate", "if (1) begin : b initial begin : a #1; disable top.b.a; $display(\"R|no\"); end end"),
    ] {
        let leaf = if tag == "instance" {
            "module leaf; initial begin : a #1; disable top.b.a; $display(\"R|no\"); end endmodule"
        } else {
            ""
        };
        let src = format!(
            "module other; initial begin : a begin : a end end endmodule\n{leaf}\n\
             module top; other o();\n  {body}\n  initial #2 $display(\"R|end\");\nendmodule\n"
        );
        assert_eq!(trace(tag, &src), ["end"], "{tag}");
    }
}

/// §23.9: a block label hides a variable or function of the definition, so a
/// `disable` in its scope names the block.
#[test]
fn disable_of_a_label_that_hides_a_name() {
    for (tag, open, close) in [
        ("block", "", ""),
        ("randcase", "randcase 1:", "endcase"),
        ("fork", "fork", "join"),
    ] {
        let src = format!(
            "module top; int c; function int f; return 1; endfunction\n\
             initial begin : outer\n  {open} begin : c #1 disable c; $display(\"R|no\"); end {close}\n\
             {open} begin : f #1 disable f; $display(\"R|no\"); end {close}\n  $display(\"R|end\");\n\
             end endmodule\n"
        );
        assert_eq!(trace(tag, &src), ["end"], "{tag}");
    }
    let e = run_expect_err("data", "module top; int c; initial begin : outer disable c; end endmodule\n");
    assert!(e.contains("cannot target a data object `c`"), "{e}");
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
#[test]
fn increment_write_counts_as_single_driver() {
    // §9.2.2.2: an `always_comb` may not share a driven variable with another
    // process. A `v++` / `v--` statement writes the whole variable, so it too
    // conflicts with another always_comb driving `v` (the reference simulator
    // rejects this under vlog-7033).
    let src = r#"
module top;
  logic [3:0] v;
  logic a;
  always_comb v = a;
  always_comb v++;
endmodule
"#;
    let e = run_expect_err("comb_incr", src);
    assert!(
        e.contains("written by an always_comb or always_latch block and by another process"),
        "stderr: {e}"
    );
}

#[test]
fn variable_indexed_write_conflicts_with_another_driver() {
    // §9.2.2.2 single-driver: a runtime-indexed write `v[i]` may touch any
    // bit of `v`, so it conflicts with another always_comb writing `v[0]`
    // (the reference simulator rejects `v[i]` beside `v[0]` under vlog-7033),
    // even though two distinct CONSTANT-index writes of `v[0]`/`v[1]` do not.
    let src = r#"
module top;
  logic [3:0] v;
  integer i;
  always_comb v[i] = 1'b1;
  always_comb v[0] = 1'b1;
endmodule
"#;
    let e = run_expect_err("comb_varidx", src);
    assert!(
        e.contains("written by an always_comb or always_latch block and by another process"),
        "stderr: {e}"
    );
}

#[test]
fn disjoint_constant_selects_do_not_conflict() {
    // Control: `v[0]` and `v[1]` are disjoint bits of `v`, so two always_comb
    // blocks writing them coexist legally (matches the reference simulator).
    let src = r#"
module top;
  logic [3:0] v;
  logic a, b;
  always_comb v[0] = a;
  always_comb v[1] = b;
endmodule
"#;
    let d = scratch("comb_disjoint");
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    assert!(
        out.status.success(),
        "expected disjoint constant selects to be accepted, but it failed\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn intra_assignment_timing_rejected_in_always_comb() {
    // §9.2.2.2: an always_comb body may contain no blocking timing control,
    // including a blocking intra-assignment delay or event.
    // The intra-assignment delay is canonicalized pre-parse into a marker call;
    // elaboration must still reject it. The reference simulator reports
    // "Timing control in always_comb/always_latch is not allowed".
    let src = r#"
module top;
  logic y, a;
  always_comb y = #5 a;
endmodule
"#;
    let e = run_expect_err("comb_intradelay", src);
    assert!(
        e.contains("intra-assignment timing control is not allowed in an always_comb"),
        "stderr: {e}"
    );
}

#[test]
fn wait_order_rejected_in_always_comb() {
    // §9.2.2.2: `wait_order` is a blocking wait statement, illegal in an
    // always_comb body.
    let src = r#"
module top;
  event e1, e2;
  logic q, a;
  always_comb begin
    wait_order (e1, e2);
    q = a;
  end
endmodule
"#;
    let e = run_expect_err("comb_waitorder", src);
    assert!(
        e.contains("wait_order statement is not allowed in an always_comb"),
        "stderr: {e}"
    );
}

#[test]
fn delay_control_rejected_in_final_block() {
    // §9.2.2 / §9.2.2.2: a `final` block may not contain timing controls. The
    // reference simulator rejects a delay inside `final` ("A delay
    // control inside a final block is illegal"). xezim canonicalizes it to a
    // blocking-control rejection.
    let src = r#"
module top;
  logic q;
  final begin
    #1 q = 1'b1;
  end
endmodule
"#;
    let e = run_expect_err("final_delay", src);
    assert!(
        e.contains("not allowed in a final procedure")
            && e.contains("a blocking delay"),
        "stderr: {e}"
    );
}

#[test]
fn intra_assignment_delay_legal_outside_always_comb() {
    // Control: a nonblocking intra-assignment delay in a plain `always` /
    // `always_ff` (with a clock edge) is perfectly legal and must keep running.
    let src = r#"
module top;
  logic q, d;
  logic clk;
  always @(posedge clk) q <= #1 d;
  initial begin
    clk = 0;
    d = 1;
    #1 clk = 1;
    #2;
    $display("R| td=%0d", q);
    $finish;
  end
endmodule
"#;
    let d = scratch("ok_intradelay_always");
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("R| td=1"),
        "expected legal intra-assignment delay to run; stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn return_in_fork_rejected_in_module_function() {
    // §9.3.2: `return` is illegal inside any `fork..join*`, including inside a
    // function body. The reference simulator rejects it ("return statement not
    // allowed within fork..join"); xezim matches.
    let src = r#"
module top;
  function int f();
    fork
      return 3;
    join_none
    return 1;
  endfunction
  initial $display("never");
endmodule
"#;
    let e = run_expect_err("ret_fork_fn", src);
    assert!(e.contains("illegal return from fork"), "stderr: {e}");
}

#[test]
fn return_in_fork_rejected_in_class_task_and_function() {
    // §9.3.2 extends to class methods: `return` inside a `fork..join*` in a
    // class task or class function is rejected, and `fork..join`/`join_any` is
    // rejected inside a class function.
    let src = r#"
class C;
  task t();
    fork
      return;
    join
  endtask
endclass
module top;
  C c;
  initial begin c = new(); c.t(); $display("never"); end
endmodule
"#;
    let e = run_expect_err("ret_fork_cls_task", src);
    assert!(e.contains("illegal return from fork"), "stderr: {e}");

    let src = r#"
class C;
  function int f();
    fork
      return 3;
    join_none
    return 1;
  endfunction
endclass
module top;
  C c;
  initial begin c = new(); void'(c.f()); $display("never"); end
endmodule
"#;
    let e = run_expect_err("ret_fork_cls_fn", src);
    assert!(e.contains("illegal return from fork"), "stderr: {e}");

    // `fork..join` / `join_any` inside a class function is rejected outright
    // (only `join_none` is legal in a function).
    let src = r#"
class C;
  function int f();
    fork
      $display("x");
    join
    return 1;
  endfunction
endclass
module top;
  C c;
  initial begin c = new(); void'(c.f()); $display("never"); end
endmodule
"#;
    let e = run_expect_err("forkjoin_cls_fn", src);
    assert!(
        e.contains("only fork-join_none is permitted inside a function"),
        "stderr: {e}"
    );
}

#[test]
fn ref_formal_in_fork_rejected_in_class_automatic_task() {
    // §9.3.2: a `ref` formal of an automatic subroutine used inside a
    // `fork..join_any`/`fork..join_none` block is rejected even for class
    // methods (reference simulator: vlog-13219).
    let src = r#"
class C;
  task automatic t(ref int x);
    fork
      #1 x = 5;
    join_none
  endtask
endclass
module top;
  C c;
  int a;
  initial begin c = new(); c.t(a); $display("never"); end
endmodule
"#;
    let e = run_expect_err("ref_fork_cls", src);
    assert!(
        e.contains("cannot be used within a fork-join_any or fork_join_none block"),
        "stderr: {e}"
    );
}

#[test]
fn fork_join_none_in_function_without_return_or_ref_still_legal() {
    // Control: `fork..join_none` inside a function with no `return` and no
    // `ref` formal is legal and must still run (reference simulator accepts).
    let src = r#"
module top;
  function int f();
    int x;
    fork
      x = 5;
    join_none
    return 2;
  endfunction
  initial begin
    $display("R| %0d", f());
    $finish;
  end
endmodule
"#;
    let d = scratch("forkjoin_none_fn_legal");
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("R| 2"),
        "expected legal fork..join_none in function to run; stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn lhs_assignment_pattern_destructures_array() {
    // §10.9: an untyped positional LHS assignment pattern destructures an
    // unpacked array into its elements. Reference simulator: `R| abc=1,2,3`.
    let src = r#"
module top;
  int a, b, c;
  logic [7:0] arr[3] = '{8'h1, 8'h2, 8'h3};
  initial begin
    '{a, b, c} = arr;
    $display("R| abc=%0d,%0d,%0d", a, b, c);
    $finish;
  end
endmodule
"#;
    let d = scratch("lhs_pat_array");
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("R| abc=1,2,3"),
        "expected array destructure; stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn lhs_assignment_pattern_destructures_struct() {
    // §10.9: destructure an unpacked struct into member-order variables.
    // Reference simulator: `R| s=100,200`.
    let src = r#"
module top;
  typedef struct { int x; int y; } st_t;
  st_t s = '{100, 200};
  int sx, sy;
  initial begin
    '{sx, sy} = s;
    $display("R| s=%0d,%0d", sx, sy);
    $finish;
  end
endmodule
"#;
    let d = scratch("lhs_pat_struct");
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("R| s=100,200"),
        "expected struct destructure; stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn lhs_assignment_pattern_from_pattern_still_rejected() {
    // §10.9: assigning an untyped pattern to an untyped LHS pattern is illegal
    // (`'{a,b,c} = '{d,e,f}`), mirroring the reference (vlog-13331).
    let src = r#"
module top;
  int a, b, c, d, e, f;
  initial begin
    '{a, b, c} = '{d, e, f};
    $display("never");
  end
endmodule
"#;
    let e = run_expect_err("lhs_pat_pattern_rhs", src);
    assert!(
        e.contains("assignment pattern is not allowed on the left-hand side"),
        "stderr: {e}"
    );
}

#[test]
fn lhs_typed_assignment_pattern_destructures() {
    // §10.9 example: a typed assignment pattern expression on the LHS
    // destructures, including from an untyped pattern RHS (the typed
    // side supplies the self-determined type).
    let src = r#"
module top;
  typedef byte U[3];
  U A;
  byte a, b, c;
  initial begin
    A = '{8'd10, 8'd20, 8'd30};
    U'{a, b, c} = A;
    $display("R| abc=%0d,%0d,%0d", a, b, c);
    U'{c, a, b} = '{a + 1, b + 1, c + 1};
    $display("R| cab=%0d,%0d,%0d", c, a, b);
    $finish;
  end
endmodule
"#;
    let d = scratch("lhs_typed_pat");
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success()
            && stdout.contains("R| abc=10,20,30")
            && stdout.contains("R| cab=11,21,31"),
        "expected typed LHS pattern destructure; stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn typed_assignment_pattern_type_operator() {
    // §10.9 / §6.23: `type(expr)'{...}` parses as a typed assignment pattern
    // and resolves the type of `expr` (both single-element and multi-element
    // packed concatenation, as well as keyed patterns on integer atoms).
    let src = r#"
module top;
  logic [15:0] x1, x2;
  integer lpi;
  initial begin
    x1 = type(x1)'{16'hA51C};
    x2 = type(x2)'{4'hA, 4'h5, 4'hC, 4'hD};
    lpi = type(lpi)'{31:1, 0:1, default:0};
    $display("R| x1=%0h x2=%0h lpi=%0h", x1, x2, lpi);
    $finish;
  end
endmodule
"#;
    let d = scratch("typed_pat_type_op");
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("R| x1=a51c x2=a5cd lpi=80000001"),
        "expected type(x)'{{...}} results; stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// §6.21, §9.3.2: a fork-local declaration hides the ref binding while
/// the child executes. The task can still write through the formal afterward.
#[test]
fn fork_local_does_not_write_through_a_shadowed_ref_formal() {
    let src = r#"
class worker;
  task run(ref int value);
    fork
      begin
        int value;
        value = 5;
        $display("R|local=%0d", value);
      end
    join_none
    wait fork;
    $display("R|formal=%0d", value);
    value = 7;
  endtask
endclass
module top;
  int value;
  worker w = new;
  initial begin
    w.run(value);
    $display("R|actual=%0d", value);
  end
endmodule
"#;
    let d = scratch("fork_ref_shadow");
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim()).args(["--no-cache", "-s", "top", "tb.sv"])
        .current_dir(&d).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let trace = stdout.lines().filter(|line| line.starts_with("R|")).collect::<Vec<_>>();
    assert_eq!(trace, ["R|local=5", "R|formal=0", "R|actual=7"]);
}
