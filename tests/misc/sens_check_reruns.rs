//! `XEZIM_SENS_CHECK` (§4.5, §9.2.2.2): with the check on, a settle runs
//! again every dependent a change mask skipped and fails on a stale value.
//! Pins that the check runs (a skipped reader is run again), finds nothing
//! stale on a correct design, leaves the results alone, writes its summary
//! to the named log, and stays silent while it is off. The stimulus comes
//! from a clocked block, so the logic settles outside any process, where
//! the masks apply.

use std::process::Command;

const SRC: &str = r#"module tb;
  reg clk = 0;
  reg [7:0] lo_b = 0, hi_b = 0;
  integer i = 0;
  always @(posedge clk) begin
    i <= i + 1;
    if (i % 4 == 3) hi_b <= hi_b + 8'd37; else lo_b <= lo_b + 8'd1;
  end
  wire [15:0] bus;
  assign bus = {hi_b, lo_b};
  logic y_lo, y_hi;
  logic [3:0] y_mid;
  always_comb y_lo = bus[0];
  always_comb y_hi = bus[15];
  always_comb y_mid = bus[11:8];
  always @(negedge clk) begin
    if (y_lo !== bus[0] || y_hi !== bus[15] || y_mid !== bus[11:8])
      $display("MISMATCH %0t", $time);
    $display("R %0t %b %b %h", $time, y_lo, y_hi, y_mid);
  end
  initial begin
    repeat (80) #5 clk = ~clk;
    $finish;
  end
endmodule
"#;

fn run(tag: &str, check: Option<&str>) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_sens_check_{}_{}", std::process::id(), tag));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tb.sv");
    std::fs::write(&path, SRC).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args([
        "--simulate",
        "--sv",
        "-s",
        "tb",
        path.to_str().unwrap(),
        "--no-cache",
    ]);
    cmd.env_remove("XEZIM_BIT_SENS");
    let log = dir.join("check.log");
    match check {
        Some("log") => {
            cmd.env("XEZIM_SENS_CHECK", log.to_str().unwrap());
        }
        Some(v) => {
            cmd.env("XEZIM_SENS_CHECK", v);
        }
        None => {
            cmd.env_remove("XEZIM_SENS_CHECK");
        }
    }
    let out = cmd.output().expect("run xezim");
    assert!(out.status.success(), "xezim failed: {:?}", out);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    if let Ok(logged) = std::fs::read_to_string(&log) {
        text.push_str("\nLOG:\n");
        text.push_str(&logged);
    }
    let _ = std::fs::remove_dir_all(&dir);
    text
}

fn results(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| l.starts_with("R ") || l.starts_with("MISMATCH"))
        .collect()
}

fn summary(text: &str) -> &str {
    text.lines()
        .find(|l| l.starts_with("[SENS-CHECK]") && l.contains("run again"))
        .unwrap_or_else(|| panic!("no summary line:\n{text}"))
}

#[test]
fn sens_check_reruns_skipped_readers_and_finds_nothing_stale() {
    let on = run("on", Some("1"));
    let off = run("off", None);
    let line = summary(&on);
    let reruns: u64 = line
        .split_whitespace()
        .nth(1)
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("bad summary line: {line}"));
    assert!(reruns > 0, "nothing was run again: {line}");
    assert!(line.ends_with(", 0 stale"), "stale values reported:\n{on}");
    assert!(
        !off.contains("[SENS-CHECK]"),
        "check output while off:\n{off}"
    );
    assert_eq!(results(&on).len(), 39, "{on}");
    assert_eq!(results(&on), results(&off));
    // Computed by hand from the stimulus: bus[15] and bus[11:8] follow
    // hi_b, bus[0] follows lo_b.
    for want in [
        "R 10 1 0 0",
        "R 160 0 1 4",
        "R 170 1 1 4",
        "R 200 1 1 9",
        "R 390 0 0 d",
    ] {
        assert!(results(&on).contains(&want), "missing {want}:\n{on}");
    }
}

#[test]
fn sens_check_writes_its_summary_to_the_named_log() {
    let text = run("log", Some("log"));
    let (out, log) = text.split_once("\nLOG:\n").expect("no log file written");
    assert!(!out.contains("[SENS-CHECK]"), "summary on stderr:\n{text}");
    assert!(summary(log).ends_with(", 0 stale"), "{log}");
    assert_eq!(results(out).len(), 39, "{out}");
}
