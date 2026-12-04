// §7.4.1, §7.4.5, §8.4, §23.9: a select chain on a bare name in a class method
// (`G[1][0]`, `H[1][0][1]`, `G[1][0][3:0]`) selects from the class member, not from
// a same-named module, package or localparam array, on the interpreter and in
// a compiled method. Expected values are the reference simulator's.
package pk;
  int PG [2][2] = '{'{1, 2}, '{3, 4}};
endpackage
import pk::*;

module top;
  int G [2][2];
  int H [2][2][2];
  int A [4];
  logic [1:0][7:0] PK;
  int G2 [2][2];
  localparam int LA [2][2] = '{'{5, 6}, '{7, 8}};

  class base;
    int G2 [2][2];
    function new(); G2[1][0] = 61; endfunction
  endclass

  class c extends base;
    int G [2][2];
    int H [2][2][2];
    int A [4];
    logic [1:0][7:0] PK;
    int LA [2][2];
    int PG [2][2];
    function new();
      super.new();
      G[1][0] = 41; H[1][0][1] = 42; A[2] = 43; PK = 16'h2c2b;
      LA[1][0] = 46; PG[1][0] = 47;
    endfunction
    function int g();     return G[1][0]; endfunction
    function int h();     return H[1][0][1]; endfunction
    function int a();     return A[2]; endfunction
    function int pk_e();  return PK[1]; endfunction
    function int part();  return G[1][0][3:0]; endfunction
    function int inh();   return G2[1][0]; endfunction
    function int la();    return LA[1][0]; endfunction
    function int pg();    return PG[1][0]; endfunction
    function int rmw();   G[1][0] += 100; G[1][0]++; return G[1][0]; endfunction
  endclass

  task automatic check(string name, int got, int want);
    if (got === want) $display("PASS %s", name);
    else $display("FAIL %s got=%0d want=%0d", name, got, want);
  endtask

  initial begin
    c o;
    G[1][0] = 77; H[1][0][1] = 78; A[2] = 79; PK = 16'h5150; G2[1][0] = 82;
    o = new;
    check("2-D member, constant indices", o.g(), 41);
    check("3-D member, constant indices", o.h(), 42);
    check("1-D member", o.a(), 43);
    check("packed member element", o.pk_e(), 44);
    check("part select of a 2-D element", o.part(), 9);
    check("inherited 2-D member", o.inh(), 61);
    check("member named like a localparam array", o.la(), 46);
    check("member named like a package array", o.pg(), 47);
    check("read-modify-write of a 2-D element", o.rmw(), 142);
    check("module arrays untouched", G[1][0] + H[1][0][1] + A[2] + G2[1][0], 77 + 78 + 79 + 82);
    check("module packed array untouched", PK, 16'h5150);
    check("localparam and package arrays", LA[1][0] * 10 + PG[1][0], 73);
    $finish;
  end
endmodule
