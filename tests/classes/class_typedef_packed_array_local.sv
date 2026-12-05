// IEEE 1800-2023 §7.4.1, §8.25: a method local that is a packed array of a
// class typedef sized by a class value parameter (`item_t [1:0] la;`) has the
// specialization's element width: `$bits`, element member writes and reads.
// Expected values are the reference simulator's.
module top;
  class box #(int W = 4);
    typedef struct packed { logic [W-1:0] data; logic [1:0] tag; } item_t;
    typedef struct packed { item_t inner; logic z; } outer_t;
    typedef logic [W-1:0] vec_t;
    function int struct_array();
      item_t [1:0] la; la = '0; la[1].data = '1; la[0].tag = 2'b10;
      return int'(la[1].data) * 1000 + int'(la[0].tag) * 100 + $bits(la);
    endfunction
    function int struct_array_2d();
      item_t [2:0][1:0] lm; lm = '0; lm[2][1].data = '1;
      return int'(lm[2][1].data) * 100 + $bits(lm);
    endfunction
    function int vector_array();
      vec_t [3:0] lv; lv = '0; lv[2] = '1;
      return int'(lv[2]) * 100 + $bits(lv);
    endfunction
    function int nested_array();
      outer_t [1:0] lo; lo = '0; lo[1].inner.data = '1; lo[1].z = 1;
      return int'(lo[1].inner.data) * 100 + $bits(lo);
    endfunction
    function int whole_value();
      item_t [1:0] la; la = '0; la[1].data = 1; la[0].data = 2;
      return int'(la);
    endfunction
  endclass
  class plain;
    typedef struct packed { logic [4:0] data; logic [1:0] tag; } item_t;
    function int struct_array();
      item_t [1:0] la; la = '0; la[1].data = '1;
      return int'(la[1].data) * 100 + $bits(la);
    endfunction
  endclass

  int fails = 0;
  task automatic check(string name, int got, int expected);
    if (got === expected) $display("T|PASS|%s", name);
    else begin
      $display("T|FAIL|%s|got=%0d|expected=%0d", name, got, expected);
      fails++;
    end
  endtask

  initial begin
    box #(5) b = new;
    box #(3) c = new;
    plain p = new;
    check("struct array", b.struct_array(), 31214);
    check("struct array, other specialization", c.struct_array(), 7210);
    check("two-dimensional struct array", b.struct_array_2d(), 3142);
    check("vector array", b.vector_array(), 3120);
    check("nested struct array", b.nested_array(), 3116);
    check("whole value", b.whole_value(), (1 << 9) | (2 << 2));
    check("class without parameters", p.struct_array(), 3114);
    $display("T|SUMMARY|%0d", fails);
    $finish;
  end
endmodule
