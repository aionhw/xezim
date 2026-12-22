//! §8.25, §23.9, §12.7.3: a class parameter hides a module constant of the
//! same name in the packed range a `foreach` over a property iterates.

#[test]
fn foreach_over_a_property_reads_the_class_parameter() {
    let sim = xezim::simulate(
        r#"
module top;
  localparam int W = 3;
  class vec #(int W = 8);
    bit [W-1:0] v;
    bit [W-1:0] row [2];
    function int bits();
      int n = 0;
      foreach (v[i]) n++;
      return n;
    endfunction
    function int row_bits();
      int n = 0;
      foreach (row[i, j]) n++;
      return n;
    endfunction
  endclass
  class wide extends vec #(24); endclass
  class plain;
    bit [W-1:0] v;
    function int bits();
      int n = 0;
      foreach (v[i]) n++;
      return n;
    endfunction
  endclass
  vec #(8) a = new;
  vec #(16) b = new;
  wide c = new;
  plain p = new;
  initial begin
    $display("%0d %0d %0d %0d", a.bits(), b.bits(), c.bits(), p.bits());
    $display("%0d %0d", a.row_bits(), b.row_bits());
  end
endmodule
"#,
        10,
    )
    .expect("simulate");
    let out: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(out, ["8 16 24 3", "16 32"]);
}

/// A `foreach` over a two-dimensional packed property whose range names a
/// class parameter iterates both dimensions.
#[test]
fn foreach_over_a_parameterized_packed_matrix() {
    let sim = xezim::simulate(
        r#"
module top;
  class vec #(int W = 8);
    bit [1:0][W-1:0] pair;
    function int bits();
      int n = 0;
      foreach (pair[i, j]) n++;
      return n;
    endfunction
  endclass
  vec #(8) a = new;
  vec #(16) b = new;
  initial $display("%0d %0d", a.bits(), b.bits());
endmodule
"#,
        10,
    )
    .expect("simulate");
    let out: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(out, ["16 32"]);
}
