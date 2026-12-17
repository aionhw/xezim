//! §4.6 / §10.4.2 (IEEE 1800-2017): nonblocking updates to one variable
//! commit in the order the scheduling statements executed. A partial NBA
//! (bit/range select) and a whole NBA to the SAME signal mature in separate
//! queues (`delayed_nba` / `delayed_nba_queue` for future-time, `nba_fast` /
//! `nba_queue` for the current slot), so the NBA region must restore the
//! schedule order when both surface in the same pass (#1872 P1 item 6).
//!
//! * a whole NBA scheduled AFTER a partial NBA wins (whole later);
//! * a partial NBA scheduled AFTER a whole NBA wins for its bit;
//! * a future-time (delayed) partial and a future-time whole maturing the
//!   same instant commit in schedule order;
//! * a matured delayed partial scheduled in an earlier slot precedes this
//!   slot's freshly-scheduled whole.
//!
//! Expected lines validated byte-for-byte against the reference simulator.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_nba_fifo_{}_{}", tag, std::process::id()));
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
fn future_partial_then_whole_in_order() {
    // a[0] <= #8 1 (scheduled t=8, due t=16) then a <= #4 0 (scheduled t=12,
    // due t=16): both mature at t=16 and the later-scheduled whole wins -> a=0.
    let src = r#"
module top;
  logic [3:0] a;
  initial begin
    #8 a[0] <= #8 1'b1;
    #4 a    <= #4 4'h0;
    #16 $display("R| a=%h", a);
    #1 $finish;
  end
endmodule
"#;
    assert_eq!(run("fifo1", src), vec!["a=0"]);
}

#[test]
fn whole_then_partial_in_order() {
    // a[0] <= #4 1 then a <= #4 0: the whole (scheduled first) applies, then
    // the partial merges its bit -> a=1.
    let src = r#"
module top;
  logic [3:0] a;
  initial begin
    a    <= #4 4'h0;
    a[0] <= #4 1'b1;
    #16 $display("R| a=%h", a);
    #1 $finish;
  end
endmodule
"#;
    assert_eq!(run("fifo4", src), vec!["a=1"]);
}

#[test]
fn matured_delayed_partial_precedes_current_whole() {
    // b[0] <= #4 1 (scheduled t=0) and, later, #4 b <= 0 (scheduled t=4).
    // At t=4 the matured partial precedes the freshly-scheduled whole -> b=0.
    let src = r#"
module top;
  logic [3:0] b;
  initial begin
    b[0] <= #4 1'b1;
    #4 b    <= 4'h0;
    #8 $display("R| b=%h", b);
    #1 $finish;
  end
endmodule
"#;
    assert_eq!(run("fifo2", src), vec!["b=0"]);
}

#[test]
fn same_slot_partial_then_whole_in_order() {
    // e[0] <= 1 then e <= 0 in the same slot: the partial goes to the queue,
    // the whole queues behind it -> e=0.
    let src = r#"
module top;
  logic [3:0] e;
  initial begin
    e[0] <= 1'b1;
    e    <= 4'h0;
    #5 $display("R| e=%h", e);
    #1 $finish;
  end
endmodule
"#;
    assert_eq!(run("fifo5", src), vec!["e=0"]);
}