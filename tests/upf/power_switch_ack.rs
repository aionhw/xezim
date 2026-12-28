//! IEEE 1801 §6.22: `create_power_switch -ack_port {port net function}` drives
//! the acknowledge net with the function of the control ports (aionhw/xezim-core#747). The
//! net stayed X because the option was parsed and never read. Before the
//! first control change the net is still X (one reference shows 0, the other X),
//! so that sample is not asserted.
use std::process::Command;

const SOURCE: &str = r#"`timescale 1ns/1ps
module blk(input logic clk, input logic [3:0] d, output logic [3:0] q);
  logic [3:0] r; always_ff @(posedge clk) r <= d; assign q = r;
endmodule
module dut(input logic clk, input logic [3:0] d, input logic ctl, output logic ack, output logic [3:0] q);
  blk u_blk(.*);
endmodule
module tb;
  import UPF::*;
  logic clk = 0, ctl = 0; logic [3:0] d = 0, q; logic ack;
  dut u(.*);
  always #5 clk = ~clk;
`define P(n) {"/tb/u/", n}
`define SHOW(t) $display("R:%-10s ctl=%b ack=%b q=%b", t, ctl, ack, q)
  initial begin
    int s;
    #1; s = supply_on(`P("VDD"), 1.0); s = supply_on(`P("VSS"), 0.0);
    `SHOW("init");
    ctl = 1; #1; `SHOW("ctl=1");
    d = 4'ha; @(posedge clk); #1; `SHOW("write a");
    ctl = 0; #1; `SHOW("ctl=0");
    d = 4'h3; @(posedge clk); #1; `SHOW("off+clk");
    ctl = 1; #1; `SHOW("ctl=1 again");
    @(posedge clk); #1; `SHOW("clk");
    $finish;
  end
endmodule
"#;

const INTENT: &str = r#"set_design_top dut
create_power_domain PD_TOP -elements {.}
create_supply_port VDD -domain PD_TOP -direction in
create_supply_net VDD -domain PD_TOP
connect_supply_net VDD -ports {VDD}
create_supply_port VSS -domain PD_TOP -direction in
create_supply_net VSS -domain PD_TOP
connect_supply_net VSS -ports {VSS}
set_domain_supply_net PD_TOP -primary_power_net VDD -primary_ground_net VSS
create_power_domain PD_SW -elements {u_blk}
create_supply_net VDD_SW -domain PD_SW
create_supply_net VSS -domain PD_SW -reuse
set_domain_supply_net PD_SW -primary_power_net VDD_SW -primary_ground_net VSS
create_power_switch sw -domain PD_SW -input_supply_port {vin VDD} -output_supply_port {vout VDD_SW} -control_port {c ctl} -on_state {on vin {c}} -off_state {off {!c}} -supply_set PD_TOP.primary -ack_port {a ack {c}}
"#;

fn run() -> String {
    let dir = std::env::temp_dir().join(format!("xezim_upf_ack_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("repro.sv"), SOURCE).unwrap();
    std::fs::write(dir.join("repro.upf"), INTENT).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args([
            "--simulate",
            "-s",
            "tb",
            "--no-cache",
            "--upf",
            "repro.upf",
            "--upf-top",
            "/tb/u",
            "repro.sv",
        ])
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

#[test]
fn the_acknowledge_net_follows_the_control_port() {
    let text = run();
    for expected in [
        "R:ctl=1      ctl=1 ack=1",
        "R:write a    ctl=1 ack=1 q=1010",
        "R:ctl=0      ctl=0 ack=0",
        "R:off+clk    ctl=0 ack=0",
        "R:ctl=1 again ctl=1 ack=1",
    ] {
        assert!(text.contains(expected), "missing `{expected}`:\n{text}");
    }
}
