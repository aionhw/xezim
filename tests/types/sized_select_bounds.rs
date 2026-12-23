//! §11.5.1, §5.7.1: a part-select of a subroutine formal or a block variable
//! whose bounds are sized or based literals. It ended the run with an
//! internal error. Expected values are Verilator's.
use xezim::simulate;

#[test]
fn part_selects_with_sized_literal_bounds() {
    let design = r#"
module top;
  function automatic logic [15:0] shifted(logic [15:0] d);
    return (d[4'd7:4'd4] + d[4'd3:4'd0]) << 2;
  endfunction
  initial begin
    for (int i = 0; i < 3; i++) begin
      automatic logic [15:0] v = 16'h12ff + i;
      automatic logic [15:0] q;
      q = v[4'd7:4'd0] + 8'd1;
      $display("T|%0h %0h %0h %0h", shifted(v), q, (v['h7:'h4] + v[3:0]) << 2, v[4'd4 +: 4]);
      $display("T|%s", v[4'd7:4'd4] > 3 ? "above" : "below");
    end
    $finish;
  end
endmodule
"#;
    let result = simulate(design, 1000).expect("the design should simulate");
    let lines: Vec<&str> = result
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.starts_with("T|"))
        .collect();
    assert_eq!(lines, ["T|78 100 8 f", "T|above", "T|0 1 0 0", "T|below", "T|4 2 4 0", "T|below"]);
}
