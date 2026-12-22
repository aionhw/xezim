//! IEEE 1800-2023 §7.10.2.3, §7.5.3, §7.8.2: `delete()` with no index empties
//! the whole collection, so none of its old rows come back when it grows
//! again: not the entries of a queue's associative-array rows (`q[k][j]`),
//! not the elements of a queue of queues, not an associative member of a
//! queued struct (`q[k].f`), and not the string-keyed rows of a dynamic
//! array, whose regrown rows keep their declared key type. A sibling whose
//! name begins with the deleted one's (`dq2` beside `dq`), the same names in
//! the other generate scope, and a module-scope queue keep their contents.
//! Expected lines are Verilator 5.054's.
use xezim::simulate;

#[test]
fn delete_removes_every_row_and_nothing_else() {
    let src = r#"module tb;
  typedef struct { int f[int]; int g; } s_t;
  int tq [$][int];
  int tq2 [$][int];
  for (genvar i = 0; i < 2; i++) begin : gs
    int dq  [$][int];
    int dq2 [$][int];
    int dd  [][string];
    int nq  [$][$];
    s_t sq  [$];
    initial begin
      int t[int]; int u[$]; s_t s;
      t[5] = 50; t[7] = 70;
      u.push_back(1); u.push_back(2);
      s.f[3] = 30; s.g = 9;
      repeat (2) begin dq.push_back(t); dq2.push_back(t); nq.push_back(u); sq.push_back(s); end
      dd = new[2]; dd[0]["a"] = 1; dd[1]["b"] = 2;
      if (i == 0) begin
        dq.delete(); nq.delete(); sq.delete(); dd.delete();
      end
      #1;
      $display("S%0d dq=%0d dq2=%0d nq=%0d sq=%0d dd=%0d", i, dq.size(), dq2.size(), nq.size(), sq.size(), dd.size());
      if (i == 0) begin
        int e[int]; int eq[$]; s_t es;
        dq.push_back(e); nq.push_back(eq); sq.push_back(es); dd = new[2];
      end
      $display("R%0d dq0=%0d ex5=%0d nq0=%0d sqf=%0d sqex=%0d dd0=%0d dd1=%0d", i, dq[0].num(), dq[0].exists(5), nq[0].size(), sq[0].f.num(), sq[0].f.exists(3), dd[0].num(), dd[1].num());
      $display("K%0d dq2=%0d %0d", i, dq2[1][7], dq2[0].num());
      dd[1]["zz"] = 4;
      begin string k; void'(dd[1].first(k)); $display("T%0d %s %0d", i, k, dd[1]["zz"]); end
    end
  end
  initial begin
    int t[int];
    t[5] = 50; t[7] = 70;
    tq.push_back(t); tq.push_back(t); tq2.push_back(t);
    tq.delete();
    #2;
    begin int e[int]; tq.push_back(e); end
    $display("B tq=%0d n=%0d ex=%0d tq2=%0d %0d", tq.size(), tq[0].num(), tq[0].exists(7), tq2.size(), tq2[0][7]);
  end
endmodule
"#;
    let want = "\
S0 dq=0 dq2=2 nq=0 sq=0 dd=0
R0 dq0=0 ex5=0 nq0=0 sqf=0 sqex=0 dd0=0 dd1=0
K0 dq2=70 2
T0 zz 4
S1 dq=2 dq2=2 nq=2 sq=2 dd=2
R1 dq0=2 ex5=1 nq0=2 sqf=1 sqex=1 dd0=1 dd1=1
K1 dq2=70 2
T1 b 4
B tq=1 n=0 ex=0 tq2=1 70";
    let got: Vec<String> = simulate(src, 100)
        .expect("simulate")
        .output
        .iter()
        .map(|l| l.message.clone())
        .collect();
    assert_eq!(got.join("\n"), want, "{got:#?}");
}
