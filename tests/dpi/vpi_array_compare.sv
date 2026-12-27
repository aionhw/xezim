// Regression for issue #2601: a fixed array found by name and one found by
// vpi_iterate(vpiRegArray) must compare as the same object, including a
// descending range.
module top;
  reg [7:0] down [3:0];
  reg [7:0] up [0:3];

  initial begin
    $compare;
    $finish;
  end
endmodule
