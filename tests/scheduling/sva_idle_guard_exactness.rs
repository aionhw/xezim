//! §16.12 (#1654): the assertion edge pass skips the clock of a site whose
//! clock has not moved, does not look at a guard of signal reads while the
//! site has nothing in flight, and remembers that guard's result while none
//! of its signals moves. These attempts pin what that must not lose: a
//! guard pulse between two ticks cancels the attempt in flight, for a guard
//! of signals, of a function call, of a bit select, of a comparison and for
//! a `default disable iff`; a pulse to x does not disable; a glitch that
//! settles in the same time step is not a pulse. The counts are the
//! reference simulator's.

#[test]
fn guard_pulses_between_ticks_still_cancel_the_attempts_in_flight() {
    let src = r#"
// disable iff guards that a pass may skip or remember (§16.12): what each
// must still do between ticks and at them.
module dm(input logic clk, req, ack, drst, output int fails);
  // f: a `default disable iff` pulse between ticks cancels the attempt in flight
  default disable iff (drst);
  initial fails = 0;
  f_p: assert property (@(posedge clk) req |-> ##3 ack) else fails++;
endmodule
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic req = 0, ack = 0, rst = 0, en = 1, gx = 0, d_rst = 0;
  logic [3:0] v = 0;
  int a_fail = 0, b_fail = 0, c_fail = 0, d_fail = 0, e_fail = 0, f_fail;
  function automatic bit off(input logic r); return r; endfunction
  // a: a pulse of the guard between two ticks while an attempt is in flight cancels it
  a_p: assert property (@(posedge clk) disable iff (rst | !en) req |-> ##3 ack) else a_fail++;
  // b: the same guard through a function call
  b_p: assert property (@(posedge clk) disable iff (off(rst)) req |-> ##3 ack) else b_fail++;
  // c: a guard that selects a bit of a vector
  c_p: assert property (@(posedge clk) disable iff (v[2]) req |-> ##3 ack) else c_fail++;
  // d: a guard of x does not disable
  d_p: assert property (@(posedge clk) disable iff (gx) req |-> ##3 ack) else d_fail++;
  // e: a guard compared with a constant
  e_p: assert property (@(posedge clk) disable iff (v == 4'd9) req |-> ##3 ack) else e_fail++;
  dm u_dm(.clk(clk), .req(req), .ack(ack), .drst(d_rst), .fails(f_fail));
  initial begin
    // attempt 1 at t=5: req high, no ack -> fails at t=35 unless cancelled
    req = 1; #6 req = 0;              // t=6
    #9 rst = 1; d_rst = 1; v = 4'b0100; v = 4'd9; // t=15: pulse just after the tick
    #1 rst = 0; d_rst = 0; v = 0;       // t=16
    // attempt 2 at t=45: no pulse -> fails at t=75
    #28 req = 1; #6 req = 0;           // t=44..50
    // attempt 3 at t=95 with gx = x pulse between ticks: x does not disable -> fails at t=125
    #44 req = 1; #6 req = 0;           // t=94..100
    #3 gx = 1'bx; #2 gx = 0;           // t=103..105
    // no attempt 4: req rises at a tick (its sampled value there is 0), while the guards are high
    #40 rst = 1; v = 4'd9; req = 1; gx = 1;  // t=145
    #6 req = 0;                         // t=151
    #20 rst = 0; v = 0; gx = 0;         // t=171
    #60 $display("a=%0d b=%0d c=%0d d=%0d e=%0d f=%0d", a_fail, b_fail, c_fail, d_fail, e_fail, f_fail);
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 1_000).expect("simulate");
    let text: Vec<&str> = sim.output.iter().map(|l| l.message.as_str()).collect();
    assert!(
        text.iter().any(|l| *l == "a=2 b=2 c=3 d=3 e=2 f=2"),
        "{}",
        text.join("\n")
    );
}
