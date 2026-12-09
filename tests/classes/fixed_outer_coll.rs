//! Per-object storage and reference-verified semantics for class properties whose
//! outer unpacked dimension(s) are fixed-size and whose inner dimension(s) are
//! collections (associative arrays, queues, or dynamic arrays; IEEE 1800 §7.4–§7.10).
use std::process::Command;

fn run_with_env(source: &str, top: &str, tag: &str, tier: &str, stress_gc: bool) -> String {
    let dir = std::env::temp_dir().join(format!(
        "xezim_fixed_outer_coll_{}_{}_{}_{}",
        std::process::id(),
        tag,
        tier,
        u8::from(stress_gc)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("design.sv");
    std::fs::write(&file, source).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", top])
        .arg(&file)
        .env("XEZIM_METHOD_TIER", tier);
    if stress_gc {
        cmd.env("XEZIM_CLASS_GC", "stress");
    }
    let result = cmd.output().expect("run xezim");
    let stdout = String::from_utf8_lossy(&result.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success(),
        "simulation failed (tier={tier}, stress_gc={stress_gc}):\n{stdout}\n{stderr}"
    );
    std::fs::remove_dir_all(dir).unwrap();
    stdout
}

const FIXED_OUTER_SV: &str = r#"module top;
  typedef bit signed [7:0] sbyte_t;

  class Base;
    int dd[4][string];
    int two[2][int][string];
    int signedarr[2][$];
    int f4[2][2][string][int];
    int dq[2][];
    int bq[2][$:2];
    int desc_aa[3:1][string];
    int desc_q[3:1][$];
    sbyte_t bs_arr[2][string];
  endclass

  class Sub extends Base;
    int sub_aa[2][string];
  endclass

  class ParamC #(parameter type K = string, parameter int W = 16);
    logic [W-1:0] pa[2][K];
  endclass

  function automatic void bump_q(ref int q[$]);
    q.push_back(44);
  endfunction

  task automatic push_row_copy(int q[$], output int sum, output int sz);
    q.push_back(99);
    sz = q.size();
    sum = 0;
    foreach (q[i]) sum += q[i];
  endtask

  initial begin
    Base h = new();
    Base h2;
    Sub sub = new();
    ParamC #(string, 16) pc = new();
    string fk, nk;
    int cnt, sum, sum2d, rsz, rsum, i_oob;

    // 1. dd[4][string]: writes, OOB ignore, exists, num, first, next, foreach, delete
    h.dd[0]["x"] = 3;
    h.dd[0]["a"] = 1;
    h.dd[2]["b"] = 9;
    i_oob = 4;
    h.dd[i_oob]["bad"] = 777;
    h.dd[-1]["bad"] = 888;
    $display("OUT|dd read=%0d/%0d/%0d ex=%0b/%0b num=%0d",
      h.dd[0]["x"], h.dd[i_oob]["bad"], h.dd[2]["b"],
      h.dd[0].exists("x"), h.dd[0].exists("nope"), h.dd[0].num());

    if (h.dd[0].first(fk))
      $display("OUT|dd_first=%s:%0d", fk, h.dd[0][fk]);
    nk = fk;
    if (h.dd[0].next(nk))
      $display("OUT|dd_next=%s:%0d", nk, h.dd[0][nk]);

    cnt = 0; sum = 0;
    foreach (h.dd[i]) begin
      cnt++;
      if (h.dd[i].exists("x")) sum += h.dd[i]["x"];
    end
    $display("OUT|dd_foreach_outer cnt=%0d sum=%0d", cnt, sum);

    sum = 0;
    foreach (h.dd[0][k]) sum += h.dd[0][k];
    $display("OUT|dd_foreach_row sum=%0d", sum);

    sum2d = 0;
    foreach (h.dd[i, k]) sum2d += h.dd[i][k] + i;
    $display("OUT|dd_foreach_2d sum=%0d", sum2d);

    // 2. two[2][int][string]
    h.two[0][10]["k"] = 11;
    h.two[1][20]["m"] = 12;
    h.two[1][30]["n"] = 13;
    $display("OUT|two read=%0d/%0d/%0d ex=%0b/%0b num=%0d/%0d",
      h.two[0][10]["k"], h.two[1][20]["m"], h.two[1][30]["n"],
      h.two[0][10].exists("k"), h.two[1].exists(20),
      h.two[0].num(), h.two[1].num());

    // 3. signedarr[2][$]
    h.signedarr[0].push_back(-5);
    h.signedarr[0].push_back(10);
    h.signedarr[1].push_front(20);
    h.signedarr[1].push_front(7);
    $display("OUT|sa sz=%0d/%0d vals=%0d/%0d/%0d/%0d",
      h.signedarr[0].size(), h.signedarr[1].size(),
      h.signedarr[0][0], h.signedarr[0][1],
      h.signedarr[1][0], h.signedarr[1][1]);
    sum = 0;
    foreach (h.signedarr[i, j]) sum += h.signedarr[i][j] + (i * 10 + j);
    $display("OUT|sa_foreach sum=%0d", sum);
    bump_q(h.signedarr[0]);
    $display("OUT|sa_ref sz=%0d last=%0d", h.signedarr[0].size(), h.signedarr[0][2]);
    push_row_copy(h.signedarr[0], rsum, rsz);
    $display("OUT|sa_val sz=%0d sum=%0d orig_sz=%0d", rsz, rsum, h.signedarr[0].size());

    // 4. f4[2][2][string][int]
    h.f4[0][1]["hi"][7] = 100;
    h.f4[1][0]["lo"][9] = 200;
    $display("OUT|f4 read=%0d/%0d ex=%0b/%0b num=%0d sz=%0d/%0d",
      h.f4[0][1]["hi"][7], h.f4[1][0]["lo"][9],
      h.f4[0][1].exists("hi"), h.f4[1][0]["lo"].exists(9),
      h.f4[0][1]["hi"].num(), $size(h.f4), $size(h.f4[0]));

    // 5. dq[2][] and bq[2][$ : 2]
    h.dq[1] = new[3];
    h.dq[1][2] = 77;
    h.bq[0] = '{1, 2, 3, 4};
    h.bq[1].push_back(5);
    h.bq[1].push_back(6);
    h.bq[1].push_back(7);
    h.bq[1].push_back(8);
    $display("OUT|dq_bq dq=%0d/%0d bq_sz=%0d/%0d",
      h.dq[1].size(), h.dq[1][2], h.bq[0].size(), h.bq[1].size());

    // 6. Descending fixed range [3:1]
    h.desc_aa[3]["z"] = 30;
    h.desc_aa[1]["a"] = 10;
    h.desc_aa[0]["bad"] = 99;
    h.desc_q[2].push_back(101);
    h.desc_q[2].push_back(202);
    $display("OUT|desc aa=%0d/%0d q=%0d/%0d sz=%0d",
      h.desc_aa[3]["z"], h.desc_aa[1]["a"], h.desc_q[2][0], h.desc_q[2][1], $size(h.desc_aa));

    // 7. Signed typed byte assoc under fixed outer + parameterized class
    h.bs_arr[1]["neg"] = -8;
    pc.pa[1]["hex"] = 16'hbeef;
    $display("OUT|bs_param bs=%0d pa=%0h", h.bs_arr[1]["neg"], pc.pa[1]["hex"]);

    // 8. Shallow copy deep-copies fixed-outer collections independently
    h2 = new h;
    h2.dd[0]["x"] = 333;
    h2.two[0][10]["k"] = 222;
    h2.signedarr[0].push_back(999);
    h2.f4[0][1]["hi"][7] = 888;
    h2.dq[1][2] = 666;
    $display("OUT|copy h=%0d/%0d/%0d/%0d/%0d h2=%0d/%0d/%0d/%0d/%0d",
      h.dd[0]["x"], h.two[0][10]["k"], h.signedarr[0].size(), h.f4[0][1]["hi"][7], h.dq[1][2],
      h2.dd[0]["x"], h2.two[0][10]["k"], h2.signedarr[0].size(), h2.f4[0][1]["hi"][7], h2.dq[1][2]);

    // 9. Subclass properties + inherited fixed-outer collections
    sub.sub_aa[1]["k"] = 515;
    sub.dd[3]["s"] = 616;
    $display("OUT|sub aa=%0d dd=%0d", sub.sub_aa[1]["k"], sub.dd[3]["s"]);

    // 10. Deletes isolate h from h2
    h2.dd[0].delete("x");
    h2.two[0].delete();
    void'(h2.signedarr[0].pop_back());
    $display("OUT|del h=%0b/%0d/%0d h2=%0b/%0d/%0d",
      h.dd[0].exists("x"), h.two[0].num(), h.signedarr[0][0],
      h2.dd[0].exists("x"), h2.two[0].num(), h2.signedarr[0][0]);
  end
endmodule
"#;

const GC_HANDLES_SV: &str = r#"module top;
  class Box;
    int v;
    function new(int x = 0); v = x; endfunction
  endclass

  class C;
    Box dd[2][string];
    Box sa[2][$];
    Box f4[2][2][string][int];
  endclass

  initial begin
    C c = new();
    Box tmp;
    for (int i = 0; i < 200; i++) tmp = new(i);
    c.dd[0]["a"] = new(11);
    c.dd[1]["b"] = new(22);
    tmp = new(33); c.sa[0].push_back(tmp);
    tmp = new(44); c.sa[1].push_back(tmp);
    c.f4[1][0]["k"][5] = new(55);
    for (int i = 0; i < 500; i++) tmp = new(i + 1000);
    tmp = null;
    #1;
    $display("OUT|gc dd=%0d/%0d sa=%0d/%0d f4=%0d",
      c.dd[0]["a"].v, c.dd[1]["b"].v,
      c.sa[0][0].v, c.sa[1][0].v,
      c.f4[1][0]["k"][5].v);
  end
endmodule
"#;

#[test]
fn fixed_outer_collections_reference_verified() {
    let expected = [
        "OUT|dd read=3/0/9 ex=1/0 num=2",
        "OUT|dd_first=a:1",
        "OUT|dd_next=x:3",
        "OUT|dd_foreach_outer cnt=4 sum=3",
        "OUT|dd_foreach_row sum=4",
        "OUT|dd_foreach_2d sum=15",
        "OUT|two read=11/12/13 ex=1/1 num=1/2",
        "OUT|sa sz=2/2 vals=-5/10/7/20",
        "OUT|sa_foreach sum=54",
        "OUT|sa_ref sz=3 last=44",
        "OUT|sa_val sz=4 sum=148 orig_sz=3",
        "OUT|f4 read=100/200 ex=1/1 num=1 sz=2/2",
        "OUT|dq_bq dq=3/77 bq_sz=3/3",
        "OUT|desc aa=30/10 q=101/202 sz=3",
        "OUT|bs_param bs=-8 pa=beef",
        "OUT|copy h=3/11/3/100/77 h2=333/222/4/888/666",
        "OUT|sub aa=515 dd=616",
        "OUT|del h=1/1/-5 h2=0/0/-5",
    ];
    for (tier, stress_gc) in [("0", false), ("1", false), ("0", true)] {
        let out = run_with_env(FIXED_OUTER_SV, "top", "main", tier, stress_gc);
        let got: Vec<&str> = out.lines().filter(|l| l.starts_with("OUT|")).collect();
        assert_eq!(
            got, expected,
            "mismatch for tier={tier}, stress_gc={stress_gc}:\n{out}"
        );
    }
}

#[test]
fn fixed_outer_collections_gc_preserves_handles() {
    for tier in ["0", "1"] {
        let out = run_with_env(GC_HANDLES_SV, "top", "gc", tier, true);
        let got: Vec<&str> = out.lines().filter(|l| l.starts_with("OUT|")).collect();
        assert_eq!(
            got,
            vec!["OUT|gc dd=11/22 sa=33/44 f4=55"],
            "GC stress mismatch for tier={tier}:\n{out}"
        );
    }
}

#[test]
fn fixed_outer_collections_oob_preserves_width_and_state() {
    let sv = r#"module top;
  class C;
    int aa_int[2][string];
    logic [7:0] f4[2][2][string][int];
    logic [7:0] q_log[2][$];
  endclass
  initial begin
    C c = new();
    int i = 5;
    $display("REF|int=%b f4oob=%b q00=%b q50=%b",
      c.aa_int[i]["x"], c.f4[i][0]["hi"][7], c.q_log[0][0], c.q_log[i][0]);
  end
endmodule
"#;
    for tier in ["0", "1"] {
        let out = run_with_env(sv, "top", "oob", tier, false);
        let got: Vec<&str> = out.lines().filter(|l| l.starts_with("REF|")).collect();
        assert_eq!(
            got,
            vec!["REF|int=00000000000000000000000000000000 f4oob=xxxxxxxx q00=xxxxxxxx q50=xxxxxxxx"],
            "OOB mismatch for tier={tier}:\n{out}"
        );
    }
}
