// IEEE 1800-2023 §8.5, §20.6.2: in a method, a bare name of a property of the
// class is that property, also when the design has a variable of the same name;
// `$bits` of it is the property's size, in a compiled method too.
class pt;
  bit [3:0] w;
  int fa[3];
  byte q[$];
  function int bw(); return $bits(w); endfunction
  function int bfa(); return $bits(fa); endfunction
  function int bq(); return $bits(q); endfunction
endclass
module top;
  logic [7:0] w;
  int fa[5];
  int q[$];
  pt p;
  initial begin
    p = new;
    p.q = '{1, 2};
    q = '{1, 2, 3};
    $display("T|w %0d %0d", p.bw(), $bits(w));
    $display("T|fa %0d %0d", p.bfa(), $bits(fa));
    $display("T|q %0d %0d", p.bq(), $bits(q));
  end
endmodule
