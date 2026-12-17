//! IEEE 1800-2023 §7.6, §10.3: a row of a multi-dimensional unpacked array may
//! be driven by a whole MULTI-dimensional unpacked array of the same shape
//! (`assign dst[1] = src;` with `src [2][2]` and `dst [2][2][2]`). Elements pair
//! by position in every dimension, left bound with left bound. The row
//! expansion took 1-D sources only, so the assignment was dropped and the row
//! read x. Expected values are from the reference simulator.

use xezim::simulate;

fn messages(src: &str) -> Vec<String> {
    let sim = simulate(src, 1_000).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

fn assert_line(msgs: &[String], want: &str) {
    assert!(
        msgs.iter().any(|m| m.trim() == want),
        "missing {want:?} in {msgs:#?}"
    );
}

#[test]
fn a_row_driven_by_a_two_dimensional_array_tracks_it() {
    let msgs = messages(
        "module t;
  logic [7:0] src [2][2];
  logic [7:0] dst [2][2][2];
  assign dst[1] = src;
  initial begin
    src[0][0] = 8'h11; src[0][1] = 8'h22; src[1][0] = 8'h33; src[1][1] = 8'h44;
    #1 $display(\"dst1=%h %h %h %h dst0=%h %h %h %h\", dst[1][0][0], dst[1][0][1], dst[1][1][0], dst[1][1][1],
                dst[0][0][0], dst[0][0][1], dst[0][1][0], dst[0][1][1]);
    src[1][1] = 8'h55;
    #1 $display(\"after=%h\", dst[1][1][1]);
  end
endmodule",
    );
    assert_line(&msgs, "dst1=11 22 33 44 dst0=xx xx xx xx");
    assert_line(&msgs, "after=55");
}

#[test]
fn descending_dimensions_pair_by_position() {
    let msgs = messages(
        "module t;
  logic [7:0] src [1:0][0:2];
  logic [7:0] dst [0:1][3:2][2:0];
  assign dst[1] = src;
  initial begin
    src[1][0] = 8'h10; src[1][1] = 8'h11; src[1][2] = 8'h12;
    src[0][0] = 8'h00; src[0][1] = 8'h01; src[0][2] = 8'h02;
    #1 $display(\"d=%h %h %h %h %h %h\", dst[1][3][2], dst[1][3][1], dst[1][3][0], dst[1][2][2], dst[1][2][1], dst[1][2][0]);
  end
endmodule",
    );
    assert_line(&msgs, "d=10 11 12 00 01 02");
}
