`timescale 1us/1ns
module slow;
  int scaled;
endmodule

module nested;
  timeunit 1ns;
  timeprecision 1ps;
  import "DPI-C" context task enter_wait();
  import "DPI-C" context function void put_zero(input string name, input int value);
  import "DPI-C" context function void watch_post_nba(input int nested);
  export "DPI-C" task await_put;
  int visible, victim;
  bit go;
  int x, seen;
  int q = 0, from_callback = 0;

  task await_put();
    wait (visible == 7);
    $display("T|nested %0d %0d %0d", $time, visible, victim);
  endtask

  initial #1 enter_wait();
  initial begin
    watch_post_nba(1);
    #2;
    q <= 1;
    $strobe("T|nested strobe %0d %0d", q, from_callback);
  end
  initial begin
    wait (go);
    put_zero("nested.x", 5);
    #0;
    seen = x;
    x = 7;
  end
  initial begin
    #2 go = 1;
    #1 $display("T|nested inactive %0d %0d", seen, x);
  end
endmodule

// IEEE 1800-2023 §4.4.2.4–§4.4.2.9, §9.2.2.2, §16.5.1, §21.2.2–§21.2.3,
// §24.3 and §38.34: each producer queues a current-slot put before Postponed.
`timescale 1ns/1ps
module post_nba;
  import "DPI-C" context function void put_zero(input string name, input int value);
  import "DPI-C" context function void put_post_nba(input int value);
  import "DPI-C" context function void watch_post_nba(input int nested);
  bit clk;
  int q = 0, inertial = 0, transport = 0, pure_value = 0, immediate = 0;
  int from_comb = 0, from_callback = 0, from_program = 0, from_assertion = 0, relayed = 0;
  post_nba_program p(clk);

  always #5 clk = ~clk;
  always @(posedge clk) q <= q + 1;
  always @(q) put_post_nba(q);
  always_comb put_zero("post_nba.from_comb", q);
  always @(inertial) relayed <= inertial;
  assert property (@(posedge clk) q == 0)
    put_zero("post_nba.from_assertion", 7);
  else
    put_zero("post_nba.from_assertion", 8);

  always @(posedge clk)
    $strobe("T|strobe %0d %0d %0d %0d %0d %0d %0d %0d %0d %0d %0d",
            $time, q, inertial, transport, pure_value, immediate,
            from_comb, from_callback, from_program, from_assertion, relayed);
  initial begin
    watch_post_nba(0);
    $monitor("T|monitor %0d %0d %0d %0d %0d %0d %0d %0d %0d %0d %0d",
             $time, q, inertial, transport, pure_value, immediate,
             from_comb, from_callback, from_program, from_assertion, relayed);
    #17 $finish;
  end
endmodule

program post_nba_program(input bit clk);
  import "DPI-C" context function void put_zero(input string name, input int value);
  initial begin
    for (int n = 1; n <= 2; n++) begin
      @(posedge clk);
      put_zero("post_nba.from_program", n);
    end
    #10;
  end
endprogram

