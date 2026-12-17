//! Per-object storage and semantics for plain N-D fixed scalar class
//! properties (`int fv[2][3]`, `logic [7:0] lv[2][3]`, `int f2d[2][2][2]`,
//! `int f4[2][2][2][2]`, signed/typedef/string/descending/param-sized/sparse
//! arrays; IEEE 1800 §7.4, §7.6, §8.12, §8.25, §12.7.3).
use std::process::Command;

fn run_with_env(
    source: &str,
    top: &str,
    tag: &str,
    tier: &str,
    stress_gc: bool,
    extra_args: &[&str],
) -> String {
    let dir = std::env::temp_dir().join(format!(
        "xezim_fixed_scalar_nd_{}_{}_{}_{}",
        std::process::id(),
        tag,
        tier,
        u8::from(stress_gc)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("design.sv");
    std::fs::write(&file, source).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", top])
        .args(extra_args)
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
    let _ = std::fs::remove_dir_all(&dir);
    stdout
}

const FIXED_SCALAR_ND_SV: &str = r#"module top;
  typedef logic [7:0] u8_t;
  typedef byte signed_byte_t;

  class Base;
    int fv[2][3];
    logic [7:0] lv[2][3];
    int f2d[2][2][2];
    int f4[2][2][2][2];
    signed_byte_t sb[2][2];
    u8_t td[2][2];
    string sv[2][2];
    int desc[3:1][2:1];

    function new();
      fv = '{'{1, 2, 3}, '{4, 5, 6}};
      lv[0][0] = 8'hAA;
      f2d = '{'{'{1, 2}, '{3, 4}}, '{'{5, 6}, '{7, 8}}};
      foreach (f4[i, j, k, l]) f4[i][j][k][l] = i + j + k + l;
      sb[0][0] = -7;
      sb[1][1] = 8'hFF;
      td[1][0] = 8'hC3;
      sv[0][1] = "hi";
      sv[1][0] = "sv";
      desc[3][2] = 10;
      desc[1][1] = 20;
    endfunction

    function int member_sum();
      int s = 0;
      foreach (fv[i, j]) s += fv[i][j];
      return s;
    endfunction

    function string desc_order();
      string res = "";
      foreach (desc[i, j]) begin
        if (i == 3 && j == 2) res = {res, "32"};
        if (i == 1 && j == 1) res = {res, "11"};
        if (desc[i][j] == 10) res = {res, "a"};
        if (desc[i][j] == 20) res = {res, "b"};
      end
      return res;
    endfunction
  endclass

  class Sub extends Base;
    int sub2d[2][2];
    function new();
      super.new();
      sub2d = '{'{51, 52}, '{61, 62}};
    endfunction
  endclass

  class ParamSized #(parameter int R = 3, parameter int W = 16);
    logic [W-1:0] arr[R][R];
    function void set_val(int r, int c, logic [W-1:0] v);
      arr[r][c] = v;
    endfunction
  endclass

  function automatic int sum_3d(int a[2][2][2]);
    int s = 0;
    for (int i = 0; i < 2; i++)
      for (int j = 0; j < 2; j++)
        for (int k = 0; k < 2; k++)
          s += a[i][j][k];
    return s;
  endfunction

  function automatic void bump_3d(ref int a[2][2][2]);
    a[1][1][1] += 100;
  endfunction

  Base c, c2;
  Sub s1;
  ParamSized #(3, 16) p1;
  int row_local[3];

  initial begin
    int s_fv = 0, s_f2d = 0, s_f4 = 0;
    c = new();
    foreach (c.fv[i, j]) s_fv += c.fv[i][j];
    foreach (c.f2d[i, j, k]) s_f2d += c.f2d[i][j][k];
    foreach (c.f4[i, j, k, l]) s_f4 += c.f4[i][j][k][l];

    $display("OUT|fv sum=%0d msum=%0d sz=%0d/%0d bits=%0d/%0d",
      s_fv, c.member_sum(), $size(c.fv, 1), $size(c.fv, 2), $bits(c.fv), $bits(c.lv[0][0]));
    $display("OUT|f2d sum=%0d fn=%0d sz=%0d/%0d/%0d",
      s_f2d, sum_3d(c.f2d), $size(c.f2d, 1), $size(c.f2d, 2), $size(c.f2d, 3));
    $display("OUT|f4 sum=%0d sz=%0d/%0d/%0d/%0d",
      s_f4, $size(c.f4, 1), $size(c.f4, 2), $size(c.f4, 3), $size(c.f4, 4));

    c.fv[1] = '{10, 20, 30};
    row_local = c.fv[1];
    $display("OUT|row local=%0d/%0d/%0d", row_local[0], row_local[1], row_local[2]);
    c.fv[0] = '{7, 3, 1};
    $display("OUT|red and=%0h or=%0h sum=%0d",
      c.fv[0].and(), c.fv[0].or(), c.fv[0].sum());

    bump_3d(c.f2d);
    c2 = new c;
    c2.fv[0][0] = 999;
    c2.f2d[1][1][1] = 888;
    c2.f4[1][1][1][1] = 777;
    $display("OUT|copy c=%0d/%0d/%0d c2=%0d/%0d/%0d",
      c.fv[0][0], c.f2d[1][1][1], c.f4[1][1][1][1],
      c2.fv[0][0], c2.f2d[1][1][1], c2.f4[1][1][1][1]);

    c2.fv = '{default: 111};
    c2.fv[1] = row_local;
    $display("OUT|wcopy c=%0d c2=%0d/%0d", c.fv[0][0], c2.fv[0][0], c2.fv[1][2]);

    $display("OUT|types sb=%0d/%0d td=%0h sv=%s/%s desc=%0d/%0d ord=%s l=%0d r=%0d",
      c.sb[0][0], c.sb[1][1], c.td[1][0], c.sv[0][1], c.sv[1][0],
      c.desc[3][2], c.desc[1][1], c.desc_order(), $left(c.desc, 1), $right(c.desc, 1));

    s1 = new();
    p1 = new();
    p1.set_val(2, 2, 16'hBEEF);
    $display("OUT|sub_param sub=%0d/%0d p=%0h sz=%0d/%0d bits=%0d oob=%b",
      s1.sub2d[0][0], s1.sub2d[1][1], p1.arr[2][2],
      $size(p1.arr, 1), $size(p1.arr, 2), $bits(p1.arr[0][0]), p1.arr[9][0]);

    $display("OUT|oob fv=%0d sb=%0d lv=%b f4=%0d",
      c.fv[9][0], c.sb[9][0], c.lv[9][0], c.f4[9][0][0][0]);
  end
endmodule
"#;

const EXPECTED: &[&str] = &[
    "OUT|fv sum=21 msum=21 sz=2/3 bits=192/8",
    "OUT|f2d sum=36 fn=36 sz=2/2/2",
    "OUT|f4 sum=32 sz=2/2/2/2",
    "OUT|row local=10/20/30",
    "OUT|red and=1 or=7 sum=11",
    "OUT|copy c=7/108/4 c2=999/888/777",
    "OUT|wcopy c=7 c2=111/30",
    "OUT|types sb=-7/-1 td=c3 sv=hi/sv desc=10/20 ord=32a11b l=3 r=1",
    "OUT|sub_param sub=51/62 p=beef sz=3/3 bits=16 oob=xxxxxxxxxxxxxxxx",
    "OUT|oob fv=0 sb=0 lv=xxxxxxxx f4=0",
];

#[test]
fn fixed_scalar_nd_per_object_and_gc_tiers() {
    for (tag, tier, stress) in [
        ("t0", "0", false),
        ("t1", "1", false),
        ("gc", "1", true),
    ] {
        let out = run_with_env(FIXED_SCALAR_ND_SV, "top", tag, tier, stress, &[]);
        let got: Vec<&str> = out.lines().filter(|l| l.starts_with("OUT|")).collect();
        assert_eq!(got, EXPECTED, "mismatch for tag={tag}");
    }
}

#[test]
fn fixed_scalar_nd_sparse_and_checkpoint() {
    let src = r#"module top;
  class C;
    int fv[2][3];
    int f2d[2][2][2];
    byte sb[2][2];
    string sv[2][2];
    int huge[300][300];
    function new();
      fv = '{'{1, 2, 3}, '{4, 5, 6}};
      foreach (f2d[i, j, k]) f2d[i][j][k] = i * 4 + j * 2 + k + 1;
      sb[1][1] = 8'hFE;
      sv[0][1] = "hello";
      sv[1][0] = "world";
      huge[1][2] = 77;
      huge[299][299] = 12345;
    endfunction
  endclass

  C c, c2;
  initial begin
    c = new();
    #10;
    c2 = new c;
    c2.fv[0][0] = 88;
    c2.huge[299][299] = 999;
    #10;
    $display("OUT|ckpt fv=%0d/%0d f2d=%0d sb=%0d sv=%s/%s huge=%0d/%0d c2=%0d/%0d",
      c.fv[0][0], c.fv[1][2], c.f2d[1][1][1],
      c.sb[1][1], c.sv[0][1], c.sv[1][0],
      c.huge[1][2], c.huge[299][299],
      c2.fv[0][0], c2.huge[299][299]);
    $finish;
  end
endmodule
"#;
    let ckpt_dir = std::env::temp_dir().join(format!("xezim_fsnd_ckpt_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ckpt_dir);
    std::fs::create_dir_all(&ckpt_dir).unwrap();
    let ckpt_file = ckpt_dir.join("state.ckpt");
    let save_arg = format!("15ns,{}", ckpt_file.display());
    let fresh = run_with_env(src, "top", "ckpt_save", "1", false, &["--save-at", &save_arg]);
    let restore_arg = ckpt_file.to_string_lossy().into_owned();
    let restored = run_with_env(src, "top", "ckpt_rest", "1", false, &["--restore", &restore_arg]);
    let _ = std::fs::remove_dir_all(&ckpt_dir);

    let fresh_out: Vec<&str> = fresh.lines().filter(|l| l.starts_with("OUT|")).collect();
    let rest_out: Vec<&str> = restored.lines().filter(|l| l.starts_with("OUT|")).collect();
    assert_eq!(
        fresh_out,
        &["OUT|ckpt fv=1/6 f2d=8 sb=-2 sv=hello/world huge=77/12345 c2=88/999"]
    );
    assert_eq!(rest_out, fresh_out);
}
