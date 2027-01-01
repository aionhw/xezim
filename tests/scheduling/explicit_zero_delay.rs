//! §4.4.2.2, §4.9.1, §10.3.3: with `--late-zero-delays` or
//! `XEZIM_LATE_ZERO_DELAYS=1`, a continuous assignment whose delay is zero
//! — `#(0, 0)`, or a run-time delay that is 0 when the right-hand side
//! changes — updates its target late in the Active region: after the Active
//! work already queued at that time (the processes the source's edge woke),
//! and before `#0` continuations and nonblocking assignments. Each
//! zero-delay hop is a round of its own. The LRM leaves this order open
//! (§4.7: the events of the Active region run in any order), so it is
//! opt-in. Verilator 5.046 gives the same values except where noted. Icarus
//! 13.0 gives other values except where noted: which of these updates it
//! makes first depends on the order in which it wakes the blocks.
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

const FLAG: &str = "--late-zero-delays";

/// What `src` displays in a run with the late updates on.
pub fn lines(src: &str) -> Vec<String> {
    lines_with(src, &[FLAG], &[])
}

fn lines_with(src: &str, args: &[&str], envs: &[(&str, &str)]) -> Vec<String> {
    static RUNS: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_zero_delay_{}_{}",
        std::process::id(),
        RUNS.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.sv"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "--no-cache", "--max-time", "1000", "-s", "top"])
        .args(args)
        .arg("t.sv")
        .envs(envs.iter().copied())
        .current_dir(&dir)
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{text}\n{err}\n{src}");
    // The banner and the last line are the run's own.
    text.lines()
        .filter(|l| !["=== ", "git ", "Simulation finished"].iter().any(|p| l.starts_with(p)))
        .map(str::to_string)
        .collect()
}

/// The switch and its environment variable give the same order. Without
/// either, a zero-delay copy of a clock moves with the clock, constant or
/// run-time delay alike, and a flop on it samples before the flops on the
/// clock itself have written.
#[test]
fn the_late_order_is_opt_in() {
    let src = r#"
module top;
  logic clk = 0, d = 0, s = 0, q = 0;
  wire c;
  assign #(0, 0) c = clk;
  always @(posedge c) q <= s;
  always @(posedge clk) s = d;
  initial begin
    for (int i = 1; i < 4; i++) begin
      d = i[0]; #1 clk = 1; #1 clk = 0;
      $display("d=%b s=%b q=%b", d, s, q);
    end
    $finish;
  end
endmodule
"#;
    let late = ["d=1 s=1 q=1", "d=0 s=0 q=0", "d=1 s=1 q=1"];
    assert_eq!(lines(src), late);
    assert_eq!(lines_with(src, &[], &[("XEZIM_LATE_ZERO_DELAYS", "1")]), late);
    let at_once = lines_with(src, &[], &[]);
    assert_eq!(at_once, ["d=1 s=1 q=0", "d=0 s=0 q=1", "d=1 s=1 q=0"]);
    assert_eq!(lines_with(&src.replace("#(0, 0)", ""), &[FLAG], &[]), at_once);
}

/// Annex E.7: `` `delay_mode_zero `` drops the delays of the modules after it,
/// as `+delay_mode_zero` does for the whole design. An explicit zero delay is
/// one of them, so a copy of a clock moves with the clock again: also a
/// primitive's in the top module, which kept its late update.
#[test]
fn zero_delay_mode_drops_an_explicit_zero_delay() {
    let src = |directive: &str, copy: &str| {
        format!(
            r#"
{directive}
module dcell(input a, output y);
  buf #(0, 0) (y, a);
endmodule
module top;
  logic clk = 0, d = 0, s = 0, q = 0;
  wire c, z;
  wire [1:0] v;
  {copy}
  always @(posedge c) q <= s;
  always @(posedge clk) s = d;
  initial begin
    for (int i = 1; i < 4; i++) begin
      d = i[0]; #1 clk = 1; #1 clk = 0;
      $display("d=%b s=%b q=%b", d, s, q);
    end
    $finish;
  end
endmodule
"#
        )
    };
    let late = ["d=1 s=1 q=1", "d=0 s=0 q=0", "d=1 s=1 q=1"];
    let at_once = ["d=1 s=1 q=0", "d=0 s=0 q=1", "d=1 s=1 q=0"];
    for copy in [
        "buf #(0, 0) (c, clk);",
        "bufif1 #(0, 0) (c, clk, 1'b1);",
        "buf #(0, 0) (v[0], clk); assign c = v[0];",
        // A disabled driver supplies Z. A buf with a floating input
        // would supply X (§28.5), masking the clock under test.
        "buf #(0, 0) (c, clk); bufif1 #(0, 0) (c, clk, 1'b0);",
        "assign #(0, 0) c = clk;",
        "dcell u(clk, c);",
    ] {
        assert_eq!(lines(&src("", copy)), late, "{copy}");
        assert_eq!(lines(&src("`delay_mode_unit", copy)), late, "{copy}");
        assert_eq!(lines(&src("`delay_mode_zero", copy)), at_once, "{copy}");
        let plus = lines_with(&src("", copy), &[FLAG, "+delay_mode_zero"], &[]);
        assert_eq!(plus, at_once, "{copy}");
    }
}

