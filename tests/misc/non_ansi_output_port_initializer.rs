//! §23.2.2.4, §6.8: an output variable port declared in a non-ANSI module
//! body with an initializer (`output logic tx = 1'b1;`) starts at that value,
//! and the connected parent signal sees it at time zero, as it does for the
//! ANSI form. The initial value was dropped, leaving the parent at `x`.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn non_ansi_output_initializer_reaches_parent() {
    let src = "module d_logic(tx); output logic tx = 1'b1; endmodule
module d_split(tx); output tx; logic tx = 1'b1; endmodule
module d_reg(tx); output reg [3:0] tx = 4'hA; endmodule
module t;
  logic a, b; logic [3:0] c;
  d_logic i1(.tx(a)); d_split i2(.tx(b)); d_reg i3(.tx(c));
  initial #1 $display(\"%b %b %h\", a, b, c);
endmodule";
    assert_eq!(lines(src), vec!["1 1 a"]);
}

#[test]
fn non_ansi_output_initializer_with_implicit_connection() {
    let src = "module dut(clk, tx);
  input logic clk;
  output logic tx = 1'b1;
endmodule
module t;
  logic clk = 0, tx;
  dut d(.*);
  initial #1 $display(\"tx=%b\", tx);
endmodule";
    assert_eq!(lines(src), vec!["tx=1"]);
}

#[test]
fn non_ansi_real_output_initializer_keeps_fraction() {
    let src = r#"
module dut(o);
  output o;
  real o = 3.75;
endmodule
module t;
  real v;
  dut d(v);
  initial #1 $display("%0.2f", v);
endmodule"#;
    assert_eq!(lines(src), ["3.75"]);
}
