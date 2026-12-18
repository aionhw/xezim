//! IEEE 1800-2017 §23.8, §8.3: a hierarchical task call written in a
//! method of a class declared inside a module (`b.get(x)` in a class of
//! `wrap`) names the task under the instance that holds the class, even
//! when the method runs from a process outside that instance. Started from
//! `top` through a package handle, the call returned at once without
//! running the task.

use xezim::simulate;

#[test]
fn module_class_method_calls_the_task_of_its_own_instance() {
    let src = r#"
package p;
  virtual class base_c;
    pure virtual task run();
  endclass
  base_c h;
endpackage
module bfm_m;
  task get(output int x);
    #10 x = 42;
  endtask
  function int peek(); return 7; endfunction
endmodule
module wrap;
  bfm_m b();
  class mon_c extends p::base_c;
    virtual task run();
      int x = -1;
      b.get(x);
      $display("T|t=%0t x=%0d peek=%0d", $time, x, b.peek());
    endtask
  endclass
  initial begin
    mon_c m;
    m = new();
    p::h = m;
  end
endmodule
module top;
  wrap w();
  initial #1 p::h.run();
endmodule
"#;
    let sim = simulate(src, 100).expect("simulate");
    let lines: Vec<&str> = sim
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|"))
        .collect();
    assert_eq!(lines, ["t=11 x=42 peek=7"]);
}
