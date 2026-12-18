//! IEEE 1800-2023 §25.7, §25.7.3: a module connected to an interface defines
//! a task for it with a hierarchical name (`task port.name`). The interface
//! declares the task `extern`, or a modport exports it, and a call through
//! the interface runs the module's body in the module's own scope. The
//! `port.name` form was a parse error.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("R "))
        .collect()
}

#[test]
fn a_call_through_the_interface_runs_the_task_the_connected_module_defines() {
    let out = lines(
        r#"
interface ifc;
  int r;
  extern task t(input int a);
  modport mp(inout r, export task t(input int a));
endinterface
module m1(ifc.mp i);
  int calls;
  task i.t(input int a); i.r = i.r + a; calls++; endtask
endmodule
module top;
  ifc i1();
  ifc i2();
  m1 u1(i1);
  m1 u2(i2);
  initial begin
    i1.r = 0; i2.r = 100;
    i1.t(5); i1.t(2); i2.t(1);
    $display("R i1.r=%0d i2.r=%0d u1.calls=%0d u2.calls=%0d", i1.r, i2.r, u1.calls, u2.calls);
  end
endmodule
"#,
    );
    assert_eq!(out, ["R i1.r=7 i2.r=101 u1.calls=2 u2.calls=1"]);
}

#[test]
fn an_initiator_calls_the_tasks_a_target_exports_through_modports() {
    // The shape of the §25.7.3 example: the target module exports `Read` and
    // `Write` through a generic interface port, and the initiator imports
    // them through its modport.
    let out = lines(
        r#"
interface simple_bus;
  logic [7:0] data;
  modport target(ref data, export Read, Write);
  modport initiator(ref data,
                    import task Read(input logic [7:0] raddr),
                           task Write(input logic [7:0] waddr));
endinterface
module memMod(interface a);
  logic [7:0] mem [4];
  logic avail = 1;
  task a.Read(input logic [7:0] raddr); avail = 0; a.data = mem[raddr]; avail = 1; endtask
  task a.Write(input logic [7:0] waddr); mem[waddr] = a.data; endtask
endmodule
module cpuMod(interface b);
  initial begin
    b.data = 8'h5a; b.Write(2);
    b.data = 0;     b.Read(2);
    $display("R data=%h", b.data);
  end
endmodule
module top;
  simple_bus sb_intf();
  memMod mem(sb_intf.target);
  cpuMod cpu(sb_intf.initiator);
endmodule
"#,
    );
    assert_eq!(out, ["R data=5a"]);
}
