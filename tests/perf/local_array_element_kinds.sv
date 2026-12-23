// §6.11.1, §7.4, §7.4.6, §11.8.1: the elements of a compiled function's
// local array keep the sign and the 2-state-ness of the element type. e1 to
// e7 store into a signed array (`byte`, `shortint`, `integer`,
// `logic signed [7:0]`) and read the element back into a wider context: by
// a constant and a run-time index, in foreach, through `return`, `>>>`, a
// comparison and a call. e8 writes and reads an `int` array at an x index:
// the store does nothing and the read gives 0. e9 reads a 2-state packed
// struct array out of range (0); e10 is an unsigned array. e11 to e16 are
// arrays of types with a sign but no integral kind (§6.19, §7.2.1): enums
// (a typedef of one, an `int` base, no base, a typedef base), signed packed
// structs (4-state and 2-state) and a signed packed array. e17 and e18
// declare two arrays in a loop body, of different signs. Each line holds
// the compiled values (a continuous assignment and a clocked block) and,
// after `|`, the interpreter's (the initial block's call).
module top;
  typedef struct packed { bit [3:0] h; bit [3:0] l; } bs_t;
  typedef enum logic signed [3:0] {M1 = -1, Z0 = 0, P3 = 3} es_t;
  typedef es_t es2_t;
  typedef enum int {IA = -5, IB = 7} ei_t;
  typedef enum {NA = -3, NB = 4} en_t;
  typedef byte sb_t;
  typedef enum sb_t {BA = -5, BB = 7} eb_t;
  typedef struct packed signed { logic [3:0] a; logic [3:0] b; } ss_t;
  typedef struct packed signed { bit [3:0] a; bit [3:0] b; } ss2_t;
  function automatic int h(input int x);
    return x;
  endfunction
  function automatic logic [31:0] e1(input logic [7:0] v, input logic [1:0] k);
    byte a [2];
    int c;
    a[1] = v;
    c = a[1];
    return c;
  endfunction
  function automatic logic [31:0] e2(input logic [7:0] v, input logic [1:0] k);
    byte a [4];
    foreach (a[j]) a[j] = v + 8'(j);
    return a[k];
  endfunction
  function automatic logic [31:0] e3(input logic [7:0] v, input logic [1:0] k);
    shortint a [2];
    a[0] = {v, v};
    a[1] = v;
    return {30'b0, a[0] < 0, a[1] < 0};
  endfunction
  function automatic logic [31:0] e4(input logic [7:0] v, input logic [1:0] k);
    byte a [2];
    a[k[0]] = v;
    return 32'(a[k[0]] >>> 2);
  endfunction
  function automatic logic [31:0] e5(input logic [7:0] v, input logic [1:0] k);
    integer a [2];
    a[0] = $signed(v);
    a[1] = a[0] / 2;
    return a[k[1]];
  endfunction
  function automatic logic [31:0] e6(input logic [7:0] v, input logic [1:0] k);
    logic signed [7:0] a [3];
    a[0] = v; a[1] = ~v; a[2] = v ^ 8'h0f;
    return a[k % 3] * 2;
  endfunction
  function automatic logic [31:0] e7(input logic [7:0] v, input logic [1:0] k);
    byte a [2];
    a[1] = v;
    return h(a[1]);
  endfunction
  function automatic logic [31:0] e8(input logic [7:0] v, input logic [1:0] k);
    int c [2];
    c[0] = 7; c[1] = 9;
    c[v[0]] = 5;
    return c[v[0]];
  endfunction
  function automatic logic [31:0] e9(input logic [7:0] v, input logic [1:0] k);
    bs_t a [3];
    a[0] = v; a[1] = ~v; a[2] = 8'h5a;
    return a[k];
  endfunction
  function automatic logic [31:0] e10(input logic [7:0] v, input logic [1:0] k);
    bit [7:0] a [2];
    int c;
    a[1] = v;
    c = a[1];
    return c;
  endfunction
  function automatic logic [31:0] e11(input logic [7:0] v, input logic [1:0] k);
    es2_t a [2];
    int c;
    a[1] = es2_t'(v[3:0]);
    c = a[1];
    return {c[15:0], 15'b0, a[1] < 0};
  endfunction
  function automatic logic [31:0] e12(input logic [7:0] v, input logic [1:0] k);
    ei_t a [2];
    a[0] = ei_t'($signed(v));
    return (a[k[0]] < 0) ? 1 : 2;
  endfunction
  function automatic logic [31:0] e13(input logic [7:0] v, input logic [1:0] k);
    en_t a [2];
    a[1] = en_t'($signed(v));
    return a[1] / 2;
  endfunction
  function automatic logic [31:0] e14(input logic [7:0] v, input logic [1:0] k);
    eb_t a [2];
    a[0] = eb_t'(v);
    return a[0] >>> 2;
  endfunction
  function automatic logic [31:0] e15(input logic [7:0] v, input logic [1:0] k);
    ss_t a [2];
    ss2_t b [2];
    a[1] = v;
    b[k[0]] = v;
    return {8'(a[1] >>> 1), 8'(b[k[0]] >>> 2), 7'b0, a[1] < 0, 7'b0, b[k[0]] < 0};
  endfunction
  function automatic logic [31:0] e16(input logic [7:0] v, input logic [1:0] k);
    logic signed [1:0][3:0] p [2];
    int c;
    p[k[0]] = v;
    c = p[k[0]];
    return c;
  endfunction
  function automatic logic [31:0] e17(input logic [7:0] v, input logic [1:0] k);
    int r;
    r = 0;
    for (int i = 0; i < 4; i++) begin
      byte a [2];
      int unsigned c [2];
      a[0] = v * i;
      a[1] = a[0] - 100;
      c[0] = a[0];
      c[1] = a[1];
      r = r * 13 + a[1] + c[0] + (a[0] * a[1]);
    end
    return r;
  endfunction
  function automatic logic [31:0] e18(input logic [7:0] v, input logic [1:0] k);
    int r;
    r = 0;
    for (int i = 0; i < 2; i++) begin
      es_t e [2];
      ss_t s [2];
      e[i] = es_t'(v[3:0] + i);
      s[i] = v + i;
      r = r * 7 + (e[i] < 0) + (s[i] < 0) * 2 + e[i] * 5 + s[i] / 2;
    end
    return r;
  endfunction
  logic clk = 0;
  logic [7:0] v;
  logic [1:0] k;
  logic [31:0] c [19];
  logic [31:0] q [19];
  assign c[1] = e1(v, k); assign c[2] = e2(v, k); assign c[3] = e3(v, k); assign c[4] = e4(v, k); assign c[5] = e5(v, k);
  assign c[6] = e6(v, k); assign c[7] = e7(v, k); assign c[8] = e8(v, k); assign c[9] = e9(v, k); assign c[10] = e10(v, k);
  assign c[11] = e11(v, k); assign c[12] = e12(v, k); assign c[13] = e13(v, k); assign c[14] = e14(v, k);
  assign c[15] = e15(v, k); assign c[16] = e16(v, k); assign c[17] = e17(v, k); assign c[18] = e18(v, k);
  always @(posedge clk) begin
    q[1] <= e1(v, k); q[2] <= e2(v, k); q[3] <= e3(v, k); q[4] <= e4(v, k); q[5] <= e5(v, k);
    q[6] <= e6(v, k); q[7] <= e7(v, k); q[8] <= e8(v, k); q[9] <= e9(v, k); q[10] <= e10(v, k);
    q[11] <= e11(v, k); q[12] <= e12(v, k); q[13] <= e13(v, k); q[14] <= e14(v, k);
    q[15] <= e15(v, k); q[16] <= e16(v, k); q[17] <= e17(v, k); q[18] <= e18(v, k);
  end
  initial begin
    for (int n = 0; n < 8; n++) begin
      case (n)
        0: v = 8'h81; 1: v = 8'b1x000001; 2: v = 8'b1z000010; 3: v = 8'h7f;
        4: v = 8'b1000000x; 5: v = 8'hff; 6: v = 8'b0x1z0101; 7: v = 8'hc4;
      endcase
      k = 2'(n + n / 4);
      #1 clk = 1;
      #1 clk = 0;
      #1;
      $display("T|e1 %0d %h %h | %h", n, c[1], q[1], e1(v, k));
      $display("T|e2 %0d %h %h | %h", n, c[2], q[2], e2(v, k));
      $display("T|e3 %0d %h %h | %h", n, c[3], q[3], e3(v, k));
      $display("T|e4 %0d %h %h | %h", n, c[4], q[4], e4(v, k));
      $display("T|e5 %0d %h %h | %h", n, c[5], q[5], e5(v, k));
      $display("T|e6 %0d %h %h | %h", n, c[6], q[6], e6(v, k));
      $display("T|e7 %0d %h %h | %h", n, c[7], q[7], e7(v, k));
      $display("T|e8 %0d %h %h | %h", n, c[8], q[8], e8(v, k));
      $display("T|e9 %0d %h %h | %h", n, c[9], q[9], e9(v, k));
      $display("T|e10 %0d %h %h | %h", n, c[10], q[10], e10(v, k));
      $display("T|e11 %0d %h %h | %h", n, c[11], q[11], e11(v, k));
      $display("T|e12 %0d %h %h | %h", n, c[12], q[12], e12(v, k));
      $display("T|e13 %0d %h %h | %h", n, c[13], q[13], e13(v, k));
      $display("T|e14 %0d %h %h | %h", n, c[14], q[14], e14(v, k));
      $display("T|e15 %0d %h %h | %h", n, c[15], q[15], e15(v, k));
      $display("T|e16 %0d %h %h | %h", n, c[16], q[16], e16(v, k));
      $display("T|e17 %0d %h %h | %h", n, c[17], q[17], e17(v, k));
      $display("T|e18 %0d %h %h | %h", n, c[18], q[18], e18(v, k));
    end
    $finish;
  end
endmodule
