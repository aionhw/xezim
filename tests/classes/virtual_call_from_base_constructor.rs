//! §8.7/§8.20: a virtual method called from a base constructor
//! dispatches to the derived override (its properties may not be
//! initialized yet); a non-virtual method binds to the base body.

use xezim::simulate;

#[test]
fn virtual_method_from_base_constructor_dispatches() {
    let src = r#"
class A;
  int base_f, base_g;
  function new(); this.f(); this.g(); endfunction
  virtual function void f(); base_f = 1; endfunction
  function void g(); base_g = 1; endfunction
endclass
class B extends A;
  int called_f, called_g;
  function void f(); called_f = 1; base_f = 2; endfunction
  function void g(); called_g = 1; endfunction
endclass
module t;
  initial begin
    B b = new;
    $display("base_f=%0d base_g=%0d called_g=%0d", b.base_f, b.base_g, b.called_g);
  end
endmodule
"#;
    let sim = simulate(src, 100_000).expect("simulate failed");
    let out = sim
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect::<Vec<_>>()
        .join("\n");
    // B.f ran during A.new (base_f=2, a base property, so it survives
    // B's property initialization); A.g ran for the non-virtual call.
    assert!(
        out.contains("base_f=2 base_g=1 called_g=0"),
        "virtual dispatch from base ctor: {out:?}"
    );
}
