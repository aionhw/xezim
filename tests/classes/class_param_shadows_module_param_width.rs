//! IEEE 1800-2017 §8.25, §6.20.2: inside a parameterized class, a packed
//! width written with the class's own value parameter (`logic [DATA_W-1:0]`)
//! takes each specialization's value, also when the module that uses the
//! class declares a parameter of the same name. The module's value was
//! taken instead, for properties and for method locals.

#[test]
fn class_parameter_wins_over_a_same_named_module_parameter() {
    let src = r#"
class C #(int DATA_W = 8);
  logic [DATA_W-1:0] p;
  function void show(string s);
    logic [DATA_W-1:0] x;
    $display("T|%s DATA_W=%0d local=%0d prop=%0d", s, DATA_W, $bits(x), $bits(p));
  endfunction
endclass
module top;
  parameter int DATA_W = 32;
  C #(4) a;
  C #(DATA_W+1) b;
  C c;
  initial begin
    a = new; b = new; c = new;
    a.show("a");
    b.show("b");
    c.show("c");
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate same-named parameters");
    let got: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(
        got,
        [
            "T|a DATA_W=4 local=4 prop=4",
            "T|b DATA_W=33 local=33 prop=33",
            "T|c DATA_W=8 local=8 prop=8",
        ]
    );
}
