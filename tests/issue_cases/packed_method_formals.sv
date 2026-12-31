// IEEE 1800-2023 §§7.4.1, 13.5.
module top;
  logic [3:0][7:0] a;
  typedef logic [3:0][7:0] lanes_t;
  class C;
    function logic [7:0] pick(logic [3:0][7:0] bytes, int i);
      return bytes[i];
    endfunction
    function logic [7:0] asc(logic [0:3][7:0] bytes, int i);
      return bytes[i];
    endfunction
    function logic [31:0] put(lanes_t bytes, int i, logic [7:0] b);
      bytes[i] = b;
      return bytes;
    endfunction
    function logic bit_of(logic [31:0] a, int i);
      return a[i];
    endfunction
    function logic [3:0][7:0] make_lanes();
      make_lanes = '0;
      make_lanes[1] = 8'h5a;
    endfunction
  endclass
  class Sized #(int N=2);
    function logic [7:0] get(logic [N-1:0][7:0] bytes, int i);
      return bytes[i];
    endfunction
  endclass
  Sized#(4) sized_obj = new;
  C c = new;
  initial begin
    for (int i=0; i<40; i++) begin
      if (sized_obj.get(32'h11223344,3) !== 8'h11) $display("FAIL param %d",i);
      if (c.pick(32'h44332211,1) !== 8'h22) $display("FAIL pick %d",i);
      if (c.asc(32'h44332211,1) !== 8'h33) $display("FAIL asc %d",i);
      if (c.put(32'h44332211,1,8'hee) !== 32'h4433ee11) $display("FAIL put %d",i);
      if (c.bit_of(32'h200,9) !== 1'b1) $display("FAIL bit %d",i);
      if (c.make_lanes() !== 32'h00005a00) $display("FAIL result %d",i);
    end
    $display("DONE");
    $finish;
  end
endmodule
