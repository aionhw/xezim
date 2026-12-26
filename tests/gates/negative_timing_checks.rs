//! §31.9 negative timing checks: with `+neg_tchk` the signals of a
//! `$setuphold` / `$recrem` with a negative limit are delayed, the
//! `delayed_reference` / `delayed_data` nets carry the delayed copies, and
//! the checks report when the delayed signals violate.

use std::path::PathBuf;
use std::process::Command;

fn run(name: &str, src: &str, args: &[&str]) -> (Vec<String>, String) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("negative_timing_checks");
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join(format!("{name}.sv"));
    std::fs::write(&sv, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "tb", "--no-cache"])
        .args(args)
        .arg(&sv)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(out.status.success(), "run failed:\n{text}{err}");
    let shown = text
        .lines()
        .filter_map(|l| l.strip_prefix("n "))
        .map(str::to_string)
        .collect();
    (shown, format!("{text}{err}"))
}

/// The window is 3 to 8 after the clock edge, so the flop latches the data
/// that is stable there (§31.9.1 b): the value that arrives 2 after the edge.
const LATCH: &str = r#"
`timescale 1ns/1ns
module flop(input clk, d, output reg q);
  wire dclk, dd;
  reg ntf = 0;
  always @(ntf) $display("n ntf %0t", $time);
  always @(dclk) if ($time > 0) $display("n dclk=%b %0t", dclk, $time);
  specify
    $setuphold(posedge clk, d, -3, 8, ntf, , , dclk, dd);
  endspecify
  initial q = 0;
  always @(posedge dclk) q <= dd;
  always @(q) if ($time > 0) $display("n q=%b %0t", q, $time);
endmodule
module tb;
  reg clk = 0, d = 0; wire q;
  flop u(clk, d, q);
  initial begin
    #10 clk = 1;
    #1 clk = 0;            // a pulse narrower than the delay
    #1 d = 1;              // 12: before the window, latched
    #18 clk = 1;           // 30
    #6 d = 0;              // 36: in the window (33, 38)
    #20 $finish;
  end
endmodule
"#;

#[test]
fn delayed_nets_latch_the_value_stable_in_the_window() {
    let (out, all) = run("latch", LATCH, &["+neg_tchk"]);
    assert_eq!(
        out,
        [
            "dclk=1 14", "q=1 14", "dclk=0 15", "dclk=1 34", "ntf 36",
        ],
        "{all}"
    );
    assert!(
        all.contains("$hold( posedge clk:30 ns, d:36 ns, 8 ns ) violation in tb.u at time 36 ns"),
        "{all}"
    );
}

/// §31.9.4: without the option the delayed nets are copies of the originals.
#[test]
fn delayed_nets_are_plain_copies_without_the_option() {
    let (out, all) = run("latch_off", LATCH, &[]);
    assert_eq!(
        out,
        ["dclk=1 10", "dclk=0 11", "dclk=1 30", "q=1 30", "ntf 36"],
        "{all}"
    );
}

/// The §31.9.2 example (Figure 31-6), 1 unit = 0.01: CP rises at 500.00, and
/// the delays are dCP 10.01, dD 0, dTI 20.02, dTE 2.02.
#[test]
fn delays_of_the_standards_example() {
    let src = r#"
`timescale 1ns/10ps
module cell_s(input CP, D, TI, TE);
  wire dCP, dD, dTI, dTE;
  reg notifier = 0;
  wire TE_cond_D, TE_cond_TI, DXTI_cond;
  assign TE_cond_D = (dTE !== 1'b1);
  assign TE_cond_TI = (dTE !== 1'b0);
  assign DXTI_cond = (dTI !== dD);
  specify
    $setuphold(posedge CP, D, -10, 20, notifier, , TE_cond_D, dCP, dD);
    $setuphold(posedge CP, TI, 20, -10, notifier, , TE_cond_TI, dCP, dTI);
    $setuphold(posedge CP, TE, -4, 8, notifier, , DXTI_cond, dCP, dTE);
  endspecify
  always @(dCP) if ($time > 0) $display("n dCP %0.2f", $realtime);
  always @(dD) if ($time > 0) $display("n dD %0.2f", $realtime);
  always @(dTI) if ($time > 0) $display("n dTI %0.2f", $realtime);
  always @(dTE) if ($time > 0) $display("n dTE %0.2f", $realtime);
endmodule
module tb;
  reg CP = 0, D = 0, TI = 0, TE = 0;
  cell_s u(CP, D, TI, TE);
  initial begin
    #500 CP = 1; D = 1; TI = 1; TE = 1;
    #100 $finish;
  end
endmodule
"#;
    let (out, all) = run("example", src, &["+neg_tchk"]);
    assert_eq!(
        out,
        ["dD 500.00", "dTE 502.02", "dCP 510.01", "dTI 520.02"],
        "{all}"
    );
}

/// §31.9.1: the other checks on a delayed signal run on its copy, a limit
/// that is then not positive is taken as 0 with a warning, and the skew
/// checks keep the undelayed signals.
#[test]
fn other_checks_follow_the_delayed_signals() {
    let src = r#"
`timescale 1ns/1ns
module cell_o(input clk, d);
  reg sh = 0, w = 0, h = 0, sk = 0;
  always @(sh) $display("n setuphold %0t", $time);
  always @(w) $display("n width %0t", $time);
  always @(h) $display("n hold %0t", $time);
  always @(sk) $display("n skew %0t", $time);
  specify
    $setuphold(posedge clk, d, -9, 20, sh);
    $width(posedge clk, 6, 0, w);
    $hold(posedge clk, d, 4, h);
    $skew(posedge clk, posedge d, 2, sk);
  endspecify
endmodule
module tb;
  reg clk = 0, d = 0;
  cell_o u(clk, d);
  initial begin
    #100 clk = 1;
    #3 d = 1;               // 103: outside (109, 120), skew 3 > 2
    #2 clk = 0;             // 105: width 5 < 6, seen 10 later
    #45 $finish;
  end
endmodule
"#;
    let (out, all) = run("others", src, &["+neg_tchk"]);
    assert_eq!(out, ["skew 103", "width 115"], "{all}");
    assert!(
        all.contains("$hold in tb.u") && all.contains("not positive; taken as 0"),
        "{all}"
    );
    let (out, all) = run("others_off", src, &[]);
    assert_eq!(out, ["skew 103", "hold 103", "width 105"], "{all}");
}

/// §31.9.1: negative limits with no common delays are set to 0, the
/// smallest first, with a warning.
#[test]
fn inconsistent_negative_limits_are_dropped() {
    let src = r#"
`timescale 1ns/1ns
module cell_i(input clk, d);
  wire dclk, dd;
  specify
    $setuphold(posedge clk, posedge d, -10, 20, , , , dclk, dd);
    $setuphold(posedge clk, negedge d, 20, -4, , , , dclk, dd);
  endspecify
  always @(posedge dclk) $display("n dclk %0t", $time);
endmodule
module tb;
  reg clk = 0, d = 0;
  cell_i u(clk, d);
  initial begin #50 clk = 1; #50 $finish; end
endmodule
"#;
    let (out, all) = run("inconsistent", src, &["+neg_tchk"]);
    assert_eq!(out, ["dclk 50"], "{all}");
    let first = all.find("negative limit -4").expect("no warning for -4");
    let second = all.find("negative limit -10").expect("no warning for -10");
    assert!(first < second, "{all}");
}

/// §31.9.1: an output cannot change before the delayed clock does, and one
/// whose path delay is longer keeps it.
#[test]
fn a_path_output_waits_for_the_delayed_clock() {
    let src = |delay: u32| {
        format!(
            r#"
`timescale 1ns/1ns
module cell_q(input CLK, D, output Q);
  wire dCLK, dD;
  reg r = 0;
  always @(posedge dCLK) r = dD;
  buf (Q, r);
  specify
    (CLK => Q) = {delay};
    $setuphold(posedge CLK, posedge D, -3, 8, , , , dCLK, dD);
    $setuphold(posedge CLK, negedge D, -7, 13, , , , dCLK, dD);
  endspecify
endmodule
module tb;
  reg CLK = 0, D = 1; wire Q;
  cell_q u(CLK, D, Q);
  always @(posedge Q) $display("n Q %0t", $time);
  initial begin #100 CLK = 1; #50 $finish; end
endmodule
"#
        )
    };
    let (out, all) = run("path_short", &src(6), &["+neg_tchk"]);
    assert_eq!(out, ["Q 107"], "{all}");
    let (out, all) = run("path_long", &src(12), &["+neg_tchk"]);
    assert_eq!(out, ["Q 112"], "{all}");
}
