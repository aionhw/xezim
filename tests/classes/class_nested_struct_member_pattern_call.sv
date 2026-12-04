// §7.2.2, §10.9.2, §13.4.1: an assignment pattern or a function result
// assigned to a nested unpacked-struct member of an element of a class
// property's collection stores every member.
typedef struct { int a; int b; } in_t;
typedef struct { int x; in_t inner; } item_t;
typedef struct { int y; item_t mid; } deep_t;
class box;
  item_t arr[4];
  item_t q[$];
  item_t d[];
  item_t aa[string];
  deep_t dp[2];
  item_t one;
  int calls;
  function in_t mk(int v);
    calls++;
    mk.a = v;
    mk.b = v + 1;
  endfunction
  function void run(int k);
    q.push_back(arr[0]);
    q.push_back(arr[1]);
    d = new[2];
    arr[0].inner = '{a: 5, b: 6};
    arr[1].inner = mk(7);
    q[0].inner = '{8, 9};
    q[1].inner = mk(10);
    arr[2].inner = q[1].inner;
    arr[2].inner.b = 99;
    d[1].inner = '{default: 3};
    aa["k"].inner = mk(20);
    arr[k + 2].inner = '{b: 41, a: 40};
    dp[1].mid.inner = '{50, 51};
    dp[0].mid = '{x: 60, inner: '{61, 62}};
    this.arr[k].inner = '{a: 70, b: 71};
    one.inner = '{80, 81};
  endfunction
endclass
module top;
  box b;
  initial begin
    b = new();
    b.run(1);
    b.one.x = 1;
    b.dp[1].mid.x = 2;
    $display("T|pat %0d %0d", b.arr[0].inner.a, b.arr[0].inner.b);
    $display("T|this %0d %0d %0d", b.arr[1].inner.a, b.arr[1].inner.b, b.calls);
    $display("T|qpat %0d %0d", b.q[0].inner.a, b.q[0].inner.b);
    $display("T|qcall %0d %0d", b.q[1].inner.a, b.q[1].inner.b);
    $display("T|copy %0d %0d %0d", b.arr[2].inner.a, b.arr[2].inner.b, b.q[1].inner.b);
    $display("T|dyn %0d %0d %0d", b.d[1].inner.a, b.d[1].inner.b, b.d[0].inner.a);
    $display("T|assoc %0d %0d", b.aa["k"].inner.a, b.aa["k"].inner.b);
    $display("T|var %0d %0d", b.arr[3].inner.a, b.arr[3].inner.b);
    $display("T|deep %0d %0d", b.dp[1].mid.inner.a, b.dp[1].mid.inner.b);
    $display("T|deep2 %0d %0d %0d", b.dp[0].mid.x, b.dp[0].mid.inner.a, b.dp[0].mid.inner.b);
    $display("T|one %0d %0d", b.one.inner.a, b.one.inner.b);
    $display("T|untouched %0d %0d", b.arr[0].x, b.q[0].x);
    b.one.inner = '{90, 91};
    b.arr[3].inner = b.mk(92);
    b.q[0].inner = '{a: 94, b: 95};
    b.dp[1].mid.inner = b.mk(96);
    $display("T|outside %0d %0d %0d %0d %0d", b.one.x, b.one.inner.a, b.one.inner.b, b.arr[3].inner.a, b.arr[3].inner.b);
    $display("T|outside2 %0d %0d %0d %0d %0d", b.q[0].inner.a, b.q[0].inner.b, b.dp[1].mid.x, b.dp[1].mid.inner.a, b.dp[1].mid.inner.b);
    $finish;
  end
endmodule
