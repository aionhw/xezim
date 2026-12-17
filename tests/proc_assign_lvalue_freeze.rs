//! §10.4.1/§11.4.1/§11.4.2 (IEEE 1800-2017): an lvalue's index expression
//! that has a side effect (`x[i++]`, `c[i++]++`) is evaluated exactly ONCE
//! for the assignment (read and write together), and an assignment used as
//! an expression (`y = (a = rhs)`) yields the value assigned to the lvalue,
//! evaluated in the lvalue's width context and truncated to it.
//!
//! Reference-simulator caveat: the commercial reference evaluates the
//! compound/inc-dec lvalue index TWICE on these shapes (e.g. `arr[i++] += 5`
//! leaves `i=2`), which deviates from §11.4.1's "any left-hand index
//! expression is only evaluated once". The expected lines below therefore
//! assert the LRM-conformant single evaluation (`i=1`), not the reference's
//! doubled count; the width/value results match the reference exactly.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_proc_lvalue_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Run `src` with top `top`, returning the simulation's `R|` lines.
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

#[test]
fn assignment_as_expression_width_and_once() {
    // §10.4.1: assignment used as an expression returns the value assigned
    // to the lvalue, evaluated in the lvalue's width context and truncated
    // to it. §11.4.1: a side-effecting lvalue index is evaluated once.
    let src = r#"
module top;
  logic [7:0] a;
  logic [3:0] b;
  logic [7:0] y1;
  logic [3:0] y2;
  integer i;
  logic [3:0] arr [0:3];

  initial begin
    a = 8'h00; y1 = 8'h00;
    y1 = (a = 4'hF + 4'h1);
    $display("R| a=%0h y1=%0h", a, y1);
    b = 4'h0; y2 = 4'h0;
    y2 = (b = 8'hAB);
    $display("R| b=%0h y2=%0h", b, y2);
    i = 0; arr = '{default: 4'h0};
    y2 = (arr[i++] += 4'h5);
    $display("R| i=%0d r=%0h arr0=%0h", i, y2, arr[0]);
    i = 0; arr = '{default: 4'h0};
    arr[i++]++;
    $display("R| inci=%0d incarr0=%0h", i, arr[0]);
    $finish;
  end
endmodule
"#;    let got = run("expr_width_once", src);
    assert_eq!(
        got,
        vec![
            "a=10 y1=10",
            "b=b y2=b",
            "i=1 r=5 arr0=5",
            "inci=1 incarr0=1",
        ],
        "assignment-as-expression must size to the lvalue and evaluate its index once"
    );
}

#[test]
fn concatenation_lhs_compound_index_once() {
    // §11.4.1 applies to every index anywhere in the lvalue, including a
    // concatenation target's members.
    let src = r#"
module top;
  integer i;
  logic [7:0] a;
  logic [7:0] b;

  initial begin
    i = 0; a = 8'h00; b = 8'h00;
    {a[i++], b} += 16'h0011;
    $display("R| i=%0d a=%0h b=%0h", i, a, b);
    $finish;
  end
endmodule
"#;
    let got = run("concat_compound_once", src);
    assert_eq!(
        got,
        vec!["i=1 a=0 b=11"],
        "the concatenation lvalue's index must be evaluated once"
    );
}