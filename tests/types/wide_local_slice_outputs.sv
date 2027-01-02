// §13.5.3, §10.7: wide part-selects partly outside a local as output arguments, against bit-by-bit stores of the converted value.
module top;
  int checks = 0, errors = 0;
  function automatic void t_s(output logic signed [69:0] y, input logic signed [69:0] v); y = v; endfunction
  task automatic k_s(output logic signed [69:0] y, input logic signed [69:0] v); y = v; endtask
  task automatic k_r(output real y, input real v); y = v; endtask
  function automatic void f_r(output real y, input real v); y = v; endfunction
  function automatic logic [199:0] below_f(logic [199:0] i, logic signed [69:0] v); logic [199:0] o; o = i; t_s(o[100:-9], v); return o; endfunction
  function automatic logic [199:0] above_f(logic [199:0] i, logic signed [69:0] v); logic [199:0] o; o = i; t_s(o[259:120], v); return o; endfunction
  function automatic logic [199:0] real_f(logic [199:0] i, real v); logic [199:0] o; o = i; f_r(o[263:136], v); return o; endfunction
  function automatic logic [199:0] rlow_f(logic [199:0] i, real v); logic [199:0] o; o = i; f_r(o[90:-5], v); return o; endfunction
  function automatic logic [199:0] ref_s(logic [199:0] i, logic signed [399:0] v, int hi, lo);
    logic [199:0] o; o = i; for (int k = lo; k <= hi; k++) if (k >= 0 && k < 200) o[k] = v[k-lo]; return o; endfunction
  logic [199:0] b1, b2, b3, b4, a1, a2, a3, a4; logic [199:0] init; logic signed [69:0] v; real r; logic trig = 0;
  always_comb begin b1 = below_f(init, v); b2 = above_f(init, v); b3 = real_f(init, r); b4 = rlow_f(init, r); end
  always @(trig) begin automatic logic [199:0] o; o = init; k_s(o[100:-9], v); a1 = o; o = init; k_s(o[259:120], v); a2 = o;
    o = init; k_r(o[263:136], r); a3 = o; o = init; k_r(o[90:-5], r); a4 = o; end
  task automatic chk(string n, logic [199:0] g, e); checks++; if (g !== e) begin errors++; $display("FAIL %s: %h, expected %h", n, g, e); end endtask
  // Eight steps: two initial values, four signed values (-1, a positive one, one whose sign is x, a negative one with
  // x and z bits) and two reals that are rounded, one of them negative. The functions run in always_comb, the tasks
  // when `trig` changes.
  initial begin
    for (int s = 0; s < 8; s++) begin
      init = s[0] ? '1 : {5{40'h5a3c_96f1_0e}}; case (s % 4) 0: v = -1; 1: v = 70'sh15_5555_0000_ffff_1234; 2: v = {1'bx, 69'h7}; 3: v = {1'b1, 65'h0, 4'bz01x}; endcase
      r = s[1] ? -1234567.5 : 98765.25; #1 trig = ~trig; #1;
      chk("below_f", b1, ref_s(init, v, 100, -9)); chk("above_f", b2, ref_s(init, v, 259, 120));
      chk("real_f", b3, ref_s(init, longint'(r), 263, 136)); chk("rlow_f", b4, ref_s(init, longint'(r), 90, -5));
      chk("below_t", a1, ref_s(init, v, 100, -9)); chk("above_t", a2, ref_s(init, v, 259, 120));
      chk("real_t", a3, ref_s(init, longint'(r), 263, 136)); chk("rlow_t", a4, ref_s(init, longint'(r), 90, -5));
    end
    $display("DONE: %0d checks, %0d errors", checks, errors); $finish;
  end
endmodule
