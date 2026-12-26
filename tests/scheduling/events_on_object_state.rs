//! IEEE 1800-2023 §9.4.2, §25.9: an event control on an expression waits on
//! the value of the expression, also when it reads properties of an object, a
//! virtual interface or a signal of an instance.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// An operator, a bit, a struct member and an element of class properties.
#[test]
fn class_properties() {
    let got = lines(
        r#"
module top;
  typedef struct {int f; int g;} s_t;
  class C; int p; int q[2]; bit [3:0] b; s_t s; static int st; endclass
  C c = new; int n[6] = '{default: 0};
  initial forever begin @(c.p + c.q[1]); n[0]++; end
  initial forever begin @(c.b[2]); n[1]++; end
  initial forever begin @(posedge c.b[0]); n[2]++; end
  initial forever begin @(c.s.f); n[3]++; end
  initial forever begin @(posedge (c.p > 3)); n[4]++; end
  initial forever begin @(C::st * 2); n[5]++; end
  initial begin
    #1 c.p = 1; #1 c.q[1] = 2; #1 c.b[2] = 1; #1 c.b[0] = 1; #1 c.b[0] = 0; #1 c.s.g = 1; #1 c.s.f = 1;
    #1 c.p = 5; #1 C::st = 3;
    #1 $display("T|%0d %0d %0d %0d %0d %0d", n[0], n[1], n[2], n[3], n[4], n[5]); $finish;
  end
endmodule
"#,
    );
    assert_eq!(got, ["3 1 1 1 1 1"]);
}

/// With and without parentheses, through a class property, an array and a
/// clock that moves alone.
#[test]
fn virtual_interface_expressions() {
    let got = lines(
        r#"
interface ifc; logic clk = 0, en = 0; endinterface
module top;
  ifc i0(); virtual ifc vif = i0; int n[5] = '{default: 0};
  class C; virtual ifc v; task run(); forever begin @(posedge (v.clk && v.en)); n[2]++; end endtask endclass
  C c = new;
  initial forever begin @(posedge (vif.clk && vif.en)); n[0]++; end
  initial forever begin @(negedge vif.clk & vif.en); n[1]++; end
  initial begin c.v = i0; c.run(); end
 
  initial forever begin @((vif.clk == 1) && vif.en); n[4]++; end
  initial begin
    #1 vif.clk = 1; #1 vif.en = 1; #1 vif.clk = 0; #1 vif.clk = 1; #1 vif.en = 0; #1 vif.clk = 0;
    #1 $display("T|%0d %0d %0d %0d %0d", n[0], n[1], n[2], n[3], n[4]); $finish;
  end
endmodule
"#,
    );
    assert_eq!(got, ["2 2 2 0 4"]);
}

/// An expression of signals of an instance, in a task and in a method.
#[test]
fn instance_signals_in_a_task() {
    let got = lines(
        r#"
module sub; logic clk = 0, en = 0; endmodule
module top;
  sub u(); logic e = 0; int n = 0, m = 0, k = 0;
  task t(); forever begin @(posedge (u.clk && u.en)); n++; end endtask
  task w(); forever begin @(posedge (u.clk & e)); m++; end endtask
  class C; task t(); forever begin @(posedge (u.clk && u.en)); k++; end endtask endclass
  C c = new;
  initial t();
  initial w();
  initial c.t();
  initial begin
    #1 u.clk = 1; #1 u.en = 1; e = 1; #1 u.clk = 0; #1 u.clk = 1;
    #1 $display("T|%0d %0d %0d", n, m, k); $finish;
  end
endmodule
"#,
    );
    assert_eq!(got, ["2 2 2"]);
}
