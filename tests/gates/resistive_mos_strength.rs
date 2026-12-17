//! IEEE 1800-2023 §28.14 (Table 28-8): a resistive MOS switch (`rnmos`, `rpmos`, `rcmos`)
//! reduces the strength of the value it passes; a strong data value comes out
//! as a pull (`%v` `Pu0`/`Pu1`). The resistive switches drove strong, like
//! `nmos`, `pmos` and `cmos`.

use xezim::simulate;

#[test]
fn resistive_mos_switches_pass_a_strong_value_as_pull() {
    let out: Vec<String> = simulate(
        r#"
module t;
  reg d0 = 0, d1 = 1, on = 1, off = 0;
  wire rn, rp, rc, n, p, c, shared;
  rnmos (rn, d1, on);
  rpmos (rp, d0, off);
  rcmos (rc, d1, on, off);
  rnmos (shared, d1, on);
  assign (strong0, strong1) shared = 1'b0;
  nmos  (n, d1, on);
  pmos  (p, d0, off);
  cmos  (c, d1, on, off);
  initial #1 $display("R rnmos=%v rpmos=%v rcmos=%v nmos=%v pmos=%v cmos=%v shared=%v", rn, rp, rc, n, p, c, shared);
endmodule
"#,
        10,
    )
    .expect("simulation failed")
    .output
    .iter()
    .map(|o| o.message.trim().to_string())
    .filter(|l| l.starts_with("R "))
    .collect();
    assert_eq!(out, ["R rnmos=Pu1 rpmos=Pu0 rcmos=Pu1 nmos=St1 pmos=St0 cmos=St1 shared=St0"]);
}
