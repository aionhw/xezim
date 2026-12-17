//! §10.4.2 (IEEE 1800-2017): isolated-bytecode partial NBAs into wide
//! (multi-word) vectors must merge only their masked bits, preserving all
//! other bits, whether they came from a same-region blocking write or a
//! sibling slice. The merge runs in slice ops (`copy_bits_from`) per
//! contiguous masked run — byte-for-byte the same result as one
//! `set_bit_code` per bit, so the non-contiguous-run and blocking-write
//! cases below must hold exactly (#1872 P2 item 5).
//!
//! The expected lines were validated byte-for-byte against the reference
//! simulator.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_nba_wide_{}_{}", tag, std::process::id()));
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
fn wide_partial_merges_noncontiguous_runs_over_blocking_write() {
    // Three separate masked runs into one 32-bit word, with a blocking write
    // of all-ones in the active region. The NBA region must apply ONLY the
    // three runs, keeping every other bit from the blocking write — the
    // non-contiguous-run merger must not lose or misplace any run.
    let src = r#"
module top;
  logic [31:0] v;
  logic clk = 0;
  always #1 clk = ~clk;
  always @(posedge clk) begin
    v[3:0]   <= 4'hA;
    v[15:8]  <= 8'h5C;
    v[31:28] <= 4'h7;
  end
  initial begin
    @(posedge clk);
    v = 32'hFFFF_FFFF;
    @(posedge clk); @(posedge clk); @(posedge clk);
    $display("R|V=%h", v);
    $finish;
  end
endmodule
"#;
    assert_eq!(run("wide_runs", src), vec!["V=7fff5cfa"]);
}

#[test]
fn wide_single_bit_override_within_prior_range() {
    // A second partial NBA overrides ONE bit already covered by a previously
    // scheduled range (masked merge unions; the later value wins).
    let src = r#"
module top;
  logic [1023:0] s1;
  logic clk = 0;
  always #1 clk = ~clk;
  always @(posedge clk) begin
    s1[7:0] <= 8'hFF;
    s1[3] <= 1'b0;
  end
  initial begin
    repeat (3) @(posedge clk);
    $display("R|S1=%b", s1[7:0]);
    $finish;
  end
endmodule
"#;
    assert_eq!(run("wide_bit_override", src), vec!["S1=11110111"]);
}

#[test]
fn wide_partials_to_distinct_wide_words() {
    // Each distinct 16kbit word gets an 8-bit partial each cycle; every
    // word's untouched bits must survive. Exercises one masked entry per
    // distinct wide signal (the per-word apply-time merge).
    let src = r#"
module top;
  localparam int W = 16384;
  logic [W-1:0] s, t;
  logic clk = 0;
  int j;
  always #1 clk = ~clk;
  always @(posedge clk) begin
    s[7:0]   <= 8'hA5;
    s[8000 +: 8] <= 8'hC3;
    t[7:0]   <= 8'h3C;
  end
  initial begin
    repeat (2) @(posedge clk);
    @(posedge clk);
    $display("R|S0=%h S8000=%h T0=%h", s[7:0], s[8007:8000], t[7:0]);
    $finish;
  end
endmodule
"#;
    assert_eq!(run("wide_words", src), vec!["S0=a5 S8000=c3 T0=3c"]);
}