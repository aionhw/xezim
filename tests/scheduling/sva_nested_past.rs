//! §16.9.3 — a `$past` nested in the operand of another `$past`.
//!
//! `$past(mem[$past(a)])` is the value `mem[$past(a)]` had at the previous
//! tick, with the inner `$past` taken at that tick too: `mem` one tick back,
//! read at `a` from two ticks back. The inner call takes its clock from the
//! same assertion.
//!
//! The operand of a `$past` is sampled at each tick outside the assertion's
//! context, so a `$past` in an index of it found no clock and read its
//! operand's current value: the cell from one tick back instead of two. At
//! the second tick that read a real cell where the inner `$past` should give
//! its default (x), which fails an `===` check against x.
//!
//! Verilator 5.038 passes the `a_idx` checks (checked with `$display` actions;
//! it rejects `p++` in an action block). It is two-state, so it can't check
//! `a_x`.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn past_nested_in_a_past_operand_reads_the_tick_before_the_sample() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("sva_nested_past");
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join("t.sv");
    std::fs::write(
        &sv,
        r#"
module child #(parameter logic [1:0] STEP = 1) (input logic clk);
  logic [1:0] a = 0;
  logic [7:0] mem [4];
  int cyc = 0, p = 0, f = 0;
  initial foreach (mem[i]) mem[i] = 8'h10 + 8'(i);
  always @(posedge clk) begin
    cyc <= cyc + 1;
    a <= a + STEP;
  end
  a_idx: assert property (@(posedge clk) cyc >= 2 |-> $past(mem[$past(a)]) == mem[$past(a, 2)]) p++; else f++;
endmodule

module t;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [1:0] u;
  logic [7:0] m [4];
  int cyc = 0;
  initial begin
    u = 1;
    foreach (m[i]) m[i] = 8'h20 + 8'(i);
  end
  always @(posedge clk) cyc <= cyc + 1;
  // The outer sample at the second tick is from the first one, where $past(u)
  // is u's default sampled value (x).
  a_x: assert property (@(posedge clk) cyc == 1 |-> $past(m[$past(u)]) === 8'bx) else $display("FAIL x %0t", $time);
  // Two instances step their index differently, so each inner $past must
  // read its own instance's history.
  child #(1) c1(clk);
  child #(3) c3(clk);
  initial begin
    #100;
    $display("c1 pass=%0d fail=%0d c3 pass=%0d fail=%0d", c1.p, c1.f, c3.p, c3.f);
    $finish;
  end
endmodule
"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "t", "--no-cache", sv.to_str().unwrap()])
        .output()
        .unwrap();
    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "run failed:\n{text}");
    assert!(!text.contains("FAIL x"), "{text}");
    assert!(
        text.contains("c1 pass=10 fail=0 c3 pass=10 fail=0"),
        "{text}"
    );
}
