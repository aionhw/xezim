//! IEEE 1801 §9.7: a save event that arrives while the domain is powered off
//! captures the corrupted state, so the saved copy is destroyed and a later
//! restore gives X (aionhw/xezim-core#746). xezim ignored that save and restored the older
//! copy. Without the save while off, the earlier copy comes back.
use std::process::Command;

const SOURCE: &str = r#"`timescale 1ns/1ps
module blk(input logic clk, input logic we, input logic [3:0] d, output logic [3:0] q, output logic [3:0] n);
  logic [3:0] r, m; always @(posedge clk) if (we) begin r <= d; m <= d; end
  assign q = r; assign n = m;
endmodule
module dut(input logic clk, input logic we, input logic [3:0] d, input logic save, input logic restore, output logic [3:0] q, output logic [3:0] n);
  blk u_blk(.clk(clk), .we(we), .d(d), .q(q), .n(n));
endmodule
module tb;
  import UPF::*;
  logic clk = 0, we = 0, save = 0, restore = 0; logic [3:0] d = 0, q, n;
  dut u(.*);
  always #5 clk = ~clk;
`define P(n) {"/tb/u/", n}
`define SHOW(t) $display("R:%-14s q=%b n=%b", t, q, n)
  task wr(input [3:0] v); begin d = v; we = 1; @(posedge clk); #1 we = 0; end endtask
  task pulse_save; begin save = 1; #2 save = 0; #1; end endtask
  task pulse_restore; begin restore = 1; #2 restore = 0; #1; end endtask
  initial begin
    int s;
    #1; s = supply_on(`P("VDD"), 1.0); s = supply_on(`P("VSS"), 0.0); s = supply_on(`P("VDD_SW"), 1.0);
    wr(4'h1); `SHOW("wr 1");
    pulse_restore; `SHOW("restore no save");
    pulse_save; `SHOW("save 1");
    wr(4'h2); `SHOW("wr 2");
    pulse_restore; `SHOW("restore on");
    wr(4'h3); pulse_save; wr(4'h4); `SHOW("save 3 wr 4");
    s = supply_off(`P("VDD_SW")); #1; `SHOW("off");
    pulse_save; `SHOW("save while off");
    s = supply_on(`P("VDD_SW"), 1.0); #1; `SHOW("up");
    pulse_restore; `SHOW("restore");
    wr(4'h6); `SHOW("wr 6");
    s = supply_off(`P("VDD_SW")); #1; s = supply_on(`P("VDD_SW"), 1.0); #1; `SHOW("cycle no save");
    pulse_restore; `SHOW("restore again");
    $finish;
  end
endmodule
"#;

const SOURCE_WITHOUT_SAVE_WHILE_OFF: &str = r#"`timescale 1ns/1ps
module blk(input logic clk, input logic we, input logic [3:0] d, output logic [3:0] q, output logic [3:0] n);
  logic [3:0] r, m; always @(posedge clk) if (we) begin r <= d; m <= d; end
  assign q = r; assign n = m;
endmodule
module dut(input logic clk, input logic we, input logic [3:0] d, input logic save, input logic restore, output logic [3:0] q, output logic [3:0] n);
  blk u_blk(.clk(clk), .we(we), .d(d), .q(q), .n(n));
endmodule
module tb;
  import UPF::*;
  logic clk = 0, we = 0, save = 0, restore = 0; logic [3:0] d = 0, q, n;
  dut u(.*);
  always #5 clk = ~clk;
`define P(n) {"/tb/u/", n}
`define SHOW(t) $display("R:%-14s q=%b n=%b", t, q, n)
  task wr(input [3:0] v); begin d = v; we = 1; @(posedge clk); #1 we = 0; end endtask
  task pulse_save; begin save = 1; #2 save = 0; #1; end endtask
  task pulse_restore; begin restore = 1; #2 restore = 0; #1; end endtask
  initial begin
    int s;
    #1; s = supply_on(`P("VDD"), 1.0); s = supply_on(`P("VSS"), 0.0); s = supply_on(`P("VDD_SW"), 1.0);
    wr(4'h1); `SHOW("wr 1");
    pulse_restore; `SHOW("restore no save");
    pulse_save; `SHOW("save 1");
    wr(4'h2); `SHOW("wr 2");
    pulse_restore; `SHOW("restore on");
    wr(4'h3); pulse_save; wr(4'h4); `SHOW("save 3 wr 4");
    s = supply_off(`P("VDD_SW")); #1; `SHOW("off");
    s = supply_on(`P("VDD_SW"), 1.0); #1; `SHOW("up");
    pulse_restore; `SHOW("restore");
    wr(4'h6); `SHOW("wr 6");
    s = supply_off(`P("VDD_SW")); #1; s = supply_on(`P("VDD_SW"), 1.0); #1; `SHOW("cycle no save");
    pulse_restore; `SHOW("restore again");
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
set_retention r0 -domain PD_SW -elements {u_blk/r} -retention_power_net VDD -retention_ground_net VSS
set_retention_control r0 -domain PD_SW -save_signal {save high} -restore_signal {restore high}
"#;

fn run(source: &str) -> String {
    run_with(source, INTENT)
}

fn run_with(source: &str, intent: &str) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_upf_save_off_{}_{}",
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

#[test]
fn a_save_while_the_domain_is_off_destroys_the_saved_copy() {
    let text = run(SOURCE);
    assert!(text.contains("R:save 3 wr 4    q=0100"), "{text}");
    assert!(text.contains("R:restore        q=xxxx"), "{text}");
    assert!(text.contains("R:restore again  q=xxxx"), "{text}");
}

#[test]
fn without_a_save_while_off_the_earlier_copy_is_restored() {
    let text = run(SOURCE_WITHOUT_SAVE_WHILE_OFF);
    assert!(text.contains("R:restore        q=0011"), "{text}");
    assert!(text.contains("R:restore again  q=0011"), "{text}");
}

/// `SOURCE` with a save condition `en` on the retention strategy; `en_off` drops
/// it just before the save that arrives while the domain is off.
fn with_condition(en_off: bool) -> (String, String) {
    let mut source = SOURCE
        .replace("input logic restore,", "input logic restore, input logic en,")
        .replace("save = 0, restore = 0;", "save = 0, restore = 0, en = 1;");
    if en_off {
        source = source.replace(
            "pulse_save; `SHOW(\"save while off\");",
            "en = 0; pulse_save; `SHOW(\"save while off\");",
        );
    }
    let intent = INTENT.replace(
        "-restore_signal {restore high}",
        "-restore_signal {restore high} -save_condition {en}",
    );
    (source, intent)
}

/// IEEE 1801-2024 §9.7.4, 2015 and 2018 §9.7.2: the retained value is corrupted
/// when the domain is off and the save signal is active AND the save condition
/// is true. With the condition true the save while off destroys the copy.
#[test]
fn a_save_while_off_with_a_true_condition_destroys_the_saved_copy() {
    let (source, intent) = with_condition(false);
    let text = run_with(&source, &intent);
    assert!(text.contains("R:save 3 wr 4    q=0100"), "{text}");
    assert!(text.contains("R:restore        q=xxxx"), "{text}");
}

/// With the save condition false, the save while off leaves the earlier copy.
#[test]
fn a_save_while_off_with_a_false_condition_keeps_the_saved_copy() {
    let (source, intent) = with_condition(true);
    let text = run_with(&source, &intent);
    assert!(text.contains("R:save 3 wr 4    q=0100"), "{text}");
    assert!(text.contains("R:restore        q=0011"), "{text}");
}
