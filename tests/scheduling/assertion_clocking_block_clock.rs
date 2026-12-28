//! IEEE 1800 §14.10, §16.5: a concurrent assertion can name a clocking block
//! directly (`@(cb)`, `@(iface.cb)`). The block's declared clock and edge must
//! drive the assertion site instead of resolving the block name as a signal.

use xezim::simulate;

fn output(src: &str) -> Vec<String> {
    simulate(src, 110)
        .expect("simulation failed")
        .output
        .iter()
        .map(|line| line.message.trim().to_string())
        .collect()
}

#[test]
fn assertion_clocked_by_module_and_interface_clocking_blocks_runs() {
    let out = output(
        r#"
interface bus_if(input logic clk);
  logic bad = 1;
  clocking icb @(posedge clk); endclocking
endinterface

module t;
  logic clk = 0, bad = 1;
  int n_ref, n_cb, n_asm, n_imp, n_if;
  bus_if i(clk);

  clocking cb @(posedge clk); endclocking
  initial repeat (20) #5 clk = ~clk;

  assert property (@(posedge clk) !bad) else n_ref++;
  assert property (@(cb) !bad) else n_cb++;
  assume property (@(cb) !bad) else n_asm++;
  assert property (@(cb) bad |=> !bad) else n_imp++;
  assert property (@(i.icb) !i.bad) else n_if++;

  initial #101 $display("%0d %0d %0d %0d %0d", n_ref, n_cb, n_asm, n_imp, n_if);
endmodule
"#,
    );

    let result = out
        .iter()
        .find(|line| line.starts_with("10 "))
        .expect("assertion count line was not displayed");
    assert_eq!(result, "10 10 10 9 10");
}

#[test]
fn assertion_in_an_interface_and_on_an_interface_port_runs() {
    let out = output(
        r#"
interface bus_if(input logic clk);
  logic bad = 1;
  int n_local;
  clocking icb @(posedge clk); endclocking
  assert property (@(icb) !bad) else n_local++;
endinterface

module child(bus_if p);
  int n_port;
  assert property (@(p.icb) !p.bad) else n_port++;
  initial #101 $display("P port=%0d local=%0d", n_port, p.n_local);
endmodule

module t;
  logic clk = 0;
  bus_if i(clk);
  child c(i);
  initial repeat (20) #5 clk = ~clk;
endmodule
"#,
    );
    assert_eq!(out, ["P port=10 local=10"]);
}

#[test]
fn sequence_clocked_by_block_is_used_by_name() {
    let out = output(
        r#"
module t;
  bit clk = 0, a = 0, b = 0;
  int failures;
  always #5 clk = ~clk;
  clocking cb @(posedge clk); endclocking
  sequence s; @(cb) a ##1 b; endsequence
  initial begin #8 a = 1; #4 a = 0; b = 1; #10 b = 0; end
  assert property (s) else failures++;
  initial #30 $display("R failures=%0d", failures);
endmodule
"#,
    );
    assert_eq!(out, ["R failures=3"]);
}
