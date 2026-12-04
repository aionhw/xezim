// A class property whose type is a typedef'd unpacked struct, copied as a
// whole in a class method and then read member by member.
// IEEE 1800-2023 7.2.2 (a structure can be assigned as a whole), 10.4.1
// (the next statement sees the result of a blocking assignment), 8.5.
// Prints PASS or FAIL per check; the expected values are what both
// reference simulators print.
typedef struct { int a; int b; } item_t;

class acc_c;
  item_t src, dst;
  int total;

  function new();
    dst.a = 1;
    src.a = 10;
    src.b = 20;
  endfunction

  function int get_a();  return dst.a;  endfunction
  function void copy();  dst = src;     endfunction

  // one copy in a method without a loop
  function void copy_once();
    dst = src;
    total = dst.a;
  endfunction
  // a copy and a read of a member, in a loop
  function void loop_copy_read(int n);
    for (int i = 0; i < n; i++) begin dst = src; total += dst.a; end
  endfunction
  // control: a member write and a read, no whole-struct copy
  function void loop_member_write(int n);
    for (int i = 0; i < n; i++) begin dst.a = 10; total += dst.a; end
  endfunction
  // the copy is made by another method
  function void loop_call_copy(int n);
    for (int i = 0; i < n; i++) begin copy(); total += dst.a; end
  endfunction
  // the member is read by a function
  function void loop_copy_call_read(int n);
    for (int i = 0; i < n; i++) begin dst = src; total += get_a(); end
  endfunction
endclass

module top;
  acc_c h;
  int errors = 0;

  task automatic check(string name, int got, int want);
    if (got === want) $display("PASS %s", name);
    else begin $display("FAIL %s got=%0d want=%0d", name, got, want); errors++; end
  endtask

  initial begin
    h = new(); h.copy_once();           check("copy once",               h.total, 10);
    h = new(); h.loop_copy_read(10);    check("copy then read in a loop", h.total, 100);
    h = new(); h.loop_member_write(10); check("member write (control)",   h.total, 100);
    h = new(); h.loop_call_copy(10);    check("copy in another method",   h.total, 100);
    h = new(); h.loop_copy_call_read(10); check("copy then call that reads", h.total, 100);
    if (errors == 0) $display("PASS all checks");
    else $display("FAIL %0d checks", errors);
    $finish;
  end
endmodule
