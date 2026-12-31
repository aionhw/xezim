// §7.2.1, §23.9, §26.3: members of a packed structure that are named like a
// parameter, a localparam and an enum label (all with other values than the
// member) of the compilation unit, of the top module, of a package that the
// compilation unit imports, of a package whose names are imported one by one,
// and of the module itself. FREE has a name of its own.
parameter PU = 0;
localparam LU = 0;
typedef enum logic {ZU, EU} unit_t;

package pw;
  parameter PW = 0;
  localparam LW = 0;
  typedef enum logic {ZW, EW} wild_t;
endpackage

package pn;
  parameter PN = 0;
  localparam LN = 0;
  typedef enum logic {ZN, EN} named_t;
endpackage

import pw::*;

// Four reads of each member, in the forms that compile apart from each other.
`define READS(P, L, E) \
  struct packed { logic P, L, E, FREE; } s; \
  assign s.P = val; \
  assign s.L = val; \
  assign s.E = val; \
  assign s.FREE = val; \
  assign r[0] = {s.P && one, s.L && one, s.E && one, s.FREE && one}; \
  assign r[1] = {s.P, s.L, s.E, s.FREE}; \
  assign r[2] = {two[s.P], two[s.L], two[s.E], two[s.FREE]}; \
  always_comb begin \
    r[3] = '0; \
    if (s.P) r[3][3] = 1; \
    if (s.L) r[3][2] = 1; \
    if (s.E) r[3][1] = 1; \
    if (s.FREE) r[3][0] = 1; \
  end

module unit_names (input logic val, one, input logic [1:0] two, output logic [3:0][3:0] r);
  `READS(PU, LU, EU)
endmodule

module top_names (input logic val, one, input logic [1:0] two, output logic [3:0][3:0] r);
  `READS(PT, LT, ET)
endmodule

module unit_import (input logic val, one, input logic [1:0] two, output logic [3:0][3:0] r);
  `READS(PW, LW, EW)
endmodule

module named_import (input logic val, one, input logic [1:0] two, output logic [3:0][3:0] r);
  import pn::PN;
  import pn::LN;
  import pn::EN;
  `READS(PN, LN, EN)
endmodule

module own_names #(parameter PO = 0) (input logic val, one, input logic [1:0] two,
                                      output logic [3:0][3:0] r);
  localparam LO = 0;
  typedef enum logic {ZO, EO} own_t;
  `READS(PO, LO, EO)
endmodule

module top;
  parameter PT = 0;
  localparam LT = 0;
  typedef enum logic {ZT, ET} top_t;
  logic val = 0, one = 1;
  logic [1:0] two = 2'b10;
  logic [3:0][3:0] u, t, w, n, o;
  unit_names u_u (.*, .r(u));
  top_names u_t (.*, .r(t));
  unit_import u_w (.*, .r(w));
  named_import u_n (.*, .r(n));
  own_names u_o (.*, .r(o));
  initial begin
    for (int i = 0; i < 3; i++) begin
      val = !i[0];
      #1 $display("T %b %h %h %h %h %h", val, u, t, w, n, o);
    end
    $finish;
  end
endmodule