/// A flop clocked by a zero-delay copy of a clock samples what the flops on
/// the clock itself wrote at the same edge, blocking or nonblocking.
#[test]
fn a_zero_delay_clock_copy_samples_after_the_source_edge() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module top;
  logic clk = 0, d = 0; reg s, q0, q1, q2, n0;
  int di = 0; real dr = 0.0;
  wire c0, c1, c2;
  assign #(0, 0) c0 = clk;
  assign #(di) c1 = clk;
  assign #(dr) c2 = clk;
  always @(posedge clk) s = d;
  always @(posedge c0) q0 = s;
  always @(posedge c1) q1 = s;
  always @(posedge c2) q2 = s;
  always @(posedge c2) n0 <= s;
  always #5 clk = ~clk;
  initial begin
    for (int i = 0; i < 4; i++) begin
      d = i[0]; #7 $display("%0d d=%b %b%b%b%b", i, d, q0, q1, q2, n0); #3;
    end
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        ["0 d=0 0000", "1 d=1 1111", "2 d=0 0000", "3 d=1 1111"]
    );
}

/// Each hop of a zero-delay chain is a round of its own, so a process woken
/// by one hop reads the next hop's old value. (Verilator 5.046 lands the
/// last hop a time step later: `end 110`.)
#[test]
fn each_zero_delay_hop_is_a_round_of_its_own() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module top;
  logic a = 0; wire b, c; int z = 0;
  assign #(0, 0) b = a;
  assign #(0, 0) c = b;
  logic e = 0; wire f, g;
  assign #(z) f = e;
  assign #(z) g = f;
  always @(posedge a) $display("a: %b%b", b, c);
  always @(posedge b) $display("b: %b%b", a, c);
  always @(posedge c) $display("c: %b%b", a, b);
  always @(posedge e) $display("e: %b%b", f, g);
  always @(posedge f) $display("f: %b%b", e, g);
  always @(posedge g) $display("g: %b%b", e, f);
  initial begin
    #1 a = 1; #1 $display("end %b%b%b", a, b, c);
    #1 e = 1; #1 $display("end %b%b%b", e, f, g);
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "a: 00", "b: 10", "c: 11", "end 111", "e: 00", "f: 10", "g: 11", "end 111"
        ]
    );
}

/// §10.3.3 inertial delay: a pulse that ends in the Active work before the
/// update's round cancels it.
#[test]
fn a_pulse_that_ends_before_the_round_cancels_its_update() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module top;
  logic a = 0, k = 0; wire y, z; int n = 0, m = 0; int dz = 0;
  assign #(0, 0) y = a;
  assign #(dz) z = k;
  always @(posedge y) n++;
  always @(posedge z) m++;
  always @(posedge a) a = 0;
  always @(posedge k) k = 0;
  initial begin #1 a = 1; #1 k = 1; #1 $display("n=%0d m=%0d y=%b z=%b", n, m, y, z); end
endmodule
"#,
    );
    assert_eq!(out, ["n=0 m=0 y=0 z=0"]);
}

/// `#(0, 5)`: a rise has a zero delay and commits late; a fall, from x at
/// time 0 too, takes 5. (Verilator 5.046 prints `0 y=0` first and applies
/// one delay to every transition.)
#[test]
fn a_zero_rise_delay_commits_late() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module top;
  logic a = 0; wire y;
  assign #(0, 5) y = a;
  always @(posedge a) $display("%0t a rises, y=%b", $time, y);
  always @(y) $display("%0t y=%b", $time, y);
  initial begin #10 a = 1; #10 a = 0; #10 $finish; end
