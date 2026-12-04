//! IEEE 1800-2023 §26.3, §6.19 (xezim-core#318): a wildcard package import
//! inside one module (`env`) must not replace a compilation-unit enum literal
//! (`GROUP8 = 3`) in sibling modules (`decode`, `top`) that do not import that
//! package.

#[test]
fn sibling_wildcard_import_does_not_shadow_unit_enum_literal() {
    let src = r#"
typedef enum logic [3:0] {GROUP1=0, GROUP8=3} group_e;
package model_pkg; parameter real GROUP8=8.0; endpackage
module env;
  import model_pkg::*;
  class model;
    function real group_value(); return GROUP8; endfunction
  endclass
  initial begin
    model m = new;
    #2 $display("model=%.1f", m.group_value());
  end
endmodule
module decode(input group_e group_size, output logic [4:0] lim);
  always_comb case (group_size)
    GROUP8: lim = 24;
    default: lim = 0;
  endcase
endmodule
module top;
  group_e g;
  logic [4:0] lim;
  env tb();
  decode dut(g, lim);
  initial begin
    g = group_e'(4'd3);
    #1 $display("GROUP8=%0d lim=%0d", GROUP8, lim);
  end
endmodule
"#;
    let sim = xezim::simulate(src, 20).expect("simulate sibling wildcard import");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(lines.contains(&"GROUP8=3 lim=24"), "got: {lines:?}");
    assert!(lines.contains(&"model=8.0"), "got: {lines:?}");
}
