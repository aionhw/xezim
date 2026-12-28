//! IEEE 1801-2024 §9.6.7: on the transition to NORMAL the combinational and
//! level-sensitive logic of the domain is re-evaluated and the edge-sensitive
//! logic is not (aionhw/xezim-core#760). A block whose inputs do not change at
//! power-up used to stay corrupt: `release` keeps the value of a variable
//! (IEEE 1800-2023 §10.6.2), and nothing woke the block.
use std::process::Command;

const SOURCE: &str = r#"`timescale 1ns/1ps
module blk(input logic clk);
  logic [3:0] a, b, c, f;
  always_comb a = 4'h5;
  always_latch if (clk) b = 4'h6;
  always @* c = 4'h7;
  always @(posedge clk) f <= 4'ha;
endmodule
module dut(input logic clk);
  blk u_blk(.clk(clk));
endmodule
module tb;
  import UPF::*;
  logic clk = 1;
  dut u(.clk(clk));
`define P(n) {"/tb/u/", n}
`define SHOW(t) $display("R:%-4s a=%b b=%b c=%b f=%b", t, u.u_blk.a, u.u_blk.b, u.u_blk.c, u.u_blk.f)
  initial begin
    int s;
    #1; s = supply_on(`P("VDD"), 1.0); s = supply_on(`P("VSS"), 0.0); s = supply_on(`P("VDD_SW"), 1.0);
    #1; `SHOW("on");
    s = supply_off(`P("VDD_SW")); #1; `SHOW("off");
    s = supply_on(`P("VDD_SW"), 1.0); #1; `SHOW("up");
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
create_supply_port VDD_SW -domain PD_SW -direction in
create_supply_net VDD_SW -domain PD_SW
connect_supply_net VDD_SW -ports {VDD_SW}
create_supply_net VSS -domain PD_SW -reuse
set_domain_supply_net PD_SW -primary_power_net VDD_SW -primary_ground_net VSS
"#;

fn run() -> String {
    let dir = std::env::temp_dir().join(format!("xezim_upf_reeval_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("repro.sv"), SOURCE).unwrap();
    std::fs::write(dir.join("repro.upf"), INTENT).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args([
            "--simulate", "-s", "tb", "--no-cache", "--upf", "repro.upf", "--upf-top", "/tb/u",
            "repro.sv",
        ])
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

#[test]
fn level_sensitive_blocks_with_constant_inputs_rerun_at_power_up() {
    let text = run();
    assert!(text.contains("R:off  a=xxxx b=xxxx c=xxxx f=xxxx"), "{text}");
    // `a` and `b` read nothing that changes at power-up; the flop is left alone.
    assert!(text.contains("R:up   a=0101 b=0110"), "{text}");
    assert!(text.contains("f=xxxx"), "the clocked block must not run:\n{text}");
}
