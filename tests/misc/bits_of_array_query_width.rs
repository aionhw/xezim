//! §20.6.2, §20.7: `$bits` of an array query function (`$size`, `$left`, ...)
//! is 32, the width of the `int` it returns. A range written
//! `[$bits($size(data))-1:0]` was folded to one bit, so the counter could never
//! reach 9 and a design that compared it to `$size(data)-1` never finished.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn bits_of_size_sets_vector_width() {
    let src = "module t;
  logic [9:0] data;
  logic [$bits($size(data))-1:0] index;
  initial begin
    index = 9;
    $display(\"%0d %b\", $bits(index), index == $size(data)-1);
  end
endmodule";
    assert_eq!(lines(src), vec!["32 1"]);
}
