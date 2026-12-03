// top: t8_24_defaults
// §8.24: A default argument value specified in the prototype may be omitted
// in the out-of-block declaration; the prototype's default still applies.
class CDef;
  extern function int f(int a = 10, int b = 20);
endclass
function int CDef::f(int a, int b = 20); return a + b; endfunction

class Base;
  extern function new(int a = 4, int b = 5);
  int x;
  int y;
endclass
function Base::new(int a, int b = 5); x = a; y = b; endfunction

module t8_24;
  CDef cd;
  Base b;
  initial begin
    cd = new;
    $display("T|8.24-defaults|f()=%0d", cd.f());
    b = new;
    $display("T|8.24-defaults|b.x=%0d b.y=%0d", b.x, b.y);
  end
endmodule