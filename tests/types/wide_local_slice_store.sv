// Constant part-select stores to locals, against the same store written bit by bit on a value extended to the select's width.
// One case: f_NAME stores an SW-bit SRC value in bits HI:LO of an LW-bit local of type KIND, r_NAME does the same bit by
// bit, and the two results are compared at each clock edge.
`define CASE(NAME, KIND, LW, HI, LO, SRC, SW) \
  function automatic KIND [LW-1:0] f_``NAME(logic [LW-1:0] init, SRC [SW-1:0] s); \
    KIND [LW-1:0] o; o = init; o[HI:LO] = s; return o; endfunction \
  function automatic KIND [LW-1:0] r_``NAME(logic [LW-1:0] init, SRC [SW-1:0] s); \
    KIND [LW-1:0] o; logic [HI-(LO):0] e; o = init; e = s; \
    for (int i = LO; i <= HI; i++) if (i >= 0 && i < LW) o[i] = e[i-(LO)]; return o; endfunction \
  KIND [LW-1:0] a_``NAME, b_``NAME; \
  always_comb a_``NAME = f_``NAME(init[LW-1:0], src[SW-1:0]); \
  always_comb b_``NAME = r_``NAME(init[LW-1:0], src[SW-1:0]); \
  always @(posedge clk) begin checks++; if (a_``NAME !== b_``NAME) begin errors++; \
    $display("FAIL %s step %0d: %h, expected %h", `"NAME`", step, a_``NAME, b_``NAME); end end

module top;
  logic clk = 0; int checks = 0, errors = 0, step = 0;
  logic [319:0] init = '0, src = '0;

  `CASE(w64,       logic,        128,  64,   1, logic,        64)
  `CASE(w65,       logic,        128,  65,   1, logic,        65)
  `CASE(cross,     logic,        288,  92,   1, logic,        92)
  `CASE(top_part,  logic,        288, 287, 178, logic,       110)
  `CASE(low_part,  logic,        288, 199,   0, logic,       200)
  `CASE(whole,     logic,        288, 287,   0, logic,       288)
  `CASE(narrow,    logic,        288, 200,  70, logic,        40)
  `CASE(narrow_s,  logic,        288, 200,  70, logic signed, 40)
  `CASE(wide_src,  logic,        288, 170,  70, logic signed, 300)
  `CASE(above,     logic,        200, 263, 130, logic,       134)
  `CASE(below,     logic,        200, 100,  -9, logic signed, 90)
  `CASE(both,      logic,        100, 129, -30, logic,       160)
  `CASE(two_state, bit,          288, 176,  94, logic,        83)
  `CASE(int_src,   bit,          288, 176,  94, bit signed,   32)
  `CASE(signed_l,  logic signed, 130, 129,  60, logic signed, 70)

  // Two stores that overlap, a fill, an indexed range with a constant start, and a compound assignment.
  function automatic logic [199:0] f_twice(logic [199:0] i, s);
    logic [199:0] o; o = i; o[150:20] = s[130:0]; o[190:100] = ~s[90:0]; o[99:30] = '1; o[5 +: 70] = s[199:130]; o[199:128] ^= s[71:0]; return o;
  endfunction
  function automatic logic [199:0] r_twice(logic [199:0] i, s);
    r_twice = i;
    for (int k = 20; k <= 150; k++) r_twice[k] = s[k-20];
    for (int k = 100; k <= 190; k++) r_twice[k] = ~s[k-100];
    for (int k = 30; k <= 99; k++) r_twice[k] = 1'b1;
    for (int k = 5; k < 75; k++) r_twice[k] = s[k+125];
    for (int k = 128; k <= 199; k++) r_twice[k] = r_twice[k] ^ s[k-128];
  endfunction
  logic [199:0] a_twice, b_twice, a_block, a_task;
  always_comb a_twice = f_twice(init[199:0], src[199:0]);
  always_comb b_twice = r_twice(init[199:0], src[199:0]);

  // The same stores on a block's local and on a task's.
  always_comb begin
    automatic logic [199:0] o;
    o = init[199:0]; o[150:20] = src[130:0]; o[190:100] = ~src[90:0]; o[99:30] = '1; o[5 +: 70] = src[199:130]; o[199:128] ^= src[71:0];
    a_block = o;
  end
  task automatic t_twice(input logic [199:0] i, s, output logic [199:0] y);
    logic [199:0] o; o = i; o[150:20] = s[130:0]; o[190:100] = ~s[90:0]; o[99:30] = '1; o[5 +: 70] = s[199:130]; o[199:128] ^= s[71:0]; y = o;
  endtask
  always_comb t_twice(init[199:0], src[199:0], a_task);
  always @(posedge clk) begin checks += 3;
    if (a_twice !== b_twice) begin errors++; $display("FAIL twice step %0d: %h, expected %h", step, a_twice, b_twice); end
    if (a_block !== b_twice) begin errors++; $display("FAIL block step %0d: %h, expected %h", step, a_block, b_twice); end
    if (a_task !== b_twice) begin errors++; $display("FAIL task step %0d: %h, expected %h", step, a_task, b_twice); end
  end

  initial begin
    for (step = 0; step < 48; step++) begin
      for (int k = 0; k < 320; k++) begin
        // Known bits first, then some x and z in the source, in the target, and in both.
        automatic int unsigned h = (k * 32'd2654435761) ^ (step * 32'd40503) ^ ((k * step) >> 3);
        init[k] = h[7]; src[k] = h[13];
        if (step >= 16 && step[0] && h[20:18] == 0) src[k] = h[9] ? 1'bx : 1'bz;
        if (step >= 24 && step[1] && h[24:22] == 0) init[k] = h[10] ? 1'bx : 1'bz;
      end
      #1 clk = 1; #1 clk = 0;
    end
    $display("DONE: %0d checks, %0d errors", checks, errors);
    $finish;
  end
endmodule
