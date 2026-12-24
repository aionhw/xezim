//! IEEE 1800-2023 §4.4.2, §4.5, §9.4.1: a process FSM the timing wheel
//! wakes at the top level resumes on a lean path, and a slot whose Active
//! work is only such a resume or a clock generator toggle, and wakes
//! nothing, ends without the slot's other stages. Neither may change what
//! any process observes.
//!
//! Each design runs with the lean paths on and with `XEZIM_LEAN_RESUME=0`,
//! and both must print the pinned lines, which are the unmodified
//! scheduler's output.

use std::process::Command;

fn run(src: &str, env: &[(&str, &str)]) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_lean_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("design.sv");
    std::fs::write(&path, src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", "top", "--no-cache"])
        .arg(&path);
    for v in [
        "XEZIM_JIT",
        "XEZIM_AOT",
        "XEZIM_TWO_STATE",
        "XEZIM_PROC_FSM",
        "XEZIM_PROC_FSM_TS",
        "XEZIM_LEAN_RESUME",
        "XEZIM_PROFILE_TIMING",
    ] {
        cmd.env_remove(v);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

fn checks(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("CHECK ")).collect()
}

/// The lean run, the general run and the pinned lines must agree.
fn pinned(src: &str, expected: &[&str]) {
    let lean = run(src, &[]);
    let general = run(src, &[("XEZIM_LEAN_RESUME", "0")]);
    assert_eq!(checks(&lean), expected, "lean paths\n{lean}");
    assert_eq!(checks(&general), expected, "general path\n{general}");
}

/// §4.4.2, §4.5, §9.4.1: delay loops due at the same times run in queue
/// order; a clock process and a data process due together leave the edge's
/// flops and an initial `@(posedge clk)` waiter reading the data written in
/// the Active region and the pre-NBA flop values, still pre-NBA after `#0`
/// (Inactive before NBA); a `#0` between two writes shows both to an `@(w)`
/// reader; a delay loop alone in its slots ends them early.
#[test]
fn same_time_races_edges_nba_and_zero_delay() {
    let src = r#"
`timescale 1ns/1ns
module top;
  logic clk = 0;
  logic [7:0] a = 0, b = 0, d = 0, q = 0, q2 = 0, w = 0;
  logic [7:0] lone = 0;
  // Two delay loops due at the same times: FIFO order decides who sees whom.
  always begin
    #2 a = a + 8'd1;
    #3 a = a + 8'd2;
  end
  always begin
    #2 b = a;
    #3 b = a + 8'd100;
  end
  // A clock process and a data process due together: whichever runs first,
  // the flop samples the data after the Active region drains (§4.4.2), and
  // its NBA commits only after every waiter of the edge ran (§4.5).
  always begin
    #5 clk = 1'b1;
    #5 clk = 1'b0;
  end
  always begin
    #5 d = d + 8'd7;
    #5 d = d + 8'd1;
  end
  always @(posedge clk) q <= d;
  always @(posedge clk) q2 <= q;
  // A third waiter on the same edge, in an initial: it reads the pre-NBA q.
  initial begin
    repeat (3) begin
      @(posedge clk);
      $display("CHECK t=%0t waiter q=%0d q2=%0d d=%0d", $time, q, q2, d);
      #0 $display("CHECK t=%0t after#0 q=%0d q2=%0d", $time, q, q2);
    end
  end
  // A delay loop alone in most of its slots, writing what nothing reads.
  always begin
    #3 lone = lone + 8'd1;
    #8 lone = lone + 8'd2;
  end
  // A delay loop with #0 between two writes, and a reader of both phases.
  always begin
    #4 w = 8'd1;
    #0 w = 8'd2;
    #6 w = 8'd0;
  end
  always @(w) $display("CHECK t=%0t w=%0d a=%0d b=%0d", $time, w, a, b);
  initial begin
    #31;
    $display("CHECK end a=%0d b=%0d d=%0d q=%0d q2=%0d w=%0d lone=%0d", a, b, d, q, q2, w, lone);
    $finish;
  end
endmodule
"#;
    pinned(
        src,
        &[
            "CHECK t=4 w=1 a=1 b=1",
            "CHECK t=4 w=2 a=1 b=1",
            "CHECK t=5 waiter q=0 q2=0 d=7",
            "CHECK t=5 after#0 q=0 q2=0",
            "CHECK t=10 w=0 a=6 b=106",
            "CHECK t=14 w=1 a=7 b=7",
            "CHECK t=14 w=2 a=7 b=7",
            "CHECK t=15 waiter q=7 q2=0 d=15",
            "CHECK t=15 after#0 q=7 q2=0",
            "CHECK t=20 w=0 a=12 b=112",
            "CHECK t=24 w=1 a=13 b=13",
            "CHECK t=24 w=2 a=13 b=13",
            "CHECK t=25 waiter q=15 q2=7 d=23",
            "CHECK t=25 after#0 q=15 q2=7",
            "CHECK t=30 w=0 a=18 b=118",
            "CHECK end a=18 b=118 d=24 q=23 q2=15 w=0 lone=7",
        ],
    );
}

/// §9.4.1, §9.4.2: a delay resume that runs into an event control, one
/// whose two-state segment reads x (the VM re-runs it), an `initial` body
/// that ends, and a body with a statement fallback (`$display`).
#[test]
fn delay_resume_into_event_wait_bail_and_fallback() {
    let src = r#"
`timescale 1ns/1ns
module top;
  logic clk = 0;
  logic [7:0] v = 0, u = 0, m = 0, k;
  logic [3:0] xv = 4'bx;
  integer n = 0;
  // Delay then edge wait in one body: the delay resume runs to an event
  // control.
  always begin
    #3 clk = 1'b1;
    #2 clk = 1'b0;
  end
  always begin
    #1 v = v + 8'd1;
    @(posedge clk) v = v + 8'd10;
  end
  // A body that reads an x value: its two-state segment hands over to the VM.
  always begin
    #4 u = u + {4'd0, xv};
    #4 xv = 4'd3;
  end
  // A body that completes without a wait on some passes.
  initial begin
    #2 m = 8'd5;
    #2 m = m + 8'd1;
  end
  always begin
    #6 n = n + 1;
    if (n == 2) $display("CHECK t=%0t n=%0d from a statement fallback", $time, n);
  end
  assign k = v + m;
  always @(k or u) $display("CHECK t=%0t k=%0d u=%0d v=%0d", $time, k, u, v);
  initial begin
    #20;
    $display("CHECK end v=%0d u=%0d m=%0d n=%0d", v, u, m, n);
    $finish;
  end
endmodule
"#;
    pinned(
        src,
        &[
            "CHECK t=0 k=0 u=0 v=0",
            "CHECK t=1 k=1 u=0 v=1",
            "CHECK t=2 k=6 u=0 v=1",
            "CHECK t=3 k=16 u=0 v=11",
            "CHECK t=4 k=18 u=x v=12",
            "CHECK t=8 k=28 u=x v=22",
            "CHECK t=9 k=29 u=x v=23",
            "CHECK t=12 n=2 from a statement fallback",
            "CHECK t=13 k=39 u=x v=33",
            "CHECK t=14 k=40 u=x v=34",
            "CHECK t=18 k=50 u=x v=44",
            "CHECK t=19 k=51 u=x v=45",
            "CHECK end v=45 u=x m=6 n=3",
        ],
    );
}

/// §23.6, §21.2.1.7: two instances of a delay loop driving an
/// `always_comb` that prints `%m`; the settle a resume triggers runs under
/// the instance's scope.
#[test]
fn instance_scope_of_the_settle() {
    let src = r#"
`timescale 1ns/1ns
module stage #(parameter int K = 1) (output logic [7:0] y);
  logic [7:0] x = 0;
  logic [7:0] z;
  always begin
    #3 x = x + K[7:0];
    #2 x = x ^ 8'h5;
  end
  // A combinational reader: the process's write settles it under the
  // process's scope.
  always_comb begin
    z = x + 8'd1;
    if (z == 8'd4) $display("CHECK t=%0t %m z=%0d", $time, z);
  end
  assign y = z;
endmodule
module top;
  wire [7:0] y1, y2;
  stage #(1) u1 (.y(y1));
  stage #(3) u2 (.y(y2));
  always @(y1 or y2) $display("CHECK t=%0t y1=%0d y2=%0d", $time, y1, y2);
  initial begin
    #23;
    $finish;
  end
endmodule
"#;
    pinned(
        src,
        &[
            "CHECK t=0 y1=1 y2=1",
            "CHECK t=3 y1=2 y2=1",
            "CHECK t=3 top.u2 z=4",
            "CHECK t=3 y1=2 y2=4",
            "CHECK t=5 y1=5 y2=4",
            "CHECK t=5 y1=5 y2=7",
            "CHECK t=8 y1=6 y2=7",
            "CHECK t=8 y1=6 y2=10",
            "CHECK t=10 y1=1 y2=10",
            "CHECK t=10 y1=1 y2=13",
            "CHECK t=13 y1=2 y2=13",
            "CHECK t=13 y1=2 y2=16",
            "CHECK t=15 y1=5 y2=16",
            "CHECK t=15 y1=5 y2=11",
            "CHECK t=18 y1=6 y2=11",
            "CHECK t=18 y1=6 y2=14",
            "CHECK t=20 y1=1 y2=14",
            "CHECK t=20 y1=1 y2=9",
        ],
    );
}

/// §4.4.2, §9.4.2: two clock generators, due together at some times, one
/// driving a net with a negedge reader; a delay loop due with the clocks at
/// some times and alone at others; an initial `@(negedge clk)` waiter. A
/// slot whose only work is a toggle that wakes nothing ends early, and
/// every other slot runs as before.
#[test]
fn clock_generator_slots() {
    let src = r#"
`timescale 1ns/1ns
module top;
  bit clk = 0, clk2 = 0;
  logic [7:0] n = 0, m = 0, k = 0, p = 0;
  wire c3;
  // Two clock generators, due together at some times; one drives a net.
  always #5 clk = ~clk;
  always #3 clk2 = ~clk2;
  assign c3 = clk2;
  always @(posedge clk) n <= n + 8'd1;
  always @(negedge c3) m <= m + n;
  // A delay loop due with the clocks at some times and alone at others.
  always begin
    #7 k = k + 8'd1;
    #4 p = p + k;
  end
  initial begin
    @(negedge clk);
    $display("CHECK t=%0t negedge waiter n=%0d k=%0d", $time, n, k);
  end
  always @(n or m or k) $display("CHECK t=%0t n=%0d m=%0d k=%0d", $time, n, m, k);
  initial begin
    #47;
    $display("CHECK end n=%0d m=%0d k=%0d p=%0d clk=%0d clk2=%0d", n, m, k, p, clk, clk2);
    $finish;
  end
endmodule
"#;
    pinned(
        src,
        &[
            "CHECK t=5 n=1 m=0 k=0",
            "CHECK t=6 n=1 m=1 k=0",
            "CHECK t=7 n=1 m=1 k=1",
            "CHECK t=10 negedge waiter n=1 k=1",
            "CHECK t=12 n=1 m=2 k=1",
            "CHECK t=15 n=2 m=2 k=1",
            "CHECK t=18 n=2 m=2 k=2",
            "CHECK t=18 n=2 m=4 k=2",
            "CHECK t=24 n=2 m=6 k=2",
            "CHECK t=25 n=3 m=6 k=2",
            "CHECK t=29 n=3 m=6 k=3",
            "CHECK t=30 n=3 m=9 k=3",
            "CHECK t=35 n=4 m=9 k=3",
            "CHECK t=36 n=4 m=13 k=3",
            "CHECK t=40 n=4 m=13 k=4",
            "CHECK t=42 n=4 m=17 k=4",
            "CHECK t=45 n=5 m=17 k=4",
            "CHECK end n=5 m=17 k=4 p=10 clk=1 clk2=1",
        ],
    );
}
