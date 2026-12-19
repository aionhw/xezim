// §9.4.2, §38.34: a flop with two edges in its event list, driven only over
// VPI by zero-delay vpiInertialDelay deposits made from cbReadWriteSynch.
module t38rw(input wire clk, input wire rst_n);
  logic q;
  always_ff @(posedge clk or negedge rst_n)
    if (!rst_n) q <= 1'b0; else q <= 1'b1;
endmodule
