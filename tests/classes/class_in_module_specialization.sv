// §8.25, §23.10, §7.2.1: a variable of an instance whose type is named through
// a class the instantiated module declares itself (`box#(Q)::item_t m;`) is
// sized and laid out by that class with the instance's arguments, also when
// another module declares a class of the same name, and so is a non-ANSI port
// declared with such a type.
module sub #(parameter int Q = 6) ();
  class box #(int W = 8);
    typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
    typedef logic [W-1:0] vec_t;
  endclass
  box#(Q)::item_t m;
  box#(Q)::vec_t [1:0] v;
endmodule

module other #(parameter int Q = 2) ();
  class box #(int W = 8);
    typedef struct packed { logic [3:0] tag; logic [W-1:0] data; } item_t;
  endclass
  box#(Q)::item_t m;
endmodule

module pn #(parameter int Q = 6) (x, y);
  class box #(int W = 8);
    typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
  endclass
  input box#(Q)::item_t x;
  output box#(Q)::item_t y;
  assign y = x;
  initial #1 $display("T|non-ANSI port|%m|%0d|%h|%h|%0d", $bits(x), x.data, x.tag, $bits(y));
endmodule

module top;
  localparam int PX = 5;
  class box #(int W = 8);
    typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
  endclass
  box#(PX)::item_t mv;
  sub #(6) s6 ();
  sub #(3) s3 ();
  other o2 ();
  logic [9:0] pa = 10'h3f2;
  logic [6:0] pb = 7'h5a;
  wire [9:0] qa;
  wire [6:0] qb;
  pn #(6) n6 (.x(pa), .y(qa));
  pn #(3) n3 (.x(pb), .y(qb));
  initial begin
    mv = '0; mv.data = 5'h1f; mv.tag = 4'h3;
    s6.m = '0; s6.m.data = '1; s6.m.tag = 2;
    s3.m = '0; s3.m.data = 3'h5; s3.m.tag = 4'h9;
    o2.m = '0; o2.m.data = 2'h2; o2.m.tag = 4'h1;
    s6.v = '0; s6.v[1] = 6'h2a;
    $display("T|top|%0d|%h", $bits(mv), mv);
    $display("T|s6|%0d|%h|%h", $bits(s6.m), s6.m, s6.m.data);
    $display("T|s3|%0d|%h", $bits(s3.m), s3.m);
    $display("T|other|%0d|%h|%h", $bits(o2.m), o2.m, o2.m.tag);
    $display("T|vector array|%0d|%h", $bits(s6.v), s6.v);
    #2 $display("T|non-ANSI outputs|%h|%h", qa, qb);
    $finish;
  end
endmodule
