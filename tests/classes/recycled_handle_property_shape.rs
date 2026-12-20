//! §8.4, §8.29: a handle freed by the collector may be given to an object of
//! another class. That object's packed properties keep their own dimensions and
//! signedness (§7.4.1, §18.4).

fn output(source: &str) -> Vec<String> {
    let sim = xezim::simulate(source, 10_000).expect("simulate");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

/// Both classes name the property `d` and hold the same bits, so a wrong
/// element width shows in the value read back.
#[test]
fn a_reused_handle_reads_its_own_packed_dimensions() {
    let out = output(
        r#"
module top;
  class bytes; bit [3:0][7:0] d = 32'h44332211; endclass
  class halves; bit [1:0][15:0] d = 32'h44332211; endclass
  int bad = 0;
  initial begin
    for (int k = 0; k < 25000; k++) begin
      automatic bytes a = new;
      if (a.d[1] !== 8'h22) bad++;
    end
    #1;
    for (int k = 0; k < 25000; k++) begin
      automatic halves b = new;
      if (b.d[1] !== 16'h4433) bad++;
    end
    $display("bad=%0d", bad);
  end
endmodule
"#,
    );
    assert_eq!(out, ["bad=0"]);
}

/// The solver reads a property's signedness for its bounds: an unsigned
/// property taken for a signed one has no value above `32'h8000_0000`.
#[test]
fn a_reused_handle_solves_with_its_own_signedness() {
    let out = output(
        r#"
module top;
  class signed_c;
    rand int q[2];
    constraint c { foreach (q[i]) { q[i] < 0; q[i] > -9; } }
  endclass
  class unsigned_c;
    rand bit [31:0] q[2];
    constraint c { foreach (q[i]) q[i] > 32'h8000_0000; }
  endclass
  class filler; int x; endclass
  int bad = 0;
  initial begin
    for (int r = 0; r < 3; r++) begin
      for (int k = 0; k < 200; k++) begin
        automatic signed_c a = new;
        if (!a.randomize() || a.q[0] >= 0 || a.q[1] >= 0) bad++;
      end
      #1;
      for (int k = 0; k < 25000; k++) begin automatic filler f = new; f.x = k; end
      #1;
      for (int k = 0; k < 200; k++) begin
        automatic unsigned_c b = new;
        if (!b.randomize() || b.q[0] <= 32'h8000_0000) bad++;
      end
      #1;
      for (int k = 0; k < 25000; k++) begin automatic filler f = new; f.x = k; end
      #1;
    end
    $display("bad=%0d", bad);
  end
endmodule
"#,
    );
    assert_eq!(out, ["bad=0"]);
}
