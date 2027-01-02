//! §7.4.1, §10.4.2: nonblocking assignments to indexed packed members of
//! unpacked struct arrays (`ch[1].code[1] <= 4'hf`) must size their queued RHS
//! to the selected packed slice width rather than falling through to 1 bit,
//! while a deeper bit-select (`ch[1].code[1][2] <= 1'b0`) stays 1 bit wide.

use xezim::simulate;

#[test]
fn nba_to_indexed_packed_member_of_unpacked_struct_preserves_slice_width() {
    const SRC: &str = r#"
module top;
  typedef struct {
    logic en;
    logic [1:0][3:0] code;
    logic [1:0][1:0][3:0] grid;
    logic [1:0][3:0] bank [2];
    logic [0:1][0:3] asc;
  } ch_t;

  ch_t ch [2];
  logic clk = 0;
  int idx = 1;
  int lane = 0;
  int fails = 0;
  int pass_count = 0;

  task automatic check(input bit ok, input string label);
    if (ok) pass_count++;
    else begin
      $display("FAIL %s", label);
      fails++;
    end
  endtask

  initial begin
    ch[0].en = 1'b1;
    ch[0].code = 8'h00;
    ch[0].grid = 16'h0000;
    ch[0].bank[0] = 8'h00;
    ch[0].bank[1] = 8'h00;
    ch[0].asc = 8'h00;

    ch[1].en = 1'b1;
    ch[1].code = 8'h00;
    ch[1].grid = 16'h0000;
    ch[1].bank[0] = 8'h00;
    ch[1].bank[1] = 8'h00;
    ch[1].asc = 8'h00;

    // 1) Upper 4-bit lane via NBA
    #5 clk = 1;
    ch[1].code[1] <= 4'hf;
    #1;
    check(ch[1].code === 8'hf0, "nba_upper_lane");
    check(ch[1].en === 1'b1, "en_untouched");
    check(ch[0].code === 8'h00, "neighbor_elem_untouched");

    // 2) Lower 4-bit lane via dynamic indices
    ch[idx].code[lane] <= 4'ha;
    #1;
    check(ch[1].code === 8'hfa, "nba_dynamic_lower_lane");

    // 3) Single bit-select must remain 1-bit wide (2'b01 writes LSB 1, not bit 1)
    ch[1].code[1][2] <= 1'b0;
    ch[1].code[0][0] <= 2'b01;
    #1;
    check(ch[1].code === 8'hbb, "nba_bit_select_one_bit");

    // 4) Fill literal `'1` expands to 4-bit lane width
    ch[0].code[1] <= '1;
    #1;
    check(ch[0].code === 8'hf0, "nba_fill_literal");

    // 5) Blocking assignment control
    ch[0].code[0] = 4'h5;
    check(ch[0].code === 8'hf5, "blocking_lane");

    // 6) 3D packed member: 1 index -> 8 bits, 2 indices -> 4 bits, 3 -> 1 bit
    ch[1].grid[1][0] <= 4'hc;
    ch[1].grid[0] <= 8'h37;
    #1;
    check(ch[1].grid === 16'h0c37, "nba_3d_packed_member");
    ch[1].grid[1][0][3] <= 1'b0;
    #1;
    check(ch[1].grid === 16'h0437, "nba_3d_bit_select");

    // 7) Unpacked array member of multi-D packed vectors (lane + whole element pdepth == 0)
    ch[1].bank[1][1] <= 4'hd;
    ch[1].bank[1][0] <= 4'h2;
    #1;
    check(ch[1].bank[1] === 8'hd2, "nba_unpacked_of_packed_member");
    check(ch[1].bank[0] === 8'h00, "nba_unpacked_neighbor_untouched");
    ch[1].bank[0] <= 8'ha5;
    #1;
    check(ch[1].bank[0] === 8'ha5, "nba_unpacked_whole_packed_elem");

    // 8) Ascending packed ranges
    ch[1].asc[1] <= 4'h6;
    #1;
    check(ch[1].asc[1] === 4'h6, "nba_ascending_packed_member");
    check(ch[1].asc[0] === 4'h0, "nba_ascending_other_lane_untouched");

    $finish;
  end
endmodule
"#;

    let sim = simulate(SRC, 100).expect("simulate failed");
    let fails = sim
        .get_signal("fails")
        .and_then(|v| v.to_u64())
        .expect("fails missing");
    let passes = sim
        .get_signal("pass_count")
        .and_then(|v| v.to_u64())
        .expect("pass_count missing");
    assert_eq!(fails, 0, "unexpected failures");
    assert_eq!(passes, 14, "expected all 14 checks to run");
}
