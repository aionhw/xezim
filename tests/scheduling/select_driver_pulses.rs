//! §10.3.3: select drivers of one net whose pulses are shorter than their
//! delays. Each new value deschedules the driver's pending update, so the
//! filtered bits never take a value while the clock runs, and the net keeps
//! an update pending the whole time. The descheduled updates must not pile
//! up in the delayed-update queue: every scan for one of the net's updates
//! visited all of them, so the cost of a clock edge grew with the run.

use std::path::PathBuf;
use std::process::Command;

fn xezim_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_xezim"))
}

fn metric(output: &str, key: &str) -> u64 {
    let start = output
        .find(key)
        .unwrap_or_else(|| panic!("missing metric {key:?} in:\n{output}"))
        + key.len();
    output[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .unwrap_or_else(|_| panic!("invalid metric {key:?} in:\n{output}"))
}

#[test]
fn descheduled_select_updates_do_not_pile_up() {
    let dir =
        std::env::temp_dir().join(format!("xezim_select_driver_pulses_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp directory");
    let source = dir.join("select_driver_pulses.sv");
    // 4000 clock edges. Bits 0 and 1 filter every pulse; bit 2 passes them.
    std::fs::write(
        &source,
        r#"`timescale 1ns/1ns
module top;
  reg clk = 0;
  reg run = 1;
  wire [2:0] o;
  assign #6 o[0] = clk;
  assign #7 o[1] = clk;
  assign #2 o[2] = clk;
  always #5 if (run) clk = ~clk;
  integer rises = 0;
  always @(posedge o[2]) rises = rises + 1;
  initial begin
    #20003 $display("fast unknown=%0d o2=%b rises=%0d", $isunknown(o[1:0]), o[2], rises);
    run = 0;
    #20 $display("held o=%b", o);
    $finish;
  end
endmodule
"#,
    )
    .expect("write test source");
    let result = Command::new(xezim_bin())
        // `--profile`: the `[PROF] delayed_queue_visits` counter read below.
        .args(["--simulate", "--profile", "--no-cache", "-s", "top"])
        .arg(&source)
        .output()
        .expect("run xezim");
    let output = format!(
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(result.status.success(), "xezim failed:\n{output}");
    assert!(
        output.contains("fast unknown=1 o2=0 rises=2000"),
        "wrong values while the clock runs:\n{output}"
    );
    assert!(
        output.contains("held o=000"),
        "wrong values once the clock stops:\n{output}"
    );
    // With the descheduled updates dropped, the scans visit about 550
    // thousand entries in all; with every one kept, about 24 million.
    let visits = metric(&output, "delayed_queue_visits=");
    assert!(
        visits < 4000 * 400,
        "{visits} delayed-queue entries visited for 4000 clock edges:\n{output}"
    );
}
