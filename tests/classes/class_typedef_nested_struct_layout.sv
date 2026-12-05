// IEEE 1800-2023 §6.18, §7.2.1, §8.25, §20.6.2: a struct typedef of a class
// with a value parameter whose member is another typedef of the class
// (`typedef struct packed { item_t inner; logic z; } outer_t;`) is laid out
// with the object's specialization: a property of it keeps its width after a
// member write, nested member reads and writes, `$bits` of the type in a
// method, a three-level nesting, a packed union member, a derived class and
// accesses from module scope. Expected values are the reference simulator's.
module top;
  class box #(int W = 4);
    typedef struct packed { logic [W-1:0] data; logic [1:0] tag; } item_t;
    typedef struct packed { item_t inner; logic z; } outer_t;
    typedef struct packed { outer_t o; logic [W-1:0] w; } deep_t;
    typedef union packed { item_t it; logic [W+1:0] raw; } u_t;
    outer_t prop;
    outer_t prop2;
    deep_t dp;
    u_t up;
    function int bits_after_write(); prop2 = '0; prop2.z = 1'b1; return $bits(prop2); endfunction
    function int nested_member(); prop = '0; prop.inner.data = '1; return int'(prop.inner.data); endfunction
    function int nested_tag(); prop = '0; prop.inner.tag = 2'b10; prop.z = 1; return int'(prop.inner.tag) * 2 + int'(prop.z); endfunction
    function int whole_inner(); prop = '0; prop.inner = '1; return int'(prop.inner.data) + int'(prop.z); endfunction
    function int inner_bits(); return $bits(prop.inner) * 100 + $bits(prop); endfunction
    function int type_bits(); return $bits(outer_t) * 10000 + $bits(item_t) * 100 + $bits(deep_t); endfunction
    function int deep_member(); dp = '0; dp.o.inner.data = '1; dp.w = 3; return int'(dp.o.inner.data) * 100 + int'(dp.w); endfunction
    function int union_member(); up = '0; up.it.data = '1; return int'(up.raw); endfunction
    function int whole_value(); prop = '0; prop.inner.data = 5'h15; prop.z = 1; return int'(prop); endfunction
  endclass
  class derived #(int W = 4) extends box #(W);
    outer_t dprop;
    function int derived_member(); dprop = '0; dprop.inner.data = '1; return int'(dprop.inner.data) * 100 + $bits(dprop); endfunction
    function int derived_type_bits(); return $bits(outer_t); endfunction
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
    derived #(6) d = new;
    check("bits after member write", b.bits_after_write(), 8);
    check("nested member", b.nested_member(), 31);
    check("nested member, other specialization", c.nested_member(), 7);
    check("nested tag and z", b.nested_tag(), 5);
    check("whole inner fill", b.whole_inner(), 31);
    check("inner and property bits", b.inner_bits(), 708);
    check("type bits in a method", b.type_bits(), 80713);
    check("type bits, other specialization", c.type_bits(), 60509);
    check("three-level member", b.deep_member(), 3103);
    check("union member", b.union_member(), 124);
    check("whole value", b.whole_value(), 8'b10101001);
    check("derived member", d.derived_member(), 6309);
    check("derived type bits", d.derived_type_bits(), 9);
    b.prop = '0; b.prop.inner.data = 5'h1e;
    check("member write from module scope", int'(b.prop.inner.data), 30);
    check("bits from module scope", $bits(b.prop), 8);
    $display("T|SUMMARY|%0d", fails);
    $finish;
  end
endmodule
