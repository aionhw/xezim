// A function gets a constant wider than 64 bits as an argument and selects
// from it; the last column reads a variable of the same value.
module top;
  typedef struct packed { logic [31:0] base; logic [15:0] len; logic [71:0] rest; logic signed [7:0] low; } cfg_t;
  localparam logic [515:0] P = {32'hf341eb8e, 32'hef981169, 388'h0, 64'ha99b2c3d_4c89ad7a};
  localparam cfg_t C = {32'h8000_1000, 16'h0200, 72'h12_3456789a_bcdef012, 8'hf0};
  function automatic logic [31:0] top_bits(logic [515:0] c, logic [2:0] x); return c[515:484] + x; endfunction
  function automatic logic [31:0] next_bits(logic [515:0] c, logic [2:0] x); return c[483:452] ^ x; endfunction
  function automatic logic is_low(logic [515:0] c, logic [2:0] x); logic signed [7:0] s; s = c[491:484] + x; return s < 3; endfunction
  function automatic logic hit(cfg_t c, logic [31:0] a); return a >= c.base && a < c.base + c.len; endfunction
  function automatic logic [15:0] low(cfg_t c, logic [2:0] x); return c.low - x; endfunction
  logic [2:0] k = 0; logic [515:0] w = P; logic [31:0] a = 32'h8000_0f00;
  logic [31:0] t, n, v; logic l, h; logic [15:0] m;
  assign t = top_bits(P, k);
  assign n = next_bits(P, k);
  assign l = is_low(P, k);
  assign h = hit(C, a);
  assign m = low(C, k);
  assign v = top_bits(w, k);
  initial begin
    repeat (6) begin #1 $display("wide %h %h %b %b %h %h", t, n, l, h, m, v); k++; a += 32'h90; end
    $finish;
  end
endmodule
