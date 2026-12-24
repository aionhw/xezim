//! IEEE 1801 §6.14, §6.41: independent supply state and lane-specific isolation.

use std::{
    fs,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

fn run(tag: &str, sv: &str, upf: &str) -> String {
    run_top(tag, sv, upf, "top")
}

fn run_top(tag: &str, sv: &str, upf: &str, top: &str) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("xezim-{tag}-{}-{now}", std::process::id()));
    fs::create_dir(&dir).expect("create test directory");
    fs::write(dir.join("case.sv"), sv).expect("write SV");
    fs::write(dir.join("case.upf"), upf).expect("write UPF");
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--no-cache", "-s", top, "--upf", "case.upf", "case.sv"])
        .output()
        .expect("run simulator");
    fs::remove_dir_all(dir).expect("remove test directory");
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{text}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    text
}

#[test]
fn upf_power_domains_use_their_own_supply_handles() {
    let text = run(
        "upf_handle",
        r#"
module leaf;
  wire unused;
endmodule
module top;
  leaf a();
  leaf b();
  initial begin
    UPF::supply_on("VA", 1.0);
    UPF::supply_off("VB");
    #2 $display("T|a=%s b=%s", UPF::get_power_state("PDA"), UPF::get_power_state("PDB"));
    UPF::supply_off("VA");
    UPF::supply_on("VB", 1.0);
    #2 $display("T|a=%s b=%s", UPF::get_power_state("PDA"), UPF::get_power_state("PDB"));
    $finish;
  end
endmodule
"#,
        r#"
set_design_top top
create_power_domain PDA -elements {a}
create_power_domain PDB -elements {b}
create_supply_net VA
create_supply_net VB
create_supply_set SSA -function {power VA}
create_supply_set SSB -function {power VB}
associate_supply_set SSA -handle {PDA.primary}
associate_supply_set SSB -handle {PDB.primary}
add_power_state PDA.primary -state {ACTIVE -supply_expr {power == FULL_ON}} -state {INACTIVE -supply_expr {power == OFF}}
add_power_state PDB.primary -state {ACTIVE -supply_expr {power == FULL_ON}} -state {INACTIVE -supply_expr {power == OFF}}
add_power_state PDA -state {ON -logic_expr {PDA.primary == ACTIVE}} -state {OFF -logic_expr {PDA.primary == INACTIVE}}
add_power_state PDB -state {ON -logic_expr {PDB.primary == ACTIVE}} -state {OFF -logic_expr {PDB.primary == INACTIVE}}
"#,
    );
    for line in ["T|a=ON b=OFF", "T|a=OFF b=ON"] {
        assert!(text.contains(line), "{line} missing:\n{text}");
    }
}

#[test]
fn upf_pst_tracks_voltage_and_partial_changes() {
    let text = run(
        "upf_pst_voltage",
        r#"
module top;
  initial begin
    UPF::supply_on("VDD", 0.8);
    #2 $display("T|voltage=0.8 state=%s", UPF::get_pst_state("PST"));
    UPF::supply_on("VDD", 1.2);
    #2 $display("T|voltage=1.2 state=%s", UPF::get_pst_state("PST"));
    UPF::supply_partial_on("VDD", 1.2);
    #2 $display("T|partial state=%s", UPF::get_pst_state("PST"));
    $finish;
  end
endmodule
"#,
        r#"
set_design_top top
create_supply_net VDD
create_supply_port VDD
add_port_state VDD -state {LowVolt 0.8} -state {HighVolt 1.2}
create_pst PST -supplies {VDD}
add_pst_state LOW -pst PST -state {LowVolt}
add_pst_state HIGH -pst PST -state {HighVolt}
"#,
    );
    for line in [
        "T|voltage=0.8 state=LOW",
        "T|voltage=1.2 state=HIGH",
        "T|partial state=UNDETERMINED",
        "PST 'PST' state 'HIGH'",
        "PST 'PST' state UNDETERMINED",
    ] {
        assert!(text.contains(line), "{line} missing:\n{text}");
    }
}

#[test]
fn no_isolation_veto_only_applies_to_the_selected_lane() {
    let text = run(
        "upf_veto",
        r#"
module leaf (input logic iso, output wire [7:0] data[0:1]);
  assign data[0] = 8'h11;
  assign data[1] = 8'h22;
endmodule
module top;
  logic iso = 0;
  wire [7:0] data[0:1];
  leaf dut(iso, data);
  initial begin
    #1 iso = 1;
    #1 $display("T|lane0=%h lane1=%h", data[0], data[1]);
    $finish;
  end
endmodule
"#,
        r#"
set_design_top top
create_power_domain PD -elements {dut}
set_isolation on_all -domain PD -applies_to outputs -clamp_value 0 -isolation_signal iso
set_isolation veto_lane -domain PD -elements {dut/data[0]} -no_isolation
"#,
    );
    assert!(text.contains("T|lane0=11 lane1=00"), "{text}");
}

/// IEEE 1801 Annex A.12. Exercise generated property reads and iteration
/// through the simulator, with a root different from the default example.
#[test]
fn upf_information_queries_follow_the_elaborated_root() {
    let text = run_top(
        "upf_info",
        r#"
module leaf; wire unused; endmodule
module bench;
  leaf a();
  longint obj, it, other, first, second, last, again;
  initial begin
    UPF::supply_on("VA", 1.0);
    #2 obj = 1000; // First domain in the generated information model.
    $display("T|path=%s", UPF::upf_query_object_pathname(obj));
    $display("T|state=%s", UPF::upf_get_value_str(
        UPF::upf_query_object_properties(obj, UPF::UPF_CURRENT_VALUE)));
    it = UPF::upf_query_object_properties(obj, UPF::UPF_POWER_STATES);
    first = UPF::upf_iter_get_next(it);
    other = UPF::upf_query_object_properties(obj, UPF::UPF_POWER_STATES);
    second = UPF::upf_iter_get_next(it);
    last = UPF::upf_iter_get_next(it);
    again = UPF::upf_iter_get_next(other);
    $display("T|independent=%b", other != it && again == first);
    $display("T|iterator=%b", first != 0 && second != 0 && first != second && last == 0);
    $finish;
  end
endmodule
"#,
        r#"
set_design_top bench
upf_version 4.0
create_power_domain PDA -elements {a}
create_supply_net VA
create_supply_set SSA -function {power VA}
associate_supply_set SSA -handle {PDA.primary}
add_power_state PDA.primary -state {ACTIVE -supply_expr {power == FULL_ON}} -state {INACTIVE -supply_expr {power == OFF}}
add_power_state PDA -state {ON -logic_expr {PDA.primary == ACTIVE}} -state {OFF -logic_expr {PDA.primary == INACTIVE}}
"#,
        "bench",
    );
    for line in ["T|path=/bench/PDA", "T|state=ON", "T|iterator=1", "T|independent=1"] {
        assert!(text.contains(line), "{line} missing in {text}");
    }
}
