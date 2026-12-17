//! IEEE 1800-2017/2023 §16.4.3: a deferred immediate assertion
//! (`assert #0` / `assert final`) declared outside a procedural block —
//! at module level or inside a generate block — behaves as if it were in an
//! `always_comb` and re-evaluates whenever an operand changes.
//!
//! xezim lowered every module-level AssertionItem to a synthetic `initial`,
//! so such an assertion fired only once at time 0 and never again.

use std::path::PathBuf;
use std::process::Command;

fn run(tag: &str, src: &str) -> String {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("module_level_deferred_assertion_{tag}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("t.sv");
    std::fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .arg("--no-cache")
        .arg("--error-exit")
        .arg(&file)
        .output()
        .expect("run xezim");
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Both a module-level assertion and one in an inlined sub-module must
/// re-fire when `a` changes at t=10, not only at time 0.
#[test]
fn module_level_and_submodule_deferred_assertions_refire() {
    let src = r#"`timescale 1ns/1ps
module sub(input logic a, input logic b);
  chk_eq: assert #0 (a === b) else $error("MISMATCH sub a=%0b b=%0b t=%0t", a, b, $time);
endmodule
module top;
  logic a = 1'b0, b = 1'b0;
  sub u_sub(.a(a), .b(b));
  top_eq: assert #0 (a === b) else $error("MISMATCH top a=%0b b=%0b t=%0t", a, b, $time);
  initial begin
    #10 a = 1'b1;
    #10 $finish;
  end
endmodule
"#;
    let out = run("refire", src);
    assert!(
        out.contains("MISMATCH top") && out.contains("t=10000"),
        "top-level deferred assertion did not re-fire at t=10:\n{out}"
    );
    assert!(
        out.contains("MISMATCH sub") && out.contains("t=10000"),
        "inlined sub-module deferred assertion did not re-fire at t=10:\n{out}"
    );
}

/// A deferred assertion inside a generate block also re-evaluates.
#[test]
fn generate_block_deferred_assertion_refires() {
    let src = r#"`timescale 1ns/1ps
module top;
  logic a = 1'b0, b = 1'b0;
  generate
    if (1) begin : g
      gen_eq: assert #0 (a === b) else $error("MISMATCH gen a=%0b b=%0b t=%0t", a, b, $time);
    end
  endgenerate
  initial begin
    #10 a = 1'b1;
    #10 $finish;
  end
endmodule
"#;
    let out = run("gen", src);
    assert!(
        out.contains("MISMATCH gen") && out.contains("t=10000"),
        "generate-block deferred assertion did not re-fire at t=10:\n{out}"
    );
}
