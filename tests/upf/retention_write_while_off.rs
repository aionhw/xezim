//! IEEE 1801 §6.49 (core#337): a write to a retained register while its power
//! domain is powered down must not overwrite the retained value; after power-up
//! the register holds its pre-power-down value and accepts subsequent writes.
use std::process::Command;

const SOURCE: &str = r#"`timescale 1ns/1ps
module ret_reg(input logic clk, input logic we, input logic [3:0] d, output logic [3:0] q);
  logic [3:0] r;
  always_ff @(posedge clk) if (we) r <= d;
  assign q = r;
endmodule
module dut(input logic clk, input logic we, input logic save, input logic restore, input logic [3:0] d, output logic [3:0] q);
  ret_reg u_ret(.clk(clk), .we(we), .d(d), .q(q));
endmodule
module tb;
  import UPF::*;
  logic clk = 0, we = 0, save = 0, restore = 0; logic [3:0] d = 0, q;
  dut u(.clk(clk), .we(we), .save(save), .restore(restore), .d(d), .q(q));
  always #5 clk = ~clk;
  initial begin
    int s;
    #1; s = supply_on("/tb/u/VDD", 1.0); s = supply_on("/tb/u/VSS", 0.0); s = supply_on("/tb/u/VDD_SW", 1.0);
    @(posedge clk); #1 d = 4'ha; we = 1; @(posedge clk); #1 we = 0;
    $display("BEFORE_OFF q=%b", q);
    save = 1; @(posedge clk); #1 save = 0;
    s = supply_off("/tb/u/VDD_SW"); #1;
    d = 4'h3; we = 1; repeat (2) @(posedge clk); #1 we = 0;
    s = supply_on("/tb/u/VDD_SW", 1.0); #1;
    restore = 1; @(posedge clk); #1 restore = 0; #1;
    $display("AFTER_UP q=%b", q);
    d = 4'h5; we = 1; @(posedge clk); #1 we = 0;
    $display("AFTER_WRITE q=%b", q);
    if (q === 4'h5) $display("WRITE_AFTER_UP PASS");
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
set_retention_control ret0 -domain PD_SW -save_signal {save high} -restore_signal {restore high}
"#;

#[test]
fn retained_register_ignores_writes_while_domain_is_off() {
    let dir = std::env::temp_dir().join(format!("xezim_upf_ret_off_{}", std::process::id()));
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
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(text.contains("BEFORE_OFF q=1010"), "{text}");
    assert!(text.contains("AFTER_UP q=1010"), "{text}");
    assert!(text.contains("AFTER_WRITE q=0101"), "{text}");
    assert!(text.contains("WRITE_AFTER_UP PASS"), "{text}");
}
