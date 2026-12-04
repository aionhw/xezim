// §7.4.1, §8.25: packed dimensions written on a declaration whose type is
// named through a class specialization (`box#(PX)::item_t [1:0] v;`) make it
// a packed array of that specialization's type: as wide as the elements of
// the specialization, element by element.
class box #(int W = 8);
  typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
  typedef logic [W-1:0] vec_t;
  typedef item_t [1:0] pair_t;
endclass

module top;
  localparam int PX = 5;
  int failures = 0;
  box#(PX)::item_t [1:0] a3;
  box#(PX)::item_t [2:0][1:0] a4;
  box#(PX)::vec_t [3:0] v4;
  box#(PX)::pair_t [1:0] pp;
  box#(PX)::item_t [1:0] a5 [2];
  box#(.W(3))::item_t [PX-1:0] a6;
  typedef box#(PX)::vec_t [1:0] vpair_t;
  vpair_t vt;

  class user;
    box#(PX)::vec_t [3:0] pv;
    function logic [19:0] write_pv();
      pv = '0; pv[2] = 5'h15; return pv;
    endfunction
    function int local_bits();
      box#(PX)::vec_t [2:0] lv;
      return $bits(lv);
    endfunction
  endclass

  task automatic check(string name, logic [63:0] got, logic [63:0] expected);
    if (got === expected) $display("T|PASS|%s", name);
    else begin
      $display("T|FAIL|%s|got=%h|expected=%h", name, got, expected);
      failures++;
    end
  endtask

  initial begin
    user u = new;
    check("struct array width", $bits(a3), 18);
    check("two-dimensional struct array width", $bits(a4), 54);
    check("vector array width", $bits(v4), 20);
    check("array of a pair typedef width", $bits(pp), 36);
    check("unpacked array element width", $bits(a5[0]), 18);
    check("named argument width", $bits(a6), 35);
    check("typedef of a vector array width", $bits(vt), 10);
    a3 = '0; a3[1].data = '1; a3[1].tag = 4'h3; a3[0].tag = 4'h9;
    check("struct array elements", a3, 18'h3e609);
    check("struct array element read", a3[1], 9'h1f3);
    v4 = '0; v4[2] = 5'h15;
    check("vector array element", v4, 20'h05400);
    a4 = '0; a4[2][0].data = 5'h11;
    check("two-dimensional struct array element", a4, 54'h00110000000000);
    check("vector array property", u.write_pv(), 20'h05400);
    check("vector array local width", u.local_bits(), 15);
    $display("T|SUMMARY|%0d", failures);
    $finish;
  end
endmodule
