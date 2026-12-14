//! §10.4.1 / §10.7 (IEEE 1800-2017): a concatenation is a valid procedural
//! assignment target. The width of each member is its LHS width (the lvalue
//! ladder: locals, class properties, ambiguous leafs), not a self-determined
//! width; a real RHS is converted to an integer of the concatenation's total
//! width before slicing; and a zero-width member (e.g. an empty slice) is
//! skipped instead of underflowing `off + pw - 1` at offset 0 (#1872 P1 item 4).
//!
//! The expected lines were validated byte-for-byte against the reference
//! simulator.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_concat_lhs_{}_{}", tag, std::process::id()));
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

#[test]
fn concat_lhs_mixed_widths_and_real_rhs() {
    // Mixed-width members are sliced by LHS width (MSB-first), and a real RHS
    // is integer-converted at the concatenation's total width.
    let src = r#"
module top;
  logic [3:0] a;
  logic [3:0] b;
  logic [7:0] c;

  initial begin
    {a, b} = 8'h9A;
    $display("R| a=%h b=%h", a, b);
    {c[7:4], c[3:0]} = 8'h5C;
    $display("R| c=%h", c);
    {a, b, c} = 24'h123456;
    $display("R| a=%h b=%h c=%h", a, b, c);
    {a, b} = 255.5;
    $display("R| a=%h b=%h", a, b);
    $finish;
  end
endmodule
"#;
    let got = run("mixed_widths", src);
    assert_eq!(
        got,
        vec![
            "a=9 b=a",
            "c=5c",
            "a=3 b=4 c=56",
            "a=0 b=0",
        ],
        "concat LHS must size each member by LHS width and real-convert the RHS"
    );
}

#[test]
fn concat_lhs_part_select_width_driven_by_lhs() {
    // A part-select member's width comes from the LHS select, not a
    // self-determined width that could diverge for class/local/ambiguous
    // leafs.
    let src = r#"
module top;
  logic [15:0] v;
  logic [3:0] lo;

  initial begin
    v = 16'h0000; lo = 4'h0;
    {v[15:8], lo} = 12'hABC;
    $display("R| v=%h lo=%h", v, lo);
    $finish;
  end
endmodule
"#;
    let got = run("part_select", src);
    assert_eq!(
        got,
        vec!["v=ab00 lo=c"],
        "the concatenation member part-select must be sized by its LHS select"
    );
}