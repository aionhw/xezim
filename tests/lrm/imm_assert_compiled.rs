//! IEEE 1800-2023 §16.3, §16.5 — a bare immediate `assert`/`assume`/`cover`
//! inside a compiled block lowers to `Insn::AssertImm` (#1920): the
//! predicate compiles to a register and only the site tally — plus, on
//! failure, the default `$error` report — runs outside the compiled insns.
//! Before the lowering the statement demoted to the AST interpreter
//! (reason=Assertion), which paid per-write name resolution for every
//! statement around it, and a package function whose body held one failed
//! to compile at all.
//!
//! The structural half asserts no `reason=Assertion` fallback site appears
//! under `XEZIM_FALLBACK_SITES=1`; the functional half pins the semantics
//! the interpreter path already had: the default report's scope names the
//! named-block chain (§21.2.1.7), the passing assert/assume/cover sites
//! print nothing, the per-site tallies land in the coverage DB, and the
//! asserting package function inlines and returns its plain twin's value.

use std::path::PathBuf;
use std::process::Command;

const IMM_ASSERT_SV: &str = r#"
`timescale 1ns/1ns
package chk_pkg;
  // #1920: a package function whose body holds a bare assert must compile
  // (it inlines into the caller) and return exactly its plain twin's value.
  function automatic int plain(input int a);
    int m;
    m = ((a >> 2) ^ (a >> 1)) & 32'h3f;
    plain = m + (a & 8'h07);
  endfunction
  function automatic int checked(input int a);
    int m;
    m = ((a >> 2) ^ (a >> 1)) & 32'h3f;
    assert (m >= 0 && m < 32'h100);
    checked = m + (a & 8'h07);
  endfunction
endpackage

module top;
  import chk_pkg::*;
  logic clk = 0;
  int tally = 0;
  int cycle = 0;
  int fn_plain = 0;
  int fn_checked = 0;
  always #5 clk = ~clk;

  always @(posedge clk) begin : watch_blk
    int local_pred;
    cycle = cycle + 1;
    begin : work
      local_pred = cycle + 1;
      assert (local_pred == cycle + 1);
      assume (tally >= 0);
      cover (local_pred > 0);
      tally = tally + local_pred;
    end
    if (cycle == 3) begin : fire
      assert (cycle < 0);
    end
    fn_plain = fn_plain + plain(cycle);
    fn_checked = fn_checked + checked(cycle);
  end

  initial begin
    #52;
    $display("tally=%0d cycle=%0d fn_plain=%0d fn_checked=%0d",
             tally, cycle, fn_plain, fn_checked);
    $finish;
  end
endmodule
"#;

fn run_bin(env: &[(&str, &str)], cov_db: Option<&str>) -> (bool, String) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("imm_assert_compiled");
    std::fs::create_dir_all(&dir).unwrap();
    let sv_path = dir.join("t.sv");
    std::fs::write(&sv_path, IMM_ASSERT_SV).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.arg("--no-cache").arg(sv_path.to_str().unwrap());
    for (k, v) in env {
        cmd.env(k, v);
    }
    if let Some(db) = cov_db {
        cmd.env("XEZIM_COV_DB", db);
    }
    let out = cmd.output().unwrap();
    let txt = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), txt)
}

/// The bare immediate family lowers and behaves exactly as the AST path
/// did: no `reason=Assertion` fallback site, exactly one default `$error`
/// report whose scope names the named-block chain, nothing from the
/// passing assert/assume/cover sites, the tallies in the coverage DB, and
/// the asserting package function matching its plain twin.
#[test]
fn immediate_assertions_compile_and_match_ast_semantics() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("imm_assert_compiled");
    std::fs::create_dir_all(&dir).unwrap();
    let cov = dir.join("cov.json");
    let _ = std::fs::remove_file(&cov);
    let (ok, txt) = run_bin(&[("XEZIM_FALLBACK_SITES", "1")], cov.to_str());
    assert!(ok, "run failed:\n{txt}");
    // Structural: the assertion statements are lowered, not demoted.
    assert!(
        !txt.contains("reason=Assertion"),
        "an assertion still demotes to the AST interpreter:\n{txt}"
    );
    // Functional: exactly one default report, its scope the named-block
    // chain the interpreter's `%m` would name (§21.2.1.7).
    assert_eq!(
        txt.matches("** Error: Assertion error.").count(),
        1,
        "expected exactly one failure report:\n{txt}"
    );
    assert!(
        txt.contains("Scope: top.watch_blk.fire"),
        "the report's scope lost the named-block chain:\n{txt}"
    );
    // The asserting package function agrees with its plain twin.
    assert!(
        txt.contains("fn_plain=23 fn_checked=23"),
        "the asserting package function diverged:\n{txt}"
    );
    // Tallies: five sites — assert/assume/cover pass 5x each, the failing
    // assert 1 fail, the inlined function's assert 5 passes.
    let db = std::fs::read_to_string(&cov).unwrap();
    assert!(
        db.contains("\"assertion_sites\": 5"),
        "site count in the coverage DB:\n{db}"
    );
    assert!(
        db.contains("\"assertion_pass_total\": 20"),
        "pass tallies in the coverage DB:\n{db}"
    );
    assert!(
        db.contains("\"assertion_fail_total\": 1"),
        "fail tallies in the coverage DB:\n{db}"
    );
    for kind in ["\"kind\": \"assert\"", "\"kind\": \"assume\"", "\"kind\": \"cover\""] {
        assert!(db.contains(kind), "{kind} site missing:\n{db}");
    }
}

const SIDE_EFFECT_SV: &str = r#"
class c;
  int count = 0;
  function void m();
    assert (this.count++ >= 0);
  endfunction
endclass

module top;
  logic clk = 0;
  int n = 0;
  c o = new;
  function automatic bit f(input int v);
    n = n + 1;
    return 1;
  endfunction
  always #5 clk = ~clk;
  always @(posedge clk) assert (f(n));
  initial begin
    #22;
    $assertoff;
    repeat (500) o.m();
    $display("n=%0d count=%0d", n, o.count);
    $finish;
  end
endmodule
"#;

/// #1954: a predicate that calls an impure function is not lowered, and the
/// insns compiled for it are dropped, so the function runs once per
/// evaluation, not twice. #1955: a predicate that writes (`this.count++`) is
/// not lowered either, so with the assertion off (§20.12) it never runs, even
/// once the method is compiled.
#[test]
fn predicate_side_effects_run_once_and_not_when_off() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("imm_assert_compiled_side");
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join("t.sv");
    std::fs::write(&sv, SIDE_EFFECT_SV).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--no-cache")
        .arg(&sv)
        .output()
        .unwrap();
    let txt = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(txt.contains("n=2 count=0"), "{txt}");
}

const INST_FN_SV: &str = r#"
module leaf;
  function automatic void bump(input int v);
    assert (v != 3);
  endfunction
endmodule

module top;
  leaf u0 ();
  leaf u1 ();
  initial begin
    for (int i = 0; i < 4; i++) begin
      u0.bump(i);
      u1.bump(i + 1);
    end
  end
endmodule
"#;

/// A function of another instance whose body is only a bare assert would
/// inline into its caller and run in the caller's scope. The assertion keeps
/// the function's own call instead, so each failure report names the
/// instance that declares the function (§21.2.1.7).
#[test]
fn immediate_assertion_in_another_instances_function_names_that_instance() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("imm_assert_compiled_inst");
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join("t.sv");
    std::fs::write(&sv, INST_FN_SV).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--no-cache")
        .arg(&sv)
        .output()
        .unwrap();
    let txt = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    for scope in ["Scope: top.u0.bump", "Scope: top.u1.bump"] {
        let hits = txt.lines().filter(|l| l.trim_end().ends_with(scope)).count();
        assert_eq!(hits, 1, "{scope}:\n{txt}");
    }
}