`timescale 1ns/1ps
module wait_puts;
  import "DPI-C" context function void put_zero(input string name, input int value);
  bit go, req, source, vpi_go, nba_go;
  wire continuous_go = source;
  event ev;
  int x, seen, served, continuous_seen, vpi_seen, event_seen, nba_seen;

  initial begin
    wait (go);
    put_zero("wait_puts.x", 5);
    #0;
    seen = x;
    x = 7;
  end
  always begin
    wait (req);
    put_zero("wait_puts.req", 0);
    #0 served++;
  end
  initial begin
    wait (continuous_go);
    put_zero("wait_puts.continuous_seen", 5);
    #0 $display("T|continuous %0d", continuous_seen);
  end
  initial begin
    wait (vpi_go);
    put_zero("wait_puts.vpi_seen", 5);
    #0 $display("T|vpi %0d", vpi_seen);
  end
  initial begin
    wait (ev.triggered);
    put_zero("wait_puts.event_seen", 5);
    #0 $display("T|event %0d", event_seen);
  end
  initial begin
    wait (nba_go);
    put_zero("wait_puts.nba_seen", 5);
    #0 $display("T|nba %0d", nba_seen);
  end

  initial begin
    #1 go = 1;
    #1 req = 1;
    #1 req = 1;
    #1 source = 1;
    #1 put_zero("wait_puts.vpi_go", 1);
    #1 -> ev;
    #1 nba_go <= 1;
    #1 $display("T|clobber %0d %0d", seen, x);
    $display("T|serve %0d %0d", served, req);
    $finish;
  end
endmodule

module top;
  import "DPI-C" context function void schedule_puts();
  import "DPI-C" context function void release_held();
  import "DPI-C" context function void check_puts();
  slow child();

  int inertial, transport, pure_value, other, side, victim, reaction;
  int idle, zero, cancelled, held, scaled;
  struct packed { logic [3:0] hi, lo; } payload = 8'h10;
  shortreal sr;
  real r;
  logic [7:0] mem [0:15];
  int slot = 7;
  logic sel = 1;
  logic [7:0] drive = 8'h24, spare = 8'h55;
  wire [7:0] net_value = sel ? drive : spare;
  wire [7:0] net_copy = net_value;

  // After the initial block ends, the only future work is this delayed put.
  always @(idle)
    if (idle) $display("T|idle %0.3f %0d", $realtime, idle);

  initial begin
    #1 schedule_puts();
    $display("T|return %0d %0d %0d %0d", zero, cancelled, inertial, held);
    #0 $display("T|inactive %0d %0d", zero, cancelled);
    #0.8 $display("T|fine scale %0d %0d", scaled, child.scaled);
    #0.4 $display("T|early %0d %0d %0d %h", inertial, transport, pure_value, payload);
    #0.3 payload = 8'hA0;
    #0.7 $display("T|maturity %0d %0d %0d %0d %0d %b %h %0.2f %0.2f %h %h",
                  inertial, transport, pure_value, victim, reaction, payload, mem[slot],
                  sr, r, net_value, net_copy);
    spare = 8'h58;
    #0.2 $display("T|unchanged driver %h %0d", net_value, held);
    drive = 8'h18;
    #0.8;
    release_held();
    $display("T|released %0d %h %0d %h", held, net_value, child.scaled, mem[slot + 1]);
    #1.2 $display("T|final %0d %0d %0d %0d %0d %0d",
                  inertial, transport, pure_value, other, side, held);
    check_puts();
  end
endmodule

module replay;
  timeunit 1ns;
  timeprecision 1ps;
  import "DPI-C" context function void schedule_replay();
  import "DPI-C" context function void replace_replay();
  struct packed { logic [3:0] hi, lo; } payload = 8'h10;
  always @(payload.lo)
    if (payload.lo == 3) $display("T|replay change %0.3f %h", $realtime, payload);

  initial begin
    #1 schedule_replay();
    #1 payload.hi = 'hC;
    #1 replace_replay();
    #4 $display("T|replay final %h", payload);
  end
endmodule


module no_put_finish;
  logic clk = 1'b0;
  int q = 0;

  always #5 clk = ~clk;
  always @(posedge clk) q <= q + 1;
  always @(posedge clk) $strobe("T|strobe %0t %0d", $time, q);

  initial $monitor("T|monitor %0t %0d", $time, q);
  initial begin
    wait (q == 2);
    $display("T|waiter finish %0t", $time);
    $finish;
  end
endmodule


module put_then_late_wait_finish;
  import "DPI-C" context function void put_zero(input string name, input int value);

  logic clk = 1'b0;
  int q = 0;
  int r = 0;

  always #5 clk = ~clk;
  always @(posedge clk) q <= q + 1;
  always @(posedge clk) $strobe("T|strobe %0t %0d %0d", $time, q, r);

  initial $monitor("T|monitor %0t %0d %0d", $time, q, r);
  initial #1 put_zero("put_then_late_wait_finish.r", 4);
  initial begin
    wait (q == 2);
    $display("T|waiter finish %0t", $time);
    $finish;
  end
endmodule

module batched_clocks;
  timeunit 1ns;
  timeprecision 1ps;
  bit clk_a, clk_b;
  import "DPI-C" context function void schedule_batched_clocks();
  initial begin
    #1 schedule_batched_clocks();
    #1 clk_b = 0;
    #1 $finish;
  end
endmodule
