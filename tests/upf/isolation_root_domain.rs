//! IEEE 1801 §6.41, §6.11: `set_isolation -applies_to outputs` on a domain
//! whose elements are the UPF scope instance (`-elements {.}`) clamps that
//! instance's outputs while the isolation control is active and the domain
//! is off. xezim isolated no port there: the outputs went to x, and no
//! "Isolation enabled" line was printed. The 1-bit output `v` is clamped
//! too, but a separate force bug lets the domain's `force dut.v = 'x`
//! override the clamp on the parent net, so only `q` is checked by value.
use std::process::Command;

const CORE: &str = "`timescale 1ns/1ps
module core(input logic clk, input logic iso, input logic [3:0] d, output logic [3:0] q, output logic v);
  always @(posedge clk) begin q <= d; v <= 1'b1; end
endmodule
";

/// A testbench driving `core dut`; `sup` is the supply path prefix.
fn tb(sup: &str) -> String {
    format!(
        "{CORE}module tb;
  import UPF::*;
  logic clk = 0, iso = 0; logic [3:0] d = 4'h5; logic [3:0] q; logic v; int s;
  core dut(.clk(clk), .iso(iso), .d(d), .q(q), .v(v));
  always #5 clk = ~clk;
  initial begin
    s = supply_on(\"{sup}/VDD\", 1.0); s = supply_on(\"{sup}/VSS\", 0.0);
    #12; if (q !== 4'h5) begin $display(\"TEST FAIL powered q=%b\", q); $finish; end
    iso = 1; #1; s = supply_off(\"{sup}/VDD\"); #1;
    if (q !== 4'h0) begin $display(\"TEST FAIL clamp q=%b\", q); $finish; end
    s = supply_on(\"{sup}/VDD\", 1.0); #1; iso = 0; #1;
    $display(\"TEST PASS\"); $finish;
  end
endmodule
"
    )
}

/// The power intent for design top `top` with domain elements `elems`.
fn intent(top: &str, elems: &str) -> String {
    format!(
        "set_design_top {top}
create_power_domain PD -elements {{{elems}}}
create_supply_port VDD -domain PD -direction in
create_supply_net VDD -domain PD
connect_supply_net VDD -ports {{VDD}}
create_supply_port VSS -domain PD -direction in
create_supply_net VSS -domain PD
connect_supply_net VSS -ports {{VSS}}
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
set_isolation iso0 -domain PD -applies_to outputs -clamp_value 0 -isolation_signal iso -isolation_sense high
"
    )
}

fn run(tag: &str, src: &str, upf: &str, upf_top: Option<&str>) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_upf_iso_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("iso.sv"), src).unwrap();
    std::fs::write(dir.join("iso.upf"), upf).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.current_dir(&dir)
        .args(["--simulate", "--no-cache", "-s", "tb", "--upf", "iso.upf"]);
    if let Some(t) = upf_top {
        cmd.args(["--upf-top", t]);
    }
    let out = cmd.arg("iso.sv").output().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

/// The issue's case: the scope is `/tb/dut` and the domain is `{.}`.
#[test]
fn isolation_on_the_scope_instance_clamps_its_outputs() {
    let text = run("dot", &tb("/tb/dut"), &intent("core", "."), Some("/tb/dut"));
    assert!(text.contains("TEST PASS"), "{text}");
    assert!(
        text.contains("Isolation enabled (strategy iso0) on port '/tb/dut/q', clamp 0"),
        "{text}"
    );
    assert!(
        text.contains("Isolation enabled (strategy iso0) on port '/tb/dut/v', clamp 0"),
        "{text}"
    );
}

/// Guard: the same isolation on a domain that names the instance from the
/// testbench scope (`-elements {dut}`) clamps as before.
#[test]
fn isolation_on_a_named_child_instance_still_clamps() {
    let text = run("child", &tb("/tb"), &intent("tb", "dut"), None);
    assert!(text.contains("TEST PASS"), "{text}");
    assert!(
        text.contains("Isolation enabled (strategy iso0) on port '/tb/dut/q', clamp 0"),
        "{text}"
    );
}

/// IEEE 1801 §11.2.3.3.4, #2007.
#[test]
fn connected_supply_port_names_drive_the_supply() {
    let src = r#"
module core;
  logic q;
endmodule
module tb;
  import UPF::*;
  core dut();
  initial begin
    if (!supply_on("VDD_IN", 1.0) || !supply_on("/tb/VSS_IN", 0.0))
      $fatal(1, "could not power the domain through its supply ports");
    #1 dut.q = 1'b1;
    #1;
    if (dut.q !== 1'b1 || get_supply_on_state("tb.VDD_IN") != 1)
      $fatal(1, "the connected net did not follow the supply port");
    $display("TEST PASS");
    $finish;
  end
endmodule
"#;
    let upf = r#"
set_design_top tb
create_supply_port VDD_IN
create_supply_port VSS_IN
create_supply_net VDD
create_supply_net VSS
connect_supply_net VDD -ports {VDD_IN}
connect_supply_net VSS -ports {VSS_IN}
create_power_domain PD -elements {dut}
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
"#;
    let text = run("connected_supply_ports", src, upf, None);
    assert!(text.contains("TEST PASS"), "{text}");
}
