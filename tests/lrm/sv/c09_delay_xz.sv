// top: c09dz
// §9.4.1 (#1717): a delay expression containing any X or Z bit is zero delay.
// The module's timeunit (1ns) is coarser than the simulator tick/precision
// (100ps), so the delay is scaled by an integer-vs-real factor; X/Z must be
// preserved through that scale and collapse the delay to zero. A plain integer
// delay still scales correctly.
module c09dz;
  timeunit 1ns;
  timeprecision 100ps;
  time t0, t1;
  initial begin
    t0 = $time; #(4'b010x); t1 = $time; $display("T|9.4.1a|x=%0t", t1 - t0);
    t0 = $time; #(4'b101z); t1 = $time; $display("T|9.4.1b|z=%0t", t1 - t0);
    t0 = $time; #100; t1 = $time; $display("T|9.4.1c|plain=%0t", t1 - t0);
  end
endmodule