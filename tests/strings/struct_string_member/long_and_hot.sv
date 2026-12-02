// A 2000-character text in a string member of an unpacked struct, through a
// queue element, a class property, a by-value result and a copy, and the
// stores of class methods run often enough to be compiled (IEEE 1800-2023
// sections 6.16 and 7.2).
module top;
  typedef struct { string name; int id; } rec_t;
  class holder_c;
    rec_t one;
    rec_t dyn[];
    function void set(string p);  one.name = p; endfunction
    function void grow(string p); dyn = new[dyn.size() + 1](dyn); dyn[dyn.size() - 1].name = p; endfunction
    function rec_t get();         return one; endfunction
  endclass
  function automatic rec_t make(string p); rec_t r; r.name = p; r.id = 1; return r; endfunction
  string s, l;
  rec_t v, q[$];
  holder_c h;
  int bad = 0;
  initial begin
    s = "";
    for (int i = 0; i < 200; i++) s = {s, $sformatf("%09d,", i)};
    q.push_back(v); q[0].name = s;
    if (q[0].name != s) bad++;
    h = new; h.set(s);
    if (h.one.name != s) bad++;
    v = make(s);
    if (v.name != s) bad++;
    v = h.get();
    if (v.name != s) bad++;
    q[0] = v;
    if (q[0].name != s) bad++;
    $display("LONG %0d %0d", s.len(), bad);
    bad = 0;
    for (int i = 0; i < 1500; i++) begin
      l = {s.substr(0, 129), $sformatf("%0d", i)};
      h.set(l);
      if (h.one.name != l) bad++;
      v = h.get();
      if (v.name != l) bad++;
      if (i < 20) begin h.grow(l); if (h.dyn[i].name != l) bad++; end
    end
    $display("HOT %0d", bad);
    $finish;
  end
endmodule
