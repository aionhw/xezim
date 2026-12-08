//! Batch 22 class & covergroup regression tests:
//! - #1856: compiled static method used as class-property declaration initializer
//! - #1859: `foreach` over a queue property of a local class-handle array inside a class method
//! - #1860: assignment pattern written to a queue property through an array element (`t[0].q = '{...}`)
//! - #1883: procedural write of covergroup instance options (`option.at_least`, `option.weight`) (§19.7)

use xezim::simulate;

fn sim_lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100_000).expect("simulate failed");
    sim.output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

#[test]
fn batch22_1856_compiled_static_method_property_decl_initializer() {
    let l = sim_lines(
        r#"
module t;
  class Base;
    function new(); endfunction
  endclass

  class Root extends Base;
    static local Root m_inst;
    extern function new();
    extern static function Root get();
  endclass
  function Root::new(); super.new(); endfunction
  function Root Root::get();
    if (m_inst == null) m_inst = new();
    return m_inst;
  endfunction

  class Holder extends Base;
    protected Root m_top = Root::get();
    function new(); super.new(); endfunction
    function bit valid();
      return (!$isunknown(m_top) && m_top !== null);
    endfunction
  endclass

  initial begin
    Holder hs[64];
    int fails = 0;
    for (int i = 0; i < 64; i++) begin
      hs[i] = new();
      if (!hs[i].valid()) fails++;
    end
    if (fails == 0) $display("PASS: all 64 handles valid");
    else            $display("FAIL: %0d/64 handles are X/null", fails);
  end
endmodule
"#,
    );
    assert_eq!(l, vec!["PASS: all 64 handles valid"]);
}

#[test]
fn batch22_1859_foreach_queue_prop_of_local_handle_array_in_method() {
    let l = sim_lines(
        r#"
class tk; string q[$]; endclass
class chk;
  function void run(tk a);
    tk t[1]; tk h; int n;
    t[0] = a; h = a;
    n = 0; foreach (t[0].q[i]) n++;
    $display("foreach (t[0].q[i]): %0d iterations, t[0].q.size()=%0d", n, t[0].q.size());
    n = 0; foreach (h.q[i]) n++;
    $display("foreach (h.q[i]):    %0d iterations", n);
  endfunction
endclass
module top;
  initial begin
    tk a = new; chk c = new; tk t[1]; int n;
    a.q.push_back("x"); a.q.push_back("y");
    c.run(a);
    t[0] = a; n = 0; foreach (t[0].q[i]) n++;
    $display("same loop in initial: %0d iterations", n);
  end
endmodule
"#,
    );
    assert_eq!(
        l,
        vec![
            "foreach (t[0].q[i]): 2 iterations, t[0].q.size()=2",
            "foreach (h.q[i]):    2 iterations",
            "same loop in initial: 2 iterations",
        ]
    );
}

#[test]
fn batch22_1860_assignment_pattern_to_queue_prop_through_array_elem() {
    let l = sim_lines(
        r#"
class tk; string q[$]; endclass
class worker;
  function void fill(tk a);
    tk t[1];
    t[0] = a;
    t[0].q = '{"m1", "m2", "m3"};
  endfunction
endclass
module top;
  initial begin
    tk t[1]; tk h; worker w = new;
    t[0] = new; h = new;
    h.q = '{"x", "y"};
    t[0].q = '{"x", "y"};
    $display("h.q=%0d %s,%s", h.q.size(), h.q[0], h.q[1]);
    $display("t[0].q=%0d %s,%s", t[0].q.size(), t[0].q[0], t[0].q[1]);
    w.fill(t[0]);
    $display("method=%0d %s", t[0].q.size(), t[0].q[2]);
    t[0].q = '{};
    $display("cleared=%0d", t[0].q.size());
  end
endmodule
"#,
    );
    assert_eq!(
        l,
        vec![
            "h.q=2 x,y",
            "t[0].q=2 x,y",
            "method=3 m3",
            "cleared=0",
        ]
    );
}

#[test]
fn batch22_1883_procedural_covergroup_instance_options() {
    let l = sim_lines(
        r#"
module tb;
  bit [1:0] v;
  covergroup cg;
    option.per_instance = 1;
    cp: coverpoint v { bins b0 = {0}; bins b1 = {1}; }
  endgroup
  covergroup cg_item;
    option.per_instance = 1;
    cp_ov: coverpoint v { option.at_least = 1; bins b0 = {0}; bins b1 = {1}; }
  endgroup
  cg d1 = new;
  cg p2 = new;
  cg_item ci = new;
  initial begin
    p2.option.at_least = 2;
    ci.option.at_least = 3; // item-level option.at_least = 1 still takes precedence
    v = 0;
    d1.sample();
    p2.sample();
    ci.sample();
    $display("s1 d1=%0.2f p2=%0.2f ci=%0.2f at_least=%0d",
             d1.get_inst_coverage(), p2.get_inst_coverage(), ci.get_inst_coverage(),
             p2.option.at_least);
    p2.sample();
    $display("s2 p2=%0.2f", p2.get_inst_coverage());
    // option.weight affects type coverage across instances (d1=50% weight=3, p2=50% -> change p2 to 100%)
    v = 1;
    p2.sample(); p2.sample();
    d1.option.weight = 1;
    p2.option.weight = 3;
    $display("type_cov=%0.2f", cg::get_coverage());
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        l,
        vec![
            "s1 d1=50.00 p2=0.00 ci=50.00 at_least=2",
            "s2 p2=50.00",
            "type_cov=87.50",
        ]
    );
}
