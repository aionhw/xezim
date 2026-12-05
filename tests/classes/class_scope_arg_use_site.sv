// §8.25, §6.20.2, §23.10 (aionhw/xezim#1769): a type named through a
// specialization in a module, interface or instance reads its arguments in
// that scope: each instance's own parameters, and a module constant named like
// a class parameter. A struct is W bits of data plus a 4-bit tag.
class box #(int W = 8);
  typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
endclass

module sub #(parameter int Q = 3);
  localparam int QQ = Q + 1;
  box#(Q)::item_t m;
  box#(QQ)::item_t n;
  box#(Q + 2)::item_t e;
  box#(.W(Q))::item_t nm;
  typedef box#(Q)::item_t mt;
  mt tm;
  initial $display("T|sub|%0d|%0d|%0d|%0d|%0d|%0d", Q, $bits(m), $bits(n), $bits(e), $bits(nm), $bits(tm));
endmodule

module same_name #(parameter int W = 1);
  box#(W)::item_t c;
  initial $display("T|same_name|%0d|%0d", W, $bits(c));
endmodule

interface ifc #(parameter int Q = 3);
  box#(Q)::item_t m;
  initial $display("T|ifc|%0d|%0d", Q, $bits(m));
endinterface

module leaf #(parameter int Q = 3);
  box#(Q)::item_t m;
  initial $display("T|leaf|%m|%0d|%0d", Q, $bits(m));
endmodule

module mid #(parameter int P = 2);
  leaf #(.Q(P * 2)) l();
  box#(P)::item_t o;
  initial $display("T|mid|%0d|%0d", P, $bits(o));
endmodule

module top;
  localparam int W = 4;
  box#(W)::item_t v;
  sub #(.Q(6)) s6();
  sub #(.Q(2)) s2();
  same_name #(.W(3)) w3();
  for (genvar gi = 0; gi < 2; gi++) begin : g
    sub #(.Q(gi + 4)) s();
  end
  leaf #(.Q(7)) arr [2] ();
  leaf d();
  defparam d.Q = 5;
  ifc #(.Q(5)) i();
  mid #(.P(4)) m4();
  mid m2();
  initial begin
    $display("T|top|%0d", $bits(v));
    #1 $finish;
  end
endmodule
