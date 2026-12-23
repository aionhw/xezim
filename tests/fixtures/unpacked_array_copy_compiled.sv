// §7.6: whole fixed-size unpacked-array copies, blocking and nonblocking,
// compiled element by element (aionhw/xezim#2461). Elements correspond
// left to right, whatever the declared direction or bounds. Every case
// checks itself and prints FAIL on a mismatch; the last line is PASS.
// +COUNT runs the hot always_comb copy many times (fallback check).

typedef struct packed { logic [3:0] hi; logic [3:0] lo; } pair_t;

module cpy (input logic clk, input logic [7:0] seed, output int errors);
  logic [7:0] s_desc [3:0], d_desc [3:0];
  logic [7:0] s_asc [0:3], d_from_asc [3:0];
  logic [7:0] s_off [1:4], d_off [5:2];
  logic [7:0] c_nxt [3:0], c_pf [3:0];
  logic [7:0] n_a [2:0], n_b [2:0];
  logic signed [7:0] sg_s [1:0], sg_d [1:0];
  pair_t ps [1:0], pd [1:0];
  logic [7:0] one_s [0:0], one_d [0:0];
  int i2_s [1:0], i2_d [1:0];
  logic [7:0] neg_s [-1:1], neg_d [-1:1];
  logic [7:0] m2_s [1:0][1:0], m2_d [1:0][1:0];

  // always_comb next-state copy, then an element override (the #2461 shape).
  always_comb begin
    c_nxt = c_pf;
    c_nxt[0] = c_pf[0] + 8'd1;
  end
  logic rst = 0;
  initial begin #2 rst = 1; #1 rst = 0; end
  always_ff @(posedge clk, posedge rst)
    if (rst) for (int i = 0; i < 4; i++) c_pf[i] <= 8'(i) * 8'd16;
    else c_pf <= c_nxt;

  task automatic check(string what, logic [7:0] got, logic [7:0] exp);
    if (got !== exp) begin
      $display("FAIL %m %s: got %h expected %h", what, got, exp);
      errors++;
    end
  endtask

  initial begin
    errors = 0;
    for (int i = 0; i < 4; i++) begin
      s_desc[i] = seed + 8'(i);
      s_asc[i] = 8'h10 + 8'(i);
      s_off[i + 1] = 8'h20 + 8'(i);
    end
    // Same shape and direction.
    d_desc = s_desc;
    for (int i = 0; i < 4; i++) check("desc", d_desc[i], seed + 8'(i));
    // Ascending source into a descending target: leftmost to leftmost.
    d_from_asc = s_asc;
    check("asc->desc [3]", d_from_asc[3], 8'h10);
    check("asc->desc [0]", d_from_asc[0], 8'h13);
    // Different bounds, opposite directions.
    d_off = s_off;
    check("off [5]", d_off[5], 8'h20);
    check("off [2]", d_off[2], 8'h23);
`ifndef VERILATOR
    // x and z travel with the element.
    s_desc[2] = 8'bx1z0_1010;
    d_desc = s_desc;
    check("xz", d_desc[2], 8'bx1z0_1010);
    s_desc[2] = seed + 8'd2;
`endif
    // A later element write wins over the copy.
    d_desc = s_desc;
    d_desc[1] = 8'hEE;
    check("override", d_desc[1], 8'hEE);
    check("override keeps", d_desc[3], seed + 8'd3);
    // Signed elements keep their value.
    sg_s[1] = -8'sd3; sg_s[0] = 8'sd5;
    sg_d = sg_s;
    if (sg_d[1] != -3 || sg_d[0] != 5) begin
      $display("FAIL %m signed: %0d %0d", sg_d[1], sg_d[0]); errors++;
    end
    // Packed-struct elements.
    ps[1] = '{hi: 4'hA, lo: 4'h5}; ps[0] = '{hi: 4'h3, lo: 4'hC};
    pd = ps;
    check("struct [1]", pd[1], 8'hA5);
    check("struct [0].lo", {4'h0, pd[0].lo}, 8'h0C);
    // One element.
    one_s[0] = 8'h42; one_d = one_s;
    check("one", one_d[0], 8'h42);
    // 2-state elements.
    i2_s[0] = 7; i2_s[1] = -1; i2_d = i2_s;
    if (i2_d[0] != 7 || i2_d[1] != -1) begin
      $display("FAIL %m int: %0d %0d", i2_d[0], i2_d[1]); errors++;
    end
    // Negative bounds and two dimensions keep the general path.
    neg_s[-1] = 8'h01; neg_s[0] = 8'h02; neg_s[1] = 8'h03;
    neg_d = neg_s;
    check("neg [-1]", neg_d[-1], 8'h01);
    check("neg [1]", neg_d[1], 8'h03);
    m2_s[1][0] = 8'h5A; m2_s[0][1] = 8'hA5;
    m2_d = m2_s;
    check("2d [1][0]", m2_d[1][0], 8'h5A);
    check("2d [0][1]", m2_d[0][1], 8'hA5);
    // Nonblocking: a whole copy and an element NBA after it (last wins),
    // and a swap (both sides sampled before either updates).
    for (int i = 0; i < 3; i++) begin n_a[i] = 8'(i); n_b[i] = 8'h80 + 8'(i); end
    n_a <= n_b;
    n_b <= n_a;
    n_a[1] <= 8'hCC;
    #0;
    #1;
    check("nba swap a[2]", n_a[2], 8'h82);
    check("nba swap b[2]", n_b[2], 8'h02);
    check("nba last wins", n_a[1], 8'hCC);
  end
endmodule

// Element types with their own storage or copy rules, in blocks that compile
// (an initial block alone does not show a wrong compiled copy).
typedef struct { int a; logic [3:0] b; } us_t;
class box; int v; function new(int x); v = x; endfunction endclass

module kinds (output int errors);
  logic clk = 0;
  us_t us [1:0], uc [1:0], un [1:0];
  string ss [1:0], sc [1:0], sn [1:0];
  real rs [1:0], rc [1:0], rn [1:0];
  box hs [1:0], hn [1:0];
  always_comb uc = us;
  always_comb sc = ss;
  always_comb rc = rs;
  always @(posedge clk) begin un <= us; sn <= ss; rn <= rs; hn <= hs; end
  initial begin
    errors = 0;
    for (int k = 1; k < 4; k++) begin
      #1;
      us[1].a = 10 * k; us[1].b = 4'(k); us[0].a = -k; us[0].b = 4'(k + 8);
      ss[1] = $sformatf("one%0d", k); ss[0] = $sformatf("a longer string %0d", k);
      rs[1] = k + 0.5; rs[0] = -k - 0.25;
      hs[1] = new(k); hs[0] = new(100 + k);
      #1 clk = 1;
      #1 clk = 0;
      if (uc[1].a != 10 * k || uc[1].b != 4'(k) || uc[0].a != -k || uc[0].b != 4'(k + 8)) begin
        $display("FAIL struct comb k=%0d", k); errors++;
      end
      if (un[1].a != 10 * k || un[1].b != 4'(k) || un[0].a != -k || un[0].b != 4'(k + 8)) begin
        $display("FAIL struct nba k=%0d", k); errors++;
      end
      if (sc[1] != ss[1] || sc[0] != ss[0] || sn[1] != ss[1] || sn[0] != ss[0]) begin
        $display("FAIL string k=%0d", k); errors++;
      end
      if (rc[1] != rs[1] || rc[0] != rs[0] || rn[1] != rs[1] || rn[0] != rs[0]) begin
        $display("FAIL real k=%0d", k); errors++;
      end
      if (hn[1] != hs[1] || hn[0] != hs[0] || hn[0].v != 100 + k) begin
        $display("FAIL handle k=%0d", k); errors++;
      end
    end
  end
endmodule

module top;
  logic clk = 0;
  int e0, e1, e2, et = 0;
  int unsigned count = 4;
  logic [7:0] t_s [1:0], t_d [1:0], t4 [3:0];

  cpy u0 (.clk(clk), .seed(8'h00), .errors(e0));
  kinds u2 (.errors(e2));
  cpy u1 (.clk(clk), .seed(8'h40), .errors(e1));

  initial begin
    if ($test$plusargs("COUNT")) count = 20000;
    #5;
    // A hierarchical source, read from the top.
    t4 = u1.d_desc;
    if (t4[1] !== 8'hEE || t4[0] !== 8'h40) begin
      $display("FAIL top hier: %h %h", t4[1], t4[0]); et++;
    end
    // A plain top-level copy.
    t_s[1] = 8'h77; t_s[0] = 8'h66; t_d = t_s;
    if (t_d[1] !== 8'h77 || t_d[0] !== 8'h66) begin
      $display("FAIL top: %h %h", t_d[1], t_d[0]); et++;
    end
    repeat (count) begin #1 clk = 1; #1 clk = 0; end
    #1;
    // Each clock the always_comb copy carries c_pf over and bumps [0].
    if (u0.c_pf[0] !== 8'(count) || u0.c_pf[3] !== 8'h30 || u1.c_pf[2] !== 8'h20) begin
      $display("FAIL comb: %h %h %h", u0.c_pf[0], u0.c_pf[3], u1.c_pf[2]); et++;
    end
    if (e0 + e1 + e2 + et == 0) $display("PASS");
    else $display("FAIL errors=%0d", e0 + e1 + e2 + et);
    $finish;
  end
endmodule
