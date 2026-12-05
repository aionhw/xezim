// §7.4.1, §8.4, §11.4.12, §23.9: a write through a select chain on a class
// property in a method (`PK[0][7] = 1`, `PK[1][3:0] = 9`, `P3[0][1] = 'ha`,
// `PK[1] += 1`, a nonblocking bit write) stores into the property, not into a
// same-named module variable, on the interpreter and in a compiled method.
// Expected values are the reference simulator's.
module top;
  logic [1:0][7:0] PK;
  logic [2:0][1:0][3:0] P3;
  int A [4];
  logic [1:0][7:0] SPK;

  class c;
    logic [1:0][7:0] PK;
    logic [2:0][1:0][3:0] P3;
    int A [4];
    static logic [1:0][7:0] SPK;
    function new(); PK = 16'h2c2b; P3 = 24'h123456; A[2] = 40; endfunction
    function void bits(); PK[0][7] = 1'b1; PK[1][3:0] = 4'h9; P3[0][1] = 4'ha; endfunction
    function void rmw(); PK[1] += 1; PK[0][0] ^= 1'b1; endfunction
    task nba(); PK[0][1] <= 1'b0; #1; endtask
    function void arr(); A[2] = 41; A[1][3:0] = 4'h9; endfunction
    static function void st(); SPK = 16'h0000; SPK[1][2] = 1'b1; SPK[0] = 8'h77; endfunction
  endclass

  task automatic check(string name, logic [31:0] got, logic [31:0] want);
    if (got === want) $display("PASS %s", name);
    else $display("FAIL %s got=%h want=%h", name, got, want);
  endtask

  initial begin
    c o = new;
    PK = 16'h5150; P3 = '0; A[2] = 7; A[1] = 0; SPK = 16'h0000;
    o.bits();
    check("bit, part select and 3-D element writes", {o.PK, 16'h0}, {16'h29ab, 16'h0});
    check("3-D packed member", o.P3, 24'h1234a6);
    o.rmw();
    check("read-modify-write", o.PK, 16'h2aaa);
    o.nba();
    check("nonblocking bit write", o.PK, 16'h2aa8);
    o.arr();
    check("unpacked member element and part select", o.A[2] * 100 + o.A[1], 4109);
    c::st();
    check("static packed member", c::SPK, 16'h0477);
    o.PK[1][0] = 1'b1;
    check("write through a handle", o.PK, 16'h2ba8);
    check("module variables untouched", {PK, 8'h0} | P3 | A[2] | A[1] | SPK, {16'h5150, 8'h0} | 7);
    $finish;
  end
endmodule