endmodule
"#,
    );
    assert_eq!(out, ["5 y=0", "10 a rises, y=0", "10 y=1", "25 y=0"]);
}

/// Bit-select, part-select and concatenation targets commit late as a whole
/// net does.
#[test]
fn select_and_concatenation_targets_commit_late() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module top;
  logic clk = 0; wire [3:0] w; wire r, s; int dz = 0;
  assign #(0, 0) w[1] = clk;
  assign #(0, 0) w[3:2] = {clk, clk};
  assign #(dz) {r, s} = {clk, ~clk};
  always @(posedge clk) $display("%0t clk: w=%b r=%b s=%b", $time, w[3:1], r, s);
  initial begin
    #1 clk = 1; #1 $display("%0t w=%b r=%b s=%b", $time, w[3:1], r, s);
    clk = 0; #1 clk = 1; #1 $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "1 clk: w=000 r=0 s=1",
            "2 w=111 r=1 s=0",
            "3 clk: w=000 r=0 s=1"
        ]
    );
}

/// §10.3.3: a run-time delay is evaluated when the right-hand side changes:
/// 0 at first (a late update), 2 once the variable says so.
#[test]
fn a_run_time_delay_that_is_zero_now_and_nonzero_later() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module top;
  logic a = 0; real d = 0.0; wire y;
  assign #(d) y = a;
  always @(posedge a) $display("%0t a: y=%b", $time, y);
  always @(y) $display("%0t y=%b", $time, y);
  initial begin #1 a = 1; #1 d = 2.0; a = 0; #5 a = 1; #5 $finish; end
endmodule
"#,
    );
    assert_eq!(
        out,
        ["0 y=0", "1 a: y=0", "1 y=1", "4 y=0", "7 a: y=0", "9 y=1"]
    );
}

/// At time 0 too: an edge an `initial` block makes wakes its processes
/// before the zero-delay copy of it moves.
#[test]
fn a_zero_delay_update_at_time_zero_commits_late() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module top;
  logic a = 0; wire y, z; logic seen_y, seen_z; real dz = 0.0;
  assign #(0, 0) y = a;
  assign #(dz) z = a;
  initial a = 1;
  always @(posedge a) begin seen_y = (y === 1'b1); seen_z = (z === 1'b1); end
  initial #1 $display("seen=%b%b now=%b%b", seen_y, seen_z, y, z);
endmodule
"#,
    );
    assert_eq!(out, ["seen=00 now=11"]);
}

/// §4.5: the NBA region comes after the Active region, so flops clocked
/// one or two zero-delay hops after the clock sample the blocking writes of
/// the clock's edge but none of its nonblocking ones. (Verilator 5.046 lets
/// the second hop land after them: `p=4`.)
#[test]
fn zero_delay_hops_precede_the_nba_region() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module top;
  logic clk = 0; wire c, e; int dz = 0;
  logic [7:0] n = 0, b = 0, m = 0, p = 0, mb = 0, pb = 0;
  assign #(0, 0) c = clk;
  assign #(dz) e = c;
  always @(posedge c) begin m <= n; mb <= b; end
  always @(posedge e) begin p <= n; pb <= b; end
  always @(posedge clk) begin n <= n + 1; b = b + 1; end
  always #5 clk = ~clk;
  initial begin
    #42 $display("n=%0d m=%0d p=%0d b=%0d mb=%0d pb=%0d", n, m, p, b, mb, pb);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["n=4 m=3 p=3 b=4 mb=4 pb=4"]);
}

/// A process the source wakes runs before the hops, and the hops finish
/// before a `#0` continuation resumes. A source that a `#0` continuation
/// changes goes through the same steps before the next one. (Verilator 5.046
/// resumes the continuation before the hops: `after a: 00`.)
#[test]
fn zero_delay_hops_finish_before_a_zero_delay_continuation() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module top;
  logic a = 0, b = 0; wire y, z, u, v; int dz = 0;
  assign #(0, 0) y = a;
  assign #(0, 0) z = y;
  assign #(dz) u = b;
  assign #(dz) v = u;
  always @(posedge a) $display("a: %b%b", y, z);
  always @(posedge b) $display("b: %b%b", u, v);
  initial begin
    #1 a = 1;
    #0 $display("after a: %b%b", y, z);
    b = 1;
    #0 $display("after b: %b%b", u, v);
  end
