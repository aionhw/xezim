//! Regressions for nested-module elaboration, modport binding, and compiler directives.

/// IEEE 1800-2023 §23.4.
#[test]
fn ignores_uninstantiated_ported_nested_module() {
    let out = xezim::simulate(r#"
module t;
  int n = 0;
  module p(input logic a);
    initial n++;
  endmodule
  initial begin
    #2;
    if (n == 0) $display("PASS n=%0d", n);
    else $display("FAIL n=%0d (nested module ran without instantiation)", n);
    $finish;
  end
endmodule
"#, 100).unwrap();
    assert!(out.output.iter().any(|line| line.message.trim() == "PASS n=0"),
            "{:?}", out.output);
}

/// IEEE 1800-2023 §25.5.4.
#[test]
fn binds_modport_expression_by_modport() {
    let out = xezim::simulate(r#"
interface I; logic [7:0] r;
 modport A(output .P(r[3:0])); modport B(output .P(r[7:4]));
endinterface
module subA(I.A i); initial i.P=4'h5; endmodule
module subB(I.B i); initial i.P=4'hA; endmodule
module t; I i(); subA ua(i.A); subB ub(i.B);
 initial begin #1; if(i.r===8'hA5) $display("PASS f03 r=%h",i.r);
  else $display("FAIL f03 r=%h",i.r); $finish; end
endmodule
"#, 100).unwrap();
    assert!(out.output.iter().any(|line| line.message.trim() == "PASS f03 r=a5"),
            "{:?}", out.output);
}

/// IEEE 1800-2023 §22.3, §22.9.
#[test]
fn resetall_clears_unconnected_drive() {
    let out = xezim::simulate(r#"
`unconnected_drive pull1
`resetall
module sub(input wire i, output wire o);
  assign o = i;
endmodule
module t;
  wire o;
  sub u(.i(), .o(o));
  initial begin
    #1;
    if (o === 1'bz) $display("PASS e55 o=%b", o);
    else $display("FAIL e55 o=%b", o);
    $finish;
  end
endmodule
"#, 100).unwrap();
    assert!(out.output.iter().any(|line| line.message.trim() == "PASS e55 o=z"),
            "{:?}", out.output);
}
