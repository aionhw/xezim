//! §8.11, §8.23, §26.3: in a method, `p.m()` on a class property `p` calls
//! through that handle even when a class of the same name exists elsewhere
//! in the design (`SB_T scoreboard;` beside a `scoreboard` class in another
//! package, as OpenTitan's `dv_base_env` has). A class scope is selected
//! with `::`, and a name in a method is found in the method's class before
//! any package scope. The call was dispatched as a static class-scope call
//! and stopped with "Illegal to access non-static method". Interpreted and
//! compiled method bodies, own and inherited properties, calls in
//! statements and expressions.

use xezim::simulate;

const SRC: &str = r#"
package sb_pkg;
  class scoreboard #(type T = int);
    int n;
    virtual function void add_item_port(string s); n++; endfunction
    function int get(); return n; endfunction
    task tick(); n += 10; endtask
  endclass
endpackage
package env_pkg;
  import sb_pkg::*;
  class base_env #(type SB_T = int);
    SB_T scoreboard;              // inherited property named like the class
  endclass
  class my_sb extends sb_pkg::scoreboard #(int); endclass
  class inh_env extends base_env #(my_sb);
    function int build();
      if (scoreboard == null) scoreboard = new();
      scoreboard.add_item_port("a");
      return scoreboard.get();
    endfunction
  endclass
  class own_env;
    scoreboard #(int) scoreboard; // own property, class name visible here
    task build();
      scoreboard = new();
      scoreboard.add_item_port("b");
      #1 scoreboard.tick();
      $display("OWN n=%0d get+1=%0d", scoreboard.n, scoreboard.get() + 1);
    endtask
  endclass
endpackage
module top;
  import env_pkg::*;
  initial begin
    inh_env e = new();
    own_env o = new();
    int r;
    for (int i = 0; i < 20; i++) r = e.build();
    $display("INH n=%0d", r);
    o.build();
  end
endmodule
"#;

#[test]
fn property_named_like_class_is_call_receiver() {
    let sim = simulate(SRC, 100).expect("simulate failed");
    let msgs: Vec<&str> = sim.output.iter().map(|l| l.message.as_str()).collect();
    assert!(msgs.contains(&"INH n=20"), "{msgs:?}");
    assert!(msgs.contains(&"OWN n=11 get+1=12"), "{msgs:?}");
}
