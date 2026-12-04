// §7.2.1, §8.25, §23.2.2.3, §26.3: a port of an instance and a package
// variable whose type is named through a class specialization have that
// specialization's width and member layout; a port's arguments are read in
// the instance, a package variable's in the package.
package pk;
  localparam int P = 6;
  class pbox #(int W = 8);
    typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
  endclass
  pbox#(P)::item_t pv;
  pbox#(7)::item_t pv7;
  pbox#(P)::item_t [1:0] pvd;
endpackage

class box #(int W = 8);
  typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
endclass

module p #(parameter int Q = 3) (input box#(Q)::item_t x, output box#(Q)::item_t y);
  assign y = x;
  initial #1 $display("T|port|%m|%0d|%0d|%h|%h", $bits(x), $bits(y), x.data, y.tag);
endmodule

module q (input box#(4)::item_t x);
  initial #1 $display("T|port literal|%0d|%h|%h", $bits(x), x.data, x.tag);
endmodule

module imp;
  import pk::*;
  initial #3 begin
    pvd = '0; pvd[1].data = 6'h3f; pvd[0].tag = 4'h7;
    $display("T|imported package variable|%0d|%0d|%h", $bits(pv), $bits(pvd), pvd);
  end
endmodule

module top;
  box#(5)::item_t a5, b5;
  box#(3)::item_t a3, b3;
  box#(4)::item_t a4;
  p #(5) u5 (.x(a5), .y(b5));
  p u3 (.x(a3), .y(b3));
  q uq (.x(a4));
  imp ui ();
  initial begin
    a5 = '0; a5.data = 5'h1d; a5.tag = 4'h6;
    a3 = '0; a3.data = 3'h5; a3.tag = 4'h2;
    a4 = '0; a4.data = 4'hb; a4.tag = 4'h1;
    $display("T|package variable|%0d|%0d|%0d", $bits(pk::pv), $bits(pk::pv7), $bits(pk::pvd));
    pk::pv = '0; pk::pv.data = 6'h2a; pk::pv.tag = 4'h5;
    $display("T|package variable members|%h|%h", pk::pv, pk::pv.data);
    #2 $display("T|outputs|%h|%h", b5, b3);
    #5 $finish;
  end
endmodule
