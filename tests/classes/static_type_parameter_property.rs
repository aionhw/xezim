//! IEEE 1800-2023 §8.9, §8.25: a static property whose type is a type
//! parameter is an object of the type that the named specialization binds.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// `new`, a member read, a member write and a method call, through
/// `C#(...)::` and a typedef.
#[test]
fn new_through_a_class_scope() {
    let got = lines(
        r#"
module top;
  class leaf; int d; leaf next; function new(int n); d = n; endfunction function int twice(); return d * 2; endfunction endclass
  class node #(type T = int); static T st; T one; endclass
  typedef node #(leaf) nl;
  node #(leaf) n = new;
  initial begin
    $display("T|%0d", node#(leaf)::st == null);
    node#(leaf)::st = new(6);
    $display("T|%0d %0d %0d", node#(leaf)::st.d, nl::st.d, n.st.d);
    nl::st = new(8); nl::st.next = new(9);
    $display("T|%0d %0d %0d", node#(leaf)::st.d, nl::st.next.d, nl::st.twice());
    nl::st.d = 3; $display("T|%0d", n.st.d);
  end
endmodule
"#,
    );
    assert_eq!(got, ["1", "6 6 6", "8 9 16", "3",]);
}
