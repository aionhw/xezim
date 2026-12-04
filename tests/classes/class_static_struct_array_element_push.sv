// §7.10.2.2, §8.9: an element of a STATIC fixed-size array of unpacked
// structs, named bare (or through `this.`) inside a method and pushed into a
// queue, carries its members.
typedef struct { int a; int b; } in_t;
typedef struct { int x; in_t inner; } item_t;
typedef struct { int x; int q[$]; } qs_t;
class pbox #(int N = 2);
  static item_t parr[N];
  item_t r[$];
  function void run();
    parr[1].x = N;
    parr[1].inner.b = 10 * N;
    r.push_back(parr[1]);
    $display("T|p%0d %0d %0d", N, r[0].x, r[0].inner.b);
  endfunction
endclass
class base_c;
  static item_t bsarr[2];
endclass
class box extends base_c;
  static item_t sarr[2];
  static item_t s2[2][2];
  item_t r[$];
  in_t ri[$];
  static qs_t qarr[2];
  qs_t rq[$];
  function void fill();
    sarr[0].x = 11; sarr[0].inner.a = 21; sarr[0].inner.b = 31;
    sarr[1].x = 12; sarr[1].inner.a = 22; sarr[1].inner.b = 32;
    s2[1][0].x = 14; s2[1][0].inner.a = 24; s2[1][0].inner.b = 34;
    bsarr[1].x = 16; bsarr[1].inner.a = 26; bsarr[1].inner.b = 36;
  endfunction
  function void run(int k);
    r.push_back(sarr[1]);
    r.push_back(this.sarr[0]);
    r.push_back(sarr[k]);
    r.push_front(sarr[0]);
    r.insert(1, sarr[1]);
    r.push_back(s2[1][0]);
    r.push_back(s2[k][k - 1]);
    r.push_back(bsarr[1]);
    r.push_back(k ? sarr[1] : sarr[0]);
    r.push_back(box::sarr[0]);
    ri.push_back(sarr[1].inner);
    ri.push_back(sarr[k - 1].inner);
    qarr[1].x = 5;
    qarr[1].q.push_back(7);
    qarr[k].q.push_back(8);
    $display("T|qarr %0d %0d %p", qarr[1].x, qarr[1].q.size(), qarr[1].q);
    rq.push_back(qarr[1]);
  endfunction
endclass
module top;
  box b;
  pbox #(2) p2;
  pbox #(3) p3;
  initial begin
    b = new();
    b.fill();
    b.run(1);
    foreach (b.r[i]) $display("T|r%0d %0d %0d %0d", i, b.r[i].x, b.r[i].inner.a, b.r[i].inner.b);
    foreach (b.ri[i]) $display("T|ri%0d %0d %0d", i, b.ri[i].a, b.ri[i].b);
    $display("T|rq %0d %0d %0d", b.rq[0].x, b.rq[0].q.size(), b.rq[0].q[1]);
    $display("T|cls %0d %0d", box::qarr[1].q.size(), box::qarr[1].q[0]);
    p2 = new();
    p3 = new();
    p2.run();
    p3.run();
    b.sarr[1].x = 99;
    $display("T|copy %0d %0d", b.r[0].x, b.r[1].x);
    $finish;
  end
endmodule
