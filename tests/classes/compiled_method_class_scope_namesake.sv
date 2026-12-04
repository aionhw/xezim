// §8.25, §23.9: a bare name in a class method resolves in the class scope
// first. A value parameter, member or static of the class hides a same-named
// compilation-unit, package, module variable or module localparam, on the
// interpreter and in a compiled method alike. Expected values are the
// reference simulator's.
package pk;
  int PW = 990;
endpackage
import pk::*;
int UW = 99;

module top;
  int MW = 98;
  localparam int LW = 97;
  int SS = 96;
  int G [2][2];
  int A [4];

  class c #(int UW = 7, int MW = 8, int PW = 9, int LW = 10);
    static function int s_sum(); return UW * 1000 + MW * 100 + PW * 10 + LW; endfunction
    function int i_sum(); return UW * 1000 + MW * 100 + PW * 10 + LW; endfunction
    function int expr(); return (UW + 1) * 2 + UW[1:0] + UW[0]; endfunction
    function int loop(); int t = 0; for (int i = 0; i < UW; i++) t += MW; return t; endfunction
  endclass

  class tc #(type T = byte, int UW = 6);
    function int f(); T v; return $bits(v) * 100 + UW; endfunction
  endclass

  class d extends c #(3, 4, 5, 6);
    function int own(); return UW + MW + PW + LW; endfunction
  endclass

  class lp;
    localparam int UW = 5;
    static function int get(); return UW; endfunction
  endclass

  class p #(int N = 2);
    static int SS = 5;
    int G [2][2];
    int A [4];
    function new(); G[1][0] = 41; A[2] = 42; endfunction
    function int s(); return SS + N; endfunction
    function int a(); return A[2]; endfunction
    function int gd(int i, int j); return G[i][j]; endfunction
    function void set(int k); G[1][1] = 43; G[k][0] = 44; endfunction
  endclass

  task automatic check(string name, int got, int want);
    if (got === want) $display("PASS %s", name);
    else $display("FAIL %s got=%0d want=%0d", name, got, want);
  endtask

  initial begin
    c#() o = new;
    c#(1, 2, 3, 4) o2 = new;
    tc#(shortint, 4) t = new;
    d x = new;
    p#() q = new;
    G[1][0] = 77; A[2] = 78;
    check("static method, default specialization", c#()::s_sum(), 7900);
    check("static method, explicit specialization", c#(1, 2, 3, 4)::s_sum(), 1234);
    check("instance method, default specialization", o.i_sum(), 7900);
    check("instance method, explicit specialization", o2.i_sum(), 1234);
    check("operand and selects", o.expr(), 20);
    check("loop bound and body", o.loop(), 56);
    check("beside a type parameter", t.f(), 1604);
    check("derived class", x.own(), 18);
    check("inherited method", x.i_sum(), 3456);
    check("class localparam", lp::get(), 5);
    check("static property", q.s(), 7);
    check("member array, one index", q.a(), 42);
    check("member array, variable indices", q.gd(1, 0), 41);
    q.set(0);
    check("member array after stores", q.gd(1, 0) * 10000 + q.gd(1, 1) * 100 + q.gd(0, 0), 414344);
    check("module array untouched", G[1][0] * 10000 + G[1][1] * 100 + G[0][0], 770000);
    check("outer declarations", UW + MW + PW + LW + SS, 99 + 98 + 990 + 97 + 96);
    $finish;
  end
endmodule
