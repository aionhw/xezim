// IEEE 1800-2023 §§7.4.1, 8.9, 26.3.
package pk;
  logic [1:0][7:0] bytes = 16'h1122;
  logic [2:3][7:0] asc = 16'h3456;
endpackage
class C;
  static logic [1:0][7:0] bytes = 16'h8182;
  static function logic [7:0] pkg(int i); return pk::bytes[i]; endfunction
  static function logic [7:0] own(int i); return C::bytes[i]; endfunction
  static function logic [7:0] ascending(int i); return pk::asc[i]; endfunction
  static function logic [15:0] combined();
    return {pk::bytes[1],C::bytes[0]};
  endfunction
endclass
module top;
  initial begin
    for (int i=0; i<40; i++) begin
      if (C::pkg(i%2) !== (i%2 ? 8'h11 : 8'h22)) $display("FAIL pkg %0d",i);
      if (C::own(i%2) !== (i%2 ? 8'h81 : 8'h82)) $display("FAIL class %0d",i);
      if (C::ascending(2+i%2) !== (i%2 ? 8'h56 : 8'h34)) $display("FAIL asc %0d",i);
      if (C::combined() !== 16'h1182) $display("FAIL concat %0d",i);
    end
    $display("bytes %h %h %h %h", C::pkg(1), C::own(1), C::ascending(3), C::combined());
    $finish;
  end
endmodule
