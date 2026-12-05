// %p of a packed struct whose type depends on a class parameter, in the shapes
// #1764 left (IEEE 1800-2023 21.2.1.7, 8.25, 6.18, 26.3): a method call printed
// from outside the class, queues and arrays of such structs, a member select,
// an object built in a method of another specialization, and a package typedef
// of the same name as a block-local typedef. Values checked on the reference
// simulator, which prints the members in decimal; the text uses the 'h form.
package pk;
  typedef struct packed { logic [3:0] a; logic [1:0] b; } item_t;
endpackage

module top;
  class box #(int W = 4);
    typedef struct packed { logic [W-1:0] data; logic [1:0] tag; } item_t;
    typedef struct packed { item_t inner; logic z; } outer_t;
    item_t prop;
    box #(7) other;
    function item_t get();
      prop = '0; prop.data = '1;
      return prop;
    endfunction
    static function item_t sget();
      item_t r; r = '0; r.data = '1; r.tag = 2'b10; return r;
    endfunction
    static function string static_text(); return $sformatf("%p", sget()); endfunction
    function outer_t oget();
      outer_t o; o = '0; o.inner.data = '1; o.z = 1; return o;
    endfunction
    function string self_call(); return $sformatf("%p", get()); endfunction
    function string this_call(); return $sformatf("%p", this.get()); endfunction
    function string inner_select();
      outer_t v;
      v = '0; v.inner.data = '1; v.inner.tag = 2'b01;
      return $sformatf("%p", v.inner);
    endfunction
    function string nested_text();
      outer_t v;
      v = '0; v.inner.data = '1; v.inner.tag = 2'b01; v.z = 1;
      return $sformatf("%p", v);
    endfunction
    function string queue_text();
      item_t q[$]; item_t w;
      w = '0; w.data = '1;
      q.push_back(w); q.push_back('0);
      return $sformatf("%p", q);
    endfunction
    function string array_text();
      item_t a[2]; item_t w;
      w = '0; w.data = '1;
      a[0] = w; a[1] = '0;
      return $sformatf("%p", a);
    endfunction
    function string dyn_text();
      item_t d[]; item_t w;
      w = '0; w.data = '1;
      d = new[2]; d[0] = '0; d[1] = w;
      return $sformatf("%p", d);
    endfunction
    function string assoc_text();
      item_t m[int]; item_t w;
      w = '0; w.data = '1;
      m[3] = w;
      return $sformatf("%p", m);
    endfunction
    function string outer_queue_text();
      outer_t q[$]; outer_t o;
      o = '0; o.inner.data = '1; o.z = 1;
      q.push_back(o);
      return $sformatf("%p", q);
    endfunction
    function int bits_of_local();
      item_t w;
      return $bits(w);
    endfunction
    function string text();
      item_t w;
      w = '0; w.data = '1;
      return $sformatf("%p", w);
    endfunction
    function void make_other(); other = new; endfunction
    function string other_call(); return $sformatf("%p", other.get()); endfunction
  endclass

  class dbox #(int V = 3) extends box #(V * 2);
  endclass

  // Objects of box built in methods of another parameterized class.
  class holder #(int W = 4);
    box #(W + 1) inner_box;
    box #(9) fixed_box;
    box #(W * 3) made3;
    dbox #(W) made_derived;
    function void build();
      inner_box = new; fixed_box = new; made3 = new(); made_derived = new;
    endfunction
    function string call_text(); return $sformatf("%p", inner_box.get()); endfunction
  endclass

  // A block-local typedef of the same name as the package's.
  class shadow #(int W = 4);
    function string local_text();
      typedef struct packed { logic [W-1:0] data; logic [1:0] tag; } item_t;
      item_t w;
      w = '0; w.data = '1;
      return $sformatf("%p", w);
    endfunction
    function string package_text();
      pk::item_t w;
      w = '0; w.a = '1;
      return $sformatf("%p", w);
    endfunction
  endclass

  typedef box #(6) box6_t;

  function automatic string call_in_function(box #(5) b);
    return $sformatf("%p", b.get());
  endfunction

  // One reference simulator ends the text of a collection with a blank.
  function automatic string rtrim(string s);
    while (s.len() > 0 && s[s.len() - 1] == " ") s = s.substr(0, s.len() - 2);
    return s;
  endfunction

  int fails = 0;
  task automatic check_text(string name, string got, string expected);
    if (got == expected) $display("T|PASS|%s", name);
    else begin
      $display("T|FAIL|%s|got=%s|expected=%s", name, got, expected);
      fails++;
    end
  endtask

  box #(5) b5;
  box b4;
  dbox #(4) d4;
  holder #(2) h;
  shadow #(5) sh;
  pk::item_t mod_item;

  initial begin
    b5 = new; b4 = new; d4 = new; h = new; sh = new;
    h.build(); b5.make_other();
    check_text("call, handle",             $sformatf("%p", b5.get()), "'{data:'h1f, tag:'h0}");
    check_text("call, default spec",       $sformatf("%p", b4.get()), "'{data:'hf, tag:'h0}");
    check_text("call, static spec",        $sformatf("%p", box#(5)::sget()), "'{data:'h1f, tag:'h2}");
    check_text("call, static typedef",     $sformatf("%p", box6_t::sget()), "'{data:'h3f, tag:'h2}");
    check_text("call, chained handle",     $sformatf("%p", h.inner_box.get()), "'{data:'h7, tag:'h0}");
    check_text("call, nested struct",      $sformatf("%p", b5.oget()), "'{inner:'{data:'h1f, tag:'h0}, z:'h1}");
    check_text("call, derived spec",       $sformatf("%p", d4.get()), "'{data:'hff, tag:'h0}");
    check_text("call, module function",    call_in_function(b5), "'{data:'h1f, tag:'h0}");
    check_text("call, bare in method",     b5.self_call(), "'{data:'h1f, tag:'h0}");
    check_text("call, this in method",     b5.this_call(), "'{data:'h1f, tag:'h0}");
    check_text("call, static in static",   box#(5)::static_text(), "'{data:'h1f, tag:'h2}");
    check_text("call, other spec object",  b5.other_call(), "'{data:'h7f, tag:'h0}");
    check_text("call, holder method",      h.call_text(), "'{data:'h7, tag:'h0}");
    check_text("member select",            b5.inner_select(), "'{data:'h1f, tag:'h1}");
    check_text("member typed by a class typedef", b5.nested_text(), "'{inner:'{data:'h1f, tag:'h1}, z:'h1}");
    check_text("queue",                    rtrim(b5.queue_text()), "'{'{data:'h1f, tag:'h0}, '{data:'h0, tag:'h0}}");
    check_text("fixed array",              rtrim(b5.array_text()), "'{'{data:'h1f, tag:'h0}, '{data:'h0, tag:'h0}}");
    check_text("dynamic array",            rtrim(b5.dyn_text()), "'{'{data:'h0, tag:'h0}, '{data:'h1f, tag:'h0}}");
    check_text("associative array",        b5.assoc_text(), "'{3:'{data:'h1f, tag:'h0}}");
    check_text("queue of nested structs",  rtrim(b5.outer_queue_text()), "'{'{inner:'{data:'h1f, tag:'h0}, z:'h1}}");
    check_text("W + 1 in holder, $bits",   $sformatf("%0d", h.inner_box.bits_of_local()), "5");
    check_text("W + 1 in holder, %p",      h.inner_box.text(), "'{data:'h7, tag:'h0}");
    check_text("literal in holder, $bits", $sformatf("%0d", h.fixed_box.bits_of_local()), "11");
    check_text("literal in holder, %p",    h.fixed_box.text(), "'{data:'h1ff, tag:'h0}");
    check_text("W * 3 in holder, $bits",   $sformatf("%0d", h.made3.bits_of_local()), "8");
    check_text("derived in holder, $bits", $sformatf("%0d", h.made_derived.bits_of_local()), "6");
    check_text("derived in holder, %p",    $sformatf("%p", h.made_derived.get()), "'{data:'hf, tag:'h0}");
    check_text("other spec in box, $bits", $sformatf("%0d", b5.other.bits_of_local()), "9");
    check_text("other spec in box, %p",    b5.other.text(), "'{data:'h7f, tag:'h0}");
    check_text("package typedef before",   sh.package_text(), "'{a:'hf, b:'h0}");
    check_text("block-local typedef",      sh.local_text(), "'{data:'h1f, tag:'h0}");
    check_text("package typedef after",    sh.package_text(), "'{a:'hf, b:'h0}");
    mod_item = '0; mod_item.a = 4'h9;
    check_text("package typedef, module variable", $sformatf("%p", mod_item), "'{a:'h9, b:'h0}");
    $display("T|SUMMARY|%0d", fails);
    $finish;
  end
endmodule
