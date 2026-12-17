`timescale 1ns/1ps
// IEEE 1800-2023 §10.3, §11.5.1: a genuinely dynamic index must
// retain its may-access set as inputs change, even if initially known.
module t;
  reg index_value, input_value;
  wire [2:0] n;
  wire selected;
  assign n[2] = 1'b1;
  assign n[0] = input_value;
  assign n[1] = ~input_value;
  assign selected = n[index_value ? 1 : 0];
  task check(input reg expected_value);
    #1;
    $display("REPORT got=%b expect=%b %s", selected, expected_value,
             (selected === expected_value && n[2] === 1'b1) ? "PASS" : "FAIL");
  endtask
  initial begin
    index_value=0; input_value=0; check(0);
    input_value=1; check(1);
    index_value=1; input_value=0; check(1);
    input_value=1; check(0);
    index_value=0; input_value=0; check(0);
    $finish;
  end
endmodule
