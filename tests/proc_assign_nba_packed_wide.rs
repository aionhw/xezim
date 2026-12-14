//! §10.4.2 (IEEE 1800-2017): NBAs targeting >64-bit packed-arena cells
//! (>64-bit element widths of large memory arrays whose cells live in the
//! packed arena) are queued in a separate `packed_wide_nba` current-slot
//! queue. Every event-loop `has_nba` / `has_pending` guard checked the
//! narrow `packed_nba` queue but NOT `packed_wide_nba`, so a timestep whose
//! ONLY pending NBAs were wide packed cells skipped `apply_nba()` and dropped
//! the write (#1872 P1 item 10):
//!
//!   event ev; logic [127:0] mem [100000];  // mem cells live in the packed arena
//!   always @(ev) mem[5][63:0] <= 64'h...;
//!   #1 -> ev;  // schedules a wide packed NBA with no clk / inactive region
//!   //   -> mem[5] must commit at the NBA region, was left X.
//!
//! A narrow trove of event-loop sites now also account for
//! `packed_wide_nba`. Expected lines validated byte-for-byte against the
//! reference simulator.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_nba_pwide_{}_{}", tag, std::process::id()));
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
fn event_triggered_wide_packed_nba_commits() {
    // A wide (>64-bit) packed-arena cell NBA is the ONLY pending NBA in the
    // timestep: the event-loop must still enter the NBA region and commit it.
    let src = r#"
module top;
  logic [127:0] mem [100000];
  event ev;
  always @(ev) begin
    mem[5][63:0] <= 64'h0123456789ABCDEF;
  end
  initial begin
    #1 -> ev;
    #1 $display("R| t1 m5=%h", mem[5]);
    #1 -> ev;
    #1 $display("R| t2 m5=%h", mem[5]);
    #1 $finish;
  end
endmodule
"#;
    assert_eq!(
        run("ev", src),
        vec![
            "t1 m5=xxxxxxxxxxxxxxxx0123456789abcdef",
            "t2 m5=xxxxxxxxxxxxxxxx0123456789abcdef",
        ]
    );
}

#[test]
fn clock_edge_wide_packed_nba_commits() {
    // Range NBAs on wide packed cells driven from a compiled edge-triggered
    // process (the `NbaAssignArrayRange` bytecode path) commit at each edge.
    let src = r#"
module top;
  logic [127:0] mem [100000];
  logic clk = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    mem[0][63:0] <= 64'h0123456789ABCDEF;
    mem[1][127:64] <= 64'hFEDCBA9876543210;
  end
  initial begin
    #12;
    $display("R| t %0d m0=%h m1=%h", $time, mem[0], mem[1]);
    #5 $finish;
  end
endmodule
"#;
    assert_eq!(
        run("edge", src),
        vec!["t 12 m0=xxxxxxxxxxxxxxxx0123456789abcdef m1=fedcba9876543210xxxxxxxxxxxxxxxx"]
    );
}