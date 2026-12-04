//! IEEE 1800-2023 §21.2.1.7, §8.25, §6.18: `%p` of a packed struct local,
//! formal, or class property whose members are sized by a class value
//! parameter or constant prints its assignment-pattern members under the
//! specialization's bound values (#1764).

#[test]
fn class_param_sized_packed_struct_percent_p() {
    let src = r#"module top;
  class box #(int W = 4);
    typedef struct packed { logic [W-1:0] data; logic [1:0] tag; } item_t;
    typedef struct packed { logic [3:0] a; logic [1:0] b; } fixed_t;
    item_t prop;
    function string flat();
      item_t w; w = '0; w.data = '1;
      return $sformatf("%p", w);
    endfunction
    function string flat_zero_p();
      item_t w; w = '0; w.data = '1;
      return $sformatf("%0p", w);
    endfunction
    function string show(item_t x); return $sformatf("%p", x); endfunction
    function string via_formal();
      item_t w; w = '0; w.tag = 2'b10; w.data = '1;
      return show(w);
    endfunction
    function string fixed();
      fixed_t f; f = '0; f.a = '1;
      return $sformatf("%p", f);
    endfunction
    function string anon();
      struct packed { logic [W-1:0] data; logic [1:0] tag; } w;
      w = '0; w.data = '1;
      return $sformatf("%p", w);
    endfunction
    function string anon_nested();
      struct packed { struct packed { logic [W-1:0] data; logic [1:0] tag; } inner; logic z; } v;
      v = '0; v.inner.data = '1; v.inner.tag = 2'b01; v.z = 1;
      return $sformatf("%p", v);
    endfunction
    function string block_typedef();
      typedef struct packed { logic [W-1:0] data; logic [1:0] tag; } local_t;
      local_t w; w = '0; w.data = '1;
      return $sformatf("%p", w);
    endfunction
    function string property_text();
      prop = '0; prop.data = '1;
      return $sformatf("%p", prop);
    endfunction
  endclass
  class cb #(int W = 4);
    typedef struct packed { logic [2:0] y; logic [W-1:0] x; } item_t;
    function string text();
      item_t w; w = '0; w.x = '1; w.y = 3'b101;
      return $sformatf("%p", w);
    endfunction
  endclass
  class base #(int W = 4);
    typedef struct packed { logic [W-1:0] data; logic [1:0] tag; } item_t;
  endclass
  class der extends base #(6);
    function string text();
      item_t w; w = '0; w.data = '1;
      return $sformatf("%p", w);
    endfunction
  endclass
  class der2 #(int V = 2) extends base #(V);
    function string text();
      item_t w; w = '0; w.data = '1;
      return $sformatf("%p", w);
    endfunction
  endclass
  class kc;
    localparam int N = 5;
    typedef struct packed { logic [N-1:0] data; logic [1:0] tag; } item_t;
    function string text();
      item_t w; w = '0; w.data = '1;
      return $sformatf("%p", w);
    endfunction
  endclass

  int fails = 0;
  task automatic check_text(string name, string got, string expected);
    if (got != expected) begin
      $display("FAIL %s got=%s expected=%s", name, got, expected);
      fails++;
    end
  endtask

  initial begin
    box #(5) b5 = new; box #(4) b4 = new; cb #(3) c3 = new; der d6 = new; der2 #(7) d7 = new; kc k = new;
    check_text("W=5 flat",              b5.flat(),          "'{data:'h1f, tag:'h0}");
    check_text("W=4 (the default) flat", b4.flat(),         "'{data:'hf, tag:'h0}");
    check_text("%0p",                   b5.flat_zero_p(),   "'{data:'h1f, tag:'h0}");
    check_text("formal",                b5.via_formal(),    "'{data:'h1f, tag:'h2}");
    check_text("fixed-width struct",    b5.fixed(),         "'{a:'hf, b:'h0}");
    check_text("anonymous struct",      b5.anon(),          "'{data:'h1f, tag:'h0}");
    check_text("anonymous nested",      b5.anon_nested(),   "'{inner:'{data:'h1f, tag:'h1}, z:'h1}");
    check_text("block-local typedef",   b5.block_typedef(), "'{data:'h1f, tag:'h0}");
    check_text("class property",        b5.property_text(), "'{data:'h1f, tag:'h0}");
    check_text("property via handle",   $sformatf("%p", b5.prop), "'{data:'h1f, tag:'h0}");
    check_text("same name in a second class", c3.text(),    "'{y:'h5, x:'h7}");
    check_text("derived, base W bound", d6.text(),          "'{data:'h3f, tag:'h0}");
    check_text("derived, own parameter", d7.text(),         "'{data:'h7f, tag:'h0}");
    check_text("class constant, no parameter", k.text(),    "'{data:'h1f, tag:'h0}");
    $display("FAILS=%0d", fails);
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 1000).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(lines, ["FAILS=0"]);
}
