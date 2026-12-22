// §26.3, §23.9: an inlined package function reads its own package's
// variables and parameters, never the calling scope's same-named ones.
// §13.4.1, §11.8.2: a package function's call has its declared return type.
package pcs_pkg;
  int lim = 5;
  logic [7:0] nar = 8'hf0;
  localparam int K = 7;
  typedef struct packed { logic [3:0] hi; logic signed [3:0] lo; } p_t;
  function automatic int rv(int i); return i + lim; endfunction
  function automatic int rn(int i); return nar + i; endfunction
  function automatic int rk(int i); return i + K; endfunction
  function automatic int inner(int i); return i * 2 + lim; endfunction
  function automatic int outer(int i); return inner(i) + K; endfunction
  function automatic real rl(int i); return i * 0.5; endfunction
  function automatic p_t ps(int i); return 8'(i * 13); endfunction
endpackage

module pcs_leaf (input logic clk, output int o [0:5]);
  int lim = 900;
  logic [3:0] nar = 4'h1;
  localparam int K = 300;
  function automatic int inner(int i); return i + 7000; endfunction
  always @(posedge clk) begin
    o[0] = 0;
    for (int i = 0; i < 40; i++) o[0] = o[0] * 3 + pcs_pkg::rv(i);
    o[1] = 0;
    for (int i = 0; i < 40; i++) o[1] = o[1] * 3 + pcs_pkg::rn(i);
    o[2] = 0;
    for (int i = 0; i < 40; i++) o[2] = o[2] * 3 + pcs_pkg::outer(i);
    o[3] = pcs_pkg::rv(1) * 1000 + pcs_pkg::rk(1);
    o[4] = pcs_pkg::rn(2);
    o[5] = pcs_pkg::outer(3);
  end
endmodule

module pcs_check;
  logic clk = 0;
  int lim = 1000;
  logic [3:0] nar = 4'h2;
  logic signed [15:0] sx = -5;
  int o [0:5];
  int a, b, ca, cb, d, e, f;
  logic [63:0] q;
  pcs_leaf u (.clk(clk), .o(o));
  always_comb ca = pcs_pkg::rv(2);
  always_comb begin
    cb = 0;
    for (int i = 0; i < 20; i++) cb = cb * 3 + pcs_pkg::rv(i);
  end
  always @(posedge clk) begin
    a = 0;
    for (int k = 0; k < 100; k++) a = a * 3 + pcs_pkg::rl(k);
    d = 0;
    for (int k = 1; k < 100; k++) d += 1000 / pcs_pkg::rl(k);
    b = pcs_pkg::rv(1);
    e = 1000 / pcs_pkg::rl(3);
    q = 0;
    for (int k = 0; k < 20; k++) q = q * 3 + (pcs_pkg::ps(k) + sx);
    f = 0;
    for (int k = 0; k < 40; k++) f = f * 3 + pcs_pkg::rn(k);
  end
  initial begin
    repeat (2) begin
      #1 clk = 1;
      #1 clk = 0;
      $display("leaf: %0d %0d %0d %0d %0d %0d", o[0], o[1], o[2], o[3], o[4], o[5]);
      $display("top: b=%0d f=%0d", b, f);
      $display("ret: a=%0d d=%0d q=%h", a, d, q);
      $display("one: e=%0d", e);
      $display("comb: ca=%0d cb=%0d", ca, cb);
      pcs_pkg::lim += 3;
      pcs_pkg::nar += 1;
      lim -= 9;
      #1;
      $display("comb after: ca=%0d cb=%0d", ca, cb);
    end
    $display("PKG_CALL_SCOPE_DONE");
    $finish;
  end
endmodule
