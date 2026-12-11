// top: c16seq
// §16.9.5: standalone sequence declarations are evaluated as clocked
// monitors; their names behave like named events (`@(seq)`, parity with
// `seq.triggered`). #1717.
module c16seq;
  logic clk = 0;
  always #3 clk = ~clk;
  logic a = 0;
  logic b = 0;
  // Never satisfied: parks (no t=0 spur), fires nothing.
  sequence s_never; @(posedge clk) 0; endsequence
  // Single-cycle boolean sequence: matches where the PREPONED sample of
  // `a` is high at a posedge (a live `a=0` driven at the same tick as the
  // edge is ignored).
  sequence s_a; @(posedge clk) a; endsequence
  // Multi-cycle sequence: completes a full cycle after `a` sampled high.
  sequence s_ab; @(posedge clk) a ##1 b; endsequence
  initial begin
    // Parked events: the never satisfied sequence must not fire at t=0
    // nor ever; the true sequences park and the waiters resume on match.
    fork
      begin @(s_never) $display("T|never|fire t=%0t", $time); end
      begin repeat (3) @(s_a) $display("T|s_a|fire t=%0t", $time); end
      begin wait (s_ab.triggered) $display("T|s_ab|wait t=%0t", $time); end
    join_none
    // Clock period 6: posedges at 3,9,15,21,27,33. `a` is high in [4,10).
    // and [14,22); `b` is high in [24,32). So `s_a` matches at the t=9,15,21
    // posedges (preponed `a`=1 there), and `a ##1 b` starts at t=15 (`a`=1),
    // checks `b` at the next posedge and completes at t=27.
    #4 a = 1;
    #6 a = 0;
    #4 a = 1;
    #8 a = 0;
    #2 b = 1;   // holds into the t=27 posedge, where `a ##1 b` completes
    #8 b = 0;
    #8 $display("T|done");
    #4 $finish;
  end
endmodule