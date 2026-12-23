// e7_resolved_net: two continuous drivers on a real-valued user-defined
// nettype whose resolution function sums the drivers (§6.6.7), swept one
// driver at a time; a reader accumulates the resolved value on each change.
// bench: xezim-only (needs nettypes)
`timescale 1ns/1ns
module top;
`ifndef N
  `define N 500000
`endif
  function automatic real rsum(input real drv[]);
    rsum = 0.0;
    foreach (drv[i]) rsum = rsum + drv[i];
  endfunction
  nettype real rnet with rsum;
  rnet n;
  real a = 0.0, b = 0.0, acc = 0.0;
  int  changes = 0;
  assign n = a;
  assign n = b;
  always @(n) begin
    acc = acc + n;
    changes = changes + 1;
  end
  always begin
    #1 a = a + 0.5;
    #1 b = 1.0 - 0.25 * a;
  end
  initial begin
    if ($test$plusargs("bench_setup")) $finish;
    #(2 * `N);
    $display("CHECKSUM e7_resolved_net events=%0d acc=%0.15g bits=%h",
             changes, acc, $realtobits(acc));
    $finish;
  end
endmodule
