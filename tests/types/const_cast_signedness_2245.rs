//! §6.24.1, §11.5.1: a constant signed narrow cast used as a compiled
//! select index keeps its signedness. `byte` is signed, so `byte'(8'hff)`
//! truncates to all-ones and sign-extends back to `-1`; the old constant
//! folder masked it to the unsigned 8-bit value 255 and read the high end
//! of the packed vector. An out-of-range index reads x.
//!
//! Covers the compiled select path (`wire` and `always_comb`), where the
//! index folds through `eval_const_expr`, alongside the bound evaluator
//! (`eval_const_bound`) and the Value-producing `fold_const` arm.

use xezim::simulate;

fn outs(src: &str, max_time: u64) -> Vec<String> {
    let sim = simulate(src, max_time).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn const_signed_narrow_cast_index_reads_x_out_of_range() {
    let src = r#"
module t;
  logic [255:0] a;
  wire r = a[byte'(8'hff)];
  logic p;
  always_comb p = a[byte'(8'hff)];
  initial begin
    a = '0;
    a[255] = 1'b1;
    #1 $display("S r=%b p=%b q=%b", r, p, a[byte'(8'hff)]);
  end
endmodule
"#;
    let o = outs(src, 10);
    let line = o.iter().find(|l| l.starts_with("S ")).expect("no S line");
    // `byte'(8'hff)` is -1, outside [255:0], so every read is x; the old
    // folder read index 255, where the vector bit was set.
    assert!(line.contains("r=x"), "r should be x, got {line:?}");
    assert!(line.contains("p=x"), "p should be x, got {line:?}");
}

#[test]
fn const_narrow_cast_keeps_target_signedness_in_value_folder() {
    let src = r#"
module tb;
  // Signed 4-bit narrow cast of -1: truncates to all-ones and sign-extends
  // back to -1 (§6.24.1 assignment to a signed target).
  localparam int S4 = int'(logic signed [3:0]'(-1));
  // Unsigned 4-bit narrow cast of -1: the same bits read as 15.
  localparam int U4 = int'(logic [3:0]'(-1));
  // `byte` is a signed 8-bit atom; `-1` stays -1 after the cast.
  localparam int SB = int'(byte'(-1));
  // Unsigned truncation: low nibble of 16'hfff9 is 1001 = 9.
  localparam int U9 = int'(logic [3:0]'(16'hfff9));
  // Signed 4-bit cast of the same bits: 1001 has MSB 1, sign-extends to -7.
  localparam int S9 = int'(logic signed [3:0]'(16'hfff9));

  initial begin
    $display("C %0d %0d %0d %0d %0d", S4, U4, SB, U9, S9);
  end
endmodule
"#;
    let o = outs(src, 10);
    assert!(
        o.iter().any(|l| l == "C -1 15 -1 9 -7"),
        "missing signedness line in {o:?}"
    );
}
