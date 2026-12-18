//! IEEE 1800-2017 §10.6.2: a released variable that no continuous
//! assignment drives keeps the forced value until the next procedural
//! assignment to it. A variable written by `always_comb` was recomputed by
//! the release itself.

#[test]
fn released_always_comb_variable_keeps_forced_value() {
    let src = r#"
module rach;
  logic [7:0] a = 5;
  logic chk;
  logic [7:0] w;
  always_comb chk = (a == 0);
  assign w = a + 1;
  initial begin
    #1 force chk = 1'b1; force w = 8'h0;
    #1 release chk;
    #0 $display("RACH rel chk=%b", chk);
    #1 release w;
    #0 $display("RACH rel w=%0d", w);
    #1 a = 7;
    #1 $display("RACH chg chk=%b w=%0d", chk, w);
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    // The continuously assigned `w` is re-driven at once; `chk` holds.
    assert!(lines.contains(&"RACH rel chk=1"), "{lines:?}");
    assert!(lines.contains(&"RACH rel w=6"), "{lines:?}");
    assert!(lines.contains(&"RACH chg chk=0 w=8"), "{lines:?}");
}
