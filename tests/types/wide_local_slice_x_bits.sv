// §11.5.1, §11.4.10: a wide constant part-select store in a recursive function keeps the known bits beside x and z bits.
// Each result is compared with the same store in pieces of 32 bits, and bit 0, which no operand reaches, is 0.
module top;
  logic [65:0] a = '0, y, z;
  int checks = 0, errors = 0;
  function automatic logic [65:0] whole(input int n, input logic [65:0] s);
    logic [65:0] o, q;
    o = '0;
    o[65:1] = s;
    if (n > 0) q = whole(n - 1, s >> 1); else q = '0;
    return o ^ (q << 1);
  endfunction
  function automatic logic [65:0] pieces(input int n, input logic [65:0] s);
    logic [65:0] o, q;
    o = '0;
    o[32:1] = s[31:0];
    o[64:33] = s[63:32];
    o[65] = s[64];
    if (n > 0) q = pieces(n - 1, s >> 1); else q = '0;
    return o ^ (q << 1);
  endfunction
  always_comb y = whole(2, a);
  always_comb z = pieces(2, a);
  task check(input logic [65:0] v);
    a = v;
    #1 checks += 2;
    if (y !== z) begin errors++; $display("%h: %h, expected %h", v, y, z); end
    if (y[0] !== 1'b0) begin errors++; $display("%h: bit 0 is %b", v, y[0]); end
  endtask
  initial begin
    check(66'h5);
    check({62'hx, 4'h5});
    check(66'h1_0000_000x_0000_0003);
    check(66'h0_z000_0000_00f0_0001);
    check({2'b1x, 64'h0});
    check(66'h3_ffff_ffff_ffff_fff0);
    $display("DONE: %0d checks, %0d errors", checks, errors);
    $finish;
  end
endmodule
