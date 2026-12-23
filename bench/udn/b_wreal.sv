`timescale 1fs/1fs
module top;
  real d0 = 0.0, d1 = 0.0, d2 = 0.0, d3 = 0.0;
  wreal n;
  assign n = d0;
  assign n = d1;
  assign n = d2;
  assign n = d3;
  function automatic string result();
    return $sformatf("%g", n);
  endfunction
  int i;
  initial begin
    for (i = 0; i < 1000000; i++) begin
      #1;
      case (i & 3)
        0: d0 = real'(i);
        1: d1 = real'(i);
        2: d2 = real'(i);
        3: d3 = real'(i);
      endcase
    end
    #1 $display("FINAL %s", result());
    $finish;
  end
endmodule
