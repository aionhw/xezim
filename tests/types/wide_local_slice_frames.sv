// Wide part-select stores to locals of recursive functions, to elements and members with neighbours, to signed locals and at run-time starts, against the same stores written bit by bit.
module top;
  logic clk = 0; int checks = 0, errors = 0, step = 0;
  logic [199:0] init = '0, src = '0; bit [199:0] known_i, known_s; logic [8:0] at = 0; logic signed [8:0] sat = 0;

  // Each call of a recursive function has locals of its own: written before the inner call, read and written after it.
  // The arguments have known bits only; x and z come from a store in the function.
  function automatic logic [199:0] f_rec(int n, logic [199:0] i, s);
    logic [199:0] o, r; o = i; r = '0; o[170:20] = s[150:0] ^ 151'(n); o[31:28] = 4'b1xz0;
    if (n > 0) r = f_rec(n - 1, {i[198:0], ~i[199]}, {s[0], s[199:1]});
    o[99:10] = o[189:100]; return {o[0], o[199:1]} ^ r;
  endfunction
  function automatic logic [199:0] r_rec(int n, logic [199:0] i, s);
    logic [199:0] o, c; r_rec = '0;
    for (int m = n; m >= 0; m--) begin
      o = i; c = s ^ 200'(m); for (int k = 0; k <= 150; k++) o[k+20] = c[k]; o[31] = 1; o[30] = 1'bx; o[29] = 1'bz; o[28] = 0;
      c = o; for (int k = 0; k < 90; k++) o[k+10] = c[k+100];
      r_rec ^= {o[0], o[199:1]}; i = {i[198:0], ~i[199]}; s = {s[0], s[199:1]};
    end
  endfunction

  // The other elements of an unpacked array, the other members of a structure and the locals beside keep their bits.
  typedef struct packed { logic [66:0] p; logic [149:0] q; logic [66:0] r; } pqr_t;
  function automatic logic [599:0] f_elem(logic [149:0] i, logic [199:0] s);
    logic [149:0] a [0:3]; a[0] = i; a[1] = ~i; a[2] = i ^ 150'd5; a[3] = '1;
    a[1][140:50] = s[90:0]; a[2][219:80] = s[139:0]; a[3][100:-9] = s[109:0]; return {a[3], a[2], a[1], a[0]};
  endfunction
  function automatic logic [599:0] r_elem(logic [149:0] i, logic [199:0] s);
    logic [149:0] a, b, c; a = ~i; b = i ^ 150'd5; c = '1;
    for (int k = 50; k <= 140; k++) a[k] = s[k-50];
    for (int k = 80; k < 150; k++) b[k] = s[k-80];
    for (int k = 0; k <= 100; k++) c[k] = s[k+9];
    return {c, b, a, i};
  endfunction
  function automatic logic [483:0] f_near(logic [149:0] i, logic [199:0] s);
    pqr_t t; logic [66:0] lo, hi; logic [65:0] o; lo = i[66:0]; o = i[65:0]; hi = ~i[66:0]; t = {hi, i, lo};
    t.q[140:50] = s[90:0]; o[160:-20] = s[180:0]; return {t, hi, o, lo};
  endfunction
  function automatic logic [483:0] r_near(logic [149:0] i, logic [199:0] s);
    logic [149:0] q; logic [65:0] o; q = i;
    for (int k = 50; k <= 140; k++) q[k] = s[k-50];
    for (int k = 0; k < 66; k++) o[k] = s[k+20];
    return {~i[66:0], q, i[66:0], ~i[66:0], o, i[66:0]};
  endfunction

  // A signed local keeps its sign for the operators after the store.
  function automatic logic [133:0] f_sign(logic [129:0] i, logic signed [69:0] s);
    logic signed [129:0] o; o = i; o[129:60] = s; o[59:0] = s; return {o < 0, o / 2 < o, 2'(o > 5), o >>> 7};
  endfunction
  function automatic logic [133:0] r_sign(logic [129:0] i, logic signed [69:0] s);
    logic signed [129:0] o; o = i;
    for (int k = 0; k < 70; k++) o[k+60] = s[k];
    for (int k = 0; k < 60; k++) o[k] = s[k];
    return {o < 0, o / 2 < o, 2'(o > 5), o >>> 7};
  endfunction

  // A start with an x or z bit writes nothing, in a constant too; one outside the local writes the bits inside.
  localparam logic [8:0] BX = 9'b0000x0100;
  function automatic logic [199:0] f_at(logic [199:0] i, s, logic [8:0] b, logic signed [8:0] c);
    logic [199:0] o; o = i; o[b +: 70] = s[69:0]; o[BX +: 90] = s[89:0]; o[c +: 66] = s[199:134]; o[150:80] = o[80:10]; o[b -: 80] = s[99:20]; return o;
  endfunction
  function automatic logic [199:0] r_at(logic [199:0] i, s, logic [8:0] b, logic signed [8:0] c);
    logic [199:0] o, t; o = i;
    if (!$isunknown(b)) for (int k = 0; k < 70; k++) if (int'(b) + k < 200) o[int'(b)+k] = s[k];
    if (!$isunknown(c)) for (int k = 0; k < 66; k++) if (int'(c) + k >= 0 && int'(c) + k < 200) o[int'(c)+k] = s[k+134];
    t = o; for (int k = 0; k <= 70; k++) o[k+80] = t[k+10];
    if (!$isunknown(b)) for (int k = 0; k < 80; k++) if (int'(b) - 79 + k >= 0 && int'(b) - 79 + k < 200) o[int'(b)-79+k] = s[k+20];
    return o;
  endfunction

  // Runs f_NAME, with the wide stores, and r_NAME, its bit-by-bit reference, on the same arguments and compares
  // their W-bit results at each clock edge. ARGS is the argument list with its parentheses.
  `define PAIR(NAME, W, ARGS) \
    logic [W-1:0] a_``NAME, b_``NAME; always_comb a_``NAME = f_``NAME ARGS; always_comb b_``NAME = r_``NAME ARGS; \
    always @(posedge clk) begin checks++; if (a_``NAME !== b_``NAME) begin errors++; \
      $display("FAIL %s step %0d: %h, expected %h", `"NAME`", step, a_``NAME, b_``NAME); end end
  `PAIR(rec,  200, (step % 9, known_i, known_s))
  `PAIR(elem, 600, (init[149:0], src))
  `PAIR(near, 484, (init[149:0], src))
  `PAIR(sign, 134, (init[129:0], src[69:0]))
  `PAIR(at,   200, (init, src, at, sat))

  // Repeatable pseudo-random stimulus: a hash of the bit number and the step gives each bit its value.
  // Steps 0 to 15 have known bits only. From step 16 on, in odd steps, about one source bit in eight is x or z;
  // from step 24 on, in steps with bit 1 set, so is about one bit in eight of the initial value.
  initial begin
    for (step = 0; step < 48; step++) begin
      for (int k = 0; k < 200; k++) begin
        automatic int unsigned h = (k * 32'd2654435761) ^ (step * 32'd40503) ^ ((k * step) >> 3);
        init[k] = h[7]; src[k] = h[13];
        if (step >= 16 && step[0] && h[20:18] == 0) src[k] = h[9] ? 1'bx : 1'bz;
        if (step >= 24 && step[1] && h[24:22] == 0) init[k] = h[10] ? 1'bx : 1'bz;
      end
      // The two-state copies turn x and z into 0. The starts run through 0 to 511 and -256 to 255, so many stores
      // are partly or wholly outside the 200 bits; every fifth `at` and every seventh `sat` has one x or z bit.
      known_i = init; known_s = src; at = 9'(step * 37); sat = 9'(step * 53);
      if (step % 5 == 4) at[step % 9] = step[3] ? 1'bx : 1'bz;
      if (step % 7 == 6) sat[step % 8] = step[2] ? 1'bz : 1'bx;
      #1 clk = 1; #1 clk = 0;
    end
    $display("DONE: %0d checks, %0d errors", checks, errors);
    $finish;
  end
endmodule
