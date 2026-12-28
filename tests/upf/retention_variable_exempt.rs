//! IEEE 1801 §6.49: `set_retention -elements {inst/var}` exempts that one
//! variable from corruption when its domain powers down; the rest of the
//! instance is still corrupted. xezim reported `retention exempt: u.u_ret.r`
//! and corrupted `r` anyway.
use std::process::Command;

const SOURCE: &str = r#"`timescale 1ns/1ps
module ret_reg(input logic clk, input logic we, input logic [3:0] d, output logic [3:0] q);
  logic [3:0] r; logic [7:0] w;
  always_ff @(posedge clk) begin if (we) r <= d; w <= 8'hff; end
  assign q = r;
endmodule
module dut(input logic clk, input logic we, input logic [3:0] d, output logic [3:0] q);
  ret_reg u_ret(.clk(clk), .we(we), .d(d), .q(q));
endmodule
module tb;
  import UPF::*;
  logic clk = 0, we = 0; logic [3:0] d = 0, q; int s;
  dut u(.clk(clk), .we(we), .d(d), .q(q));
  always #5 clk = ~clk;
  initial begin
    s = supply_on("/tb/u/VDD", 1.0); s = supply_on("/tb/u/VSS", 0.0); s = supply_on("/tb/u/VDD_SW", 1.0);
    @(posedge clk); #1 d = 4'ha; we = 1; @(posedge clk); #1 we = 0;
    if (u.u_ret.r !== 4'ha) $display("TEST FAIL pre r=%b", u.u_ret.r);
    s = supply_off("/tb/u/VDD_SW"); #1;
    $display("WHILE_OFF r=%b w=%b", u.u_ret.r, u.u_ret.w);
    if (u.u_ret.r === 4'bxxxx && u.u_ret.w === 8'bxxxxxxxx) $display("TEST PASS");
    else $display("TEST FAIL leaf exemption: expected r=xxxx w=xxxxxxxx");
    s = supply_on("/tb/u/VDD_SW", 1.0); #1;
    $display("AFTER_UP r=%b w=%b", u.u_ret.r, u.u_ret.w);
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
set_retention ret0 -domain PD_SW -elements {u_ret/r}
"#;

fn run(tag: &str, intent: &str) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_upf_ret_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("leaf.sv"), SOURCE).unwrap();
    std::fs::write(dir.join("leaf.upf"), intent).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--simulate", "-s", "tb", "--no-cache", "--upf", "leaf.upf", "--upf-top", "/tb/u", "leaf.sv"])
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

/// `r` reads X while off like its sibling `w`, but its power-down value is
/// back at power-up and `w`'s is not (aionhw/xezim-core#745).
#[test]
fn a_retained_variable_keeps_its_value_while_its_sibling_is_corrupted() {
    let text = run("var", INTENT);
    assert!(text.contains("WHILE_OFF r=xxxx w=xxxxxxxx"), "{text}");
    assert!(text.contains("AFTER_UP r=1010 w=xxxxxxxx"), "{text}");
    assert!(text.contains("TEST PASS"), "{text}");
}

/// Guard: with no retention strategy both variables are corrupted.
#[test]
fn without_retention_both_variables_are_corrupted() {
    let intent = INTENT.replace("set_retention ret0 -domain PD_SW -elements {u_ret/r}\n", "");
    assert_ne!(intent, INTENT);
    let text = run("none", &intent);
    assert!(text.contains("WHILE_OFF r=xxxx w=xxxxxxxx"), "{text}");
}
