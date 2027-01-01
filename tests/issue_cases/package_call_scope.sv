// §26.3 (#3199): a package call must use the lexical declaration even after compilation.
package pa;
  function automatic int val(int k); return 1; endfunction
  int hits;
  function automatic void show(); hits++; endfunction
  function void f(); show(); endfunction
  class c;
    function void m(); show(); endfunction
    function int get(); return val(0); endfunction
  endclass
endpackage
package pb;
  function automatic int val(int k); return 2; endfunction
  int hits;
  function automatic void show(); hits++; endfunction
  function void f(); show(); endfunction
endpackage
module top;
  int hits; pa::c o = new;
  function automatic void show(); hits++; endfunction  // never called
  initial begin
    repeat (100) begin pa::f(); pb::f(); o.m(); end
    if (pa::hits != 200 || pb::hits != 100 || hits != 0) $display("FAIL calls");
    if (o.get() != 1 || pb::val(0) != 2) $display("FAIL expression");
    $display("DONE");
  end
endmodule
