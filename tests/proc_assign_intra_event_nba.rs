//! §9.4.5 / §10.4.2 (#1872 P1 item 9): an intra-assignment EVENT control on
//! a nonblocking assignment (`lhs <= [repeat(n)] @(edge sig) rhs`) is
//! canonicalized to `$__xz_intra_ev` and implemented by spawning a deferred
//! one-shot child process that waits the events then posts a plain NBA.
//!
//! Two divergence fixes:
//!   1. The child was spawned WITHOUT the parent's `this`/class/automatic
//!      context, so a deferred `this.x <= @(posedge clk) 77` inside a class
//!      method later lost its instance handle and the write was silently
//!      dropped (`cx=0` instead of `77`). The child now inherits a snapshot
//!      of the parent process context (mirroring a fork child) plus the
//!      process-scope hint.
//!   2. `repeat(<=0) @(event) rhs` was built with ZERO event waits and the
//!      deferred child's NBA posted too late, so `b <= repeat(0) @(posedge
//!      clk) 1; b <= 2;` reversed FIFO order (`b=1` instead of `2`). Per the
//!      reference simulator ("as if there is no repeat construct"),
//!      `repeat(<=0)` assigns IMMEDIATELY and stays in FIFO order with later
//!      NBAs, so the trailing `b <= 2` commits after it and `b` ends up `2`.
//!
//! Expected lines validated byte-for-byte against the reference simulator.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "xezim_intra_ev_nba_{}_{}",
        tag,
        std::process::id()
    ));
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
fn repeat_zero_assigns_immediately_and_fifo() {
    // `b <= repeat(0) @(posedge clk) 1; b <= 2;` — repeat(0) assigns
    // immediately, in FIFO order with the trailing `b <= 2`, so the later
    // `b <= 2` wins at t1 and stays after two posedges.
    let src = r#"
module top;
  logic [3:0] b = 0;
  logic clk = 0;
  always #5 clk = ~clk;
  initial begin
    b <= repeat(0) @(posedge clk) 1;
    b <= 2;
    #1 $display("R| t1 b=%0d", b);
    repeat(2) @(posedge clk);
    #1 $display("R| t3 b=%0d", b);
    #1 $finish;
  end
endmodule
"#;
    assert_eq!(run("repeat0", src), vec!["t1 b=2", "t3 b=2"]);
}

#[test]
fn repeat_zero_alone_assigns_immediately() {
    // `b <= repeat(0) @(posedge clk) 7;` with nothing after it assigns 7 at
    // once ("as if no repeat construct"), not deferred to an edge.
    let src = r#"
module top;
  logic [3:0] b = 0;
  logic clk = 0;
  always #5 clk = ~clk;
  initial begin
    b <= repeat(0) @(posedge clk) 7;
    #1 $display("R| t1 b=%0d", b);
    @(posedge clk);
    #1 $display("R| t2 b=%0d", b);
    #1 $finish;
  end
endmodule
"#;
    assert_eq!(run("repeat0alone", src), vec!["t1 b=7", "t2 b=7"]);
}

#[test]
fn deferred_class_member_keeps_instance_context() {
    // A class method defers `this.x <= @(posedge clk) 77`; the deferred child
    // must keep the parent's `this` handle or the write is dropped.
    let src = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  class C;
    int x = 0;
    task run;
      @(posedge clk);
      this.x <= @(posedge clk) 77;
    endtask
  endclass
  C c;
  initial begin
    c = new();
    c.run();
    #1 $display("R| t1 cx=%0d", c.x);
    @(negedge clk);
    @(negedge clk);
    #1 $display("R| t2 cx=%0d", c.x);
    #1 $finish;
  end
endmodule
"#;
    assert_eq!(run("cls", src), vec!["t1 cx=0", "t2 cx=77"]);
}

#[test]
fn repeat_n_waits_n_edges_and_keeps_context() {
    // `repeat(3)` must wait 3 posedges; the trailing `b <= 2` wins at t1.
    let src = r#"
module top;
  logic [3:0] b = 0;
  logic clk = 0;
  integer cnt = 3;
  always #5 clk = ~clk;
  initial begin
    b <= repeat(cnt) @(posedge clk) 9;
    b <= 2;
    #1 $display("R| t1 b=%0d", b);
    repeat(cnt) @(posedge clk);
    #1 $display("R| t2 b=%0d", b);
    #1 $finish;
  end
endmodule
"#;
    assert_eq!(run("repn", src), vec!["t1 b=2", "t2 b=9"]);
}