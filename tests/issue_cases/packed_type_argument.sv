// §6.20.3, §7.4.1 (#3241)
class lanes #(type T = logic [3:0][7:0]);
  T prop;
  function logic [7:0] from_formal(T bytes, int i);
    return bytes[i];
  endfunction
  function logic [7:0] from_local(logic [31:0] w, int i);
    T bytes = w;
    return bytes[i];
  endfunction
  function logic [7:0] from_property(logic [31:0] w, int i);
    prop = w;
    return prop[i];
  endfunction
  function int size(T bytes);
    return $size(bytes);
  endfunction
endclass

module top;
  typedef logic [3:0][7:0] word_t;
  lanes a = new;
  lanes #(logic [3:0][7:0]) b = new;
  lanes #(word_t) c = new;
  logic [31:0] w = 32'h44332211;
  initial begin
    if (a.from_formal(w, 1) !== 8'h22 || a.from_local(w, 2) !== 8'h33 ||
        a.from_property(w, 3) !== 8'h44 || a.size(w) != 4) $display("FAIL a");
    if (b.from_formal(w, 1) !== 8'h22 || b.from_local(w, 2) !== 8'h33 ||
        b.from_property(w, 3) !== 8'h44 || b.size(w) != 4) $display("FAIL b");
    if (c.from_formal(w, 1) !== 8'h22 || c.from_local(w, 2) !== 8'h33 ||
        c.from_property(w, 3) !== 8'h44 || c.size(w) != 4) $display("FAIL c");
    $display("DONE");
  end
endmodule
