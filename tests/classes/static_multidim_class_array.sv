// §7.4.5, §8.9, §10.9.1: a multi-dimensional static array of a class is one
// shared store of elements of the declared type: read and written in static
// and instance methods, through the class scope and a handle, from module
// scope, inherited, initialized by a nested pattern, iterated by `foreach`
// and in a class with a value parameter. Expected values are the reference
// simulator's.
typedef struct packed { logic [7:0] a; logic [7:0] b; } pr_t;

module top;
  class base;
    static int IB [2][3];
  endclass

  class c extends base;
    static int S2 [2][2];
    static byte B3 [2][2][2];
    static logic [11:0] L2 [1:0][0:2];
    static pr_t P2 [2][2];
    static int S3 [2][2] = '{'{1, 2}, '{3, 4}};
    static function void sset();
      S2[1][0] = 45; B3[1][0][1] = -3; L2[1][2] = 12'habc; P2[1][1] = '{8'h12, 8'h34};
      IB[1][2] = 66;
    endfunction
    static function int sget(); return S2[1][0] + IB[1][2]; endfunction
    function int iget(); return S2[1][0] * 1000 + IB[1][2]; endfunction
    function void iset(); S2[0][1] = 7; S2[0][1] += 1; endfunction
    static function byte b3(); return B3[1][0][1]; endfunction
    static function logic [11:0] l2(); return L2[1][2]; endfunction
    static function pr_t p2(); return P2[1][1]; endfunction
  endclass

  class p #(int N = 2);
    static int SP [2][2];
    static function void s(); SP[1][1] = N * 10; endfunction
    static function int g(); return SP[1][1]; endfunction
  endclass

  task automatic check(string name, int got, int want);
    if (got === want) $display("PASS %s", name);
    else $display("FAIL %s got=%0d want=%0d", name, got, want);
  endtask

  initial begin
    c o = new;
    int sum;
    c::sset();
    o.iset();
    check("static method", c::sget(), 111);
    check("instance method", o.iget(), 45066);
    check("read-modify-write in a method", c::S2[0][1], 8);
    check("byte element, three dimensions", c::b3(), -3);
    check("logic element, descending first dimension", c::l2(), 12'habc);
    check("packed struct element", c::p2(), 16'h1234);
    check("class scope reads", c::S2[1][0] * 100 + c::B3[1][0][1], 4497);
    check("class scope logic and struct", c::L2[1][2] + c::P2[1][1], 12'habc + 16'h1234);
    check("inherited through the derived class", c::IB[1][2], 66);
    check("inherited through the base class", base::IB[1][2], 66);
    check("handle reads", o.S2[1][0] * 100 + o.IB[1][2], 4566);
    check("pattern initializer", c::S3[0][0] * 100 + c::S3[1][0] * 10 + o.S3[1][1], 134);
    c::S2[1][1] = 99; o.S2[0][0] = 11;
    check("writes from module scope", c::S2[1][1] * 100 + c::S2[0][0], 9911);
    sum = 0;
    foreach (c::S2[i, j]) sum += c::S2[i][j];
    check("foreach", sum, 163);
    check("$size", $size(c::S2) * 10 + $size(c::S2, 2), 22);
    p#()::s(); p#(3)::s();
    check("value-parameter class, two specializations", p#()::g() * 100 + p#(3)::g(), 2030);
    $finish;
  end
endmodule
