// §11.8.1, §11.6.1, §7.4.1, §11.5.1: members of a packed-array-of-struct
// formal's elements as operands. See formal_struct_elem_operands.rs.
package fseo_pkg;
  typedef struct packed {
    logic signed [4:0] s;
    logic        [4:0] u;
    logic        [8:0] w;
    logic [1:0][2:0]   arr;
    logic        [7:4] h;
    logic        [0:3] g;
  } e_t;
  typedef e_t [3:0] a_t;
  // A signed member with an unsigned one is unsigned (§11.8.1).
  function automatic logic signed [31:0] f_add(a_t a, int i);
    return a[i].s + a[i].u;
  endfunction
  function automatic logic signed [31:0] f_mul(a_t a, int i);
    return a[i].s * a[i].u;
  endfunction
  function automatic logic signed [31:0] f_sra(a_t a, int i);
    return (a[i].s >>> 1) + a[i].u;
  endfunction
  // Alone, a signed member extends with its sign.
  function automatic logic signed [31:0] f_sgn(a_t a, int i);
    return a[i].s + 5'sd1;
  endfunction
  // The operands widen to the 64-bit context before the subtraction (§11.6.1).
  function automatic logic [63:0] f_wide(a_t a, int i);
    return (a[i].u - a[i].w) >> 1;
  endfunction
  // Selects on members whose labels are not [w-1:0] (§7.4.1, §11.5.1).
  function automatic logic [31:0] f_arr1(a_t a, int i);
    return a[i].arr[1];
  endfunction
  function automatic logic [31:0] f_arrj(a_t a, int i, int j);
    return a[i].arr[j];
  endfunction
  function automatic logic [31:0] f_arrc(a_t a);
    return a[2].arr[1];
  endfunction
  function automatic logic [31:0] f_arrr(a_t a, int i);
    return a[i].arr[1:1];
  endfunction
  function automatic logic [31:0] f_hup(a_t a, int i);
    return a[i].h[4+:2];
  endfunction
  function automatic logic [31:0] f_h5(a_t a, int i);
    return a[i].h[5];
  endfunction
  function automatic logic [31:0] f_g1(a_t a, int i);
    return a[i].g[1];
  endfunction
endpackage

module fseo_check;
  import fseo_pkg::*;
  a_t x;
  int i, j;
  logic clk = 0;
  logic signed [31:0] add, mul, sra, sgn;
  logic [63:0] wide;
  logic [31:0] arr1, arrj, arrc, arrr, hup, h5, g1;
  always @(posedge clk) begin
    add  <= f_add(x, i);
    mul  <= f_mul(x, i);
    sra  <= f_sra(x, i);
    sgn  <= f_sgn(x, i);
    wide <= f_wide(x, i);
    arr1 <= f_arr1(x, i);
    arrj <= f_arrj(x, i, j);
    arrc <= f_arrc(x);
    arrr <= f_arrr(x, i);
    hup  <= f_hup(x, i);
    h5   <= f_h5(x, i);
    g1   <= f_g1(x, i);
  end
  initial begin
    for (int k = 0; k < 6; k++) begin
      i = k % 4;
      j = k / 2 % 2;
      x = 136'h9a_35c7_e1f2_b86d_0f3a_7c1e_5d29_b4c8 * (k + 3) ^ {136{k[0]}};
      #1 clk = 1;
      #1 clk = 0;
      #1;
      $display("k%0d: add=%0d mul=%0d sra=%0d sgn=%0d wide=%h", k, add, mul, sra, sgn, wide);
      $display("k%0d: arr1=%h arrj=%h arrc=%h arrr=%h hup=%h h5=%h g1=%h", k, arr1, arrj, arrc,
               arrr, hup, h5, g1);
    end
    $display("FORMAL_STRUCT_ELEM_OPERANDS_DONE");
    $finish;
  end
endmodule
