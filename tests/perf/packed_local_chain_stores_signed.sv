// §7.4.1: a packed local declared signed as a whole keeps its signedness
// through select stores.
module top;
  typedef logic signed [1:0][7:0] s2_t;
  function automatic logic [31:0] sgn(logic [15:0] a, int i, int j, logic b);
    logic signed [1:0][7:0] v;
    s2_t w;
    v = a;
    w = a;
    v[i][j] = b;
    w[i][3:0] = {4{b}};
    return {(v < 0) ? 8'hff : 8'h00, (w < 0) ? 8'hff : 8'h00, 16'(v ^ w)};
  endfunction
  logic clk = 0;
  logic [15:0] a;
  int i, j;
  logic b;
  logic [31:0] q, c, f;
  assign q = sgn(a, i, j, b);
  always_comb c = sgn(a, i, j, b);
  always @(posedge clk) f <= sgn(a, i, j, b);
  initial begin
    for (int k = 0; k < 6; k++) begin
      a = 16'(k * 16'h3c5a) ^ 16'h8001;
      i = k % 2; j = (k * 3) % 8; b = k[0];
      #1 clk = 1;
      #1 clk = 0;
      #1 $display("T|%0d %h %h %h", k, q, c, f);
    end
    $finish;
  end
endmodule
