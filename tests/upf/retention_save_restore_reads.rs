//! IEEE 1801 §6.49 / §9.7: under a retention strategy with save and restore
//! controls, the retained state is the copy taken by the save event. The
//! register itself reads X from power-down until the restore event loads that
//! copy, and a write made after the save (while still powered) is not what
//! comes back.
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
    save = 1; @(posedge clk); #1 save = 0;
    d = 4'h6; we = 1; @(posedge clk); #1 we = 0;
    $display("BEFORE_OFF r=%b", u.u_ret.r);
    s = supply_off("/tb/u/VDD_SW"); #1;
    $display("OFF r=%b q=%b", u.u_ret.r, q);
    d = 4'h3; we = 1; repeat (2) @(posedge clk); #1 we = 0;
    s = supply_on("/tb/u/VDD_SW", 1.0); #1;
    $display("UP r=%b q=%b", u.u_ret.r, q);
    restore = 1; @(posedge clk); #1 restore = 0; #1;
    $display("RESTORED r=%b q=%b", u.u_ret.r, q);
    d = 4'h5; we = 1; @(posedge clk); #1 we = 0;
    $display("AFTER_WRITE r=%b", u.u_ret.r);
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

const CONTROL: &str = "set_retention_control ret0 -domain PD_SW -save_signal {save high} -restore_signal {restore high}\n";

fn run(tag: &str, intent: &str, source: &str) -> String {
    let dir =
        std::env::temp_dir().join(format!("xezim_upf_ret_reads_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("repro.sv"), source).unwrap();
    std::fs::write(dir.join("repro.upf"), intent).unwrap();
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
fn a_controlled_retained_register_reads_x_until_restore() {
    let text = run("ctl", &format!("{INTENT}{CONTROL}"), SOURCE);
    for want in [
        "BEFORE_OFF r=0110",
        "OFF r=xxxx q=xxxx",
        "UP r=xxxx q=xxxx",
        "RESTORED r=1010 q=1010",
        "AFTER_WRITE r=0101",
    ] {
        assert!(text.contains(want), "missing {want:?}:\n{text}");
    }
    assert!(
        !text.contains("save event with the domain powered"),
        "{text}"
    );
}

#[test]
fn a_save_that_ends_as_the_domain_powers_down_is_kept() {
    // The save pulse ends in the same time step as `supply_off`.
    let source = SOURCE.replace(
        "    $display(\"BEFORE_OFF r=%b\", u.u_ret.r);\n    s = supply_off(\"/tb/u/VDD_SW\"); #1;",
        "    $display(\"BEFORE_OFF r=%b\", u.u_ret.r);\n    save = 1; #1 save = 0; s = supply_off(\"/tb/u/VDD_SW\"); #1;",
    );
    assert_ne!(source, SOURCE);
    let text = run("edge", &format!("{INTENT}{CONTROL}"), &source);
    assert!(text.contains("RESTORED r=0110 q=0110"), "{text}");
    assert!(
        !text.contains("save event with the domain powered"),
        "{text}"
    );
}

#[test]
fn a_retained_register_without_controls_still_holds_its_value() {
    let text = run("plain", INTENT, SOURCE);
    for want in ["OFF r=0110", "UP r=0110", "AFTER_WRITE r=0101"] {
        assert!(text.contains(want), "missing {want:?}:\n{text}");
    }
}
