//! IEEE 1800-2023 §11.5.1: a trailing part-select on a multidimensional
//! packed associative-array element drops the write when wholly out of range
//! and clips it to the dimension's in-range physical bits when partially out of
//! range, preserving source-bit alignment without clobbering neighbouring
//! slices. Covered: inner 1-bit sub-dim selects (constant, `+:` / `-:`,
//! negative base, non-zero lower bound, ascending last dim, fill/signed RHS,
//! absent-key creation, `this.`-qualified and nonblocking writes) and
//! outer/mid multi-element selects (constant, `+:` / `-:`, ascending outer dim,
//! non-zero background preservation). Expected outputs verified byte-for-byte
//! against reference simulators.

fn lines(src: &str) -> Vec<String> {
    xezim::simulate(src, 1000)
        .expect("simulate")
        .output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| !m.starts_with("[xezim]") && !m.starts_with("Simulation"))
        .collect()
}

/// Bank-L shapes: trailing part-selects on the innermost 1-bit dimension of
/// multidimensional packed associative-array elements.
#[test]
fn inner_dim_trailing_part_select_clips_to_dim_bounds() {
    let src = r#"
module t_clip_inner;
  typedef bit [1:0][3:0][7:0] crumb_t;
  typedef bit [1:0][3:0][7:4] nib_t;
  typedef bit [1:0][3:0][0:3] risl_t;

  class Holder;
    crumb_t handle_map [int];
    function automatic void write_outer(int k);
      this.handle_map[k][1][2][9:2] = 8'hff;
    endfunction
  endclass

  crumb_t last [int];
  crumb_t ghost [int];
  crumb_t nba_m [int];
  nib_t   nib  [int];
  risl_t  risl [int];
  Holder  h = new;
  logic   clk = 0;
  int     kneg = -3, a4 = 4, a7 = 7, neg2 = -2;

  always_ff @(posedge clk) nba_m[0][1][2][9:2] <= 8'hff;

  initial begin
    last[0] = 64'h0; last[0][1][2][9:2] = 8'hff;
    last[1] = 64'h0; last[1][1][2][a4 +: 8] = 8'hff;
    last[2] = 64'h0; last[2][1][2][kneg +: 4] = 4'hf;
    last[3] = 64'h0; last[3][1][2][a7 -: 9] = 9'h1ff;
    last[4] = 64'h0; last[4][1][2][15:8] = 8'hff;
    last[5] = 64'h0; last[5][1][2][9:2] = 8'h1c;
    last[6] = 64'h0; last[6][1][2][7 -: 9] = 9'h0ff;
    last[7] = 64'h0; last[7][1][2][neg2 +: 8] = 8'h1c;
    last[8] = 64'hffff_ffff_ffff_ffff; last[8][1][2][9:2] = 8'h1c;
    last[9] = 64'hffff_ffff_ffff_ffff; last[9][1][2][kneg +: 4] = 4'h0;
    last[10] = 64'h0; last[10][1][2][9:2] = 4'sb1010;
    last[11] = 64'h0; last[11][1][2][9:2] = '1;

    nib[0] = 32'h0; nib[0][1][2][9:6] = 4'hf;
    nib[1] = 32'h0; nib[1][1][2][3:0] = 4'hf;
    risl[0] = 32'h0; risl[0][1][2][0:5] = 4'hf;
    risl[1] = 32'h0; risl[1][1][2][0:5] = 4'shf;

    ghost.delete();
    ghost[5][1][2][9:2] = 8'hff;
    ghost[6][1][2][15:8] = 8'hff;

    h.handle_map[0] = 64'h0;
    h.write_outer(0);

    nba_m[0] = 64'h0;
    #1 clk = 1;
    #1;

    $display("L1=%h L4=%h L5=%h L6=%h L3=%h", last[0], last[1], last[2], last[3], last[4]);
    $display("A92=%h B79=%h An2=%h", last[5], last[6], last[7]);
    $display("BG92=%h BGn3=%h SGN=%h FILL=%h", last[8], last[9], last[10], last[11]);
    $display("NIB10=%h NIB11=%h RISL=%h RISLS=%h", nib[0], nib[1], risl[0], risl[1]);
    $display("GHOST ex5=%0d ex6=%0d num=%0d v5=%h", ghost.exists(5), ghost.exists(6), ghost.num(), ghost[5]);
    $display("THIS=%h NBA=%h", h.handle_map[0], nba_m[0]);
  end
endmodule
"#;
    assert_eq!(
        lines(src),
        [
            "L1=00fc000000000000 L4=00f0000000000000 L5=0001000000000000 L6=00ff000000000000 L3=0000000000000000",
            "A92=0070000000000000 B79=007f000000000000 An2=0007000000000000",
            "BG92=ff73ffffffffffff BGn3=fffeffffffffffff SGN=00e8000000000000 FILL=00fc000000000000",
            "NIB10=0c000000 NIB11=00000000 RISL=03000000 RISLS=0f000000",
            "GHOST ex5=1 ex6=0 num=1 v5=00fc000000000000",
            "THIS=00fc000000000000 NBA=00fc000000000000",
        ]
    );
}

