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
  gj_t d0, d1, d2, d3;
  gjnet n;
  assign n = d0;
  assign n = d1;
  assign n = d2;
  assign n = d3;
  initial begin
    d0.g = 1.0;
    d0.j = 0.0;
    d1.g = 2.0;
    d1.j = 0.0;
    d2.g = 3.0;
    d2.j = 0.0;
    d3.g = 4.0;
    d3.j = 0.0;
  end
  function automatic string result();
    return $sformatf("%g %g", n.g, n.j);
  endfunction
  int i;
  initial begin
    for (i = 0; i < 1000000; i++) begin
      #1;
      case (i & 3)
        0: d0 = '{g: 1.0, j: real'(i)};
        1: d1 = '{g: 2.0, j: real'(i)};
        2: d2 = '{g: 3.0, j: real'(i)};
        3: d3 = '{g: 4.0, j: real'(i)};
      endcase
    end
    #1 $display("FINAL %s", result());
    $finish;
  end
endmodule
