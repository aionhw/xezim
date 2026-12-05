// §7.4.5, §8.9, §8.25: a multi-dimensional static array of a class with a
// value parameter, sized by that parameter (`static int SQ[N][2]`,
// `static byte SR[2][N:1]`), has each specialization's shape: its last
// elements are written and read in its methods, and `foreach` sees the shape.
// Expected values are the reference simulator's.
module top;
  class p #(int N = 2);
    static int SQ [N][2];
    static byte SR [2][N:1];
    static function void s();
      SQ[N-1][1] = N;
      SR[1][N] = N * 2;
      SR[0][1] = -N;
    endfunction
    static function int g(); return SQ[N-1][1] * 1000 + SR[1][N] * 10; endfunction
    static function int sz(); return $size(SQ) * 10 + $size(SR, 2); endfunction
    static function int n();
      int k = 0;
      foreach (SQ[i, j]) k++;
      return k;
    endfunction
  endclass

  task automatic check(string name, int got, int want);
    if (got === want) $display("PASS %s", name);
    else $display("FAIL %s got=%0d want=%0d", name, got, want);
  endtask

  initial begin
    p#()::s();
    p#(3)::s();
    check("default specialization", p#()::g(), 2040);
    check("N = 3", p#(3)::g(), 3060);
    check("foreach over each shape", p#()::n() * 10 + p#(3)::n(), 46);
    check("$size in a method", p#()::sz() * 100 + p#(3)::sz(), 2233);
    $finish;
  end
endmodule
