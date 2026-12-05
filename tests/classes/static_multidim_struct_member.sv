// §7.2.1, §7.4.5, §8.9, §23.9: a member of a packed-struct element of a
// multi-dimensional static class array (`SP[1][1].b`) reads and writes that
// element's bits, in static and instance methods and through the class
// scope, also beside a same-named module array. Expected values are the
// reference simulator's.
typedef struct packed { logic [7:0] a; logic [7:0] b; } pr_t;

module top;
  pr_t SP [2][2];

  class c;
    static pr_t SP [2][2];
    static pr_t SQ [2][2][2];
    static function void s();
      SP[1][1] = '{8'h12, 8'h34};
      SP[0][1].a = 8'h56;
      SQ[1][0][1].b = 8'h9a;
    endfunction
    static function int g(); return SP[1][1].b * 1000 + SP[0][1].a; endfunction
    function int i(); return SP[1][1].a + SP[0][1].a + SQ[1][0][1].b; endfunction
  endclass

  task automatic check(string name, logic [31:0] got, logic [31:0] want);
    if (got === want) $display("PASS %s", name);
    else $display("FAIL %s got=%h want=%h", name, got, want);
  endtask

  initial begin
    c o = new;
    SP[1][1] = '{8'h99, 8'h99}; SP[0][1] = 0;
    c::s();
    c::SP[1][0].b = 8'h0f;
    check("member reads in a static method", c::g(), 52086);
    check("member reads in an instance method", o.i(), 258);
    check("class scope member reads", {c::SP[1][1].a, c::SP[1][0].b, c::SQ[1][0][1].b}, 24'h120f9a);
    check("member write keeps the other member", c::SP[0][1].a, 8'h56);
    check("module array untouched", {SP[1][1], SP[0][1]}, 32'h99990000);
    $finish;
  end
endmodule
