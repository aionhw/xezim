// §7.4.1, §8.4, §23.9: a select chain on a packed class property
// (`PK[1][0]`, `PK[0][3:0]`, `P3[2][1][3]`) in a method reads the property,
// not a same-named module variable whose packed dimensions the chain used to
// take, on the interpreter and in a compiled method. Expected values are the
// reference simulator's.
module top;
  logic [1:0][7:0] PK;
  logic [2:0][1:0][3:0] P3;
  logic [1:0][7:0] SPK;

  class base;
    logic [1:0][7:0] PK;
  endclass

  class c extends base;
    logic [2:0][1:0][3:0] P3;
    static logic [1:0][7:0] SPK;
    function new(); PK = 16'h2c2b; P3 = 24'h123456; SPK = 16'h4d4c; endfunction
    function int bits(); return PK[1][0] * 10 + PK[1][2]; endfunction
    function int part(); return PK[0][3:0]; endfunction
    function int elem(); return PK[1]; endfunction
    function int deep(); return P3[2][1][3] * 10 + P3[1][0]; endfunction
    static function int st(); return SPK[1][2] * 10 + SPK[0][0]; endfunction
  endclass

  task automatic check(string name, int got, int want);
    if (got === want) $display("PASS %s", name);
    else $display("FAIL %s got=%0d want=%0d", name, got, want);
  endtask

  initial begin
    c o = new;
    PK = 16'h5150; P3 = '0; SPK = 16'h0000;
    check("bits of an inherited packed member", o.bits(), 1);
    check("part select of an element", o.part(), 11);
    check("element", o.elem(), 44);
    check("three packed dimensions", o.deep(), 4);
    check("static packed member", c::st(), 10);
    check("module variables untouched", PK + P3 + SPK, 16'h5150);
    $finish;
  end
endmodule
