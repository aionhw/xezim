//! IEEE 1800-2017 §10.7, §10.3: a row of a multi-dimensional unpacked array may
//! be driven by a WHOLE fixed-size unpacked array, not only by an assignment
//! pattern (`assign dst[1] = src;` where `src` is `logic [7:0] [2]`).
//!
//! The row-expansion path admitted assignment-pattern right-hand sides only, so
//! a whole-array source fell through to the whole-array pairing, which cannot
//! find the row's base in `module.arrays` (a 2-D/N-D base lives in `arrays_2d` /
//! `arrays_nd`). The assignment was dropped and every element of the row read x.
//! Expected values are from the reference simulator.
//!
//! Scope: a ONE-dimensional source. A multi-dimensional source (`dst[1] = src`
//! with `src [2][2]` into `dst [2][2][2]`) needs the expansion to recurse over
//! rows and is still dropped; tracked separately on #1865.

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
fn continuous_row_from_whole_array() {
    let msgs = messages(
        "module t;
  logic [7:0] src [2];
  logic [7:0] dst [2][2];
  assign dst[1] = src;
  initial begin
    src[0] = 8'h11; src[1] = 8'h22;
    #1 $display(\"dst1=%h%h dst0=%h%h\", dst[1][0], dst[1][1], dst[0][0], dst[0][1]);
  end
endmodule",
    );
    assert_line(&msgs, "dst1=1122 dst0=xxxx");
}

#[test]
fn descending_row_and_wide_elements() {
    let msgs = messages(
        "module t;
  logic [39:0] src [2];
  logic [39:0] dst [2][1:0];
  assign dst[0] = src;
  initial begin
    src[0] = 40'hab00000001; src[1] = 40'hcd00000002;
    #1 $display(\"dst0=%h%h\", dst[0][0], dst[0][1]);
  end
endmodule",
    );
    assert_line(&msgs, "dst0=cd00000002ab00000001");
}

#[test]
fn row_source_tracks_the_driver() {
    let msgs = messages(
        "module t;
  logic [7:0] src [2];
  logic [7:0] dst [2][2];
  assign dst[1] = src;
  initial begin
    src[0] = 8'h11; src[1] = 8'h22;
    #1 $display(\"first=%h%h\", dst[1][0], dst[1][1]);
    src[0] = 8'h33;
    #1 $display(\"second=%h%h\", dst[1][0], dst[1][1]);
  end
endmodule",
    );
    assert_line(&msgs, "first=1122");
    assert_line(&msgs, "second=3322");
}
