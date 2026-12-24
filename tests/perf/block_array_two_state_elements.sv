// §6.11.1, §7.2.1, §7.4.6: an element of a block's array whose type is a
// 2-state packed struct, packed array or enum holds no x or z, and a read at
// an x, z or out-of-range index gives 0; an element of a 4-state type keeps
// x and z. The arrays are declared in an always block, in tasks that one
// `case` arm or another inlines, and in a class method. Each step moves the
// index k, which is x, z or out of range on some steps; kv is a valid index
// on every step. Rows 0 to 9 of `r` (stores at a constant index, reads at a
// run-time one) and `q` (the reverse) are, by element type: a bit struct, a
// bit enum, a bit packed array, a struct of logic and bit, an int enum, a
// signed bit struct, bit [7:0], byte, int and logic [7:0]. `u` collects
// compound assignments and increments (rows 0 to 3), the tasks (4, 5), the
// class method (6, 7) and member stores and reads (8, 9).
module top;
  typedef struct packed { bit [3:0] h; bit [3:0] l; } bs_t;
  typedef enum bit [2:0] {A, B, C} be_t;
  typedef bit [1:0][3:0] bp_t;
  typedef struct packed { logic [3:0] h; bit [3:0] l; } mx_t;
  typedef enum int {IA = 3, IB = -2} ie_t;
  typedef struct packed signed { bit [3:0] h; bit [3:0] l; } ss_t;
  class Cm;
    function logic [7:0] m(input logic [7:0] v, input logic [2:0] k);
      bs_t a [4];
      for (int j = 0; j < 4; j++) a[j] = 8'h11;
      a[k[1:0]] = v;
      return a[k];
    endfunction
    function logic [7:0] mb(input logic [7:0] v, input logic [2:0] k);
      logic [7:0] o;
      begin
        bs_t a [4];
        for (int j = 0; j < 4; j++) a[j] = 8'h11;
        a[k[1:0]] = v;
        o = a[k];
      end
      return o;
    endfunction
  endclass
  task automatic t4(input logic [7:0] v, input logic [1:0] kk, output logic [7:0] o);
    begin
      logic [7:0] g [4];
      for (int j = 0; j < 4; j++) g[j] = v;
      o = g[kk];
    end
  endtask
  task automatic t2(input logic [7:0] v, input logic [1:0] kk, input logic [2:0] k,
                    output logic [7:0] o);
    begin
      bs_t a [4];
      for (int j = 0; j < 4; j++) a[j] = 8'h11;
      a[kk] = v;
      o = a[k];
    end
  endtask
  logic clk = 0;
  logic [7:0] v, v2;
  logic [2:0] k;
  logic [1:0] kv;
  logic [1:0] sel;
  logic [7:0] r [10], q [10], u [10];
  Cm obj = new;
  always @(posedge clk) begin
    automatic bs_t a [4];
    automatic be_t e [4];
    automatic bp_t p [4];
    automatic mx_t m [4];
    automatic ie_t i [4];
    automatic ss_t s [4];
    automatic bit [7:0] w [4];
    automatic byte y [4];
    automatic int n [4];
    automatic logic [7:0] g [4];
    for (int j = 0; j < 4; j++) begin
      a[j] = 1; e[j] = B; p[j] = 1; m[j] = 1; i[j] = IA; s[j] = 1; w[j] = 1; y[j] = 1; n[j] = 1;
      g[j] = 1;
    end
    a[1] = v; e[1] = be_t'(v[2:0]); p[1] = v; m[1] = v; i[1] = ie_t'(v); s[1] = v; w[1] = v;
    y[1] = v; n[1] = v; g[1] = v;
    r[0] = a[k]; r[1] = e[k]; r[2] = p[k]; r[3] = m[kv]; r[4] = i[k]; r[5] = s[k]; r[6] = w[k];
    r[7] = y[k]; r[8] = n[k]; r[9] = g[kv];
    a[k[1:0]] = v; e[k[1:0]] = be_t'(v[2:0]); p[k[1:0]] = v; m[kv] = v;
    i[k[1:0]] = ie_t'(v); s[k[1:0]] = v; w[k[1:0]] = v; y[k[1:0]] = v; n[k[1:0]] = v;
    g[kv] = v;
    q[0] = a[2]; q[1] = e[2]; q[2] = p[2]; q[3] = m[2]; q[4] = i[2]; q[5] = s[2]; q[6] = w[2];
    q[7] = y[2]; q[8] = n[2]; q[9] = g[2];
  end
  // Compound assignment and increment.
  always @(posedge clk) begin
    automatic bs_t a [4];
    for (int j = 0; j < 4; j++) a[j] = v;
    a[k[1:0]] += v2;
    a[1] += 8'd1;
    a[k[1:0]]++;
    a[2]++;
    u[0] = a[0]; u[1] = a[1]; u[2] = a[2]; u[3] = a[3];
  end
  // A 4-state array in one arm, a 2-state one in the other.
  always @(posedge clk) begin
    case (sel)
      2'd0: t4(v, kv, u[4]);
      default: t2(v, k[1:0], k, u[4]);
    endcase
    case (sel)
      2'd1: t4(v, kv, u[5]);
      default: t2(v, k[1:0], k, u[5]);
    endcase
  end
  always @(posedge clk) begin
    u[6] = obj.m(v, k);
    u[7] = obj.mb(v, k);
  end
  // Member stores and reads of an element.
  always @(posedge clk) begin
    automatic bs_t a [4];
    for (int j = 0; j < 4; j++) a[j] = 8'h11;
    a[k[1:0]].h = v[7:4];
    a[2].l = v[3:0];
    u[8] = a[k[1:0]];
    u[9] = {4'h0, a[k].l};
  end
  initial begin
    v = 8'b1x0z_01x1;
    for (int c = 0; c < 6; c++) begin
      case (c)
        0: k = 1;
        1: k = 2;
        2: k = 3'bx;
        3: k = 5;
        4: k = 3'b0z1;
        default: k = 0;
      endcase
      kv = 2'(c % 4);
      sel = 2'(c % 3);
      v2 = c[0] ? 8'b0000_00x1 : 8'h03;
      #1 clk = 1;
      #1 clk = 0;
      #1;
      for (int j = 0; j < 10; j++) $display("T|%0d %0d %b %b %b", c, j, r[j], q[j], u[j]);
    end
    $finish;
  end
endmodule
