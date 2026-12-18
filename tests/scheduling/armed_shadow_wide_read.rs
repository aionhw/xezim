//! `XEZIM_ARMED_EDGE_SHADOW=1` cross-checks every skipped un-armed flop
//! firing against the block's read snapshot. A block that reads a signal
//! wider than 64 bits in full never fills that snapshot, so the check
//! compared live values against stale slots and stopped the run with a
//! false "ARMED shadow miss". The shadow mode must give the default mode's
//! result.

use std::process::Command;

const SRC: &str = r#"`timescale 1ns/1ps
module top;
  reg clk = 0;
  reg en = 1;
  reg [4:0] sel = 0;
  reg [127:0] wide = 128'h1;
  reg [7:0] q = 0;
  always @(posedge clk) if (en) q <= wide[sel*4 +: 4] + 8'd4;
  initial begin
    repeat (4) begin #5 clk = 1; #5 clk = 0; end
    $display("SHADOW q=%0d", q);
    $finish;
  end
endmodule
"#;

fn run(shadow: bool) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_armed_shadow_wide_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp directory");
    let source = dir.join("armed_shadow_wide.sv");
    std::fs::write(&source, SRC).expect("write test source");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    if shadow {
        cmd.env("XEZIM_ARMED_EDGE_SHADOW", "1");
    } else {
        cmd.env_remove("XEZIM_ARMED_EDGE_SHADOW");
    }
    let out = cmd
        .args(["--simulate", "--no-cache", "-s", "top"])
        .arg(&source)
        .output()
        .expect("run xezim");
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn shadow_mode_skips_blocks_without_a_valid_snapshot() {
    let plain = run(false);
    assert!(plain.contains("SHADOW q=5"), "default mode:\n{plain}");
    let shadow = run(true);
    assert!(!shadow.contains("ARMED shadow miss"), "false shadow miss:\n{shadow}");
    assert!(shadow.contains("SHADOW q=5"), "shadow mode:\n{shadow}");
}
