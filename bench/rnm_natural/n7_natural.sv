// Natural form: the package's nettype used by its qualified name, no import.
`timescale 1ns/1ns
module n7_pkg_nettype;
  parameter int N = 1000000;
  n7_ee::ee_net n;
  n7_ee::ee_t da, db;
  assign n = da;
  assign n = db;
  int unsigned wakes = 0;
  real acc = 0.0;
  always @(n.V) begin
    wakes = wakes + 1;
    acc = acc + n.V;
  end
  initial begin
    da = '{V: 0.0, I: 0.0, R: 1.0e3};
    db = '{V: 1.0, I: 0.0, R: 1.0e3};
    forever #1 da.V = (da.V == 0.0) ? 1.0 : 0.0;
  end
  initial begin
    #(N);
    #0;
    $display("n7 wakes=%0d acc=%0.1f", wakes, acc);
    $finish;
  end
endmodule
