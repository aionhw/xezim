//! IEEE 1800-2023 §7.4.6 Table 7-1: reading an unpacked fixed array of class
//! handles, interface-class handles, typedef'd handles, `chandle`, or
//! `virtual interface` at an invalid index (out-of-range, negative, dynamic
//! out-of-range, or x/z) must return `null` (all bits zero) in both
//! interpreted and compiled (`always_comb` / `always_ff`) contexts, while
//! `logic` still returns `x`, `bit` still returns `0`, and in-range elements are
//! preserved. Verified byte-for-byte against reference simulators.

use xezim::simulate;

fn sim_lines(src: &str) -> Vec<String> {
    simulate(src, 100_000)
        .unwrap_or_else(|e| panic!("simulate failed: {e}"))
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect()
}

#[test]
fn invalid_index_class_handle_array_returns_null() {
    let lines = sim_lines(
        r#"
interface my_if;
  logic a;
endinterface

interface class IC;
  pure virtual function int f();
endclass

package P;
  class PC;
    int x;
  endclass
  typedef PC pc_t;
endpackage

module top;
  class C;
    int v;
    C prop_arr[3];
    chandle prop_ch[2];
  endclass
  typedef C handle_t;
  typedef virtual my_if vif_t;

  my_if intf();
  C ca[4];
  C ca2d[2][3];
  handle_t ha[2];
  IC ica[3];
  P::pc_t pca[2];
  chandle cha[2];
  virtual my_if vifa[2];
  vif_t vta[2];
  logic la[4];
  bit ba[4];

  int dyn_oob = 9;
  int neg_idx = -1;
  logic [3:0] xz_idx = 4'bx;
  logic clk = 0;

  logic comb_ca_null, comb_cha_null, comb_vifa_null, comb_vta_null, comb_la_x, comb_ba_0;
  logic comb_ca2d_null;
  always_comb begin
    comb_ca_null = (ca[dyn_oob] == null);
    comb_cha_null = (cha[dyn_oob] == null);
    comb_vifa_null = (vifa[dyn_oob] == null);
    comb_vta_null = (vta[dyn_oob] == null);
    comb_la_x = (la[dyn_oob] === 1'bx);
    comb_ba_0 = (ba[dyn_oob] === 1'b0);
    comb_ca2d_null = (ca2d[dyn_oob][0] == null);
  end

  C ff_ca;
  chandle ff_cha;
  logic ff_la;
  bit ff_ba;
  always_ff @(posedge clk) begin
    ff_ca <= ca[dyn_oob];
    ff_cha <= cha[dyn_oob];
    ff_la <= la[dyn_oob];
    ff_ba <= ba[dyn_oob];
  end

  initial begin
    C local_ca[3];
    C obj;
    obj = new();
    ca[1] = new();
    ca[1].v = 42;
    ca2d[1][2] = new();
    ca2d[1][2].v = 99;
    #1;
    clk = 1;
    #1;
    $display("M01_oob: %0d", ca[9] == null);
    $display("M02_neg: %0d", ca[neg_idx] == null);
    $display("M03_dyn: %0d", ca[dyn_oob] == null);
    $display("M04_tdef: %0d", ha[9] == null);
    $display("M05_ic: %0d", ica[9] == null);
    $display("M06_pkg: %0d", pca[9] == null);
    $display("M07_chandle: %0d", cha[9] == null);
    $display("M08_vif: %0d", vifa[9] == null);
    $display("M09_viftdef: %0d", vta[9] == null);
    $display("M10_xz: %0d", ca[xz_idx] == null);
    $display("M11_inrange_null: %0d", ca[0] == null);
    $display("M12_inrange_val: %0d", ca[1].v);
    $display("M13_2d_oob: %0d", ca2d[9][0] == null);
    $display("M14_2d_inrange: %0d", ca2d[1][2].v);
    $display("M15_local: %0d", local_ca[9] == null);
    $display("M16_prop_c: %0d", obj.prop_arr[9] == null);
    $display("M17_prop_ch: %0d", obj.prop_ch[9] == null);
    $display("M18_logic_x: %0d", la[9] === 1'bx);
    $display("M19_bit_0: %0d", ba[9] === 1'b0);
    $display("M20_comb_ca: %0d", comb_ca_null);
    $display("M21_comb_cha: %0d", comb_cha_null);
    $display("M22_comb_vifa: %0d", comb_vifa_null);
    $display("M23_comb_vta: %0d", comb_vta_null);
    $display("M24_comb_la: %0d", comb_la_x);
    $display("M25_comb_ba: %0d", comb_ba_0);
    $display("M26_comb_ca2d: %0d", comb_ca2d_null);
    $display("M27_ff_ca: %0d", ff_ca == null);
    $display("M28_ff_cha: %0d", ff_cha == null);
    $display("M29_ff_la: %0d", ff_la === 1'bx);
    $display("M30_ff_ba: %0d", ff_ba === 1'b0);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        lines,
        vec![
            "M01_oob: 1",
            "M02_neg: 1",
            "M03_dyn: 1",
            "M04_tdef: 1",
            "M05_ic: 1",
            "M06_pkg: 1",
            "M07_chandle: 1",
            "M08_vif: 1",
            "M09_viftdef: 1",
            "M10_xz: 1",
            "M11_inrange_null: 1",
            "M12_inrange_val: 42",
            "M13_2d_oob: 1",
            "M14_2d_inrange: 99",
            "M15_local: 1",
            "M16_prop_c: 1",
            "M17_prop_ch: 1",
            "M18_logic_x: 1",
            "M19_bit_0: 1",
            "M20_comb_ca: 1",
            "M21_comb_cha: 1",
            "M22_comb_vifa: 1",
            "M23_comb_vta: 1",
            "M24_comb_la: 1",
            "M25_comb_ba: 1",
            "M26_comb_ca2d: 1",
            "M27_ff_ca: 1",
            "M28_ff_cha: 1",
            "M29_ff_la: 1",
            "M30_ff_ba: 1",
        ]
    );
}
