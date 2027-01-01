// IEEE 1800-2023 §§7.4.1, 11.5.1, 26.3 (#3217, #3218).
package p;
  localparam N = 32'h12345679;
  localparam logic [31:0] T = N;
  localparam logic [0:1][3:0] A = 8'h75;
endpackage
module top;
  class C;
    function logic [7:0] part(int i); return p::N[8*i +: 8]; endfunction
    function logic [7:0] fixed(); return p::N[31:24]; endfunction
    function logic [1:0] bits(); return {p::N[3],p::N[0]}; endfunction
  endclass
  C c = new;
  logic [4:0] ix;
  int hi = 28;
  int lo = -4;
  initial begin
    if (c.part(1) !== 8'h56 || c.fixed() !== 8'h12 || c.bits() !== 2'b11) $display("FAIL method");
    if (p::T[ix] !== 1'bx || p::T[ix +: 8] !== 8'hxx) $display("FAIL unknown");
    if (p::T[ix]) $display("FAIL condition");
    ix = 'z;
    if (p::T[ix -: 8] !== 8'hxx) $display("FAIL z");
    if (p::T[hi +: 8] !== 8'hx1 || p::T[hi+12] !== 1'bx) $display("FAIL high");
    if (p::T[lo +: 8] !== 8'h9x) $display("FAIL low");
    if (p::A[1 +: 2] !== 8'h5x || p::A[0 -: 2] !== 8'hx7) $display("FAIL lanes");
    $display("DONE");
  end
endmodule
