//! Per-object storage and reference-verified semantics for class properties
//! whose outer unpacked dimension(s) are dynamic arrays or queues and whose
//! inner dimension(s) are collections (dynamic arrays, queues, mixed
//! fixed+associative, or associative arrays; IEEE 1800 §7.4–§7.10).
use std::process::Command;

fn run_with_env(source: &str, top: &str, tag: &str, tier: &str, stress_gc: bool) -> String {
    let dir = std::env::temp_dir().join(format!(
        "xezim_multi_dyn_queue_coll_{}_{}_{}_{}",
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

const MULTI_DYN_QUEUE_SV: &str = r#"module top;
  typedef int q_t[$];
  typedef bit signed [7:0] sbyte_t;

  class Base;
    int d[][];
    int dq[][$];
    int ddd[][][];
    int qq[$][$ : 3];
    int qqq[$][string];
    q_t tq[];
    int da2d[][2][string];
    sbyte_t sd[][];
    sbyte_t sqq[$][string];

    function void fill_from_method();
      d = new[2];
      d[0] = new[2];
      d[0][0] = 7;
      d[0][1] = 8;
      d[1] = new[1];
      d[1][0] = 9;
      dq = new[2];
      dq[0].push_back(12);
      dq[1].push_back(34);
      da2d = new[2];
      da2d[0][1]["m"] = 99;
    endfunction

    function int sum_3d();
      int s = 0;
      foreach (ddd[i, j, k]) s += ddd[i][j][k] + i * 100 + j * 10 + k;
      return s;
    endfunction
  endclass

  class Sub extends Base;
    int sub_qq[$][$ : 2];
  endclass

  class RandC;
    Base src;
    rand int x;
    rand int rd[][];
    constraint c_rd {
      x inside { src.d[0][0], src.dq[0][0], src.qq[0][0], src.da2d[0][1]["m"] };
      rd.size() == 2;
      foreach (rd[i]) rd[i].size() == 2;
      foreach (rd[i, j]) rd[i][j] inside {[10:20]};
    }
  endclass

  function automatic void bump_q(ref int q[$]);
    q.push_back(77);
  endfunction

  task automatic copy_q(int q[$], output int sz, output int sum);
    q.push_back(100);
    sz = q.size();
    sum = 0;
    foreach (q[i]) sum += q[i];
  endtask

  initial begin
    Base c = new();
    Base c2 = new();
    Base c3;
    Sub sub = new();
    RandC rc = new();
    string fk;
    int s, qsz, qsum, rok;

    // 1. Bare property access from a class method (`d[][]`, `dq[][$]`, `da2d[][2][string]`).
    c.fill_from_method();
    $display("OUT|method d=%0d/%0d/%0d dq=%0d/%0d da2d=%0d",
      c.d[0][0], c.d[0][1], c.d[1][0], c.dq[0][0], c.dq[1][0], c.da2d[0][1]["m"]);

    // 2. 3D dynamic array (`ddd[][][]`) ragged allocation and unqualified 3-var foreach.
    c.ddd = new[2];
    c.ddd[0] = new[2];
    c.ddd[0][0] = new[2];
    c.ddd[0][1] = new[1];
    c.ddd[1] = new[1];
    c.ddd[1][0] = new[2];
    c.ddd[0][0][0] = 1;
    c.ddd[0][0][1] = 2;
    c.ddd[0][1][0] = 3;
    c.ddd[1][0][0] = 4;
    c.ddd[1][0][1] = 5;
    $display("OUT|ddd sz=%0d/%0d/%0d sum=%0d",
      c.ddd.size(), c.ddd[0].size(), c.ddd[1][0].size(), c.sum_3d());

    // 3. Queue of bounded queues (`qq[$][$ : 3]`): push_back, push_front, 2-var foreach.
    c.qq.push_back('{10, 20});
    c.qq.push_back('{30});
    c.qq.push_front('{5, 6});
    s = 0;
    foreach (c.qq[i, j]) s += c.qq[i][j] * (i + 1) + j;
    $display("OUT|qq sz=%0d/%0d/%0d sum=%0d", c.qq.size(), c.qq[0].size(), c.qq[1].size(), s);

    // 4. Queue of associative arrays (`qqq[$][string]`): push, push_front, num/exists/first, foreach.
    begin
      int empty_aa[string];
      c.qqq.push_back(empty_aa);
      c.qqq.push_back(empty_aa);
      c.qqq[0]["x"] = 10;
      c.qqq[1]["y"] = 20;
      c.qqq.push_front(empty_aa);
      c.qqq[0]["z"] = 30;
    end
    s = 0;
    foreach (c.qqq[i, k]) s += c.qqq[i][k] + i * 100;
    if (c.qqq[1].first(fk))
      $display("OUT|qqq sz=%0d num=%0d ex=%0b first=%s:%0d sum=%0d",
        c.qqq.size(), c.qqq[1].num(), c.qqq[1].exists("x"), fk, c.qqq[1][fk], s);

    // 5. Typedef dynamic array of queues (`q_t tq[]`).
    c.tq = new[2];
    c.tq[0].push_back(91);
    c.tq[1].push_back(92);
    $display("OUT|tq sz=%0d/%0d vals=%0d/%0d", c.tq.size(), c.tq[0].size(), c.tq[0][0], c.tq[1][0]);

    // 6. Dynamic of fixed-2 of associative (`da2d[][2][string]`): foreach, $size, exists, num.
    c.da2d[1][0]["n"] = 11;
    s = 0;
    foreach (c.da2d[i, j, k]) s += c.da2d[i][j][k] + i * 10 + j;
    $display("OUT|da2d sum=%0d $size=%0d/%0d/%0d ex=%0b/%0b num=%0d",
      s, $size(c.da2d), $size(c.da2d, 2), $size(c.da2d[0]),
      c.da2d[0][1].exists("m"), c.da2d[5][0].exists("m"), c.da2d[0][1].num());

    // 7. `ref` and by-value queue formals on `dq[0]`.
    bump_q(c.dq[0]);
    copy_q(c.dq[0], qsz, qsum);
    $display("OUT|formals dq0=%0d/%0d copy=%0d/%0d",
      c.dq[0].size(), c.dq[0][1], qsz, qsum);

    // 8. `new[n](other)` cross-object deep copy (`d`, `da2d`).
    c2.d = new[2](c.d);
    c2.da2d = new[2](c.da2d);
    c2.d[0][0] = 555;
    c2.da2d[0][1]["m"] = 666;
    $display("OUT|new_src orig=%0d/%0d copy=%0d/%0d",
      c.d[0][0], c.da2d[0][1]["m"], c2.d[0][0], c2.da2d[0][1]["m"]);

    // 9. Signed narrow element preservation (`sbyte_t`).
    c.sd = new[1];
    c.sd[0] = new[1];
    c.sd[0][0] = -7;
    begin
      sbyte_t e[string];
      c.sqq.push_back(e);
      c.sqq[0]["neg"] = -12;
    end
    $display("OUT|signed sd=%0d sqq=%0d", c.sd[0][0], c.sqq[0]["neg"]);

    // 10. Randomization reading Category B properties and solving `rand rd[][]`.
    rc.src = c;
    if (rc.randomize()) begin
      rok = (rc.rd.size() == 2 && rc.rd[0].size() == 2 && rc.rd[1].size() == 2
             && rc.rd[0][0] >= 10 && rc.rd[0][0] <= 20
             && rc.rd[1][1] >= 10 && rc.rd[1][1] <= 20
             && (rc.x == c.d[0][0] || rc.x == c.dq[0][0] || rc.x == c.qq[0][0] || rc.x == c.da2d[0][1]["m"]));
      $display("OUT|rand ok=%0d", rok);
    end else begin
      $display("OUT|rand ok=0");
    end

    // 11. Deep shallow-copy (`c3 = new c`) and subclass inheritance.
    c3 = new c;
    c3.d[0][0] = 900;
    c3.ddd[0][0][0] = 901;
    c3.qq[0][0] = 902;
    c3.qqq[1]["x"] = 903;
    c3.tq[0][0] = 904;
    c3.da2d[0][1]["m"] = 905;
    $display("OUT|copy c=%0d/%0d/%0d/%0d/%0d/%0d c3=%0d/%0d/%0d/%0d/%0d/%0d",
      c.d[0][0], c.ddd[0][0][0], c.qq[0][0], c.qqq[1]["x"], c.tq[0][0], c.da2d[0][1]["m"],
      c3.d[0][0], c3.ddd[0][0][0], c3.qq[0][0], c3.qqq[1]["x"], c3.tq[0][0], c3.da2d[0][1]["m"]);

    sub.sub_qq.push_back('{11, 22});
    sub.d = new[1];
    sub.d[0] = new[1];
    sub.d[0][0] = 33;
    $display("OUT|sub qq=%0d d=%0d", sub.sub_qq[0][1], sub.d[0][0]);

    // 12. Resize shrink + delete + pop_front cleanup.
    c.d = new[1](c.d);
    c.dq = new[1];
    c.qqq.pop_front();
    c.da2d.delete();
    $display("OUT|shrink d=%0d/%0d dq=%0d qqq=%0d/%0d da2d=%0d/%0d",
      c.d.size(), c.d[1][0], c.dq[1].size(), c.qqq.size(), c.qqq[0].num(),
      c.da2d.size(), c.da2d[0][1].exists("m"));
  end
endmodule
"#;

const GC_HANDLES_SV: &str = r#"module top;
  class Box;
    int v;
    function new(int x = 0); v = x; endfunction
  endclass

  class Holder;
    Box bd[][];
    Box bq[][$];
    Box bddd[][][];
    Box bqq[$][$ : 2];
    Box bqqq[$][string];
    Box bda2d[][2][string];
    Box buqq[$][$];
  endclass

  initial begin
    Holder h = new();
    Holder h2;
    Box tmp;

    for (int i = 0; i < 200; i++) tmp = new(i);
    h.bd = new[1];
    h.bd[0] = new[1];
    tmp = new(11); h.bd[0][0] = tmp;

    h.bq = new[1];
    tmp = new(22); h.bq[0].push_back(tmp);

    h.bddd = new[1];
    h.bddd[0] = new[1];
    h.bddd[0][0] = new[1];
    tmp = new(33); h.bddd[0][0][0] = tmp;

    begin
      Box qtmp[$:2];
      tmp = new(44); qtmp.push_back(tmp);
      h.bqq.push_back(qtmp);
    end

    begin
      Box e[string];
      tmp = new(55); e["k"] = tmp;
      h.bqqq.push_back(e);
    end

    h.bda2d = new[1];
    tmp = new(66); h.bda2d[0][1]["k"] = tmp;

    begin
      Box uq[$];
      tmp = new(77); uq.push_back(tmp);
      h.buqq.push_back(uq);
    end

    h2 = new h;
    for (int i = 0; i < 600; i++) tmp = new(i + 1000);
    tmp = null;
    h2 = null;
    for (int i = 0; i < 400; i++) tmp = new(i + 2000);
    tmp = null;

    $display("OUT|gc bd=%0d bq=%0d bddd=%0d bqq=%0d bqqq=%0d bda2d=%0d buqq=%0d",
      h.bd[0][0].v, h.bq[0][0].v, h.bddd[0][0][0].v,
      h.bqq[0][0].v, h.bqqq[0]["k"].v, h.bda2d[0][1]["k"].v, h.buqq[0][0].v);
  end
endmodule
"#;

#[test]
fn multi_dyn_queue_collections_match_reference_per_object() {
    let expected = [
        "OUT|method d=7/8/9 dq=12/34 da2d=99",
        "OUT|ddd sz=2/2/2 sum=227",
        "OUT|qq sz=3/2/2 sum=163",
        "OUT|qqq sz=3 num=1 ex=1 first=x:10 sum=360",
        "OUT|tq sz=2/1 vals=91/92",
        "OUT|da2d sum=121 $size=2/2/2 ex=1/0 num=1",
        "OUT|formals dq0=2/77 copy=3/189",
        "OUT|new_src orig=7/99 copy=555/666",
        "OUT|signed sd=-7 sqq=-12",
        "OUT|rand ok=1",
        "OUT|copy c=7/1/5/10/91/99 c3=900/901/902/903/904/905",
        "OUT|sub qq=22 d=33",
        "OUT|shrink d=1/0 dq=0 qqq=2/1 da2d=0/0",
    ];
    for (tier, stress_gc) in [("0", false), ("1", false), ("0", true)] {
        let out = run_with_env(MULTI_DYN_QUEUE_SV, "top", "main", tier, stress_gc);
        let got: Vec<&str> = out.lines().filter(|l| l.starts_with("OUT|")).collect();
        assert_eq!(
            got, expected,
            "mismatch for tier={tier}, stress_gc={stress_gc}:\n{out}"
        );
    }
}

#[test]
fn multi_dyn_queue_collections_gc_preserves_handles() {
    for tier in ["0", "1"] {
        let out = run_with_env(GC_HANDLES_SV, "top", "gc", tier, true);
        let got: Vec<&str> = out.lines().filter(|l| l.starts_with("OUT|")).collect();
        assert_eq!(
            got,
            vec!["OUT|gc bd=11 bq=22 bddd=33 bqq=44 bqqq=55 bda2d=66 buqq=77"],
            "GC stress mismatch for tier={tier}:\n{out}"
        );
    }
}

#[test]
fn multi_dyn_queue_collections_unbounded_nested_queue() {
    let sv = r#"module top;
  class C;
    int uqq[$][$];
  endclass
  initial begin
    C c = new();
    C c2;
    int s = 0;
    c.uqq.push_back('{10, 20, 30, 40});
    c.uqq.push_back('{50});
    c.uqq[0].push_back(45);
    foreach (c.uqq[i, j]) s += c.uqq[i][j];
    c2 = new c;
    c2.uqq[0][0] = 999;
    $display("OUT|uqq sz=%0d/%0d/%0d sum=%0d orig=%0d copy=%0d",
      c.uqq.size(), c.uqq[0].size(), c.uqq[1].size(), s, c.uqq[0][0], c2.uqq[0][0]);
  end
endmodule
"#;
    for (tier, stress_gc) in [("0", false), ("1", false), ("0", true)] {
        let out = run_with_env(sv, "top", "uqq", tier, stress_gc);
        let got: Vec<&str> = out.lines().filter(|l| l.starts_with("OUT|")).collect();
        assert_eq!(
            got,
            vec!["OUT|uqq sz=2/5/1 sum=195 orig=10 copy=999"],
            "unbounded uqq mismatch for tier={tier}, stress_gc={stress_gc}:\n{out}"
        );
    }
}

#[test]
fn multi_dyn_queue_collections_oob_preserves_width_and_state() {
    let sv = r#"module top;
  class C;
    logic [7:0] ld[][];
    logic [7:0] ldq[][$];
    logic [7:0] lddd[][][];
    logic [7:0] lqq[$][$ : 2];
    logic [7:0] lqqq[$][string];
    logic [7:0] lda2d[][2][string];
  endclass
  initial begin
    C c = new();
    c.ld = new[1];
    c.ld[0] = new[1];
    c.ldq = new[1];
    c.lddd = new[1];
    c.lda2d = new[1];
    $display("REF|ld=%b ldq=%b lddd=%b lqq=%b lqqq=%b lda2d=%b",
      c.ld[5][0], c.ldq[5][0], c.lddd[0][5][0], c.lqq[3][0], c.lqqq[2]["k"], c.lda2d[0][2]["k"]);
  end
endmodule
"#;
    for tier in ["0", "1"] {
        let out = run_with_env(sv, "top", "oob", tier, false);
        let got: Vec<&str> = out.lines().filter(|l| l.starts_with("REF|")).collect();
        assert_eq!(
            got,
            vec!["REF|ld=xxxxxxxx ldq=xxxxxxxx lddd=xxxxxxxx lqq=xxxxxxxx lqqq=xxxxxxxx lda2d=xxxxxxxx"],
            "OOB mismatch for tier={tier}:\n{out}"
        );
    }
}
