//! IEEE 1800-2023 clauses 11.3 and 11.4: constructs the operator rules make
//! ILLEGAL must be rejected, and legal real arithmetic must still run.
//!
//! - §11.3.1 Table 11-1: `%`, `~`, bitwise and reduction operators, and
//!   shifts are not defined for `real` operands. The reference rejects them
//!   ("Illegal operator for real values: %.") yet ALLOWS `===`/`!==` on real
//!   (they compare bit patterns) and all `+ - * /` and relational/logical ops.
//! - §11.3.6: an assignment expression (`=`, `+=`, ...) or `++`/`--` is
//!   illegal in a continuous assignment / net declaration assignment (the
//!   reference: "Illegal assignment expression in continuous assignment."),
//!   though it is legal inside a procedural body.
//! - §11.4.11: an UNSIZED integer constant in a concatenation is illegal; the
//!   reference treats it as 32-bit and warns (vlog-2121 "Illegal
//!   concatenation of an unsized constant").
//!
//! Issue #2026 sub-items #5 and #6, and #2027 sub-item #1. Rejections are
//! verified against the reference simulator; all legal cases below are
//! verified byte-for-byte against it. (The issue text claims `===` on real is
//! illegal, but the reference ACCEPTS it, so we accept it too.)

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_ch11_ill_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Run the CLI binary on `src`. Returns (stdout, exit_code, stderr).
fn run_stdout(tag: &str, src: &str) -> (String, i32, String) {
    let d = scratch(tag);
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&d);
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

// ---------------------------------------------------------------------------
// #2026 #5 — assignment operators in continuous assignments are rejected.
// ---------------------------------------------------------------------------

#[test]
fn continuous_assign_rejects_assignment_expression() {
    // `wire y = (a = a + 1)` — an assignment expression in a net declaration
    // assignment (a continuous assignment). Reference: "Illegal assignment
    // expression in continuous assignment."
    let (stdout, code, stderr) = run_stdout(
        "assign_expr_net",
        r#"
module top;
  int a = 0;
  wire [31:0] y = (a = a + 1);
  initial $display("T|unreachable");
endmodule
"#,
    );
    assert_ne!(code, 0, "net-decl assignment expression must be rejected; got stdout:\n{stdout}");
    assert!(
        stderr.contains("assignment expression (=, +=, ...) is illegal in a continuous"),
        "expected the continuous-assignment error; got stderr:\n{stderr}"
    );
}

#[test]
fn continuous_assign_rejects_incdec() {
    // `wire z = a++` — pre/post increment/decrement in a continuous assignment.
    let (stdout, code, stderr) = run_stdout(
        "incdec_continuous",
        r#"
module top;
  int a = 0;
  wire [31:0] z = a++;
  initial $display("T|unreachable");
endmodule
"#,
    );
    assert_ne!(code, 0, "++/-- in a continuous assignment must be rejected; got stdout:\n{stdout}");
    assert!(
        stderr.contains("increment/decrement operator"),
        "expected the ++/-- continuous-assignment error; got stderr:\n{stderr}"
    );
}

#[test]
fn procedural_assignment_expression_still_legal() {
    // The same `(a = a + 1)` inside a procedural body is legal (reference
    // accepts it and runs it). Guard against over-rejecting.
    let (stdout, code, _) = run_stdout(
        "procedural_assign_expr_ok",
        r#"
module top;
  int a = 0, b = 0, y;
  initial begin
    a = 5;
    b = (a = a + 1);   // assignment expression in a procedural body: legal
    y = a++;           // post-increment in a procedural body: legal
    $display("T|b=%0d y=%0d a=%0d", b, y, a);
  end
endmodule
"#,
    );
    assert_eq!(code, 0, "procedural assignment expression must run; got stdout:\n{stdout}");
    assert!(
        stdout.contains("T|b=6 y=6 a=7"),
        "expected legal procedural values; got:\n{stdout}"
    );
}

