// §8.25, §8.8, §7.8: `new` whose target class is a type parameter, in a
// compiled class method. Each specialization constructs the class it binds,
// with the constructor's arguments and defaults; the element form fills an
// associative member declared in a parameterized base class. `+COUNT` runs
// only the shapes that compile, in a loop, for the fallback count.
class item;
  string nm; int tag;
  function new(string n = "dflt", int t = 1); nm = n; tag = t; endfunction
  virtual function string kind(); return "item"; endfunction
endclass
class big_item extends item;
  int extra;
  function new(string n = "big", int t = 2); super.new(n, t); extra = 40; endfunction
  virtual function string kind(); return "big_item"; endfunction
endclass
class pitem #(int W = 4);
  bit [W-1:0] v;
  function new(string n = ""); v = '1; endfunction
endclass

// Local of type T.
class registry #(type T = item);
  function T make(string n); T obj; obj = new(n); return obj; endfunction
  function T make_dflt(); T obj; obj = new; return obj; endfunction
  function T make_empty_arg(); T obj; obj = new(, 9); return obj; endfunction
endclass

// Associative member whose element type is the BASE class's T.
class pool_base #(type KEY = int, type T = item);
  protected T pool[KEY];
  // Rows, not handles: `rows[k] = new[2]` sizes a row (§7.5.1).
  protected T rows[KEY][];
  function int size(); return pool.num(); endfunction
endclass
class string_pool #(type T = item) extends pool_base #(string, T);
  function T get(string key);
    if (!pool.exists(key)) pool[key] = new(key);
    return pool[key];
  endfunction
  function string rows_fill(string k);
    rows[k] = new[2];
    rows[k][1] = new(k);
    return $sformatf("%0d %s %0d", rows[k].size(), rows[k][1].nm, rows[k][0] == null);
  endfunction
  // A local of the member's name shadows it: this `pool` is an int-keyed map.
  function int shadowed(int k);
    item pool[int];
    pool[k] = new("s", k);
    return pool[k].tag;
  endfunction
endclass

module top;
  initial begin
    registry #(item) ri = new;
    registry #(big_item) rb = new;
    registry #(pitem #(8)) rp = new;
    string_pool #(item) spi = new;
    string_pool #(big_item) spb = new;
    item it; big_item bi; pitem #(8) pi;
    int bad = 0, n = 1;
    bit count_only = $test$plusargs("COUNT");
    if (count_only) n = 200;
    for (int i = 0; i < n; i++) begin
      it = ri.make("a");
      if (it.kind() != "item" || it.nm != "a" || it.tag != 1) bad++;
      bi = rb.make("b");
      if (bi.kind() != "big_item" || bi.nm != "b" || bi.tag != 2 || bi.extra != 40) bad++;
      it = ri.make_dflt();
      if (it.nm != "dflt" || it.tag != 1) bad++;
      bi = rb.make_empty_arg();
      if (bi.nm != "big" || bi.tag != 9) bad++;
      it = spi.get($sformatf("k%0d", i % 3));
      if (it.kind() != "item" || it.nm != $sformatf("k%0d", i % 3)) bad++;
      bi = spb.get("x");
      if (bi.kind() != "big_item" || bi.nm != "x" || bi.extra != 40) bad++;
      if (spi.shadowed(5) != 5) bad++;
    end
    if (spi.size() != (n < 3 ? n : 3) || spb.size() != 1) bad++;
    if (!count_only) begin
      // T bound to a parameterized class: still constructed correctly.
      pi = rp.make("p");
      if (pi.v != 8'hff) bad++;
      if (spi.rows_fill("r") != "2 r 1") bad++;
    end
    if (bad == 0) $display("PASS"); else $display("FAIL bad=%0d", bad);
  end
endmodule
