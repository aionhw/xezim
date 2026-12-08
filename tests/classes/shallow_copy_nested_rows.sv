// §8.12 (#1714): a shallow copy owns its own nested collection rows: a
// delete, write or clear through the copy leaves the source object's rows,
// and the copy's rows outlive the source object.
typedef struct { int d[][int][string]; int aa[string]; int q[$]; int dd[]; } s_t;
typedef struct { int x; string s; } in_t;
class A;
  int v[][int][string];
  int w[][string];
  s_t st;
  in_t sa[string];
  int fq[2][string];
  int qa[$][int];
endclass
module top;
  int fails = 0;
  task check(string label, bit ok);
    if (ok) $display("T|PASS|%s", label);
    else begin fails++; $display("T|FAIL|%s", label); end
  endtask
  initial begin
    A a, b;
    int r[int];
    a = new;
    a.v = new[2];
    a.v[0][5]["k"] = 1;
    a.v[0][6]["j"] = 2;
    a.v[1][7]["m"] = 3;
    a.w = new[1];
    a.w[0]["x"] = 4;
    a.st.d = new[1];
    a.st.d[0][5]["k"] = 1;
    a.st.d[0][6]["k"] = 2;
    a.st.aa["x"] = 3;
    a.st.q.push_back(4);
    a.st.dd = new[2];
    a.st.dd[1] = 5;
    a.sa["k"].x = 1; a.sa["k"].s = "one"; a.sa["j"].x = 2;
    a.fq[1]["m"] = 3; a.fq[1]["n"] = 4;
    r[5] = 50; r[6] = 60;
    a.qa.push_back(r);
    b = new a;
    b.v[0].delete(5);
    b.w[0].delete("x");
    check("dynamic of associative: source row kept", a.v[0][5]["k"] == 1 && a.v[0].num() == 2);
    check("dynamic of associative: copy row deleted",
          b.v[0].num() == 1 && !b.v[0].exists(5) && b.v[0][6]["j"] == 2);
    check("dynamic of associative, one level", a.w[0].num() == 1 && a.w[0]["x"] == 4 && b.w[0].num() == 0);
    b.v[1][7]["m"] = 30;
    a.v[1][7]["n"] = 31;
    check("dynamic of associative: rows written apart",
          a.v[1][7]["m"] == 3 && a.v[1][7].num() == 2 && b.v[1][7]["m"] == 30 && b.v[1][7].num() == 1);
    b.v[1].delete();
    check("dynamic of associative: copy row cleared", a.v[1].num() == 1 && b.v[1].num() == 0);
    b.st.d[0].delete(5);
    b.st.aa.delete("x");
    b.st.q.push_back(40);
    b.st.dd[1] = 50;
    check("struct member dynamic of associative",
          a.st.d[0].num() == 2 && a.st.d[0][5]["k"] == 1 && b.st.d[0].num() == 1);
    check("struct member associative", a.st.aa.num() == 1 && b.st.aa.num() == 0);
    check("struct member queue", a.st.q.size() == 1 && b.st.q.size() == 2);
    check("struct member dynamic array", a.st.dd[1] == 5 && b.st.dd[1] == 50);
    b.sa.delete("k");
    b.fq[1].delete("m");
    b.qa[0].delete(5);
    b.sa["j"].x = 20;
    check("associative of structs",
          a.sa.num() == 2 && a.sa["k"].x == 1 && a.sa["k"].s == "one" && a.sa["j"].x == 2
          && b.sa.num() == 1 && b.sa["j"].x == 20);
    check("fixed of associative", a.fq[1].num() == 2 && a.fq[1]["m"] == 3 && b.fq[1].num() == 1);
    check("queue of associative", a.qa[0].num() == 2 && a.qa[0][5] == 50 && b.qa[0].num() == 1);
    a = null;
    begin
      A c = new;
      c.st.aa["y"] = 9;
      c.v = new[1];
      c.v[0][1]["z"] = 1;
      check("copy rows outlive the source",
            b.st.d[0].num() == 1 && b.st.d[0][6]["k"] == 2 && b.v[0][6]["j"] == 2);
    end
    $display("T|SUMMARY|%0d", fails);
  end
endmodule
