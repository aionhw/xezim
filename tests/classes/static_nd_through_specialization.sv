// §8.23, §8.25, §20.7: a multi-dimensional static array of a parameterized
// class named through a specialization from outside the class
// (`p#(3)::SQ[2][1]`, `$size(p#(3)::SQ)`) is that specialization's array:
// its elements are the ones the class's static methods write, and the array
// query functions see its shape. Also through a typedef of the
// specialization, from a package, and from a method of another class.
// Expected values are the reference simulator's.
package pk;
  class pp #(int N = 2);
    static int SQ [N][2];
    static function void s(); SQ[N-1][1] = N; endfunction
  endclass
endpackage
module top;
  class p #(int N = 2);
    typedef struct packed { logic [3:0] a; logic [3:0] b; } s_t;
    static int SQ [N][2];
    static s_t SP [N][2];
    static int S1 [N];
    static int S3 [N][2][2];
    static int F2 [2][3];
    static function void s();
      SQ[N-1][1] = N;
      S1[N-1] = N * 10;
      S3[N-1][1][0] = N * 100;
      F2[1][2] = N + 7;
      SP[N-1][0] = 8'hA0 + N;
    endfunction
    static function int g(); return SQ[0][0]; endfunction
    static function int ga(); return SP[1][1].a; endfunction
  endclass
  typedef p#(3) p3_t;
  class user;
    static function int get(); return p#(4)::SQ[3][1]; endfunction
    static function int sz(); return $size(p#(4)::SQ); endfunction
  endclass
  int checked = 0, failed = 0;
  task automatic check(string name, int got, int want);
    checked++;
    if (got == want) $display("PASS %s", name);
    else begin
      failed++;
      $display("FAIL %s: expected %0d, got %0d", name, want, got);
    end
  endtask
  initial begin
    int N = 1;
    p#(3)::s();
    p#()::s();
    p#(4)::s();
    pk::pp#(3)::s();
    check("element of p#(3)", p#(3)::SQ[2][1], 3);
    check("element of p#()", p#()::SQ[1][1], 2);
    check("element through a typedef", p3_t::SQ[2][1], 3);
    check("one-dimensional element", p#(3)::S1[2], 30);
    check("three-dimensional element", p#(3)::S3[2][1][0], 300);
    check("fixed-size two-dimensional element", p#(3)::F2[1][2], 10);
    check("fixed-size two-dimensional element of p#()", p#()::F2[1][2], 9);
    check("package class element", pk::pp#(3)::SQ[2][1], 3);
    check("index read in the caller's scope", p#(3)::SQ[N + 1][N], 3);
    check("part-select of an element", p#(3)::SQ[2][1][1:0], 3);
    check("member of a struct element", p#(3)::SP[2][0].b, 3);
    check("$size of p#()", $size(p#()::SQ), 2);
    check("$size of p#(3)", $size(p#(3)::SQ), 3);
    check("$size through a typedef", $size(p3_t::SQ), 3);
    check("$size of the one-dimensional array through a typedef", $size(p3_t::S1), 3);
    check("$size of the second dimension", $size(p#(3)::SQ, 2), 2);
    check("$size of the third dimension", $size(p#(3)::S3, 3), 2);
    check("$size of a row", $size(p#(3)::SQ[0]), 2);
    check("$left", $left(p#(3)::SQ), 0);
    check("$right", $right(p#(3)::SQ), 2);
    check("$high", $high(p#(3)::SQ), 2);
    check("$dimensions", $dimensions(p#(3)::SQ), 3);
    check("$unpacked_dimensions", $unpacked_dimensions(p#(3)::S3), 3);
    check("$size of the package class array", $size(pk::pp#(3)::SQ), 3);
    check("read in a method of another class", user::get(), 4);
    check("$size in a method of another class", user::sz(), 4);
    p#(3)::SQ[0][0] = 77;
    check("write from module scope", p#(3)::SQ[0][0], 77);
    check("write seen by the class's method", p#(3)::g(), 77);
    check("other specialization untouched", p#()::SQ[0][0], 0);
    p#(4)::SQ[1][0] = 11;
    p#(4)::SQ[1][0] += 1;
    check("compound write", p#(4)::SQ[1][0], 12);
    p#(3)::SP[1][1].a = 4'd9;
    check("member write seen by the class's method", p#(3)::ga(), 9);
    check("member write leaves the other member", p#(3)::SP[1][1].b, 0);
    p3_t::SQ[0][1] = 5;
    check("write through a typedef", p#(3)::SQ[0][1], 5);
    if (failed == 0) $display("SUMMARY all %0d checks passed", checked);
    else $display("SUMMARY %0d of %0d checks failed", failed, checked);
    $finish;
  end
endmodule
