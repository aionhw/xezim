// §9.4.5 / §9.4.2.1 (#1717): intra-assignment EVENT controls with a
// multi-term `or` list or an `iff` qualifier. Validated byte-for-byte against
// the reference simulator.
//   a  = @(posedge phi1 or posedge phi2) d;  // first of the two posedges
//   b  = @(posedge clk iff en) d;            // posedge of clk while en is true
module c09i17;
  logic phi1 = 0, phi2 = 0, clk = 0, en = 0, d = 0;
  logic a = 1'b1, b = 1'b1, c1 = 1'b1;
  int ev_a = -1;
  initial begin
    fork begin a = @(posedge phi1 or posedge phi2) d; ev_a = $time; end join_none
    fork begin b = @(posedge clk iff en) d; end join_none
    fork begin c1 = @(posedge clk) d; end join_none
    #5  $display("T|t5|%0d %0d %0d", a, b, c1);
    #2  phi2 = 1;
    #1  $display("T|t8|%0d %0d", a, ev_a);
    #1  clk = 1;
    #1  $display("T|t10|%0d", b);
    #2  en = 1;
    #2  clk = 0;
    #2  clk = 1;
    #1  $display("T|t17|%0d", b);
    #1  clk = 0;
    #1  clk = 1;
    #1  $display("T|t20|%0d", c1);
    #1  $finish;
  end
endmodule