endmodule
"#,
    );
    assert_eq!(out, ["a: 00", "after a: 11", "b: 00", "after b: 11"]);
}

/// §6.6.1, §10.3.3: of two drivers on one net, only one has a zero delay.
/// The net resolves its late value with the other driver's current one.
/// (Verilator 5.046 does not compile it: a tristate construct it does not
/// support.)
#[test]
fn two_drivers_on_a_net_one_of_them_with_a_zero_delay() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module top;
  logic en = 1, a = 0, b = 0; wire m;
  assign #(0, 0) m = en ? a : 1'bz;
  assign m = en ? 1'bz : b;
  always @(posedge a) $display("%0t a: m=%b", $time, m);
  initial begin
    #1 a = 1;
    #0 $display("%0t m=%b", $time, m);
    #1 en = 0;
    #0 $display("%0t m=%b", $time, m);
    #1 b = 1;
    #0 $display("%0t m=%b", $time, m);
    #1 en = 1; a = 0;
    #0 $display("%0t m=%b", $time, m);
    #1 a = 1;
    #0 $display("%0t m=%b", $time, m);
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "1 a: m=0", "1 m=1", "2 m=0", "3 m=1", "4 m=0", "5 a: m=0", "5 m=1"
        ]
    );
}

/// §10.6.2: a forced middle hop holds the rest of the chain while the hop
/// before it still commits late; released, it follows its driver again.
/// (Verilator 5.046 gives other values from the `#0` line on.)
#[test]
fn a_forced_middle_hop_of_a_zero_delay_chain() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module top;
  logic a = 0; wire h1, h2, h3;
  assign #(0, 0) h1 = a;
  assign #(0, 0) h2 = h1;
  assign #(0, 0) h3 = h2;
  always @(posedge a) $display("%0t a: %b%b%b", $time, h1, h2, h3);
  always @(posedge h1) $display("%0t h1: %b%b%b", $time, h1, h2, h3);
  initial begin
    #1 force h2 = 1'b0; a = 1;
    #1 $display("%0t forced %b%b%b", $time, h1, h2, h3);
    a = 0;
    #0 $display("%0t forced #0 %b%b%b", $time, h1, h2, h3);
    #1 release h2;
    #0 $display("%0t released %b%b%b", $time, h1, h2, h3);
    a = 1;
    #1 $display("%0t after %b%b%b", $time, h1, h2, h3);
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "1 a: 000",
            "1 h1: 100",
            "2 forced 100",
            "2 forced #0 000",
            "3 released 000",
            "3 a: 000",
            "3 h1: 100",
            "4 after 111"
        ]
    );
}

/// §9.4.3: a `wait` that a round makes true resumes before the next round,
/// though the next round makes it false again: at the module level, in a
/// task, a fork, an `always` block and a class method (on a virtual
/// interface), through a function call and on an event's triggered state,
/// as `@(y iff !z)` resumes. A `wait` that the last round makes true
/// resumes before a `#0` continuation. (Verilator 5.046 gives the same
/// lines, with `after #0` first. Icarus 13.0 resumes `wait (z)` first too.)
#[test]
fn a_wait_a_round_makes_true_resumes_before_the_next_round() {
    let out = lines(
        r#"
`timescale 1ns/1ns
interface ifc(input logic a);
  wire y, z;
  assign #(0, 0) y = a;
  assign #(0, 0) z = y;
endinterface
class watcher;
  virtual ifc v;
  function new(virtual ifc v); this.v = v; endfunction
  task run(); wait (v.y && !v.z); $display("class %0t %b%b", $time, v.y, v.z); endtask
endclass
module top;
  logic a = 0; wire y, z; event e;
  assign #(0, 0) y = a;
  assign #(0, 0) z = y;
  ifc i(a);
  function automatic bit apart(logic p, logic q); return p && !q; endfunction
  task automatic in_task(); wait (y && !z); $display("task %0t %b%b", $time, y, z); endtask
  always @(posedge y) -> e;
  always begin wait (y && !z); $display("always %0t %b%b", $time, y, z); wait (!y); end
  initial begin wait (y && !z); $display("module %0t %b%b", $time, y, z); end
  initial in_task();
  initial fork begin wait (y && !z); $display("fork %0t %b%b", $time, y, z); end join_none
  initial begin wait (apart(y, z)); $display("call %0t %b%b", $time, y, z); end
  initial begin wait (e.triggered && !z); $display("triggered %0t %b%b", $time, y, z); end
  initial begin @(y iff !z); $display("iff %0t %b%b", $time, y, z); end
  initial begin watcher w; w = new(i); w.run(); end
  initial begin #1 a = 1; #0 $display("after #0 %b%b", y, z); #1 $finish; end
endmodule
"#,
    );
    let (last, waits) = out.split_last().expect("no output");
    let mut waits = waits.to_vec();
    waits.sort();
    assert_eq!(
        waits,
        [
            "always 1 10",
            "call 1 10",
            "class 1 10",
            "fork 1 10",
            "iff 1 10",
            "module 1 10",
            "task 1 10",
            "triggered 1 10"
        ],
        "{out:?}"
    );
    assert_eq!(last, "after #0 11", "{out:?}");
    let out = lines(
        r#"
`timescale 1ns/1ns
module top;
  logic a = 0; wire y, z;
  assign #(0, 0) y = a;
  assign #(0, 0) z = y;
  initial begin wait (z); $display("wait %0t %b", $time, z); end
  initial begin #1 a = 1; #0 $display("after #0 %b", z); #1 $finish; end
endmodule
"#,
    );
    assert_eq!(out, ["wait 1 1", "after #0 1"]);
}

