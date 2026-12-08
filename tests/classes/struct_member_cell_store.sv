// §7.2, §6.11.3, §8.5 (#1714): a method's write of a member of an unpacked
// struct property keeps the member's own width and signedness, whether the
// method runs in the interpreter, compiled, or as a one-statement setter.
typedef struct { bit [3:0] a; logic [7:0] b; int c; logic signed [5:0] s; } s_t;
class C;
  s_t p;
  function void f(int x);
    p.a = x;
    p.b = x;
    p.c = x;
  endfunction
  function void g(longint x);
    p.a = x;
    p.c = x;
  endfunction
  function void seta(int x); p.a = x; endfunction
  function void sets(int x); p.s = x; endfunction
endclass
module top;
  int fails = 0;
  task check(string label, bit ok);
    if (ok) $display("T|PASS|%s", label);
    else begin fails++; $display("T|FAIL|%s", label); end
  endtask
  initial begin
    C o = new;
    C q = new;
    int r;
    o.f(-1);
    check("negative value into unsigned members", o.p.a == 15 && o.p.b == 255 && o.p.c == -1);
    o.f(20);
    check("value wider than the member", o.p.a == 4 && o.p.b == 20 && o.p.c == 20);
    o.g(64'h1_0000_0013);
    check("64-bit value", o.p.a == 3 && o.p.c == 19);
    check("member in an expression", o.p.a + 4'd1 == 4'd4);
    for (int i = 0; i < 40; i++) begin
      q.seta(-1 - i);
      q.sets(100 + i);
    end
    check("setter, unsigned member", q.p.a == 8);
    check("setter, signed member", q.p.s == 11);
    r = q.p.a + q.p.s;
    check("setter members in an expression", r == 19);
    q.seta(-2);
    check("setter after the loop", q.p.a == 14);
    $display("T|SUMMARY|%0d", fails);
  end
endmodule
