//! §9.3.1, §21.2.1: a process state machine whose `$display` reads a block
//! local runs each statement once per pass. The two-state executor handed
//! such a segment back to the VM at the report, and the VM ran the segment
//! again from its resume point; the blocking store ahead of the report was
//! not undone, so `g` advanced twice per pass.
use std::process::Command;

const SRC: &str = r#"`timescale 1ns/1ns
module top;
  int unsigned g;
  initial begin
    int r;
    g = 1;
    repeat (3) begin
      #1;
      g = g * 32'd1664525 + 32'd1013904223;
      r = int'(g[7:0]);
      $display("T|r=%0d g=%0d", r, g);
    end
  end
endmodule
"#;

#[test]
fn a_report_reading_a_local_does_not_rerun_the_segment() {
    let dir = std::env::temp_dir().join(format!("xezim_fsm_report_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, SRC).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "top",
            path.to_str().unwrap(),
            "--no-cache",
        ])
        .env("XEZIM_PROC_FSM", "1")
        .env("XEZIM_PROC_LOOP_STATS", "1")
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    assert!(
        text.lines().any(|l| l.starts_with("[PROC-FSM] registered")),
        "the process was not compiled:\n{text}"
    );
    let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
    assert_eq!(
        lines,
        [
            "T|r=108 g=1015568748",
            "T|r=219 g=1586005467",
            "T|r=126 g=2165703038",
        ],
        "{text}"
    );
}
