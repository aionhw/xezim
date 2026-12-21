// §10.3.3, §3.14.3, §9.4.1: continuous assignments whose delay is a
// run-time expression (a variable, not a constant).
`timescale 1ns / 1ps
module rtd_fine (input logic a, output wire y);
  real d = 1.2344;  // rounds to 1.234 ns at a 1 ps precision
  assign #(d) y = a;
endmodule

`timescale 1ns / 100ps
module rtd_coarse (input logic a, output wire y);
  real d = 1.2344;  // rounds to 1.2 ns at a 100 ps precision
  assign #(d) y = a;
endmodule

`timescale 1ns / 1ps
module rtd;
  logic a = 0;
  wire yf, yc;
  rtd_fine f (.a(a), .y(yf));
  rtd_coarse c (.a(a), .y(yc));

  // Inertial: a pulse shorter than the delay is swallowed.
  real dl = 3.0;
  logic p = 0;
  wire yp, yh;
  assign #(dl) yp = p;
  assign #(dl / 2) yh = p;

  // A new delay value applies from the next change of the right-hand side.
  real dv = 2.0;
  logic q = 0;
  wire yq;
  assign #(dv) yq = q;

  // An x delay is zero.
  integer kx;
  logic r = 0;
  wire yr;
  assign #(kx) yr = r;

  // An integer delay variable on a vector; a real into an integral net.
  int ki = 4;
  logic [7:0] v = 8'h00;
  wire [7:0] yv;
  assign #(ki) yv = v + 8'd1;
  real rr = 0.0;
  wire [7:0] yrr;
  assign #(dv) yrr = rr;

  // Constant bit- and part-select targets, each its own delay.
  logic s = 0;
  real ds = 1.5;
  wire [7:0] sv;
  logic [0:3] rv;  // rv[1] is never driven
  assign #(ds) sv[0] = s;
  assign #(ds * 2) sv[3:2] = {s, ~s};
  assign #(ds) sv[7] = ~s;
  assign #(ds) rv[0] = s;
  assign #(ds * 2) rv[2+:2] = {~s, s};

  // §11.5.1, §5.7.1: a literal index has its own width and signedness:
  // 2'sb11 is -1, 3'sb101 is -3, 2'd5 is 2'b01 and 3'sb111 is -1.
  wire [7:-4] nb, ni, nd, nr;
  assign #(ds) nb[2'sb11] = s;
  assign #(ds) ni[3'sb101 +: 2] = {s, ~s};
  assign #(ds) nd[2'd5 -: 2] = {~s, s};
  assign #(ds) nr[3'sb001 : 3'sb111] = {s, ~s, s};

  initial begin
    #10 a = 1;
    #1.21 $display("T|prec|a|yc=%b yf=%b", yc, yf);
    #0.03 $display("T|prec|b|yc=%b yf=%b", yc, yf);
    #8.76 p = 1;
    #1 p = 0;
    #4 $display("T|inertial|a|yp=%b yh=%b", yp, yh);
    #5 p = 1;
    #1.6 $display("T|inertial|b|yp=%b yh=%b", yp, yh);
    #2.4 $display("T|inertial|c|yp=%b yh=%b", yp, yh);
    #6 q = 1;
    #1 $display("T|newdelay|a|yq=%b", yq);
    #2 $display("T|newdelay|b|yq=%b", yq);
    #1 dv = 5.0;
    #1 q = 0;
    #2 $display("T|newdelay|c|yq=%b", yq);
    #4 $display("T|newdelay|d|yq=%b", yq);
    #9 r = 1;
    #0.5 $display("T|xdelay|yr=%b", yr);
    #9.5 v = 8'h05;
    rr = 1.4;
    #3 $display("T|vector|a|yv=%h", yv);
    #2 $display("T|vector|b|yv=%h", yv);
    #5 rr = 3.6;
    #4 $display("T|real|a|yrr=%0d", yrr);
    #2 $display("T|real|b|yrr=%0d", yrr);
    #5 s = 1;
    #1 $display("T|slice|a|sv=%b rv=%b_%b", sv, rv[0], rv[2:3]);
    #1 $display("T|slice|b|sv=%b rv=%b_%b", sv, rv[0], rv[2:3]);
    #2 $display("T|slice|c|sv=%b rv=%b_%b", sv, rv[0], rv[2:3]);
    s = 0;
    #1 s = 1;
    #4 $display("T|slice|d|sv=%b rv=%b_%b", sv, rv[0], rv[2:3]);
    s = 0;
    #2 $display("T|slice|e|sv=%b rv=%b_%b", sv, rv[0], rv[2:3]);
    $display("T|lit|a|nb=%b ni=%b nd=%b nr=%b", nb, ni, nd, nr);
    s = 1;
    #1 $display("T|lit|b|nb=%b ni=%b nd=%b nr=%b", nb, ni, nd, nr);
    #1 $display("T|lit|c|nb=%b ni=%b nd=%b nr=%b", nb, ni, nd, nr);
    $finish;
  end
endmodule
