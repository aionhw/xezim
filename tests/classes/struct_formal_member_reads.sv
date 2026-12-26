// IEEE 1800-2023 §7.2, §8.25, §13.5.1, §13.5.2: class methods that read
// members of an unpacked-struct input formal, declared as the struct or as a
// type parameter bound to it. See struct_formal_member_reads.rs for the
// derivation of every expected value.
package sfr;
  typedef struct {
    string       kind;
    real         v;
    int          n;
    int unsigned u;
    logic [7:0]  b;
    bit   [3:0]  nib;
    longint      big;
  } xact_t;
  typedef struct { int a; real r; } inner_t;
  typedef struct { inner_t in1; byte c; string tag; } outer_t;
  typedef struct { int arr[2]; int k; } arr_t;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } pk_t;

  class sb;
    // A real class property: a statement over it runs as a statement
    // fallback, which carries the struct leaves it names.
    real    sum;
    int     cnt, neg, big_u, bsum, xs;
    longint bigsum;
    int     kinds;
    function void write(xact_t x);
      if (x.kind == "I") return;
      sum += x.v;
      cnt += x.n;
      if (x.n < 0) neg++;
      if (x.u > 32'd200) big_u++;
      if ($isunknown(x.b)) xs++;
      else bsum += x.b + x.nib;
      bigsum += x.big;
      kinds += x.kind.len() + (x.kind == "G" ? 10 : 0);
    endfunction
    // Writes to members of the formal stay in the callee (pass by value).
    function int scratch(xact_t x);
      x.n = x.n * 2;
      x.v = x.v + 1.0;
      x.kind = (x.kind == "SS") ? "TT" : "U";
      x.nib = x.nib + 4'd1;
      return x.n + int'(x.v) + x.kind.len() + x.nib;
    endfunction
    // A member write inside a statement fallback, read back compiled.
    function real fallback_write(xact_t x);
      x.v = sum * 0.0 + x.v * 2.0;
      return x.v + x.n;
    endfunction
    function int nest(outer_t o);
      return o.in1.a + int'(o.in1.r) + o.c + o.tag.len();
    endfunction
    // Two struct formals: the leaves of each follow the formals in order.
    function real two(inner_t y, xact_t x);
      return x.v + y.r + y.a - x.n;
    endfunction
    // An unpacked array member: declines (formal_struct_use).
    function int arr(arr_t s);
      return s.arr[1] + s.k;
    endfunction
    // Written, then passed whole: declines (formal_struct_use).
    function int fwd_after_write(xact_t x);
      x.n = 99;
      return peek(x);
    endfunction
    function int peek(xact_t y);
      return y.n;
    endfunction
    // A packed struct formal.
    function int pk(pk_t q);
      return q.hi * 16 + q.lo;
    endfunction
  endclass

  class tsb #(type T = int);
    real acc;
    int  hits;
    function void write(T t);
      acc += t.v * t.n;
      if (t.kind == "G") hits++;
    endfunction
  endclass
endpackage

module top;
  import sfr::*;
  sb s;
  tsb #(xact_t) ts;
  xact_t x;
  outer_t o;
  arr_t a;
  pk_t q;
  int fails;
  longint scratch_sum, nest_sum, arr_sum, fwd_sum, pk_sum;
  real fb_sum, two_sum;

  task automatic check_i(string what, longint got, longint exp);
    if (got !== exp) begin
      $display("TAG_FAIL %s: got %0d expected %0d", what, got, exp);
      fails++;
    end
  endtask

  task automatic check_r(string what, real got, real exp);
    if (got != exp) begin
      $display("TAG_FAIL %s: got %f expected %f", what, got, exp);
      fails++;
    end
  endtask

  initial begin
    s = new;
    ts = new;
    for (int i = 0; i < 300; i++) begin
      x.kind = (i % 5 == 0) ? "I" : ((i % 2 == 1) ? "G" : "SS");
      x.v = i * 0.25;
      x.n = i - 100;
      x.u = i;
      x.b = (i % 50 == 7) ? 8'bx : 8'(i);
      x.nib = 4'(i);
      x.big = longint'(i) << 33;
      s.write(x);
      ts.write(x);
      scratch_sum += s.scratch(x);
      fb_sum += s.fallback_write(x);
      // The caller's struct is untouched by the callees' member writes.
      if (x.n != i - 100 || x.v != i * 0.25 || x.nib != 4'(i)
          || x.kind != ((i % 5 == 0) ? "I" : ((i % 2 == 1) ? "G" : "SS"))) begin
        $display("TAG_FAIL caller struct changed at %0d", i);
        fails++;
      end
      o.in1.a = i;
      o.in1.r = 1.5 * i;
      o.c = 8'(i);
      o.tag = (i % 3 == 0) ? "abc" : "z";
      nest_sum += s.nest(o);
      two_sum += s.two(o.in1, x);
      a.arr[0] = 3;
      a.arr[1] = 3 * i;
      a.k = 1;
      arr_sum += s.arr(a);
      fwd_sum += s.fwd_after_write(x);
      if (x.n != i - 100) begin
        $display("TAG_FAIL forwarded write leaked at %0d", i);
        fails++;
      end
      q = 8'(i);
      pk_sum += s.pk(q);
    end
    check_r("sum", s.sum, 9000.0);
    check_i("cnt", s.cnt, 12000);
    check_i("neg", s.neg, 80);
    check_i("big_u", s.big_u, 80);
    check_i("bsum", s.bsum, 27968);
    check_i("xs", s.xs, 6);
    check_i("bigsum", s.bigsum, 36000 * 64'd8589934592);
    check_i("kinds", s.kinds, 1560);
    check_r("acc", ts.acc, 1117512.5);
    check_i("hits", ts.hits, 120);
    check_i("scratch", scratch_sum, 43908);
    check_r("fallback_write", fb_sum, 37275.0);
    check_i("nest", nest_sum, 113518);
    check_r("two", two_sum, 108487.5);
    check_i("arr", arr_sum, 134850);
    check_i("fwd", fwd_sum, 29700);
    check_i("pk", pk_sum, 33586);
    if (fails == 0) $display("TAG_PASS");
  end
endmodule
