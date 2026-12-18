// An array of interface instances, for tests/dpi/vpi_interface_array.c (see
// tests/strings/vpi_interface_array.rs).
interface ifc #(parameter W = 8) ();
  logic [W-1:0] d;
endinterface

module top;
  ifc #(.W(8)) a[2] ();
  ifc #(.W(8)) r[3:1] ();
  ifc #(.W(8)) s ();
  initial begin
    a[0].d = 8'h11; a[1].d = 8'h22; s.d = 8'h33;
    r[1].d = 8'h41; r[2].d = 8'h42; r[3].d = 8'h43;
  end
endmodule
