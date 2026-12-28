//! IEEE 1801 §6.49: a retained element keeps its value through the
//! power-down of its domain. Its logic is unpowered while the domain is off,
//! so a write that arrives then must not land. xezim exempted the retained
//! register from corruption but kept it writable: a write while off replaced
//! the retained value, and after power-up the register read `0011` instead
//! of the `1010` it held at power-down. Under save and restore controls the
//! retained state is the saved copy: the register reads X while off and the
//! restore brings back `1010`. Without controls the register reads X while off and takes the power-down value back at power-up (aionhw/xezim-core#745).
use std::process::Command;

const SOURCE: &str = r#"`timescale 1ns/1ps
module ret_reg(input logic clk, input logic we, input logic [3:0] d, output logic [3:0] q);
  logic [3:0] r;
  always_ff @(posedge clk) if (we) r <= d;
  assign q = r;
endmodule
module dut(input logic clk, input logic we, input logic save, input logic restore, input logic [3:0] d, output logic [3:0] q, output logic [3:0] p);
  ret_reg u_ret(.clk(clk), .we(we), .d(d), .q(q));
  ret_reg u_oth(.clk(clk), .we(we), .d(d), .q(p));
endmodule
module tb;
  import UPF::*;
  logic clk = 0, we = 0, save = 0, restore = 0; logic [3:0] d = 0, q, p;
  dut u(.clk(clk), .we(we), .save(save), .restore(restore), .d(d), .q(q), .p(p));
  always #5 clk = ~clk;
  initial begin
    int s;
    #1; s = supply_on("/tb/u/VDD", 1.0); s = supply_on("/tb/u/VSS", 0.0); s = supply_on("/tb/u/VDD_SW", 1.0);
    @(posedge clk); #1 d = 4'ha; we = 1; @(posedge clk); #1 we = 0;
    $display("BEFORE q=%b p=%b", q, p);
    save = 1; @(posedge clk); #1 save = 0;
    s = supply_off("/tb/u/VDD_SW"); #1;
    d = 4'h3; we = 1; repeat (2) @(posedge clk); #1 we = 0;
    $display("WHILE_OFF q=%b r=%b p=%b", q, u.u_ret.r, p);
    s = supply_on("/tb/u/VDD_SW", 1.0); #1;
    restore = 1; @(posedge clk); #1 restore = 0; #1;
    $display("AFTER q=%b", q);
    d = 4'h6; we = 1; @(posedge clk); #1 we = 0;
    $display("WRITTEN q=%b p=%b", q, p);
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
create_power_domain PD_SW -elements {u_ret u_oth}
create_supply_port VDD_SW -domain PD_SW -direction in
create_supply_net VDD_SW -domain PD_SW
connect_supply_net VDD_SW -ports {VDD_SW}
create_supply_net VSS -domain PD_SW -reuse
set_domain_supply_net PD_SW -primary_power_net VDD_SW -primary_ground_net VSS
set_retention ret0 -domain PD_SW -elements {u_ret} -retention_power_net VDD -retention_ground_net VSS
set_retention_control ret0 -domain PD_SW -save_signal {save high} -restore_signal {restore high}
"#;

fn run(source: &str) -> String {
    run_with(source, INTENT)
}

/// The same strategy without `set_retention_control`: the register reads X
/// while off and the power-down value comes back at power-up.
fn run_without_controls(source: &str) -> String {
    let intent: String = INTENT
        .lines()
        .filter(|line| !line.starts_with("set_retention_control"))
        .map(|line| format!("{line}\n"))
        .collect();
    assert_ne!(intent, INTENT);
    run_with(source, &intent)
}

fn run_with(source: &str, intent: &str) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_upf_ret_hold_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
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

/// The issue's case: the write while the domain is off does not land. Under
/// save and restore controls the register reads X while off and the restore
/// brings back `1010`; without them the register reads X while off and
/// `1010` returns at power-up.
#[test]
fn a_write_while_off_does_not_reach_the_retained_register() {
    let text = run(SOURCE);
    assert!(text.contains("BEFORE q=1010 p=1010"), "{text}");
    assert!(text.contains("WHILE_OFF q=xxxx r=xxxx"), "{text}");
    assert!(text.contains("AFTER q=1010"), "{text}");
    let text = run_without_controls(SOURCE);
    assert!(text.contains("WHILE_OFF q=xxxx r=xxxx"), "{text}");
    assert!(text.contains("AFTER q=1010"), "{text}");
}

/// Guard: the instance outside the retention strategy is still corrupted
/// while off, and after power-up both registers take writes again.
#[test]
fn unretained_logic_is_corrupted_and_writes_resume_after_power_up() {
    let text = run(SOURCE);
    assert!(text.contains(" p=xxxx\n"), "{text}");
    assert!(text.contains("WRITTEN q=0110 p=0110"), "{text}");
}

/// IEEE 1801 §6.53. A chain of wire aliases carries the retained value
/// without turning driven nets into additional storage.
#[test]
fn retention_follows_single_driver_aliases() {
    for connection in [
        "wire [3:0] a; assign a = r; assign q = a;",
        "wire [3:0] a = r; wire [3:0] b = a; assign q = b;",
    ] {
        let text = run_without_controls(&SOURCE.replace("assign q = r;", connection));
        assert!(text.contains("WHILE_OFF q=xxxx r=xxxx p=xxxx"), "{text}");
        assert!(text.contains("WRITTEN q=0110 p=0110"), "{text}");
    }
}

/// IEEE 1801 §6.53. A resolved net with multiple drivers is not an alias
/// of the retained register, even if one driver currently supplies Z.
#[test]
fn retention_stops_at_multiple_drivers() {
    let text = run_without_controls(&SOURCE.replace(
        "assign q = r;",
        "wire [3:0] a = r; assign a = 4'bz; assign q = a;",
    ));
    assert!(text.contains("BEFORE q=1010 p=1010"), "{text}");
    assert!(text.contains("WHILE_OFF q=xxxx r=xxxx p=xxxx"), "{text}");
}
