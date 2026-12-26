//! §8.25: a static property uses its declaring specialization (#2807).

#[test]
fn construct_through_specialization() {
    let src = r#"
module top;
  class leaf; int d; function new(int n); d = n; endfunction endclass
  class node #(type T = int); static T st; T one; endclass
  node #(leaf) n = new;
  initial begin
    node#(leaf)::st = new(6);
    if (node#(leaf)::st == null) $display("null"); else $display("%0d", node#(leaf)::st.d);
  end
endmodule
"#;
    let sim = xezim::simulate(src, 10000).unwrap();
    let messages: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(messages, ["6"]);
}

#[test]
fn typedef_and_explicit_scope_share_handle() {
    let src = r#"
module top;
  class leaf; int d; function new(int n); d=n; endfunction endclass
  class node #(type T = int); static T st; endclass
  typedef node#(leaf) alias_t;
  initial begin
    alias_t::st = new(6);
    $display("before %0d",alias_t::st.d);
    alias_t::st.d = 3;
    $display("after %0d %0d", alias_t::st.d, node#(leaf)::st.d);
  end
endmodule
"#;
    let sim = xezim::simulate(src, 10000).unwrap();
    let messages: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(messages, ["before 6", "after 3 3"]);
}
