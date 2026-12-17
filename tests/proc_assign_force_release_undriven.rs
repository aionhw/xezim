//! §10.6.2 / §6.6.1 #1873 Item 3: `release` of an UNDRIVEN net must return
//! the net to its natural value (`z`, or the 0/1 pull of a tri0/tri1) rather
//! than leaving the forced value stuck, because nothing re-drives it.
//! Also covers release inside an edge block re-reading the driven value.
//!
//! Expected lines validated byte-for-byte against reference simulators.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "xezim_pa_release_undriven_{}_{}",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(tag: &str, src: &str) -> String {
    let d = scratch(tag);
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.trim_start().starts_with("R|"))
        .map(|l| l.trim_start().trim_start_matches("R|").trim().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn release_undriven_net_returns_to_natural() {
    let src = r#"
module top;
  wire w;                 // undriven -> z
  tri0 t0;                // undriven -> pulled 0
  tri1 t1;                // undriven -> pulled 1
  initial begin
    #1;
    force w = 1'b1; force t0 = 1'b1; force t1 = 1'b0;
    #1;
    $display("R| forced w=%b t0=%b t1=%b", w, t0, t1);
    release w; release t0; release t1;
    #1;
    $display("R| after w=%b t0=%b t1=%b", w, t0, t1);
    $finish;
  end
endmodule
"#;
    let got = run("undriven", src);
    assert_eq!(got, "forced w=1 t0=1 t1=0\nafter w=z t0=0 t1=1", "{got}");
}

#[test]
fn release_reads_driven_value_in_edge_block() {
    let src = r#"
module top;
  logic clk = 0;
  wire w = clk;               // driven net: w follows clk
  initial forever #5 clk = ~clk;
  initial begin
    force w = 1'b0;
    #1;
    $display("R| forced w=%b", w);
  end
  always @(posedge clk) begin
    release w;
    #0;
    $display("R| edge w=%b clk=%b", w, clk);
  end
  initial #30 $finish;
endmodule
"#;
    let got = run("edge_release", src);
    assert!(
        got.lines().all(|l| l == "forced w=0" || l == "edge w=1 clk=1"),
        "{got}"
    );
}