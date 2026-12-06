// %p of packed-struct class properties whose type depends on a class
// parameter (IEEE 1800-2023 21.2.1.7, 8.25): queue, fixed, dynamic and
// associative array properties, their elements, a struct property with a
// member of another class typedef and its member select, printed in a method,
// from module scope, through a handle chain and from a method of another
// class.
module top;
  class box #(int W = 4);
    typedef struct packed { logic [W-1:0] data; logic [1:0] tag; } item_t;
    typedef struct packed { item_t inner; logic z; } outer_t;
    item_t pq[$]; item_t pa[2]; item_t pd[]; item_t pm[int]; outer_t po; outer_t poq[$];
    item_t px[2];
    function void fill();
      item_t v; outer_t o;
      v = '0; v.data = '1;
      pq.push_back(v); pa[0] = '0; pa[1] = v;
      pd = new[2]; pd[0] = '0; pd[1] = v; pm[7] = v;
      po = '0; po.inner.data = '1; po.inner.tag = 1; po.z = 1;
      o = po; poq.push_back(o);
    endfunction
    function string m_pq();    return $sformatf("%p", pq); endfunction
    function string m_pq0();   return $sformatf("%p", pq[0]); endfunction
    function string m_pa();    return $sformatf("%p", pa); endfunction
    function string m_pa1();   return $sformatf("%p", pa[1]); endfunction
    function string m_this();  return $sformatf("%p", this.pa[1]); endfunction
    function string m_pd();    return $sformatf("%p", pd); endfunction
    function string m_pm();    return $sformatf("%p", pm); endfunction
    function string m_po();    return $sformatf("%p", po); endfunction
    function string m_inner(); return $sformatf("%p", po.inner); endfunction
    function string m_poq();   return $sformatf("%p", poq); endfunction
    function string m_px();    return $sformatf("%p", px); endfunction
  endclass
  class holder;
    box #(5) b;
    function void build(); b = new; b.fill(); endfunction
    function string c_pq();    return $sformatf("%p", b.pq); endfunction
    function string c_pa1();   return $sformatf("%p", b.pa[1]); endfunction
    function string c_inner(); return $sformatf("%p", b.po.inner); endfunction
    function string c_pm();    return $sformatf("%p", b.pm); endfunction
  endclass

  // One reference simulator ends the text of a collection with a blank.
  function automatic string squeeze(string s);
    string r = "";
    for (int i = 0; i < s.len(); i++)
      if (!(s[i] == " " && (i + 1 == s.len() || s[i + 1] == "}"))) r = {r, s.substr(i, i)};
    return r;
  endfunction

  int fails = 0;
  task automatic check_text(string name, string got, string expected);
    got = squeeze(got);
    if (got == expected) $display("T|PASS|%s", name);
    else begin
      $display("T|FAIL|%s|got=%s|expected=%s", name, got, expected);
      fails++;
    end
  endtask

  box #(5) b;
  holder h;
  initial begin
    b = new; b.fill(); h = new; h.build();
    check_text("method, queue",              b.m_pq(),    "'{'{data:'h1f, tag:'h0}}");
    check_text("method, queue element",      b.m_pq0(),   "'{data:'h1f, tag:'h0}");
    check_text("method, fixed array",        b.m_pa(),    "'{'{data:'h0, tag:'h0}, '{data:'h1f, tag:'h0}}");
    check_text("method, fixed element",      b.m_pa1(),   "'{data:'h1f, tag:'h0}");
    check_text("method, this element",       b.m_this(),  "'{data:'h1f, tag:'h0}");
    check_text("method, dynamic array",      b.m_pd(),    "'{'{data:'h0, tag:'h0}, '{data:'h1f, tag:'h0}}");
    check_text("method, associative array",  b.m_pm(),    "'{7:'{data:'h1f, tag:'h0}}");
    check_text("method, nested struct",      b.m_po(),    "'{inner:'{data:'h1f, tag:'h1}, z:'h1}");
    check_text("method, member select",      b.m_inner(), "'{data:'h1f, tag:'h1}");
    check_text("method, queue of nested",    b.m_poq(),   "'{'{inner:'{data:'h1f, tag:'h1}, z:'h1}}");
    check_text("method, unwritten array",    b.m_px(),    "'{'{data:'hXX, tag:'hX}, '{data:'hXX, tag:'hX}}");
    check_text("module, queue",              $sformatf("%p", b.pq),       "'{'{data:'h1f, tag:'h0}}");
    check_text("module, queue element",      $sformatf("%p", b.pq[0]),    "'{data:'h1f, tag:'h0}");
    check_text("module, fixed array",        $sformatf("%p", b.pa),       "'{'{data:'h0, tag:'h0}, '{data:'h1f, tag:'h0}}");
    check_text("module, fixed element",      $sformatf("%p", b.pa[1]),    "'{data:'h1f, tag:'h0}");
    check_text("module, dynamic array",      $sformatf("%p", b.pd),       "'{'{data:'h0, tag:'h0}, '{data:'h1f, tag:'h0}}");
    check_text("module, dynamic element",    $sformatf("%p", b.pd[1]),    "'{data:'h1f, tag:'h0}");
    check_text("module, associative array",  $sformatf("%p", b.pm),       "'{7:'{data:'h1f, tag:'h0}}");
    check_text("module, associative element", $sformatf("%p", b.pm[7]),  "'{data:'h1f, tag:'h0}");
    check_text("module, nested struct",      $sformatf("%p", b.po),       "'{inner:'{data:'h1f, tag:'h1}, z:'h1}");
    check_text("module, member select",      $sformatf("%p", b.po.inner), "'{data:'h1f, tag:'h1}");
    check_text("module, queue of nested",    $sformatf("%p", b.poq),      "'{'{inner:'{data:'h1f, tag:'h1}, z:'h1}}");
    check_text("module, unwritten array",    $sformatf("%p", b.px),       "'{'{data:'hXX, tag:'hX}, '{data:'hXX, tag:'hX}}");
    check_text("chain, queue",               $sformatf("%p", h.b.pq),       "'{'{data:'h1f, tag:'h0}}");
    check_text("chain, fixed element",       $sformatf("%p", h.b.pa[1]),    "'{data:'h1f, tag:'h0}");
    check_text("chain, member select",       $sformatf("%p", h.b.po.inner), "'{data:'h1f, tag:'h1}");
    check_text("chain, nested struct",       $sformatf("%p", h.b.po),       "'{inner:'{data:'h1f, tag:'h1}, z:'h1}");
    check_text("chain, dynamic array",       $sformatf("%p", h.b.pd),       "'{'{data:'h0, tag:'h0}, '{data:'h1f, tag:'h0}}");
    check_text("other class, queue",         h.c_pq(),    "'{'{data:'h1f, tag:'h0}}");
    check_text("other class, fixed element", h.c_pa1(),   "'{data:'h1f, tag:'h0}");
    check_text("other class, member select", h.c_inner(), "'{data:'h1f, tag:'h1}");
    check_text("other class, associative",   h.c_pm(),    "'{7:'{data:'h1f, tag:'h0}}");
    $display("T|SUMMARY|%0d", fails);
    $finish;
  end
endmodule
