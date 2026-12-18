// Two packages export `who` under one C name (IEEE 1800-2017 sec. 35.5.3).
// A context import declared in a package calls the export of that package;
// svSetScope selects one by name. Lines tagged `T|` are checked by the
// cargo test.
package pa;
  function int who(); return 1; endfunction
  export "DPI-C" function who;
  import "DPI-C" context function int call_who_a();
endpackage
package pb;
  function int who(); return 2; endfunction
  export "DPI-C" function who;
  import "DPI-C" context function int call_who_b();
  import "DPI-C" context function int call_who_in(input string path);
endpackage
module top;
  initial begin
    $display("T|import a=%0d b=%0d", pa::call_who_a(), pb::call_who_b());
    $display("T|set pa=%0d pb=%0d", pb::call_who_in("pa"), pb::call_who_in("pb"));
  end
endmodule
