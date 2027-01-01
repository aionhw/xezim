// IEEE 1800-2023 §§6.24.2, 7.12.2, 8.10, 11.4.11, 23.9 (#3230–#3234).
package p;
  class base; endclass
  class ext extends base; endclass
  class other extends base; endclass
  class port; endclass
  class mon; port ap = new; endclass
  class agent; mon m = new; endclass
  class u;
    agent rx;
    function bit is_null(port a); return a == null; endfunction
    function bit run(); return is_null((rx != null) ? rx.m.ap : null); endfunction
    function void cast_check(base h, base wrong);
      ext u;
      bit ok;
      ok = $cast(u, h);
      if (!ok || u != h) $display("FAIL cast");
      void'($cast(u, wrong));
      if (u != h) $display("FAIL mismatch");
    endfunction
  endclass
endpackage

class item;
  int px[$];
  static function item make(int px[$]);
    item it = new;
    it.px = px;
    return it;
  endfunction
endclass
module top;
  function automatic void check_order(string q[$]);
    q.sort();
    if (q[0] != "aaa") $display("FAIL sort");
    q.rsort();
    if (q[0] != "b") $display("FAIL rsort");
  endfunction
  initial begin
    automatic p::u obj = new;
    automatic p::ext h = new;
    automatic p::other wrong = new;
    automatic int v[$] = '{1, 2};
    automatic item a = item::make(v);
    if (a.px.size() != 2 || a.px[1] != 2) $display("FAIL formal");
    check_order('{"b", "aaa"});
    obj.cast_check(h, wrong);
    if (!obj.run()) $display("FAIL null");
    obj.rx = new;
    if (obj.run()) $display("FAIL selected");
    $display("DONE");
  end
endmodule
