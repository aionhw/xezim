// Nested associative rows of a local and of an object, deleted and released
// repeatedly; every surviving row keeps its value.
class Holder;
  int na[int][int];
  int nn[int][int][string];
endclass

module top;
  int fails = 0;

  task automatic check(string label, bit ok);
    if (ok) $display("T|PASS|%s", label);
    else begin
      $display("T|FAIL|%s", label);
      fails++;
    end
  endtask

  task automatic local_rows(int k, output int n, output int v, output int w, output int d);
    int laa[int][int];
    int lda[][int];
    int lnn[int][int][string];
    laa[k % 4][k] = k;
    laa[(k + 1) % 4][k] = k + 1;
    laa[(k + 2) % 4][1] = 7;
    lnn[k][1]["a"] = k;
    lnn[k][2]["b"] = 2 * k;
    laa.delete((k + 1) % 4);
    lnn[k].delete(1);
    n = laa.num() + lnn[k].num();
    v = laa[k % 4][k] + lnn[k][2]["b"];
    w = laa.exists((k + 1) % 4);
    lda = new[3];
    lda[0][k] = k;
    lda[2][k + 1] = 1;
    lda = new[2](lda);
    lda = new[4](lda);
    d = lda[0][k] + 100 * lda[2].num() + 1000 * lda.size();
  endtask

  initial begin
    Holder h = new;
    int n, v, w, d, sum_n = 0, sum_v = 0, sum_w = 0, sum_d = 0;
    for (int k = 0; k < 40; k++) begin
      local_rows(k, n, v, w, d);
      sum_n += n;
      sum_v += v;
      sum_w += w;
      sum_d += d;
    end
    check("local rows count", sum_n == 120);
    check("local rows values", sum_v == 2340);
    check("local deleted rows gone", sum_w == 0);
    check("local dynamic rows resized", sum_d == 160780);

    for (int k = 0; k < 40; k++) begin
      if (k >= 8) h.na.delete(k % 8);
      h.na[k % 8][k] = k;
      h.nn[k % 5][k]["x"] = k;
      if (k % 5 == 4) h.nn[k % 5].delete(k - 5);
    end
    check("object rows count", h.na.num() == 8 && h.na[7].num() == 1);
    check("object row value", h.na[7][39] == 39 && h.na[0][32] == 32);
    check("object nested row deleted", !h.nn[4].exists(34) && h.nn[4][39]["x"] == 39);
    h.na.delete();
    h.nn.delete();
    check("object rows cleared", h.na.num() == 0 && h.nn.num() == 0);
    h.na[3][4] = 5;
    check("object row after clear", h.na[3][4] == 5 && h.na[3].num() == 1);
    $display("T|SUMMARY|%0d", fails);
  end
endmodule
