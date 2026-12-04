// §5.7.1, §7.2.1, §8.9: an unsized fill (`'0`, `'1`) assigned to a static
// packed-struct property in a method takes the property's width, so the
// members written after it and a read through the class scope see the whole
// struct.
module top;
  typedef struct packed { logic [4:0] data; logic [3:0] tag; } it_t;
  int failures = 0;

  class c;
    static it_t st;
    static struct packed { logic [4:0] data; logic [3:0] tag; } sa;
    static logic [8:0] sv;
    function void set_ones(); st = '1; sa = '1; sv = '1; endfunction
    function void set();
      st = '0; st.data = 5'h13; st.tag = 4'h2;
      sa = '0; sa.data = 5'h0b; sa.tag = 4'h9;
    endfunction
    function logic [4:0] read_data(); return st.data; endfunction
  endclass

  task automatic check(string name, logic [31:0] got, logic [31:0] expected);
    if (got === expected) $display("T|PASS|%s", name);
    else begin
      $display("T|FAIL|%s|got=%h|expected=%h", name, got, expected);
      failures++;
    end
  endtask

  initial begin
    c o = new;
    o.set_ones();
    check("fill of ones", c::st, 9'h1ff);
    check("fill of ones, anonymous struct", c::sa, 9'h1ff);
    check("fill of ones, vector", c::sv, 9'h1ff);
    check("width after a fill", $bits(c::st), 9);
    o.set();
    check("members after a zero fill", c::st, 9'h132);
    check("member read through the class scope", c::st.data, 5'h13);
    check("member read through a handle", o.st.tag, 4'h2);
    check("member read in a method", o.read_data(), 5'h13);
    check("anonymous struct members", c::sa, 9'h0b9);
    c::st.tag = 4'hc; o.sa.data = 5'h1f;
    check("member written through the class scope", c::st, 9'h13c);
    check("member written through a handle", c::sa, 9'h1f9);
    $display("T|SUMMARY|%0d", failures);
    $finish;
  end
endmodule