/// The forms that need the explicit zero delay kept apart from no delay:
/// `#0`, a parameter that is 0, a real local parameter 0.0, `wire #0`,
/// `buf #0`, `not #0` and an instance's real parameter 0.0. A flop clocked
/// by any of these copies of a clock samples what the clock's own flop
/// wrote at the same edge.
#[test]
fn explicit_zero_delay_forms_sample_after_the_source_edge() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module cp #(parameter real T = 1.0) (input clk, input d, output reg q);
  wire c; reg s;
  assign #(T) c = clk;
  always @(posedge clk) s = d;
  always @(posedge c) q = s;
endmodule
module top;
  logic clk = 0, d = 0; reg s, q0, q1, q2, q3, q4, q5; wire q6;
  parameter P = 0; localparam real R = 0.0;
  wire c0, c1, c2, c4, c5;
  assign #0 c0 = clk;
  assign #(P) c1 = clk;
  assign #(R) c2 = clk;
  wire #0 c3 = clk;
  buf #0 (c4, clk);
  not #0 (c5, ~clk);
  cp #(.T(0.0)) u (clk, d, q6);
  always @(posedge clk) s = d;
  always @(posedge c0) q0 = s;
  always @(posedge c1) q1 = s;
  always @(posedge c2) q2 = s;
  always @(posedge c3) q3 = s;
  always @(posedge c4) q4 = s;
  always @(posedge c5) q5 = s;
  always #5 clk = ~clk;
  initial begin
    for (int i = 0; i < 6; i++) begin
      d = i[0] ^ i[1]; #7 $display("%0d d=%b %b%b%b%b%b%b%b", i, d, q0, q1, q2, q3, q4, q5, q6); #3;
    end
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "0 d=0 0000000",
            "1 d=1 1111111",
            "2 d=1 1111111",
            "3 d=0 0000000",
            "4 d=0 0000000",
            "5 d=1 1111111"
        ]
    );
}

/// A chain of `assign #0`, `assign #0` and `wire #0`: each hop is a round of
/// its own, and a `#0` continuation resumes after the last. A `buf #0` whose
/// input pulses within the Active work does not move. (Verilator 5.046
/// resumes the `#0` continuation before the first hop, `after #0: 000`, and
/// moves `d` after the last line.)
#[test]
fn explicit_zero_delay_chains_and_pulses() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module top;
  logic a = 0; wire b, c;
  assign #0 b = a;
  assign #0 c = b;
  wire #0 d = c;
  logic k = 0; wire y; int n = 0;
  buf #0 (y, k);
  always @(posedge y) n++;
  always @(posedge k) k = 0;
  always @(posedge a) $display("a: %b%b%b", b, c, d);
  always @(posedge b) $display("b: %b%b%b", a, c, d);
  always @(posedge c) $display("c: %b%b%b", a, b, d);
  always @(posedge d) $display("d: %b%b%b", a, b, c);
  initial begin
    #1 a = 1;
    #0 $display("after #0: %b%b%b", b, c, d);
    #1 k = 1; #1 $display("n=%0d y=%b", n, y);
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "a: 000",
            "b: 100",
            "c: 110",
            "d: 111",
            "after #0: 111",
            "n=0 y=0"
        ]
    );
}

