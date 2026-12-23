// §10.4.1, §12.4, §12.5, §7.4.6: a variable preset to x or z (or left at its
// x default) and overwritten on only some paths reads x or z on the paths
// that skip the overwrite. Each step toggles c, d and s and changes a and b,
// so a value left over from the step before differs from x.
module top;
  logic clk = 0;
  logic c, d;
  logic [1:0] s;
  logic [2:0] n, kx;
  logic [7:0] a, b;
  logic [7:0] r [32];
  logic [127:0] w;
  logic [31:0] e [3];
  function automatic logic [7:0] f_preset(input logic c, input logic [7:0] a);
    f_preset = 'x;
    if (c) f_preset = a;
  endfunction
  function automatic logic [7:0] f_local(input logic c, input logic [7:0] a);
    logic [7:0] y;
    y = 8'bx;
    if (c) y = a;
    return y ^ 8'h0f;
  endfunction
  function automatic logic [7:0] f_nodefault(input logic [1:0] s, input logic [7:0] a);
    case (s)
      2'd0: f_nodefault = a;
      2'd1: f_nodefault = ~a;
    endcase
  endfunction
  function automatic logic [31:0] f_logic_index(input logic [7:0] v);
    logic [31:0] k [3];
    k[0] = v; k[1] = v + 1; k[2] = v + 2;
    return k[v[1:0]];
  endfunction
  function automatic logic [31:0] f_x_index(input logic [7:0] v, input logic c);
    logic [31:0] k [2];
    k[0] = v; k[1] = ~v;
    return k[c ? 1'bx : v[0]];
  endfunction
  // An if without else.
  always_comb begin
    automatic logic [7:0] y;
    y = 'x;
    if (c) y = a;
    r[0] = y;
  end
  // A case without default.
  always_comb begin
    automatic logic [7:0] y;
    y = 'x;
    case (s)
      2'd0: y = a;
      2'd1: y = b;
    endcase
    r[1] = y;
  end
  // The x on the else path only.
  always_comb begin
    automatic logic [7:0] y;
    if (c) y = 'x;
    else y = a;
    r[2] = y;
  end
  // The declaration's own x default.
  always_comb begin
    automatic logic [7:0] y;
    if (c) y = a;
    r[3] = y;
  end
  // z, and a constant of x, z, 0 and 1 bits.
  always_comb begin
    automatic logic [7:0] y;
    y = 'z;
    if (c) y = a;
    r[4] = y;
  end
  always_comb begin
    automatic logic [7:0] y;
    y = 8'b1x0z_1x0z;
    if (c) y = a;
    r[5] = y;
  end
  // The preset in an outer branch, and two nested ifs.
  always_comb begin
    automatic logic [7:0] y;
    if (c) begin
      y = 'x;
      if (d) y = a;
    end else y = b;
    r[6] = y;
  end
  always_comb begin
    automatic logic [7:0] y;
    y = 'x;
    if (c) begin
      if (d) y = a;
    end
    r[7] = y;
  end
  // An else-if chain whose last arm reads the preset.
  always_comb begin
    automatic logic [7:0] y;
    y = 'x;
    if (c) y = a;
    else if (d) y = b;
    else y = y ^ 8'h55;
    r[8] = y;
  end
  // A loop: the preset before it, and inside it.
  always_comb begin
    automatic logic [7:0] y;
    y = 'x;
    for (int i = 0; i < n; i++) if (s == i[1:0]) y = a + 8'(i);
    r[9] = y;
  end
  always_comb begin
    automatic logic [7:0] y, acc;
    acc = 0;
    for (int i = 0; i < n; i++) begin
      y = 'x;
      if (i[0] == c) y = 8'(i);
      acc = acc + 8'(y === 8'bx);
    end
    r[10] = acc;
  end
  // Only some bits preset: a part-select and a concatenation.
  always_comb begin
    automatic logic [7:0] y;
    y = a;
    y[7:4] = 4'bx;
    if (c) y[7:4] = b[3:0];
    r[11] = y;
  end
  always_comb begin
    automatic logic [3:0] p, q;
    {p, q} = {4'bx, 4'bz};
    if (c) p = a[3:0];
    if (d) q = b[3:0];
    r[12] = {p, q};
  end
  // The joined register read in a condition.
  always_comb begin
    automatic logic [7:0] y;
    y = 'x;
    if (c) y = a;
    if (y[0] === 1'bx) r[13] = 8'hee;
    else r[13] = y;
  end
  // Results and locals of functions called from continuous assignments.
  assign r[14] = f_preset(c, a);
  assign r[15] = f_local(c, a);
  assign r[16] = f_nodefault(s, a);
  assign e[0] = 0;
  assign e[1] = f_logic_index(a);
  assign e[2] = f_x_index(a, c);
  // A blocking temporary in a clocked block.
  always @(posedge clk) begin
    automatic logic [7:0] t;
    t = 'x;
    if (c) t = a;
    r[17] <= t;
  end
  // A wide x replicate.
  always_comb begin
    automatic logic [127:0] y;
    y = {128{1'bx}};
    if (c) y = {16{a}};
    w = y;
  end
  // Controls: the preset overwritten before the branch, a signal preset,
  // and 0 and 1 fills.
  always_comb begin
    automatic logic [7:0] y;
    y = 'x;
    y = a ^ 8'h01;
    if (c) y = a;
    r[18] = y;
  end
  always_comb begin
    r[19] = 'x;
    case (s)
      2'd0: r[19] = a;
      2'd1: r[19] = b;
    endcase
  end
  always_comb begin
    automatic logic [7:0] y;
    y = '0;
    if (c) y = a;
    r[20] = y;
  end
  always_comb begin
    automatic logic [7:0] y;
    y = '1;
    if (c) y = a;
    r[21] = y;
  end
  // unique and priority forms.
  always_comb begin
    automatic logic [7:0] y;
    y = 'x;
    unique case (s)
      2'd0: y = a;
      2'd1: y = b;
    endcase
    r[22] = y;
  end
  always_comb begin
    automatic logic [7:0] y;
    y = 'x;
    priority case (1'b1)
      c: y = a;
      d: y = b;
    endcase
    r[23] = y;
  end
  always_comb begin
    automatic logic [7:0] y;
    y = 'x;
    unique if (c) y = a;
    else if (d) y = b;
    r[24] = y;
  end
  always_comb begin
    automatic logic [7:0] y;
    y = 'x;
    priority if (c) y = a;
    r[25] = y;
  end
  // A priority encoder: the preset, then a loop with a conditional store.
  always_comb begin
    automatic logic [7:0] y;
    y = 'x;
    for (int i = 0; i < 4; i++) if (b[i] & c) y = 8'(i);
    r[26] = y;
  end
  // x only in the else arm.
  always_comb begin
    automatic logic [7:0] y;
    if (c) y = a;
    else y = 'x;
    r[27] = y;
  end
  // A nested if in a loop whose break skips the write.
  always_comb begin
    automatic logic [7:0] y;
    y = 'x;
    for (int i = 0; i < 4; i++) begin
      if (b[i]) break;
      if (c) begin
        if (d) y = a + 8'(i);
      end
    end
    r[28] = y;
  end
  // A block's array read at an out-of-range and at an x index.
  always @(posedge clk) begin
    automatic logic [7:0] g [4];
    for (int i = 0; i < 4; i++) g[i] = a ^ 8'(i);
    r[29] = g[n];
  end
  always @(posedge clk) begin
    automatic logic [7:0] g [4];
    for (int i = 0; i < 4; i++) g[i] = b ^ 8'(i);
    r[30] = g[kx];
  end
  // A chain of copies in a loop, against program order.
  always_comb begin
    automatic logic [7:0] y, z, t;
    y = a;
    z = b;
    t = a ^ b;
    for (int i = 0; i < n; i++) begin
      t = z;
      z = y;
      y = 'x;
    end
    r[31] = t;
  end
  initial begin
    for (int k = 0; k < 8; k++) begin
      c = k[0] ^ k[2];
      d = k[1];
      s = 2'(k + k / 4);
      n = 3'(k % 4 + 1);
      kx = d ? 3'bxxx : 3'(s);
      a = 8'h31 + 8'(k * 17);
      b = 8'h0f ^ 8'(k * 3);
      #1 clk = 1;
      #1 clk = 0;
      #1;
      $display("T|%0d %b%b %0d %0d %h %h | %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h | %h %h %h | %h %h %h %h | %h | %h %h %h %h %h | %h %h %h %h %h", k, c, d, s, n, a, b,
               r[0], r[1], r[2], r[3], r[4], r[5], r[6], r[7], r[8], r[9], r[10], r[11], r[12], r[13], r[14], r[15], r[16], r[17],
               e[0], e[1], e[2], r[18], r[19], r[20], r[21], w, r[22], r[23], r[24], r[25], r[26],
               r[27], r[28], r[29], r[30], r[31]);
    end
    $finish;
  end
endmodule
