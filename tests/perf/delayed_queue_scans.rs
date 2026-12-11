//! §10.3.3 inertial delay: many delayed continuous assignments pending at
//! once. Scheduling an update cancels the net's pending one, every delta
//! asks whether an update is due, and every time advance asks for the next
//! due time. The `delayed_queue_visits` profile counter counts the pending
//! updates those questions examine; the ceiling keeps each from scanning
//! every pending update of the design again. The design checks itself: every
//! delayed net settles to its driver's final value of the cycle.
use std::process::Command;

const DESIGN: &str = r#"
`timescale 1ns / 1ps
module top;
  localparam int N = 256;
  logic [N-1:0] a = '0;
  wire [N-1:0] y;
  for (genvar i = 0; i < N; i++) begin : g
    wire w;
    assign #(1 + i % 7) w = a[i];
    assign y[i] = w;
  end
  int errors = 0;
  initial begin
    for (int c = 0; c < 200; c++) begin
      for (int k = 0; k < N / 32; k++) a[k*32 +: 32] = $urandom;
      #2;
      for (int k = 0; k < N / 32; k++) a[k*32 +: 32] = $urandom;
      #10;
      if (y !== a) errors++;
    end
    $display("T|errors=%0d", errors);
    $finish;
  end
endmodule
"#;

fn run() -> (Vec<String>, u64) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_delayed_queue_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    std::fs::write(dir.join("design.sv"), DESIGN).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "top", "--no-cache"])
        .arg(dir.join("design.sv"))
        .env("XEZIM_PROFILE_TIMING", "1")
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    let lines = text
        .lines()
        .filter(|l| l.starts_with("T|"))
        .map(str::to_string)
        .collect();
    let visits = text
        .lines()
        .filter(|l| l.starts_with("[PROF]"))
        .flat_map(str::split_whitespace)
        .find_map(|w| w.strip_prefix("delayed_queue_visits=")?.parse().ok())
        .unwrap_or_else(|| panic!("missing delayed_queue_visits:\n{text}"));
    (lines, visits)
}

#[test]
fn pending_delayed_updates_are_not_rescanned_per_operation() {
    let (lines, visits) = run();
    assert_eq!(lines, ["T|errors=0"]);
    eprintln!("delayed_queue_visits={visits}");
    assert!(
        visits <= CEILING,
        "delayed_queue_visits={visits} exceeds {CEILING}: a delayed-update operation scans the whole queue again"
    );
}

const CEILING: u64 = 2_000_000;
