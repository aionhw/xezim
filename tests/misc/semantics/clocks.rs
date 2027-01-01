use super::output;

#[test]
fn inherited_timescale_874() {
    let got = output(
        r##"
module t;
  timeunit 1ns;
  timeprecision 1ps;
  module inner;
    event go, done;
    initial begin
      @(go);
      #2;
      -> done;
    end
  endmodule
  inner i();
  realtime t0, el;
  initial begin
    #1;
    t0 = $realtime;
    -> i.go;
    @(i.done);
    el = $realtime - t0;
    $display("elapsed=%f", el);
    $finish;
  end
endmodule
"##,
    );
    assert_eq!(got, ["elapsed=2.000000"]);
}

#[test]
fn instance_cycle_delay_876_0() {
    let got = output(
        r##"
module suba(input bit c); default clocking cb @(posedge c); endclocking
  initial begin ##2; $display("a=%0d", $time); end endmodule
module subb(input bit c); default clocking cb @(posedge c); endclocking
  initial begin ##2; $display("b=%0d", $time); end endmodule
module top; bit ca=0, cbk=0; always #5 ca=~ca;
  always begin #3; forever #5 cbk=~cbk; end
  suba a(ca); subb b(cbk);
  initial #40 $finish;
endmodule
"##,
    );
    assert_eq!(got, ["a=15", "b=18"]);
}

#[test]
fn gated_history_3244() {
    let got = output(
        r##"
module top;
  logic clk = 0, en = 0;
  int c = 0, last = 0;
  always #5 clk = ~clk;
  always @(negedge clk) begin  // away from the clock edge
    c = c + 1;
    en = (c == 2 || c == 5 || c == 6 || c == 9);
    if (c == 11) $finish;
  end
  always @(posedge clk iff en) begin
    if (last != 0) $display("%0t c=%0d $past(c)=%0d, last run had c=%0d", $time, c, $past(c), last);
    last = c;
  end
endmodule
"##,
    );
    assert_eq!(
        got,
        [
            "55 c=5 $past(c)=2, last run had c=2",
            "65 c=6 $past(c)=5, last run had c=5",
            "95 c=9 $past(c)=6, last run had c=6"
        ]
    );
}

#[test]
fn inferred_clock_3265_0() {
    let got = output(
        r##"
module monitor(input logic slow, d);
  clocking cb @(posedge slow); input d; endclocking
endmodule
module top;
  logic clk = 0, slow = 0;
  int c = 0, wrong = 0;
  always #1 clk = ~clk;
  always #5 slow = ~slow;
  monitor u(slow, clk);
  always @(posedge clk) begin
    c <= c + 1;
    if (c > 1 && $past(c) != c - 1) wrong++;
  end
  initial #101 begin $display("%0d of %0d wrong", wrong, c); $finish; end
endmodule
"##,
    );
    assert_eq!(got, ["0 of 50 wrong"]);
}

#[test]
fn inferred_clock_3265_1() {
    let got = output(
        r##"
module top;
  logic clk = 0, rst_n = 1;
  int d = 0, wrong = 0, n = 0;
  always #5 clk = ~clk;
  always @(negedge clk) d <= d + 1;
  always @(negedge rst_n or posedge clk)
    if (!rst_n) n <= 0;
    else begin
      n <= n + 1;
      if (n > 1 && $past(d) != d - 1) wrong++;
    end
  initial begin #12 rst_n = 0; #10 rst_n = 1; #200 $display("%0d of %0d wrong", wrong, n); $finish; end
endmodule
"##,
    );
    assert_eq!(got, ["0 of 20 wrong"]);
}

#[test]
fn inferred_clock_3265_2() {
    let got = output(
        r##"
module counter(input logic clk);
  int c = 0, failed = 0;
  default clocking cb @(posedge clk); endclocking
  always @(posedge clk) c <= c + 1;
  assert property (c > 1 |-> $past(c) == c - 1) else failed++;
endmodule
module top;
  logic clk = 0, slow = 0;
  always #1 clk = ~clk;
  always #5 slow = ~slow;
  counter u_slow(slow);
  counter u_fast(clk);
  initial #101 begin $display("slow: %0d failed, fast: %0d failed", u_slow.failed, u_fast.failed); $finish; end
endmodule
"##,
    );
    assert_eq!(got, ["slow: 0 failed, fast: 0 failed"]);
}

#[test]
fn assertion_guard_before_nba_3243() {
    let lines = output(
        r##"
module top;
  logic clk = 0, en = 0;
  int c = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    c <= c + 1;
    en <= (c == 2 || c == 3 || c == 6);
    if (c == 9) $finish;
  end
  a: assert property (@(posedge clk iff en) 0)
    else $display("%0t assertion ticks, c=%0d", $time, $sampled(c));
  always @(posedge clk iff en) $display("%0t always runs, c=%0d", $time, c);
endmodule
"##,
    );
    let ticks: Vec<_> = lines
        .iter()
        .filter(|s| s.contains("assertion"))
        .map(String::as_str)
        .collect();
    assert_eq!(
        ticks,
        [
            "35 assertion ticks, c=3",
            "45 assertion ticks, c=4",
            "75 assertion ticks, c=7"
        ]
    );
}

#[test]
fn missing_child_clock_876() {
    let err = xezim::simulate(
        r##"
module sub; initial begin ##5; end endmodule
module top; bit clk=0;
  default clocking cb @(posedge clk); endclocking
  sub s();
endmodule
"##,
        100,
    )
    .err()
    .expect("unclocked cycle delay");
    assert!(err.to_string().contains("default clocking"));
}

#[test]
fn top_generate_cycle_delay_3278() {
    let got = output(r#"
`timescale 1ns/1ns
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  default clocking cb @(posedge clk); endclocking
  if (1) begin : g
    initial begin
      ##2;
      $display("two cycles end at %0t", $time);
    end
  end
  initial #100 $finish;
endmodule
"#);
    assert_eq!(got, ["two cycles end at 15"]);
}
