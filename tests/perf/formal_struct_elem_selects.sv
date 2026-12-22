// §7.4.1, §11.5.1, §11.6.1: selects on members of the elements of a
// packed-array-of-struct formal. See formal_struct_elem_selects.rs.
package fses_pkg;
  typedef struct packed {
    logic [8:0]      lo;
    logic [0:15]     up;
    logic signed [8:0] sg;
    logic [7:4]      h;
    logic [1:0][2:0] arr;
  } e_t;
  typedef e_t [0:3] a_t;
  // Bit select of an ascending member, in a comparison sized to 16 bits.
  function automatic logic [7:0] f_cmp(a_t a, int i, int j);
    return (a[j].up[0] - a[j].up) >= (a[1].lo & a[j].sg);
  endfunction
  function automatic logic [7:0] f_up(a_t a, int i);
    return {a[i].up[0], a[i].up[1:3], a[i].up[14 +: 2]};
  endfunction
  function automatic logic [7:0] f_h(a_t a, int i, int j);
    return {a[i].h[5], a[i].h[4 + j], a[i].h[6:5], a[i].h[4 +: 2]};
  endfunction
  function automatic logic [7:0] f_arr(a_t a, int i, int j);
    return {a[i].arr[1], a[i].arr[j], a[2].arr[0][2]};
  endfunction
endpackage

module fses_check;
  import fses_pkg::*;
  a_t a;
  int i, j;
  logic clk = 0;
  logic [7:0] cmp, up, h, arr;
  always @(posedge clk) begin
    cmp <= f_cmp(a, i, j);
    up  <= f_up(a, i);
    h   <= f_h(a, i, j);
    arr <= f_arr(a, i, j);
  end
  initial begin
    for (int k = 0; k < 6; k++) begin
      i = k % 4;
      j = (k / 2) % 2;
      a = (k == 0) ? '1 : {4{44'h9a3_5c7e_1f2b}} * (k + 3);
      #1 clk = 1;
      #1 clk = 0;
      #1 $display("k%0d: cmp=%h up=%h h=%h arr=%h", k, cmp, up, h, arr);
    end
    $display("FORMAL_STRUCT_ELEM_SELECTS_DONE");
    $finish;
  end
endmodule