/// §28.4, §28.7: a tristate primitive with a zero delay, on a net with
/// other drivers, drives `L` or `H` while its control is unknown, as with
/// no delay: the net's other bits keep their values. (Icarus 13.0 gives the
/// same values. Verilator 5.046 does not compile it: a tristate construct it
/// does not support.)
#[test]
fn zero_delay_tristate_primitives_with_an_unknown_control() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module top;
  logic c = 0, d = 1;
  wire [3:0] u, w; wire a; wire [1:0] o; wire [5:0] v;
  bufif1 #0 (u[1], d, c); assign #0 u[3] = d; bufif1 #0 (u[1], 1'b0, 1'b0);
  bufif1 #0 (w[1], d, c); bufif0 #0 (w[1], d, c); assign #0 w[3] = d;
  pullup (a); bufif1 #0 (a, d, c);
  nmos #0 (o[0], d, c); assign #0 o[0] = 1'bz; assign #0 o[1] = d;
  and #0 (v[0], c, d); bufif1 #0 (v[2], c, d); bufif1 #0 (v[2], d, c);
  task show; $display("T %b %b %b %b %b", u, w, a, o, v); endtask
  initial begin
    #1 show; c = 1; #1 show; c = 1'bx; #1 show; d = 0; #1 show; d = 1'bz; #1 show; c = 0; d = 1; #1 show;
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "T 1zzz 1z1z 1 1z zzz0z0",
            "T 1z1z 1z1z 1 11 zzz1z1",
            "T 1zxz 1zxz 1 1x zzzxzx",
            "T 0zxz 0zxz x 0x zzzxz0",
            "T zzxz zzxz x zz zzzxzx",
            "T 1zzz 1z1z 1 1z zzz0z0",
        ]
    );
}

/// §10.3.3: such a primitive's update is still late. Its net changes after
/// a net that copies the control with no delay has woken its process, and
/// once for each change, the value and the control together. (Verilator
/// 5.046 does not compile it. On Icarus 13.0 the net changes before the
/// copy's process runs.)
#[test]
fn zero_delay_tristate_primitives_update_late() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module top;
  logic c = 0, d = 1;
  wire [3:0] u; wire a, k;
  bufif1 #0 (u[1], d, c); assign #0 u[3] = d; bufif1 #0 (u[1], 1'b0, 1'b0);
  pullup (a); bufif1 #0 (a, d, c);
  assign k = c;
  always @(k) if ($time > 0) $display("T k %b %b c=%b", u, a, c);
  always @(u) if ($time > 0) $display("T u %b %b c=%b", u, a, c);
  initial begin
    #1 c = 1;
    #1 c = 1'bx; d = 0;
    #1 $display("T end %b %b", u, a);
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "T k 1zzz 1 c=1",
            "T u 1z1z 1 c=1",
            "T k 1z1z 1 c=x",
            "T u 0zxz x c=x",
            "T end 0zxz x",
        ]
    );
}

/// §7.4.2, §10.3.3, §6.6.1: a net that is an element of an array resolves
/// the delayed value of each driver with the others' values at that time,
/// as a scalar net does. (Icarus 13.0 gives the same values.)
#[test]
fn delayed_drivers_of_an_array_element_resolve() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module top;
  logic a = 0, b = 0, c = 0;
  wire z[0:3], n[0:3], g[0:1];
  wire [1:0] v[0:1][1:0];
  assign #0 z[1] = a;
  assign z[1] = b;
  assign #1 n[2] = a;
  assign n[2] = b;
  bufif1 #0 (g[0], a, c);
  bufif1 (g[0], b, 1'b1);
  assign #0 v[1][0] = {a, c};
  assign #0 v[1][0] = {b, c};
  initial for (int i = 0; i < 8; i++) begin
    {c, a, b} = i[2:0];
    #5 $display("%b%b%b z=%b n=%b g=%b v=%b", c, a, b, z[1], n[2], g[0], v[1][0]);
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "000 z=0 n=0 g=0 v=00",
            "001 z=x n=x g=1 v=x0",
            "010 z=x n=x g=0 v=x0",
            "011 z=1 n=1 g=1 v=10",
            "100 z=0 n=0 g=0 v=01",
            "101 z=x n=x g=x v=x1",
            "110 z=x n=x g=x v=x1",
            "111 z=1 n=1 g=1 v=11",
        ]
    );
}
