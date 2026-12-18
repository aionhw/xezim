//! §6.19, §12.5: an enum label in a case item names the constant of the
//! module that declares it. With another module of the design declaring an
//! enum label of the same name (`e_ready` = 0 in `dram`, 2 in `uce`), the
//! compiled case of the instance below the top took the other module's
//! value and matched the wrong item.
use xezim::simulate;

#[test]
fn case_item_label_reads_its_own_module() {
    let out: Vec<String> = simulate(
        r#"
module dram(input logic clk);
  enum logic [1:0] { e_ready, e_read, e_write } st;
endmodule
module uce(input logic clk, output logic [7:0] out);
  enum logic [3:0] { e_reset, e_init, e_ready } state_r;
  initial state_r = e_ready;
  always_comb begin
    case (state_r)
      e_ready: out = 8'd11;
      e_init:  out = 8'd22;
      default: out = 8'd99;
    endcase
  end
endmodule
module top;
  logic clk = 0; logic [7:0] out;
  dram d(.clk(clk));
  uce u(.clk(clk), .out(out));
  initial #1 $display("T|out=%0d", out);
endmodule
"#,
        100,
    )
    .expect("simulate")
    .output
    .iter()
    .map(|l| l.message.clone())
    .filter(|m| m.starts_with("T|"))
    .collect();
    assert_eq!(out, ["T|out=11"]);
}
