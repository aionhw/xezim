`timescale 1fs/1fs
package bp;
  function automatic real resolve_sum(input real drivers[]);
    real total;
    total = 0.0;
    foreach (drivers[k]) total += drivers[k];
    return total;
  endfunction
  nettype real rsum with resolve_sum;
  typedef struct { real g; real j; } gj_t;
  function automatic gj_t resolve_gj(input gj_t drivers[]);
    gj_t tot;
    tot.g = 0.0;
    tot.j = 0.0;
    foreach (drivers[k]) begin
      tot.g += drivers[k].g;
      tot.j += drivers[k].j;
    end
    return tot;
  endfunction
  nettype gj_t gjnet with resolve_gj;
endpackage
module top;
  import bp::*;
  real g0 = 1.0, g1 = 2.0, g2 = 3.0, g3 = 4.0;
  real j0 = 0.0, j1 = 0.0, j2 = 0.0, j3 = 0.0;
  rsum g, j;
  assign g = g0;
  assign j = j0;
  assign g = g1;
  assign j = j1;
  assign g = g2;
  assign j = j2;
  assign g = g3;
  assign j = j3;
  function automatic string result();
    return $sformatf("%g %g", g, j);
  endfunction
  int i;
  initial begin
    for (i = 0; i < 1000000; i++) begin
      #1;
      case (i & 3)
        0: j0 = real'(i);
        1: j1 = real'(i);
        2: j2 = real'(i);
        3: j3 = real'(i);
      endcase
    end
    #1 $display("FINAL %s", result());
    $finish;
  end
endmodule
