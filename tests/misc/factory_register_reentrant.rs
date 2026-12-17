//! IEEE 1800-2023 §8.10 and §7.8.1. A recursive call can pass the same object
//! handle to the same method. The associative array tracks the object, and
//! both invocations execute the declared body.
use xezim::simulate;

fn out_line(sim: &xezim::compiler::Simulator, tag: &str) -> String {
    sim.output
        .iter()
        .map(|o| o.message.clone())
        .find(|m| m.starts_with(tag))
        .unwrap_or_else(|| panic!("no {tag} line"))
}

#[test]
fn recursive_registration_executes_both_calls() {
    const SRC: &str = r#"
typedef class factory;
class wrapper;
  string name;
  bit entered;
  function new(string n); name = n; endfunction
  function string get_type_name();
    if (!entered) begin
      entered = 1;
      factory::get().register(this);
    end
    return name;
  endfunction
endclass
class factory;
  static factory m_inst;
  bit m_types[wrapper];
  int  reg_count;
  int  dbl_count;
  static function factory get();
    if (m_inst == null) m_inst = new();
    return m_inst;
  endfunction
  function void register(wrapper obj);
    string nm = obj.get_type_name();  // may re-enter register for `obj`
    if (m_types.exists(obj)) begin
      dbl_count = dbl_count + 1;      // double registration detected
    end else begin
      m_types[obj] = 1;
      reg_count = reg_count + 1;
    end
  endfunction
endclass
module top;
  initial begin
    wrapper w;
    w = new("trigger");
    factory::get().register(w);       // outer register; get_type_name re-enters
    $display("reg_count=%0d dbl_count=%0d", factory::get().reg_count, factory::get().dbl_count);
    if (factory::get().reg_count == 1 && factory::get().dbl_count == 1)
      $display("TAG_PASS");
    else
      $display("TAG_FAIL");
  end
endmodule
"#;
    let sim = simulate(SRC, 100).expect("simulate failed");
    assert_eq!(out_line(&sim, "reg_count="), "reg_count=1 dbl_count=1");
    assert_eq!(out_line(&sim, "TAG_"), "TAG_PASS");
}
