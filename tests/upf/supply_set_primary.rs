//! IEEE 1801 `create_supply_set` / `create_power_domain -supply {primary
//! <set>}`: a domain whose primary supply is a supply set is powered by the
//! set's power and ground nets. xezim reported "no primary supplies (always
//! on)" for such a domain, so `supply_off` on the set's power net corrupted
//! nothing.
use std::process::Command;

const SOURCE: &str = r#"`timescale 1ns/1ps
// Two instances, one always-on, one on a switched supply, with the power
// intent written only with supply sets (no set_domain_supply_net).
module blk(input logic clk, input logic [3:0] d, output logic [3:0] q);
  always @(posedge clk) q <= d;
endmodule
module top;
  import UPF::*;
  logic clk = 0; logic [3:0] d = 4'h5; logic [3:0] qa, qs; int s;
  blk u_aon(.clk(clk), .d(d), .q(qa));
  blk u_sw (.clk(clk), .d(d), .q(qs));
  always #5 clk = (clk === 1'b0);
  initial begin
    #1; s = supply_on("/top/VDD", 1.0); s = supply_on("/top/VSS", 0.0); s = supply_on("/top/VDD_SW", 1.0);
    #1; d = 4'h5; #12; s = supply_off("/top/VDD_SW"); #1;
    $display("qa=%b qs=%b", qa, qs);
    if (qs === 4'bxxxx && qa === 4'h5) $display("TEST PASS"); else $display("TEST FAIL: switched domain not corrupted (supply sets ignored)");
    $finish;
  end
endmodule
"#;

/// Power intent written only with supply sets (the issue's file).
const SETS: &str = r#"set_design_top top
create_supply_port VDD -direction in
create_supply_port VSS -direction in
create_supply_port VDD_SW -direction in
create_supply_net VDD
create_supply_net VSS
create_supply_net VDD_SW
connect_supply_net VDD -ports {VDD}
connect_supply_net VSS -ports {VSS}
connect_supply_net VDD_SW -ports {VDD_SW}
create_supply_set SS_AON -function {power VDD} -function {ground VSS}
create_supply_set SS_SW  -function {power VDD_SW} -function {ground VSS}
create_power_domain PD_AON -elements {.} -exclude_elements {u_sw} -supply {primary SS_AON}
create_power_domain PD_SW  -elements {u_sw} -supply {primary SS_SW}
"#;

/// The same intent with `set_domain_supply_net` instead of supply sets.
const NETS: &str = r#"set_design_top top
create_supply_port VDD -direction in
create_supply_port VSS -direction in
create_supply_port VDD_SW -direction in
create_supply_net VDD
create_supply_net VSS
create_supply_net VDD_SW
connect_supply_net VDD -ports {VDD}
connect_supply_net VSS -ports {VSS}
connect_supply_net VDD_SW -ports {VDD_SW}
create_power_domain PD_AON -elements {.} -exclude_elements {u_sw}
create_power_domain PD_SW  -elements {u_sw}
set_domain_supply_net PD_AON -primary_power_net VDD -primary_ground_net VSS
set_domain_supply_net PD_SW -primary_power_net VDD_SW -primary_ground_net VSS
"#;

fn run(tag: &str, intent: &str) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_upf_sset_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("repro.sv"), SOURCE).unwrap();
    std::fs::write(dir.join("repro.upf"), intent).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--simulate", "--no-cache", "-s", "top", "--upf", "repro.upf", "repro.sv"])
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

/// The issue's case: the switched domain is corrupted, the always-on one
/// keeps its value.
#[test]
fn a_domain_on_a_supply_set_powers_down() {
    let text = run("sets", SETS);
    assert!(text.contains("qa=0101 qs=xxxx"), "{text}");
    assert!(text.contains("TEST PASS"), "{text}");
    assert!(!text.contains("no primary supplies"), "{text}");
    assert!(text.contains("Power domain 'PD_SW' is powered down"), "{text}");
}

/// Guard: the same intent with supply nets behaves the same.
#[test]
fn the_same_intent_with_supply_nets_is_unchanged() {
    let text = run("nets", NETS);
    assert!(text.contains("qa=0101 qs=xxxx"), "{text}");
    assert!(text.contains("TEST PASS"), "{text}");
}
