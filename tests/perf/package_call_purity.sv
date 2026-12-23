// §26.3: a package function's bare call names the package's own function,
// so its purity is that function's. Here pq::twice calls pq::helper, which
// is pure, while the name `helper` also names functions that write state:
// the top module's own `helper`, and pr::helper, which `dut` imports
// explicitly. Both pq::twice calls compile inline, and neither of the
// writing functions runs (the counts stay 0).
package pq;
  function automatic logic [7:0] helper(logic [7:0] a);
    return a ^ 8'h5a;
  endfunction
  function automatic logic [7:0] twice(logic [7:0] a);
    return helper(helper(a) + 8'd1);
  endfunction
endpackage
package pr;
  int cnt = 0;
  function automatic logic [7:0] helper(logic [7:0] a);
    cnt++;
    return a + 8'd9;
  endfunction
endpackage
module dut;
  import pr::helper;
  import pq::twice;
  logic clk = 0;
  logic [7:0] x = 0, a, b, c;
  assign a = twice(x);
  always_comb b = twice(x);
  always @(posedge clk) c <= twice(x);
  initial begin
    for (int k = 0; k < 4; k++) begin
      x = 8'h23 * k + 8'h07;
      #1 clk = 1;
      #1 clk = 0;
      #1 $display("T|d%0d %h | %h %h %h | %0d", k, x, a, b, c, pr::cnt);
    end
  end
endmodule
module top;
  import pq::twice;
  int calls = 0;
  function automatic logic [7:0] helper(logic [7:0] a);
    calls++;
    return a;
  endfunction
  dut u_d();
  logic clk = 0;
  logic [7:0] x = 0, a, b, c;
  assign a = twice(x);
  always_comb b = twice(x);
  always @(posedge clk) c <= twice(x);
  initial begin
    for (int k = 0; k < 4; k++) begin
      x = 8'h31 * k + 8'h02;
      #1 clk = 1;
      #1 clk = 0;
      #1 $display("T|t%0d %h | %h %h %h | %0d", k, x, a, b, c, calls);
    end
    #1 $finish;
  end
endmodule
