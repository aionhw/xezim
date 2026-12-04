// §13.5, §7.2.1, §8.25, §20.6.2: an input formal of a packed struct type (a
// named one, or one named through a class specialization) holds the actual
// converted to the struct's width, so `$bits` of the formal is the type's
// width whatever the actual (`'0`, a narrower value).
class box #(int W = 8);
  typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
  typedef logic [W-1:0] vec_t;
endclass

module top;
  localparam int PX = 5;
  typedef struct packed { logic [4:0] data; logic [3:0] tag; } it_t;
  int failures = 0;

  class user;
    function int spec_struct(box#(PX)::item_t x); return $bits(x); endfunction
    function int spec_vector(box#(PX)::vec_t x); return $bits(x); endfunction
    function int named_struct(it_t x); return $bits(x); endfunction
    function logic [4:0] member(box#(PX)::item_t x); return x.data; endfunction
    task spec_task(input box#(3)::item_t x, output int n); n = $bits(x); endtask
  endclass

  function automatic int module_formal(box#(PX)::item_t x); return $bits(x); endfunction
  function automatic int module_named(it_t x); return $bits(x); endfunction

  task automatic check(string name, int got, int expected);
    if (got == expected) $display("T|PASS|%s", name);
    else begin
      $display("T|FAIL|%s|got=%0d|expected=%0d", name, got, expected);
      failures++;
    end
  endtask

  initial begin
    user u = new;
    int n;
    check("specialization struct formal", u.spec_struct('0), 9);
    check("specialization vector formal", u.spec_vector('0), 5);
    check("named struct formal", u.named_struct('0), 9);
    check("named struct formal, narrow actual", u.named_struct(3'd1), 9);
    check("member of the formal", u.member(9'h0f3), 5'h0f);
    u.spec_task('1, n);
    check("task formal", n, 7);
    check("module function formal", module_formal('0), 9);
    check("module function named struct formal", module_named('1), 9);
    $display("T|SUMMARY|%0d", failures);
    $finish;
  end
endmodule
