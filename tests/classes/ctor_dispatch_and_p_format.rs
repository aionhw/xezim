//! §8.7 constructor-time method binding and §21.2.1.7 %p of a class
//! fixed-array property. §8.17 Note 2 and §8.20 govern virtual dispatch.

use xezim::simulate;

fn u(sim: &xezim::compiler::Simulator, n: &str) -> u64 {
    sim.get_signal(n)
        .or_else(|| sim.get_signal(&format!("tb.{}", n)))
        .unwrap_or_else(|| panic!("signal not found: {}", n))
        .to_u64()
        .unwrap_or_else(|| panic!("{} is x/z", n))
}

#[test]
fn base_ctor_dispatches_before_derived_initializers() {
    let src = r#"
class B;
  int r, base_result;
  virtual function int f(); return 1; endfunction
  function int g(); return 1; endfunction
  function new(); r = f(); base_result = g(); endfunction
endclass
class D extends B;
  int y = 5;
  function int g(); return 2; endfunction
  virtual function int f(); return y + 100; endfunction
endclass
module tb;
  int dr, bound, after_init;
  initial begin
    D d = new;
    dr = d.r;
    bound = d.base_result;
    after_init = d.f();
  end
endmodule
"#;
    let sim = simulate(src, 20).expect("simulate failed");
    assert_eq!(u(&sim, "dr"), 100, "D::f sees y before initialization");
    assert_eq!(u(&sim, "bound"), 1, "nonvirtual call binds B::g");
    assert_eq!(u(&sim, "after_init"), 105, "D::f sees initialized y");
}

#[test]
fn percent_p_class_fixed_array_property() {
    let src = r#"
class C;
  int arr[3];
endclass
module tb;
  initial begin
    C c = new;
    c.arr[1] = 9;
    $display("T|p=%p", c.arr);
  end
endmodule
"#;
    let sim = simulate(src, 20).expect("simulate failed");
    let line = sim
        .output
        .iter()
        .map(|o| o.message.clone())
        .find(|m| m.starts_with("T|p="))
        .expect("output line");
    assert_eq!(line, "T|p='{0, 9, 0}");
}
