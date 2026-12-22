// §26.3, §12.7.1: package-scoped calls (`pkg::f(i)`) in the body of a
// `for (int i ...)` loop. See pkg_call_loop.rs.
package pcl_pkg;
  localparam int unsigned Lo = 10;
  localparam int unsigned Hi = 30;
  function automatic logic in_window(input int unsigned w);
    return (w >= Lo) && (w <= Hi);
  endfunction
  function automatic int unsigned win_idx(input int unsigned w);
    return w - Lo;
  endfunction
  function automatic int unsigned rest_idx(input int unsigned w);
    if (w > Hi) begin
      return w - (Hi - Lo + 1);
    end
    return w;
  endfunction
endpackage

module pcl_regs (
    input logic clk,
    input logic rst_n,
    input logic load,
    input logic [95:0][15:0] pre,
    output logic [31:0] sum_win,
    output logic [31:0] sum_rest
);
  logic [20:0][15:0] win;
  logic [74:0][15:0] rest;
  // 96 trips: past the unroller's limit, so the loop compiles only with its
  // variable in a register.
  always_ff @(posedge clk or negedge rst_n) begin
    if (!rst_n) begin
      for (int i = 0; i < 96; i++) begin : clear_regs
        if (pcl_pkg::in_window(i)) begin : clear_win
          win[pcl_pkg::win_idx(i)] <= 16'(i);
        end else begin : clear_rest
          rest[pcl_pkg::rest_idx(i)] <= 16'(0);
        end
      end
    end else if (load) begin
      for (int i = 0; i < 96; i++) begin : load_regs
        if (pcl_pkg::in_window(i)) begin
          win[pcl_pkg::win_idx(i)] <= pre[i] ^ win[pcl_pkg::win_idx(i)];
        end else begin
          rest[pcl_pkg::rest_idx(i)] <= pre[i] + 16'(i);
        end
      end
    end
  end
  always_comb begin
    sum_win = 0;
    sum_rest = 0;
    for (int k = 0; k < 21; k++) sum_win = sum_win * 3 + win[k];
    for (int k = 0; k < 75; k++) sum_rest = sum_rest * 3 + rest[k];
  end
endmodule

module pcl_check;
  logic clk = 0, rst_n = 1, load = 0;
  logic [95:0][15:0] pre;
  logic [31:0] sum_win, sum_rest;
  pcl_regs u (.*);
  initial begin
    for (int k = 0; k < 96; k++) pre[k] = 16'(32'h9e3779b9 * (k + 1));
    #1 rst_n = 0;
    #1 rst_n = 1;
    #1;
    $display("reset: win=%h rest=%h", sum_win, sum_rest);
    for (int cyc = 0; cyc < 30; cyc++) begin
      load = (cyc % 3 != 2);
      pre[(cyc*7)%96] = pre[(cyc*7)%96] ^ 16'(cyc * 40503);
      #1 clk = 1;
      #1 clk = 0;
    end
    #1;
    $display("loaded: win=%h rest=%h", sum_win, sum_rest);
    $display("PKG_CALL_LOOP_DONE");
    $finish;
  end
endmodule
