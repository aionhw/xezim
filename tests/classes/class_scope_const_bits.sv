// §20.6.2, §8.25: `$bits` of a type named through a class specialization in
// a constant expression (a localparam, a declaration's range) is the width of
// that specialization's type, with a module, package, literal or named
// argument.
package pk;
  localparam int P = 6;
  class pbox #(int W = 8);
    typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
    typedef logic [W-1:0] vec_t;
  endclass
endpackage

class ubox #(int W = 8);
  typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
endclass

module top;
  localparam int PX = 5;
  class box #(int W = 8);
    typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
    typedef item_t [1:0] pair_t;
  endclass
  typedef box#(PX)::item_t t9;
  localparam int B = $bits(box#(PX)::item_t);
  localparam int B2 = $bits(box#(3)::pair_t);
  localparam int B3 = $bits(pk::pbox#(pk::P)::item_t);
  localparam int B4 = $bits(box#(.W(PX + 1))::item_t) * 2;
  localparam int B5 = $bits(t9);
  localparam int B6 = $bits(pk::pbox#(2)::vec_t);
  localparam int B7 = $bits(ubox#(PX)::item_t);
  logic [$bits(box#(PX)::item_t)-1:0] a6;
  logic [B-1:0] a7;
  int failures = 0;

  task automatic check(string name, int got, int expected);
    if (got == expected) $display("T|PASS|%s", name);
    else begin
      $display("T|FAIL|%s|got=%0d|expected=%0d", name, got, expected);
      failures++;
    end
  endtask

  initial begin
    check("localparam", B, 9);
    check("localparam of a pair typedef", B2, 14);
    check("localparam, package class", B3, 10);
    check("localparam, named argument", B4, 20);
    check("localparam of a typedef", B5, 9);
    check("localparam, package vector", B6, 2);
    check("localparam, unit class", B7, 9);
    check("declaration range", $bits(a6), 9);
    check("range from the localparam", $bits(a7), 9);
    check("run-time operand", $bits(box#(PX)::item_t), 9);
    $display("T|SUMMARY|%0d", failures);
    $finish;
  end
endmodule