// ---------------------------------------------------------------------------
// #2026 #6 — operators that are illegal on `real` operands are rejected.
// ---------------------------------------------------------------------------

#[test]
fn illegal_real_ops_rejected() {
    // Each of these is rejected by the reference.
    for (tag, expr) in [
        ("mod", "r = a % b;"),
        ("bitand", "r = a & b;"),
        ("bitor", "r = a | b;"),
        ("bitxor", "r = a ^ b;"),
        ("unary_not", "r = ~a;"),
        ("reduction", "r = &a;"),
        ("shift_left", "r = a << b;"),
        ("arith_shift_right", "r = a >>> b;"),
        ("wildcard", "r = (a ==? 1);"),
    ] {
        let src = format!(
            "module top;\n  real a = 5.5, b = 2.0;\n  integer r;\n  initial {expr}\n  initial $display(\"T|unreachable\");\nendmodule\n"
        );
        let (stdout, code, _) = run_stdout(&format!("reject_{tag}"), &src);
        assert_ne!(code, 0, "`{expr}` on a real operand must be rejected; got:\n{stdout}");
    }
}

#[test]
fn legality_of_specific_ops_matches_reference() {
    // Shifts are illegal only when the LEFT (value) operand is real; a real
    // shift-AMOUNT is accepted by the reference (`i << a`). `===`/`!==` and
    // `+ - * /`, comparisons and relational ops on real are ALL legal.
    let (stdout, code, stderr) = run_stdout(
        "legal_ops",
        r#"
module top;
  real a = 5.5, b = 2.0;
  integer i = 3;
  integer r1, r2, r3;
  real rp = 0.0;
  logic e;
  initial begin
    rp = a + b;      // legal Add
    rp = a * b;      // legal Mul
    rp = a / b;      // legal Div
    rp = a - b;      // legal Sub
    r1 = a === b;    // reference allows === on real
    r2 = a > b;      // relational legal
    r3 = i << a;     // integral shifted by real amount is legal
    e = !a;          // logical not on real is legal
    $display("T|%d %d %d %b", rp == rp, r1, r2, e);
  end
endmodule
"#,
    );
    assert_eq!(code, 0, "legal real operators must not be rejected; got:\n{stdout}\n{stderr}");
}

// ---------------------------------------------------------------------------
// #2027 #1 — unsized constant in a concatenation must warn (and still run).
// ---------------------------------------------------------------------------

#[test]
fn unsized_concat_warns() {
    // `{32'h1234_5678, 1}` — the `1` is an unsized constant. Reference warns
    // (vlog-2121 "Illegal concatenation of an unsized constant") and treats it
    // as 32-bit, giving the same `y` as xezim.
    let (stdout, code, stderr) = run_stdout(
        "unsized_concat",
        r#"
module top;
  logic [31:0] x;
  logic [63:0] y;
  assign x = {1'b0, 4'h5, 2'b10};
  assign y = {32'h1234_5678, 1};
  initial $display("T|x=%h y=%h", x, y);
endmodule
"#,
    );
    assert_eq!(code, 0, "unsized-concat warning must not reject the design; got:\n{stdout}");
    assert!(
        stdout.contains("T|x=00000016 y=1234567800000001"),
        "expected the 32-bit treatment of the unsized constant (matching the reference); got:\n{stdout}"
    );
    assert!(
        stderr.contains("unsized constant"),
        "expected an 'unsized constant' warning; got stderr:\n{stderr}"
    );
}

#[test]
fn sized_concat_does_not_warn() {
    // Every element carries a width prefix -> the reference does NOT warn.
    let (stdout, code, stderr) = run_stdout(
        "sized_concat",
        r#"
module top;
  logic [31:0] x;
  assign x = {1'b0, 4'h5, 2'b10};
  initial $display("T|x=%h", x);
endmodule
"#,
    );
    assert_eq!(code, 0, "sized concatenation must run; got:\n{stdout}");
    assert!(
        !stderr.contains("unsized constant"),
        "sized concatenation must not warn; got stderr:\n{stderr}"
    );
}