// IEEE 1800-2023 §20.6.2, §6.24.3, §11.4.14.1, §8.25: $bits of a class type or
// class handle is the bit-stream size of the object's data members.
class base_c; byte b0; endclass
class pt extends base_c; int a; bit [4:0] f; static int s; endclass
class empty_c; endclass
class dyn_c; int a; string s; int q[$]; pt h; endclass
class pw #(int W = 4); bit [W-1:0] x; int y; endclass
class tp #(type T = int); T v; byte z; endclass
typedef pt pt_t;
class holder #(type T = int);
  T h;
  static function int sb(); return $bits(T); endfunction
  function int ib(); return $bits(T); endfunction
  function int hb(); return $bits(h); endfunction
  function int thb(); return $bits(this); endfunction
endclass
module m #(type T = int) ();
  T v;
  int rt, vb;
  initial begin
    rt = $bits(T);
    v = new;
    vb = $bits(v);
  end
endmodule
module top;
  int errors = 0;
  m #(pt) mp();
  m #(empty_c) me();
  pt p;
  dyn_c d;
  int n_always;
  bit go;
  always @(go) n_always = $bits(p);
  task automatic check(string what, int got, int exp);
    if (got == exp) $display("T|PASS|%s", what);
    else begin
      $display("T|FAIL|%s got %0d expected %0d", what, got, exp);
      errors++;
    end
  endtask
  initial begin
    holder #(pt) hp = new;
    check("class type", $bits(pt), 45);
    check("empty class type", $bits(empty_c), 0);
    check("typedef of a class", $bits(pt_t), 45);
    check("class type with dynamic members", $bits(dyn_c), 32);
    check("value-parameter specialization", $bits(pw#(16)), 48);
    check("default specialization", $bits(pw), 36);
    check("type-parameter member, integral", $bits(tp#(shortint)), 24);
    check("type-parameter member, class", $bits(tp#(pt)), 8);
    check("static method, type parameter", holder#(pt)::sb(), 45);
    check("type parameter bound to an empty class", holder#(empty_c)::sb(), 0);
    check("type parameter bound by name", holder#(.T(empty_c))::sb(), 0);
    check("type parameter bound to a typedef", holder#(pt_t)::sb(), 45);
    check("type parameter bound to a specialization", holder#(pw#(8))::sb(), 40);
    check("type parameter bound to int", holder#(int)::sb(), 32);
    check("method, type parameter", hp.ib(), 45);
    check("null handle", $bits(p), 0);
    check("null handle property", hp.hb(), 0);
    p = new;
    hp.h = p;
    check("handle", $bits(p), 45);
    check("handle property", hp.hb(), 45);
    check("this", hp.thb(), 45);
    d = new;
    check("object with empty members", $bits(d), 32);
    d.s = "AB";
    d.q = '{1, 2, 3};
    check("object with dynamic members", $bits(d), 144);
    d.h = p;
    check("object with a handle member", $bits(d), 189);
    go = 1;
    #1;
    check("handle in an always block", n_always, 45);
    check("module type parameter", mp.rt, 45);
    check("module variable of a type parameter", mp.vb, 45);
    check("module type parameter, empty class", me.rt, 0);
    $display("T|SUMMARY|%0d", errors);
  end
endmodule
