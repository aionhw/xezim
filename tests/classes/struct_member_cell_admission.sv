// §7.2, §8.25 (#1714): members of an unpacked struct property that are not a
// fixed-width integral scalar keep their own layout when a method writes them:
// a member typed by a class type parameter takes each specialization's width,
// and whole unpacked-array and class-handle members are copied whole.
typedef struct { int x; byte y; } in_t;
typedef int arr3_t[3];
class Item; int v; function new(int n); v = n; endfunction endclass
typedef struct { int arr[3]; Item h; arr3_t ta; bit [3:0] n; } s_t;
class C;
  s_t st;
  function void f1(); st.arr = '{1, 2, 3}; endfunction
  function void f3(); Item it = new(7); st.h = it; endfunction
  function void f4(); st.ta = '{4, 5, 6}; endfunction
  function void f5(int k); st.n = k; endfunction
endclass
class D #(type T = byte);
  typedef struct { T a; int k; } s_t;
  s_t p;
  function void f(longint x); p.a = x; p.k = x; endfunction
endclass
module top;
  int fails = 0;
  task check(string label, bit ok);
    if (ok) $display("T|PASS|%s", label);
    else begin fails++; $display("T|FAIL|%s", label); end
  endtask
  initial begin
    C o = new;
    D #(shortint) d16 = new;
    D d8 = new;
    o.f1(); o.f3(); o.f4(); o.f5(-3);
    check("unpacked array member", o.st.arr[0] == 1 && o.st.arr[1] == 2 && o.st.arr[2] == 3);
    check("class handle member", o.st.h != null && o.st.h.v == 7);
    check("unpacked typedef member", o.st.ta[0] == 4 && o.st.ta[2] == 6);
    check("integral member", o.st.n == 13);
    d16.f(64'h12345);
    d8.f(64'h12345);
    check("type parameter member, shortint", d16.p.a == 16'h2345 && d16.p.k == 32'h12345);
    check("type parameter member, default byte", d8.p.a == 8'h45);
    $display("T|SUMMARY|%0d", fails);
  end
endmodule