/// Bank-O / Bank-P / Bank-Q / Bank-W shapes: trailing part-selects on outer or
/// middle multi-element packed dimensions of associative-array elements.
#[test]
fn outer_and_mid_dim_trailing_part_select_clips_to_dim_bounds() {
    let src = r#"
module t_clip_outer;
  typedef bit [1:0][3:0][7:0]      crumb_t;
  typedef bit [3:0][7:0]           biscuit_t;
  typedef bit [1:0][1:0][3:0][7:0] pretzel_t;
  typedef bit [1:0][4:1][7:0]      offset_t;
  typedef bit [0:1][0:3][7:0]      rising_t;

  crumb_t   o3  [int];
  biscuit_t o2  [int];
  pretzel_t p4  [int];
  offset_t  q_off [int];
  rising_t  q_ris [int];

  initial begin
    o3[0] = 64'h0; o3[0][7:0] = 64'hdeadbeef;
    o3[1] = 64'h0; o3[1][3:0] = 64'hdeadbeef;
    o3[2] = 64'h0; o3[2][2:1] = 64'hdeadbeef;
    o3[3] = 64'h0; o3[3][1 +: 2] = 64'hdeadbeef;
    o3[4] = 64'h0; o3[4][3:2] = 64'hdeadbeef;
    o3[5] = {64{1'b1}}; o3[5][2:1] = 64'hdeadbeef;
    o3[6] = 64'h0; o3[6][7:0] = '1;

    o2[0] = 32'h0; o2[0][4:3] = 32'hdeadbeef;
    o2[1] = 32'h0; o2[1][3 +: 2] = 16'habcd;
    o2[2] = {32{1'b1}}; o2[2][1 -: 3] = 24'habc;

    p4[0] = {128{1'b1}}; p4[0][0][7:0] = 64'hdeadbeef;
    p4[1] = {128{1'b1}}; p4[1][1][0][-3 +: 4] = 4'h0;
    p4[2] = 128'h0; p4[2][1][1][7:0] = 32'hdeadbeef;

    q_off[0] = 64'h0; q_off[0][2:1] = 64'hdeadbeef;
    q_ris[0] = 64'h0; q_ris[0][0:2] = 128'hdeadbeefcafebabe1122334455667788;

    $display("O1=%h O2=%h O3=%h W1=%h W0=%h", o3[0], o3[1], o3[2], o3[3], o3[4]);
    $display("OBG=%h OFILL=%h", o3[5], o3[6]);
    $display("O10=%h W6=%h W9BG=%h", o2[0], o2[1], o2[2]);
    $display("P0BG=%h P1BG=%h P2=%h", p4[0], p4[1], p4[2]);
    $display("Q1=%h Q3=%h", q_off[0], q_ris[0]);
  end
endmodule
"#;
    assert_eq!(
        lines(src),
        [
            "O1=00000000deadbeef O2=00000000deadbeef O3=deadbeef00000000 W1=deadbeef00000000 W0=0000000000000000",
            "OBG=deadbeefffffffff OFILL=ffffffffffffffff",
            "O10=ef000000 W6=cd000000 W9BG=ffff000a",
            "P0BG=ffffffffffffffff00000000deadbeef P1BG=ffffffffffffff00ffffffffffffffff P2=deadbeef000000000000000000000000",
            "Q1=deadbeef00000000 Q3=cafebabe11223344",
        ]
    );
}
