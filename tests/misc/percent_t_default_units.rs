//! IEEE 1800-2017 §20.4.3, §21.2.1.3: with no `$timeformat` call, `%t`
//! prints in the default units, the smallest time precision of the design
//! (here 1us). It printed in the 1ns global tick (`t=10000`).

#[test]
fn percent_t_without_timeformat_uses_smallest_precision() {
    let src = r#"
`timescale 1us/1us
module ptdu;
  initial begin
    #10 $display("PTDU t=%0t d=%0d", $time, $time);
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 1_000_000).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(lines.contains(&"PTDU t=10 d=10"), "{lines:?}");
}

#[test]
fn percent_t_default_units_follow_finest_module_precision() {
    let src = r#"
`timescale 1us/10ns
module ptdu_fine;
  initial begin
    #3 $display("PTDF t=%0t", $time);
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 1_000_000).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    // 3us printed in units of 10ns.
    assert!(lines.contains(&"PTDF t=300"), "{lines:?}");
}
