//! [#1875 Part 2 item 1] Continuous assigns whose RHS is an untyped
//! assignment pattern (`assign s = '{a:1,b:2};`) must compile onto the
//! bytecode tier instead of falling back to the AST interpreter — the
//! continuous-assign compiler never set `pattern_ctx`, so `compile_expr`
//! could not lower `ExprKind::AssignmentPattern` and every such assign
//! (the `assign s = '{...}` idiom inside every SoC gate model) ran at
//! interpreted speed.
//!
//! Expected lines validated byte-for-byte against the reference simulators:
//! packed-struct, unpacked-struct, and `'{default:...}` vector patterns all
//! drive the same values on both the bytecode and interpreted paths.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_1875_p2c1_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(tag: &str, src: &str) -> Vec<String> {
    let d = scratch(tag);
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .lines()
        .filter(|l| l.trim_start().starts_with("R|"))
        .map(|l| l.trim_start().trim_start_matches("R|").trim().to_string())
        .collect()
}

/// Assert the emitted `R|` lines equal `expected` exactly.
fn check(tag: &str, src: &str, expected: &[&str]) {
    let got = run(tag, src);
    assert_eq!(
        got,
        expected,
        "tag={tag}\nsource:\n{src}\nstdout lines differ",
    );
}

#[test]
fn cont_assign_packed_struct_pattern() {
    // `assign p = '{a:1, b:0};` on a packed struct → bytecode.
    check(
        "packed",
        r#"
module top;
  typedef struct packed { logic a; logic b; } P;
  P p;
  assign p = '{a: 1, b: 0};
  initial begin
    #1 $display("R| p=%0d%0d", p.a, p.b);
  end
endmodule
"#,
        &["p=10"],
    );
}

#[test]
fn cont_assign_unpacked_struct_pattern() {
    // `assign s = '{x:7, y:9};` on an unpacked struct → bytecode.
    check(
        "unpacked",
        r#"
module top;
  typedef struct { int x; int y; } S;
  S s;
  assign s = '{x: 7, y: 9};
  initial begin
    #1 $display("R| s=%0d,%0d", s.x, s.y);
  end
endmodule
"#,
        &["s=7,9"],
    );
}

#[test]
fn cont_assign_default_vector_pattern() {
    // `assign v = '{default: 1'b1};` on a plain wire → bytecode.
    check(
        "default",
        r#"
module top;
  logic [3:0] v;
  assign v = '{default: 1'b1};
  initial begin
    #1 $display("R| v=%b", v);
  end
endmodule
"#,
        &["v=1111"],
    );
}

#[test]
fn packed_pattern_wide_constant_run_folding() {
    // A concatenation-driven packed pattern with a long run of adjacent
    // constant bytes must fold onto one LoadConst (not O(n^2) concat_with
    // rebuilds) and still produce the same bits.
    check(
        "wide_const_run",
        r#"
module top;
  logic [63:0] w;
  assign w = {8'h00, 8'h11, 8'h22, 8'h33, 8'h44, 8'h55, 8'h66, 8'h77};
  initial begin
    #1 $display("R| w=%h", w);
  end
endmodule
"#,
        &["w=0011223344556677"],
    );
}

#[test]
fn cont_assign_member_unpacked_array_pattern() {
    // assign s.p = '{default:6};` on an unpacked-array struct member used to
    // collapse to one scalar (0,0,0,0); it must spread 6 to every element.
    check(
        "member_array",
        r#"
module top;
  typedef struct { int p[4]; int q; } S;
  S s;
  assign s.p = '{default: 6};
  initial begin
    #1 $display("R| s.p=%0d,%0d,%0d,%0d q=%0d", s.p[0],s.p[1],s.p[2],s.p[3], s.q);
  end
endmodule
"#,
        &["s.p=6,6,6,6 q=0"],
    );
}

#[test]
fn cont_assign_member_array_live_input() {
    // A member-array pattern fed from a live signal must re-fire when it
    // changes, and each pattern item must bind positionally.
    check(
        "member_live",
        r#"
module top;
  typedef struct { int p[4]; int q; } S;
  S s;
  logic [3:0] i;
  assign s.p = '{i+1, 20, 30, 40};
  assign s.q = i;
  initial begin
    i = 5;
    #1 $display("R| s.p=%0d,%0d,%0d,%0d q=%0d", s.p[0],s.p[1],s.p[2],s.p[3], s.q);
    i = 8;
    #1 $display("R| s.p=%0d,%0d,%0d,%0d q=%0d", s.p[0],s.p[1],s.p[2],s.p[3], s.q);
  end
endmodule
"#,
        &["s.p=6,20,30,40 q=5", "s.p=9,20,30,40 q=8"],
    );
}

#[test]
fn cont_assign_pattern_with_live_signal_inputs() {
    // The point of bytecode: an untyped pattern feeding from a live signal
    // input must re-fire when that input changes, on the compiled tier.
    check(
        "live",
        r#"
module top;
  typedef struct { int a; int b; } S;
  logic [7:0] i;
  S s;
  assign s = '{a: i + 1, b: i + 2};
  initial begin
    i = 10;
    #1 $display("R| s=%0d,%0d", s.a, s.b);
    i = 20;
    #1 $display("R| s=%0d,%0d", s.a, s.b);
  end
endmodule
"#,
        &["s=11,12", "s=21,22"],
    );
}

#[test]
fn cont_assign_concat_rhs_calls_still_inline() {
    // Regression guard: a concat-RHS decode assign with a function call must
    // still inline the call on the bytecode tier after the pattern_ctx work.
    check(
        "concat_call",
        r#"
module top;
  function automatic int f(input int w); return w * 2; endfunction
  logic [7:0] a, b, i;
  assign {a, b} = {8'(f(i)), 8'h00};
  initial begin
    i = 21;
    #1 $display("R| a=%0d b=%0d", a, b);
  end
endmodule
"#,
        &["a=42 b=0"],
    );
}