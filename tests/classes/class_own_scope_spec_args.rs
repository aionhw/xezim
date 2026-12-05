//! IEEE 1800-2023 §8.25, §8.25.1, §6.20.2 (#1754): value specialization
//! arguments of a class-scoped type reference written inside a class method
//! (`box#(W)::item_t` in `box`, `box#(V * 2)::item_t` in `holder`) are
//! evaluated in the executing method's specialization rather than against the
//! target class's defaults.

#[test]
fn class_scoped_type_reads_the_executing_specialization() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let src = r#"
module top;
  localparam int PX = 5;
  function automatic int want(int w);
    return (w + 4) * 65536 + ((1 << w) - 1);
  endfunction

  class box #(int W = 8);
    typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
    function int own_local();
      box#(W)::item_t v; v.data = '1; v.tag = 0;
      return $bits(v) * 65536 + int'(v.data);
    endfunction
    function int own_named();
      box#(.W(W))::item_t v; v.data = '1; v.tag = 0;
      return $bits(v) * 65536 + int'(v.data);
    endfunction
    function int own_module_const();
      box#(PX)::item_t v; v.data = '1; v.tag = 0;
      return $bits(v) * 65536 + int'(v.data);
    endfunction
    function int own_literal();
      box#(3)::item_t v; v.data = '1; v.tag = 0;
      return $bits(v) * 65536 + int'(v.data);
    endfunction
    function int own_formal_in(box#(W)::item_t x);
      return $bits(x) * 65536 + int'(x.data);
    endfunction
    function int own_call_formal();
      box#(W)::item_t v; v.data = '1; v.tag = 0;
      return own_formal_in(v);
    endfunction
    function box#(W)::item_t own_ret();
      box#(W)::item_t r; r.data = '1; r.tag = 0;
      return r;
    endfunction
    function int own_use_ret();
      box#(W)::item_t r; r = own_ret();
      return $bits(r) * 65536 + int'(r.data);
    endfunction
    function int bare_local();
      item_t v; v.data = '1; v.tag = 0;
      return $bits(v) * 65536 + int'(v.data);
    endfunction
  endclass
  class sub #(int W = 8) extends box #(W);
    function int sub_base_scoped();
      box#(W)::item_t v; v.data = '1; v.tag = 0;
      return $bits(v) * 65536 + int'(v.data);
    endfunction
    function int sub_self_scoped();
      sub#(W)::item_t v; v.data = '1; v.tag = 0;
      return $bits(v) * 65536 + int'(v.data);
    endfunction
  endclass
  class holder #(int V = 3);
    function int via_v();
      box#(V * 2)::item_t v; v.data = '1; v.tag = 0;
      return $bits(v) * 65536 + int'(v.data);
    endfunction
    function int via_plus();
      box#(V + 1)::item_t v; v.data = '1; v.tag = 0;
      return $bits(v) * 65536 + int'(v.data);
    endfunction
    localparam int M = V * 3;
    function int via_body_const();
      box#(M)::item_t v; v.data = '1; v.tag = 0;
      return $bits(v) * 65536 + int'(v.data);
    endfunction
    function int via_named();
      box#(.W(V))::item_t v; v.data = '1; v.tag = 0;
      return $bits(v) * 65536 + int'(v.data);
    endfunction
    function int via_sub();
      sub#(V)::item_t v; v.data = '1; v.tag = 0;
      return $bits(v) * 65536 + int'(v.data);
    endfunction
  endclass

  int fails = 0;
  task automatic check(string what, int got, int expected);
    if (got === expected) $display("PASS %s", what);
    else begin
      fails++;
      $display("FAIL %s got=%0d expected=%0d", what, got, expected);
    end
  endtask

  initial begin
    box #(12) b = new; box #(5) c = new; box #(8) d = new; sub #(6) s = new;
    holder #(4) h = new;
    check("own W=12", b.own_local(), want(12));
    check("own W=5", c.own_local(), want(5));
    check("own W=8 (the default)", d.own_local(), want(8));
    check("named .W(W)", b.own_named(), want(12));
    check("module constant", b.own_module_const(), want(5));
    check("literal", b.own_literal(), want(3));
    check("own formal", b.own_call_formal(), want(12));
    check("own return", b.own_use_ret(), want(12));
    check("bare local", b.bare_local(), want(12));
    check("derived uses base scoped", s.sub_base_scoped(), want(6));
    check("derived uses self scoped", s.sub_self_scoped(), want(6));
    check("other class V*2", h.via_v(), want(8));
    check("other class V+1", h.via_plus(), want(5));
    check("other class body constant", h.via_body_const(), want(12));
    check("other class named", h.via_named(), want(4));
    check("other class sub#(V)", h.via_sub(), want(4));
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    let fails: Vec<&&str> = lines.iter().filter(|l| l.starts_with("FAIL")).collect();
    let passes = lines.iter().filter(|l| l.starts_with("PASS")).count();
    assert!(fails.is_empty(), "failures: {fails:?}\nall output: {lines:?}");
    assert_eq!(passes, 16, "expected 16 PASS lines, got {passes}: {lines:?}");
}
