//! IEEE 1801 §6.49: a retention strategy with no save, restore or condition
//! control still keeps the value the register had at power-down. The register
//! reads X while its domain is off, a write that arrives then does not land,
//! and the kept value is back at power-up (aionhw/xezim-core#745). It used to read the
//! retained value while off.
use std::process::Command;

const SOURCE: &str = r#"`timescale 1ns/1ps
module ret_reg(input logic clk, input logic we, input logic [3:0] d, output logic [3:0] q);
  logic [3:0] r;
  always_ff @(posedge clk) if (we) r <= d;
  assign q = r;
endmodule
module dut(input logic clk, input logic we, input logic [3:0] d, output logic [3:0] q);
  ret_reg u_ret(.clk(clk), .we(we), .d(d), .q(q));
endmodule
module tb;
  import UPF::*;
  logic clk = 0, we = 0; logic [3:0] d = 0, q;
  dut u(.clk(clk), .we(we), .d(d), .q(q));
  always #5 clk = ~clk;
  initial begin
    int s;
    #1; s = supply_on("/tb/u/VDD", 1.0); s = supply_on("/tb/u/VSS", 0.0); s = supply_on("/tb/u/VDD_SW", 1.0);
    @(posedge clk); #1 d = 4'ha; we = 1; @(posedge clk); #1 we = 0;
    $display("A before off      : q=%b", q);
    s = supply_off("/tb/u/VDD_SW"); #1;
    $display("B just after off  : q=%b", q);
    #20;
    $display("C while off       : q=%b", q);
    d = 4'h3; we = 1; repeat (2) @(posedge clk); #1 we = 0;
    $display("D write while off : q=%b", q);
    s = supply_on("/tb/u/VDD_SW", 1.0); #1;
    $display("E after power-up  : q=%b", q);
    d = 4'h5; we = 1; @(posedge clk); #1 we = 0;
    $display("F write after on  : q=%b", q);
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
create_power_domain PD_SW -elements {u_ret}
create_supply_port VDD_SW -domain PD_SW -direction in
create_supply_net VDD_SW -domain PD_SW
connect_supply_net VDD_SW -ports {VDD_SW}
create_supply_net VSS -domain PD_SW -reuse
set_domain_supply_net PD_SW -primary_power_net VDD_SW -primary_ground_net VSS
set_retention ret0 -domain PD_SW -elements {u_ret} -retention_power_net VDD -retention_ground_net VSS
"#;

fn run() -> String {
    let dir = std::env::temp_dir().join(format!("xezim_upf_ret_kept_{}", std::process::id()));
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
fn uncontrolled_retention_reads_x_while_off_and_keeps_the_value() {
    let text = run();
    for expected in [
        "A before off      : q=1010",
        "B just after off  : q=xxxx",
        "C while off       : q=xxxx",
        "D write while off : q=xxxx",
        "E after power-up  : q=1010",
        "F write after on  : q=0101",
    ] {
        assert!(text.contains(expected), "missing `{expected}`:\n{text}");
    }
}
