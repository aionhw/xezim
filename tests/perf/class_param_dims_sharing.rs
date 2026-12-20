//! §7.4.1, §8.25: the packed dimensions of a class property whose range names
//! a class parameter are worked out once per specialization. The walk copies
//! the module's parameter table, which a large design fills with many rows.

fn run(objects: usize) -> (Vec<String>, u64) {
    let source = format!(
        r#"
module top;
  class vec #(int W = 8);
    bit [W-1:0] v;
    bit [1:0][W-1:0] pair;
    // A `foreach` asks for the dimensions; element selects do not.
    function int bits();
      int n = 0;
      foreach (v[i]) n++;
      return n;
    endfunction
  endclass
  class wide extends vec #(24); endclass
  // Kept, so that every object has a handle of its own.
  vec #(8) a8[$];
  vec #(16) a16[$];
  wide a24[$];
  int bad = 0;
  initial begin
    for (int k = 0; k < {objects}; k++) begin
      automatic vec #(8) a = new;
      automatic vec #(16) b = new;
      automatic wide c = new;
      a8.push_back(a); a16.push_back(b); a24.push_back(c);
      a.v = 8'h80; b.v = 16'h8000; c.v = 24'h800000;
      a.pair = 16'h2211; b.pair = 32'h44332211; c.pair = 48'h665544332211;
      if (a.v[7] !== 1 || b.v[15] !== 1 || c.v[23] !== 1) bad++;
      if (a.pair[1] !== 8'h22 || b.pair[1] !== 16'h4433) bad++;
      if (c.pair[1] !== 24'h665544) bad++;
      if (a.bits() != 8 || b.bits() != 16 || c.bits() != 24) bad++;
    end
    $display("bad=%0d", bad);
  end
endmodule
"#
    );
    let sim = xezim::simulate(&source, 10).expect("simulate");
    let out = sim.output.iter().map(|o| o.message.clone()).collect();
    (out, sim.param_table_rows_copied())
}

#[test]
fn parameter_dependent_dimensions_are_shared_by_a_specialization() {
    let (few, few_rows) = run(4);
    let (many, many_rows) = run(400);
    assert_eq!(few, ["bad=0"]);
    assert_eq!(many, ["bad=0"]);
    assert_eq!(few_rows, many_rows, "rows copied grow with the objects");
}
