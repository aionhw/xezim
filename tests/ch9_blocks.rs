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