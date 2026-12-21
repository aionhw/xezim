//! Issue #2029 items 3, 4 and 7.
//!
//! - **item 3**: `localparam int P = 1:2:3;` is a `constant_mintypmax_expression`
//!   (IEEE 1800-2023 §A.2.4). It must parse, defaulting to the typical
//!   (`+typdelays`) element and honoring `+mindelays`/`+maxdelays`.
//! - **item 4**: a procedural delay `#(min:typ:max)` picks its element from the
//!   same compile-time delay-mode selection (default/mindelays/maxdelays).
//! - **item 7**: a `let` may not call itself — directly or mutually — and a
//!   recursive (package) `let` is rejected at elaboration before simulation
//!   (IEEE 1800-2023 §11.13), not merely guarded at runtime.
//!
//! CLI-level tests: the delay-mode switches are process-global selection made
//! by argument parsing, so they are exercised through the `xezim` binary.

use std::path::PathBuf;
use std::process::Command;

fn xezim_bin() -> PathBuf {
    std::path::PathBuf::from(env!("CARGO_BIN_EXE_xezim"))
}

fn run(tag: &str, args: &[&str], src: &str) -> std::process::Output {
    let dir = std::env::temp_dir().join(format!("xezim_let_mintypmax_{}", tag));
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join("t.sv");
    std::fs::write(&sv, src).unwrap();
    Command::new(xezim_bin())
        .args(args)
        .arg(&sv)
        .output()
        .expect("run xezim")
}

fn stdout(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

const MINTYPMAX_SRC: &str = r#"
module top;
  localparam int P = 1:2:3;
  int a;
  initial begin
    a = (10:20:30) + (1:2:3);
    $display("P=%0d a=%0d", P, a);
  end
endmodule
"#;

const DELAY_SRC: &str = r#"
module top;
  initial begin
    #(2:4:6);
    $display("t=%0t", $time);
  end
endmodule
"#;

const REC_SRC: &str = r#"
package p;
  let a(x) = b(x);
  let b(x) = a(x);
endpackage
module top;
  import p::*;
  initial $display("%0d", a(1));
endmodule
"#;

/// §A.2.4: a constant parameter initializer may be a `min:typ:max` triple;
/// the default (no flag) element is `typ`. Cross-checked byte-for-byte against
/// the reference simulator (default P=2 a=22).
#[test]
fn param_mintypmax_defaults_to_typ() {
    let out = run("pdef", &["--simulate", "-s", "top"], MINTYPMAX_SRC);
    assert!(
        stdout(&out).contains("P=2 a=22"),
        "default element should be typ, got: {}",
        stdout(&out)
    );
}

#[test]
fn param_mintypmax_picks_min() {
    let out = run(
        "pmin",
        &["--simulate", "-s", "top", "+mindelays"],
        MINTYPMAX_SRC,
    );
    assert!(
        stdout(&out).contains("P=1 a=11"),
        "+mindelays should select min, got: {}",
        stdout(&out)
    );
}

#[test]
fn param_mintypmax_picks_max() {
    let out = run(
        "pmax",
        &["--simulate", "-s", "top", "+maxdelays"],
        MINTYPMAX_SRC,
    );
    assert!(
        stdout(&out).contains("P=3 a=33"),
        "+maxdelays should select max, got: {}",
        stdout(&out)
    );
}

/// §11.11 / §A.8.3: a procedural delay `#(min:typ:max)` honors the same
/// delay-mode selection. Reference: default t=4, +mindelays t=2, +maxdelays t=6.
#[test]
fn procedural_delay_defaults_to_typ() {
    let out = run("ddef", &["--simulate", "-s", "top"], DELAY_SRC);
    assert!(
        stdout(&out).contains("t=4"),
        "procedural delay default should be typ, got: {}",
        stdout(&out)
    );
}

#[test]
fn procedural_delay_picks_min() {
    let out = run("dmin", &["--simulate", "-s", "top", "+mindelays"], DELAY_SRC);
    assert!(
        stdout(&out).contains("t=2"),
        "+mindelays delay should be min, got: {}",
        stdout(&out)
    );
}

#[test]
fn procedural_delay_picks_max() {
    let out = run("dmax", &["--simulate", "-s", "top", "+maxdelays"], DELAY_SRC);
    assert!(
        stdout(&out).contains("t=6"),
        "+maxdelays delay should be max, got: {}",
        stdout(&out)
    );
}

/// §11.13: a mutually recursive package `let` (`a` calls `b`, `b` calls `a`)
/// is rejected at elaboration (nonzero exit) — not silently guarded at runtime
/// with a 0 result. Matches the reference simulator's reject-at-compile.
#[test]
fn recursive_package_let_fails_elaboration() {
    let out = run("rec", &["--simulate", "-s", "top"], REC_SRC);
    assert!(
        !out.status.success(),
        "recursive let should fail elaboration (nonzero exit)"
    );
    let dis = stderr(&out) + &stdout(&out);
    let dis = dis.to_lowercase();
    assert!(
        dis.contains("recursive let"),
        "elaboration message should mention recursion, got: {}",
        dis
    );
}

/// A NON-recursive sibling package-let reference (`a` calls `b`, `b` does not
/// reach `a`) is legal and must still evaluate. Guard against false positives
/// from the recursion check.
#[test]
fn non_recursive_package_let_chain_still_works() {
    let src = r#"
package p;
  let a(x) = b(x) + 1;
  let b(x) = x + 1;
endpackage
module top;
  import p::*;
  initial $display("%0d", a(5));
endmodule
"#;
    let out = run("chain", &["--simulate", "-s", "top"], src);
    assert!(
        out.status.success(),
        "non-recursive sibling let chain should pass, got: {}",
        stderr(&out)
    );
    assert!(
        stdout(&out).contains("7"),
        "a(5)=b(5)+1=7, got: {}",
        stdout(&out)
    );
}