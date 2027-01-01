//! §14.3/§23.6/§25.5.4: a clocking block reached hierarchically.
//! Its clocking event may name the clock by hierarchical reference
//! (`@(posedge top.clk)` in a nested program), and a property declared
//! in the block may be asserted through the block (`b1.sb.p1` through a
//! modport exposing it). The hierarchical clock name was looked up
//! verbatim in the flattened signal table, so `@(cb)` returned at
//! time 0; the property reference never resolved to the declaration
//! keyed under the block, so the assertion failed every cycle.
use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 1000)
        .expect("simulate")
        .output
        .iter()
        .map(|l| l.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect()
}

/// Nested program whose clocking block clocks on `top.clk`.
#[test]
fn nested_program_clocking_on_hierarchical_clock() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module top;
  logic clk = 0, d = 0;
  always #5 clk = ~clk;
  initial begin #4 d = 1; end
  program p;
    clocking cb @(posedge top.clk);
      input d;
    endclocking
    initial begin
      @(cb);
      $display("T|y=%0d t=%0d", cb.d, $time);
    end
  endprogram
endmodule
"#,
    );
    assert_eq!(out, ["T|y=1 t=5"], "{out:?}");
}

/// The module itself, and a submodule, clocking on `top.clk`.
#[test]
fn module_and_submodule_clocking_on_hierarchical_clock() {
    let out = lines(
        r#"
`timescale 1ns/1ns
module sub;
  clocking cb @(posedge top.clk);
    input top.d;
  endclocking
  initial begin
    @(cb);
    $display("T|sub d=%0d t=%0d", cb.d, $time);
  end
endmodule
module top;
  logic clk = 0, d = 0;
  always #5 clk = ~clk;
  initial begin #4 d = 1; end
  clocking cb @(posedge top.clk);
    input d;
  endclocking
  sub s();
  initial begin
    @(cb);
    $display("T|top d=%0d t=%0d", cb.d, $time);
    #15 $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["T|sub d=1 t=5", "T|top d=1 t=5"], "{out:?}");
}

/// A property declared in a clocking block, asserted through a modport
/// that exposes the block.
#[test]
fn clocking_block_property_through_modport() {
    let out = lines(
        r#"
`timescale 1ns/1ns
interface A_Bus(input logic clk);
  logic req, gnt;
  clocking sb @(posedge clk);
    default input #1step;
    input req;
    input gnt;
    property p1;
      req |-> ##[1:3] gnt;
    endproperty
  endclocking
  modport STB(clocking sb);
endinterface
program T(A_Bus.STB b1);
  int p = 0, f = 0;
  a1: assert property (b1.sb.p1) p++; else f++;
  initial begin
    #60;
    $display("T|p=%0d f=%0d", p, f);
    $finish;
  end
endprogram
module t;
  logic clk = 0;
  A_Bus bus(clk);
  T prog(bus);
  initial begin
    bus.req = 0;
    bus.gnt = 0;
    fork
      begin repeat (16) begin #5 clk = ~clk; end end
    join_none
    @(negedge clk); bus.req = 1;
    @(negedge clk); bus.req = 0; bus.gnt = 1;
    @(negedge clk); bus.gnt = 0;
  end
endmodule
"#,
    );
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].ends_with("f=0"), "{out:?}");
    assert!(!out[0].starts_with("T|p=0 "), "{out:?}");
}

/// The simple form: a clocking-block property that is just `req`,
/// asserted from a program through the modport and from a module
/// through the interface instance.
#[test]
fn clocking_block_property_simple_form() {
    let out = lines(
        r#"
`timescale 1ns/1ns
interface A_Bus(input logic clk);
  logic req, gnt;
  clocking sb @(posedge clk);
    input req;
    input gnt;
    property p1;
      req;
    endproperty
  endclocking
  modport STB(clocking sb);
endinterface
program T(A_Bus.STB b1);
  int p = 0, f = 0;
  a1: assert property (b1.sb.p1) p++; else f++;
  initial begin
    #35;
    $display("T|prog p=%0d f=%0d", p, f);
    $finish;
  end
endprogram
module t;
  logic clk = 0;
  A_Bus bus(clk);
  T prog(bus);
  int p = 0, f = 0;
  a2: assert property (bus.sb.p1) p++; else f++;
  initial begin
    bus.req = 1;
    bus.gnt = 0;
    forever #5 clk = ~clk;
  end
  initial begin
    #35;
    $display("T|mod p=%0d f=%0d", p, f);
  end
endmodule
"#,
    );
    assert_eq!(out, ["T|mod p=3 f=0", "T|prog p=4 f=0"], "{out:?}");
}
