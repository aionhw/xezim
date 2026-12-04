// §7.2, §7.4, §8.25: a member of an element of a fixed-array class property
// whose element type is an anonymous packed struct (or a struct named through
// a class specialization) is written and read in that element's bits, as for
// an element of a named struct type.
class box #(int W = 8);
  typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
endclass

module top;
  localparam int PX = 5;
  typedef struct packed { logic [4:0] data; logic [3:0] tag; } it_t;
  int failures = 0;

  class user;
    struct packed { logic [4:0] data; logic [3:0] tag; } arr [2];
    it_t arr2 [2];
    box#(PX)::item_t arr3 [2];
    struct packed { logic [4:0] data; logic [3:0] tag; } arr4 [1:0][1:0];
    function void fill();
      arr[1] = '0; arr[1].data = 5'h1e; arr[1].tag = 4'h1;
      arr2[1] = '0; arr2[1].data = 5'h1e; arr2[1].tag = 4'h1;
      arr3[0] = '0; arr3[0].data = 5'h0d; arr3[0].tag = 4'h2;
      arr4[1][0] = '0; arr4[1][0].data = 5'h11; arr4[1][0].tag = 4'h4;
    endfunction
    function logic [4:0] read_data(); return arr[1].data; endfunction
  endclass

  task automatic check(string name, logic [31:0] got, logic [31:0] expected);
    if (got === expected) $display("T|PASS|%s", name);
    else begin
      $display("T|FAIL|%s|got=%h|expected=%h", name, got, expected);
      failures++;
    end
  endtask

  initial begin
    user u = new;
    u.fill();
    check("anonymous struct element", u.arr[1], 9'h1e1);
    check("anonymous struct member read", u.arr[1].data, 5'h1e);
    check("anonymous struct member read in a method", u.read_data(), 5'h1e);
    check("named struct element", u.arr2[1], 9'h1e1);
    check("specialization struct element", u.arr3[0], 9'h0d2);
    check("specialization struct member read", u.arr3[0].tag, 4'h2);
    check("two-dimensional element", u.arr4[1][0], 9'h114);
    check("two-dimensional member read", u.arr4[1][0].data, 5'h11);
    u.arr[0] = '0; u.arr[0].tag = 4'h7;
    check("member written from outside", u.arr[0], 9'h007);
    $display("T|SUMMARY|%0d", failures);
    $finish;
  end
endmodule
