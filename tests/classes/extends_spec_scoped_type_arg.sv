// §8.13, §8.25, §8.25.1: a type named through a class specialization
// (`box#(PX)::item_t`) as the type argument of an `extends` clause binds the
// base class's type parameter to that type, so a base property of that type
// has its width and member layout in the derived class. Literal, constant,
// derived-class-parameter, named and inherited forms. Expected values
// are the reference simulator's.
// Another class's typedef of the same name: the vector typedef below is
// `box`'s, not this one.
class other #(int W = 8);
  typedef logic [W-1:0] vec_t;
endclass
class box #(int W = 8);
  typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
  typedef logic [W-1:0] vec_t;
endclass
class holder #(type T = int, int N = 3);
  T val;
  function int bits_of_val(); return $bits(val); endfunction
  function int n(); return N; endfunction
endclass
class h1 #(type T = int);
  T val;
  function int bits_of_val(); return $bits(val); endfunction
endclass
module top;
  localparam int PX = 5;
  class d1 extends holder#(box#(PX)::item_t, 4);
    function int own_bits(); return $bits(val); endfunction
  endclass
  class d2 extends holder#(box#(6)::item_t);
  endclass
  class d3 extends h1#(box#(PX)::vec_t);
  endclass
  class d4 #(int Q = 7) extends h1#(box#(Q)::item_t);
  endclass
  class d5 extends holder#(.T(box#(PX)::item_t), .N(2));
  endclass
  class d7 extends d1;
    function int bits7(); return $bits(val); endfunction
  endclass
  int checked = 0, failed = 0;
  task automatic check(string name, int got, int want);
    checked++;
    if (got == want) $display("PASS %s", name);
    else begin
      failed++;
      $display("FAIL %s: expected %0d, got %0d", name, want, got);
    end
  endtask
  initial begin
    d1 a = new;
    d2 b = new;
    d3 c = new;
    d4 d = new;
    d4 #(2) e = new;
    d5 f = new;
    d7 h = new;
    check("$bits(val) in the derived class", a.own_bits(), 9);
    check("$bits(val) in the base class", a.bits_of_val(), 9);
    check("value argument beside it", a.n(), 4);
    check("literal specialization argument", b.bits_of_val(), 10);
    check("default value parameter beside it", b.n(), 3);
    check("vector typedef", c.bits_of_val(), 5);
    check("derived class parameter, default", d.bits_of_val(), 11);
    check("derived class parameter, specialized", e.bits_of_val(), 6);
    check("named arguments", f.bits_of_val(), 9);
    check("named value argument", f.n(), 2);
    check("one more level of inheritance", h.bits7(), 9);
    a.val = '1;
    check("member data after a fill", a.val.data, 31);
    check("member tag after a fill", a.val.tag, 15);
    a.val.data = 5'd3;
    check("member write", a.val, 9'h03f);
    check("$bits of the property through a handle", $bits(a.val), 9);
    if (failed == 0) $display("SUMMARY all %0d checks passed", checked);
    else $display("SUMMARY %0d of %0d checks failed", failed, checked);
    $finish;
  end
endmodule
