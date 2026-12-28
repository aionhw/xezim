//! IEEE 1801-2018 UPF simulation regressions.
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

fn run(source: &str, intent: &str, includes: &[(&str, &str)]) -> String {
    run_at(source, intent, includes, "tb", &[])
}

fn run_at(
    source: &str,
    intent: &str,
    includes: &[(&str, &str)],
    top: &str,
    extra: &[&str],
) -> String {
    static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_upf_siblings_{}_{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("top.sv"), source).unwrap();
    fs::write(dir.join("top.upf"), intent).unwrap();
    for (name, content) in includes {
        fs::write(dir.join(name), content).unwrap();
    }
    let result = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args([
            "--simulate",
            "--no-cache",
            "-s",
            top,
            "--upf",
            "top.upf",
            "top.sv",
        ])
        .args(extra)
        .output()
        .unwrap();
    fs::remove_dir_all(&dir).unwrap();
    let text = String::from_utf8_lossy(&result.stdout).into_owned()
        + &String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success() && !text.contains("** Error:"),
        "{text}"
    );
    assert!(text.contains("Simulation finished"), "{text}");
    text
}

/// IEEE 1801-2018 §§4.3.6 and 6.24.
#[test]
fn scoped_supply_names_are_distinct() {
    let text = run(
        r#"
module leaf;
  logic witness;
  initial witness=0;
endmodule
module tb;
  import UPF::*;
  leaf u();
  initial begin
    void'(supply_on("/tb/u_VDD",0.9));
    void'(supply_on("/tb/u/VDD",1.1));
    #1 $display("CHECK root=%0.1f local=%0.1f",get_supply_voltage("/tb/u_VDD"),get_supply_voltage("/tb/u/VDD"));
    $finish;
  end
endmodule
"#,
        r#"
upf_version 3.1
set_design_top tb
create_supply_net u_VDD
create_supply_port u_VDD -direction in
connect_supply_net u_VDD -ports u_VDD
set_scope u
create_supply_net VDD
create_supply_port VDD -direction in
connect_supply_net VDD -ports VDD
"#,
        &[],
    );
    assert!(text.contains("CHECK root=0.9 local=1.1"), "{text}");
}

const SUPPLY_PORT_SOURCE: &str = r#"
module leaf(input logic clk, output logic q);
  always_ff @(posedge clk) q<=1;
endmodule
module tb;
  import UPF::*;
  logic clk=0;
  wire q;
  leaf u_dut(clk,q);
  initial begin
    void'(supply_on("/tb/VSS",0.0));
    void'(supply_on("/tb/VROOT",1.0));
    #2 clk=1;
    #2 $display("CHECK parent=%0d child=%0d q=%b",get_supply_on_state("/tb/VROOT"),get_supply_on_state("/tb/u_dut/INSIDE"),q);
    void'(supply_off("/tb/VROOT"));
    #2 $display("CHECK off=%0d q=%b",get_supply_on_state("/tb/u_dut/INSIDE"),q);
    $finish;
  end
endmodule
"#;

const PARENT_SUPPLIES: &str = r#"
upf_version 3.1
set_design_top tb
create_supply_net VROOT
create_supply_port VROOT -direction in
connect_supply_net VROOT -ports VROOT
create_supply_net VSS
create_supply_port VSS -direction in
connect_supply_net VSS -ports VSS
"#;

const CHILD_SUPPLY: &str = r#"
set_scope u_dut
create_supply_port PIN -direction in
create_supply_net INSIDE
connect_supply_net INSIDE -ports PIN
create_power_domain CHILD -elements {.}
set_domain_supply_net CHILD -primary_power_net INSIDE -primary_ground_net /VSS
set_scope /
"#;

const CONNECT_CHILD_SUPPLY: &str = "connect_supply_net VROOT -ports {u_dut/PIN}\n";

fn check_supply_port(intent: &str) {
    let text = run(SUPPLY_PORT_SOURCE, intent, &[]);
    assert!(text.contains("CHECK parent=1 child=1 q=1"), "{text}");
    assert!(text.contains("CHECK off=0 q=x"), "{text}");
}

/// IEEE 1801-2018 §§4.3.8–4.3.9.
#[test]
fn input_supply_port_connects_its_two_sides() {
    check_supply_port(&format!(
        "{PARENT_SUPPLIES}{CHILD_SUPPLY}{CONNECT_CHILD_SUPPLY}"
    ));
}

/// IEEE 1801-2018 §§4.3.8–4.3.9. The HighConn can be specified before the LowConn.
#[test]
fn input_supply_port_connections_are_order_independent() {
    check_supply_port(&format!(
        "{PARENT_SUPPLIES}{CONNECT_CHILD_SUPPLY}{CHILD_SUPPLY}"
    ));
}

/// IEEE 1801 §6.20 and #2253. A root domain may be named from a child
/// scope, and the named domain controls where the net and port are declared.
#[test]
fn supply_declarations_use_the_named_domain_scope() {
    let text = run(
        r#"
module leaf;
    logic [3:0] q = 4'b1010;
endmodule
module tb;
    import UPF::*;
    leaf u_b();
    int status;
    initial begin
        status = supply_on("/tb/VSS", 0.0);
        status = supply_on("/tb/VDD", 1.0);
        #1 $display("CHECK on=%0d q=%b", status, u_b.q);
        status = supply_off("/tb/VDD");
        #1 $display("CHECK off=%0d q=%b", status, u_b.q);
        $finish;
    end
endmodule
"#,
        r#"
set_design_top tb
create_power_domain PD -elements {u_b}
set_scope u_b
create_supply_net VDD -domain /PD
create_supply_port VDD -domain /PD
create_supply_net VSS -domain /PD
create_supply_port VSS -domain /PD
set_scope /
connect_supply_net VDD -ports {VDD}
connect_supply_net VSS -ports {VSS}
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
"#,
        &[],
    );
    assert!(text.contains("CHECK on=1 q=1010"), "{text}");
    assert!(text.contains("CHECK off=1 q=xxxx"), "{text}");
}

/// IEEE 1801-2018 §6.33.
#[test]
fn load_upf_applies_a_file_in_every_named_scope() {
    let text = run(
        r#"
module leaf;
  logic witness;
  initial witness=0;
endmodule
module tb;
  import UPF::*;
  leaf u_a(), u_b();
  int a,b;
  initial begin
    a=supply_on("/tb/u_a/VP",0.9);
    b=supply_on("/tb/u_b/VP",1.1);
    #1 $display("CHECK a=%0d b=%0d va=%0.1f vb=%0.1f",a,b,get_supply_voltage("/tb/u_a/VP"),get_supply_voltage("/tb/u_b/VP"));
    $finish;
  end
endmodule
"#,
        r#"
upf_version 3.1
set_design_top tb
load_upf block.upf -scope {u_a u_b}
"#,
        &[(
            "block.upf",
            r#"
create_supply_net VP
create_supply_port VP -direction in
connect_supply_net VP -ports VP
"#,
        )],
    );
    assert!(text.contains("CHECK a=1 b=1 va=0.9 vb=1.1"), "{text}");
}

/// IEEE 1801-2018 §6.45.
#[test]
fn isolation_changes_only_the_selected_output_lane() {
    let text = run(
        r#"
module leaf(input logic d, output wire q);
  assign q=d;
endmodule
module tb;
  import UPF::*;
  logic iso=0;
  wire [1:0] q;
  wire control;
  leaf u_dut(1'b1,q[0]), u_other(1'b1,q[1]), u_control(1'b1,control);
  initial begin
    void'(supply_on("/tb/VDD",1.0));
    void'(supply_on("/tb/VSS",0.0));
    void'(supply_on("/tb/VISO",1.0));
    #3 iso=1;
    #2 $display("CHECK lanes=%b control=%b",q,control);
    iso=0;
    #2 $display("CHECK released=%b control=%b",q,control);
    $finish;
  end
endmodule
"#,
        r#"
upf_version 3.1
set_design_top tb
create_supply_net VDD
create_supply_port VDD -direction in
connect_supply_net VDD -ports VDD
create_supply_net VSS
create_supply_port VSS -direction in
connect_supply_net VSS -ports VSS
create_supply_net VISO
create_supply_port VISO -direction in
connect_supply_net VISO -ports VISO

create_power_domain PD -elements {u_dut u_control}
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
create_supply_set SS_ISO -function {power VISO} -function {ground VSS}
set_isolation I -domain PD -applies_to outputs -clamp_value 0 -isolation_signal iso -isolation_supply SS_ISO -location parent
"#,
        &[],
    );
    assert!(text.contains("CHECK lanes=10 control=0"), "{text}");
    assert!(text.contains("CHECK released=11 control=1"), "{text}");
}

/// IEEE 1801-2018 §§6.45 and 9.8.
#[test]
fn isolation_output_corrupts_when_its_own_supply_goes_off() {
    let text = run(
        r#"
module leaf(input logic d, output wire q);
  assign q=d;
endmodule
module tb;
  import UPF::*;
  logic iso=0;
  wire q;
  leaf u_dut(1'b1,q);
  initial begin
    void'(supply_on("/tb/VDD",1.0));
    void'(supply_on("/tb/VSS",0.0));
    void'(supply_on("/tb/VISO",1.0));
    #3 iso=1;
    #2 $display("CHECK clamp=%b",q);
    void'(supply_off("/tb/VISO"));
    #2 $display("CHECK loss=%b",q);
    void'(supply_on("/tb/VISO",1.0));
    #2 $display("CHECK recovered=%b",q);
    $finish;
  end
endmodule
"#,
        r#"
upf_version 3.1
set_design_top tb
create_supply_net VDD
create_supply_port VDD -direction in
connect_supply_net VDD -ports VDD
create_supply_net VSS
create_supply_port VSS -direction in
connect_supply_net VSS -ports VSS
create_supply_net VISO
create_supply_port VISO -direction in
connect_supply_net VISO -ports VISO

create_power_domain PD -elements {u_dut}
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
create_supply_set SS_ISO -function {power VISO} -function {ground VSS}
set_isolation I -domain PD -applies_to outputs -clamp_value 0 -isolation_signal iso -isolation_supply SS_ISO -location parent
"#,
        &[],
    );
    assert!(text.contains("CHECK clamp=0"), "{text}");
    assert!(text.contains("CHECK loss=x"), "{text}");
    assert!(text.contains("CHECK recovered=0"), "{text}");
}

/// IEEE 1801-2018 §6.22.
#[test]
fn switch_error_state_overrides_on_state() {
    let text = run(
        r#"
module tb;
  import UPF::*;
  logic en=1, fault=0;
  initial begin
    void'(supply_on("/tb/VDD",1.0));
    #1 $display("CHECK initial=%b",tb.upf__VOUT);
    fault=1;
    #1 $display("CHECK changed=%b",tb.upf__VOUT);
    fault=0;
    #1 $display("CHECK recovered=%b",tb.upf__VOUT);
    $finish;
  end
endmodule
"#,
        r#"
upf_version 3.1
set_design_top tb
create_supply_net VDD
create_supply_port VDD -direction in
connect_supply_net VDD -ports VDD
create_supply_net VOUT
create_power_switch SW -input_supply_port {vin VDD} -output_supply_port {vout VOUT} -control_port {enable en} -control_port {fault fault} -on_state {on vin {enable}} -error_state {bad {fault}}
"#,
        &[],
    );
    assert!(text.contains("CHECK initial=1"), "{text}");
    assert!(text.contains("CHECK changed=x"), "{text}");
    assert!(text.contains("CHECK recovered=1"), "{text}");
}

/// IEEE 1801-2018 §6.22.
#[test]
fn switch_observes_unknown_control_in_true_expression() {
    let text = run(
        r#"
module tb;
  import UPF::*;
  logic en=1, fault=0;
  initial begin
    void'(supply_on("/tb/VDD",1.0));
    #1 $display("CHECK initial=%b",tb.upf__VOUT);
    fault=1'bx;
    #1 $display("CHECK changed=%b",tb.upf__VOUT);
    void'(supply_off("/tb/VDD"));
    #1 $display("CHECK input_off=%b",tb.upf__VOUT);
    $finish;
  end
endmodule
"#,
        r#"
upf_version 3.1
set_design_top tb
create_supply_net VDD
create_supply_port VDD -direction in
connect_supply_net VDD -ports VDD
create_supply_net VOUT
create_power_switch SW -input_supply_port {vin VDD} -output_supply_port {vout VOUT} -control_port {enable en} -control_port {fault fault} -on_state {on vin {enable || fault}}
"#,
        &[],
    );
    assert!(text.contains("CHECK initial=1"), "{text}");
    assert!(text.contains("CHECK changed=x"), "{text}");
    assert!(text.contains("CHECK input_off=0"), "{text}");
}

const RETENTION_SOURCE: &str = r#"
module leaf(input logic clk, input logic save, restore, input logic [35:0] d);
  logic [35:0] q;
  always_ff @(posedge clk) q<=d;
endmodule
module tb;
  import UPF::*;
  logic clk=0, save=0, restore=0;
  logic [35:0] d=36'hadeadcafe;
  leaf u_dut(clk, save, restore, d);
  initial begin
    #1;
    void'(supply_on("/tb/VDD",1.0));
    void'(supply_on("/tb/VSS",0.0));
    void'(supply_on("/tb/VRET",1.0));
    #3 clk=1;
    #2 clk=0;
    #1 save=1;
    #1 save=0;
    #1 $display("CHECK saved=%h",u_dut.q);
    d=36'h500000000;
    #2 clk=1;
    #2 clk=0;
    #1 $display("CHECK before_off=%h",u_dut.q);
    void'(supply_off("/tb/VDD"));
    #3 void'(supply_on("/tb/VDD",1.0));
    #3 restore=1;
    #2 restore=0;
    #2 $display("CHECK restored=%h",u_dut.q);
    $finish;
  end
endmodule
"#;

const RETENTION_INTENT: &str = r#"
upf_version 3.1
set_design_top tb
create_supply_net VDD
create_supply_port VDD -direction in
connect_supply_net VDD -ports VDD
create_supply_net VSS
create_supply_port VSS -direction in
connect_supply_net VSS -ports VSS
create_supply_net VRET
create_supply_port VRET -direction in
connect_supply_net VRET -ports VRET

create_power_domain PD -elements {u_dut}
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
create_supply_set SS_RET -function {power VRET} -function {ground VSS}
set_retention R -domain PD -elements {u_dut/q} -retention_supply SS_RET -save_signal {u_dut/save posedge} -restore_signal {u_dut/restore posedge}
"#;

/// IEEE 1801-2018 §6.50.
#[test]
fn restore_uses_the_value_at_the_save_event() {
    let text = run(RETENTION_SOURCE, RETENTION_INTENT, &[]);
    assert!(text.contains("CHECK saved=adeadcafe"), "{text}");
    assert!(text.contains("CHECK before_off=500000000"), "{text}");
    assert!(text.contains("CHECK restored=adeadcafe"), "{text}");
}

/// IEEE 1801-2018 §6.50. Removing backup power invalidates the saved value.
#[test]
fn restore_detects_loss_of_retention_supply_after_save() {
    let source = RETENTION_SOURCE.replace(
        "#3 void'(supply_on(\"/tb/VDD\",1.0));",
        r#"void'(supply_off("/tb/VRET"));
    #1 void'(supply_on("/tb/VRET",1.0));
    #2 void'(supply_on("/tb/VDD",1.0));"#,
    );
    let text = run(&source, RETENTION_INTENT, &[]);
    assert!(text.contains("CHECK saved=adeadcafe"), "{text}");
    assert!(text.contains("CHECK before_off=500000000"), "{text}");
    assert!(text.contains("Supply OFF applied on '/tb/VRET'"), "{text}");
    assert!(text.contains("CHECK restored=xxxxxxxxx"), "{text}");
}

/// IEEE 1801-2018 §6.50.
#[test]
fn no_retention_overrides_default_retention() {
    let text = run(
        r#"
module leaf(input logic clk, output logic q, control);
  always_ff @(posedge clk) begin q<=1; control<=1; end
endmodule
module tb;
  import UPF::*;
  logic clk=0;
  wire q,control;
  leaf u_dut(clk,q,control);
  initial begin
    void'(supply_on("/tb/VDD",1.0));
    void'(supply_on("/tb/VSS",0.0));
    #2 clk=1;
    #2 $display("CHECK on=%b control=%b",q,control);
    void'(supply_off("/tb/VDD"));
    #2 $display("CHECK off=%b control=%b",q,control);
    $finish;
  end
endmodule
"#,
        r#"
upf_version 3.1
set_design_top tb
create_supply_net VDD
create_supply_port VDD -direction in
connect_supply_net VDD -ports VDD
create_supply_net VSS
create_supply_port VSS -direction in
connect_supply_net VSS -ports VSS

create_power_domain PD -elements {u_dut}
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
set_retention NEVER -domain PD -elements {u_dut/q} -no_retention
set_retention DEFAULT -domain PD
"#,
        &[],
    );
    assert!(text.contains("CHECK on=1 control=1"), "{text}");
    assert!(text.contains("CHECK off=x control=x"), "{text}");
}

/// IEEE 1801-2018 §11.2.3.2.8.
#[test]
fn partial_on_remains_distinct_from_full_on() {
    let text = run(
        r#"
module tb;
  import UPF::*;
  initial begin
    void'(supply_partial_on("/tb/VDD",0.6));
    #1 $display("CHECK on=%0d voltage=%0.1f",get_supply_on_state("/tb/VDD"),get_supply_voltage("/tb/VDD"));
    void'(supply_on("/tb/VDD",1.0));
    #1 $display("CHECK full=%0d",get_supply_on_state("/tb/VDD"));
    void'(supply_off("/tb/VDD"));
    #1 $display("CHECK off=%0d",get_supply_on_state("/tb/VDD"));
    $finish;
  end
endmodule
"#,
        r#"
upf_version 3.1
set_design_top tb
create_supply_net VDD
create_supply_port VDD -direction in
connect_supply_net VDD -ports VDD
"#,
        &[],
    );
    assert!(text.contains("CHECK on=0 voltage=0.6"), "{text}");
    assert!(text.contains("CHECK full=1"), "{text}");
    assert!(text.contains("CHECK off=0"), "{text}");
}

/// IEEE 1801-2018 §§6.33 and 6.52.
#[test]
fn scoped_load_restores_the_callers_scope_after_all_instances() {
    let text = run(
        r#"
module leaf;
  logic live;
endmodule
module cluster;
  leaf left(), right();
endmodule
module tb;
  import UPF::*;
  cluster u_cluster();
  initial begin
    void'(supply_on("/tb/u_cluster/left/VP", 0.9));
    void'(supply_on("/tb/u_cluster/right/VP", 1.1));
    void'(supply_on("/tb/u_cluster/AFTER", 0.8));
    #1 $display("CHECK left=%0.1f right=%0.1f caller=%0.1f",
                get_supply_voltage("/tb/u_cluster/left/VP"),
                get_supply_voltage("/tb/u_cluster/right/VP"),
                get_supply_voltage("/tb/u_cluster/AFTER"));
    $finish;
  end
endmodule
"#,
        r#"
set_design_top tb
set_scope u_cluster
load_upf block.upf -scope {left right}
create_supply_net AFTER
create_supply_port AFTER -direction in
connect_supply_net AFTER -ports AFTER
"#,
        &[(
            "block.upf",
            r#"
set_design_top leaf
set_scope /
create_supply_net VP
create_supply_port VP -direction in
connect_supply_net VP -ports VP
"#,
        )],
    );
    assert!(
        text.contains("CHECK left=0.9 right=1.1 caller=0.8"),
        "{text}"
    );
}

/// IEEE 1801-2018 §6.22.
#[test]
fn switch_resolves_independent_voltages_and_recovers_after_a_conflict() {
    let text = run(
        r#"
module tb;
  import UPF::*;
  logic a = 0, b = 1;
  initial begin
    void'(supply_off("/tb/VA"));
    void'(supply_on("/tb/VB", 1.1));
    #1 $display("CHECK b_only=%b voltage=%0.1f",
                tb.upf__VOUT, get_supply_voltage("/tb/VOUT"));
    void'(supply_on("/tb/VA", 0.8));
    #1 a = 1;
    #1 $display("CHECK conflict=%b", tb.upf__VOUT);
    b = 0;
    #1 $display("CHECK a_only=%b voltage=%0.1f",
                tb.upf__VOUT, get_supply_voltage("/tb/VOUT"));
    void'(supply_on("/tb/VA", 0.7));
    #1 $display("CHECK a_changed=%b voltage=%0.1f",
                tb.upf__VOUT, get_supply_voltage("/tb/VOUT"));
    $finish;
  end
endmodule
"#,
        r#"
set_design_top tb
create_supply_net VA
create_supply_port VA -direction in
connect_supply_net VA -ports VA
create_supply_net VB
create_supply_port VB -direction in
connect_supply_net VB -ports VB
create_supply_net VOUT
create_power_switch SW -input_supply_port {vin_a VA} -input_supply_port {vin_b VB}   -output_supply_port {vout VOUT} -control_port {a a} -control_port {b b}   -on_state {state_a vin_a {a}} -on_state {state_b vin_b {b}}
"#,
        &[],
    );
    assert!(text.contains("CHECK b_only=1 voltage=1.1"), "{text}");
    assert!(text.contains("CHECK conflict=x"), "{text}");
    assert!(text.contains("CHECK a_only=1 voltage=0.8"), "{text}");
    assert!(text.contains("CHECK a_changed=1 voltage=0.7"), "{text}");
}

/// IEEE 1801-2018 §6.22. A true ON rule cannot hide an unknown contribution.
#[test]
fn switch_resolves_unknown_controls_across_separate_on_states() {
    let text = run(
        r#"
module tb;
  import UPF::*;
  logic a = 1, b = 0;
  initial begin
    void'(supply_on("/tb/VDD", 1.0));
    #1 $display("CHECK known=%b", tb.upf__VOUT);
    b = 1'bx;
    #1 $display("CHECK unknown=%b", tb.upf__VOUT);
    void'(supply_off("/tb/VDD"));
    #1 $display("CHECK off=%b", tb.upf__VOUT);
    $finish;
  end
endmodule
"#,
        r#"
set_design_top tb
create_supply_net VDD
create_supply_port VDD -direction in
connect_supply_net VDD -ports VDD
create_supply_net VOUT
create_power_switch SW -input_supply_port {vin VDD} -output_supply_port {vout VOUT}   -control_port {a a} -control_port {b b} -on_state {state_a vin {a}} -on_state {state_b vin {b}}
"#,
        &[],
    );
    assert!(text.contains("CHECK known=1"), "{text}");
    assert!(text.contains("CHECK unknown=x"), "{text}");
    assert!(text.contains("CHECK off=0"), "{text}");
}

/// IEEE 1801-2018 §§6.22 and 11.2.3.2.8.
#[test]
fn partial_switch_state_survives_full_on_translation() {
    const SOURCE: &str = r#"
module tb;
  import UPF::*;
  logic full = 0;
  initial begin
    void'(supply_on("/tb/VDD", 0.9));
    #1 $display("CHECK partial=%0d voltage=%0.1f",
                get_supply_on_state("/tb/VOUT"), get_supply_voltage("/tb/VOUT"));
    full = 1;
    #1 $display("CHECK full=%0d voltage=%0.1f",
                get_supply_on_state("/tb/VOUT"), get_supply_voltage("/tb/VOUT"));
    $finish;
  end
endmodule
"#;
    const INTENT: &str = r#"
set_design_top tb
create_supply_net VDD
create_supply_port VDD -direction in
connect_supply_net VDD -ports VDD
create_supply_net VOUT
create_power_switch SW -input_supply_port {vin VDD} -output_supply_port {vout VOUT}   -control_port {full full} -on_partial_state {limited vin {!full}} -on_state {enabled vin {full}}
"#;
    let default = run(SOURCE, INTENT, &[]);
    let translated = run(
        SOURCE,
        &format!(
            "{INTENT}set_partial_on_translation FULL_ON
"
        ),
        &[],
    );
    assert!(default.contains("CHECK partial=0 voltage=0.9"), "{default}");
    assert!(
        translated.contains("CHECK partial=1 voltage=0.9"),
        "{translated}"
    );
    for text in [&default, &translated] {
        assert!(text.contains("state PARTIAL_ON"), "{text}");
        assert!(text.contains("CHECK full=1 voltage=0.9"), "{text}");
    }
}

#[test]
fn upf_query_pst() {
    let output = run_at(
        r#"module top; logic a;
  initial begin
    void'(UPF::supply_on("VDD", 1.0)); void'(UPF::supply_on("VP", 1.0)); #1;
    $display("direct=%s", UPF::get_pst_state("T"));
    // object ids are 1000, 2000, ... in the order domain, PST, nets
    for (int h = 1000; h <= 2000; h += 1000) if (UPF::upf_query_object_type(h) == UPF::upfPowerStateTable)
      $display("query=%s", UPF::upf_get_value_str(UPF::upf_query_object_properties(h, UPF::UPF_CURRENT_VALUE)));
    $finish; end
endmodule
"#,
        r#"upf_version 2.1
create_power_domain PD -elements {.}
create_supply_net VDD -domain PD
create_supply_port VP
connect_supply_net VDD -ports {VP}
add_port_state VP -state {ON 1.0} -state {OFF off}
create_pst T -supplies {VP}
add_pst_state RUN -pst T -state {ON}
add_pst_state DOWN -pst T -state {OFF}
"#,
        &[],
        "top",
        &[],
    );
    assert!(output.contains("direct=RUN"), "{output}");
    assert!(output.contains("query=RUN"), "{output}");
}

#[test]
fn upf_query_empty_pst() {
    let output = run_at(
        r#"module top; logic a;
  initial begin void'(UPF::supply_on("VDD", 1.0)); #1 $display("alive"); $finish; end
endmodule
"#,
        r#"upf_version 2.1
create_power_domain PD -elements {.}
create_supply_net VDD -domain PD
create_pst T -supplies {VDD}
"#,
        &[],
        "top",
        &[],
    );
    assert!(output.contains("alive"), "{output}");
}

#[test]
fn upf_query_scope() {
    let output = run_at(
        r#"module blk(input logic a, output logic y); assign y = a; endmodule
module top; logic a, y; blk u_b(.a, .y);
  initial begin
    #1;
    for (int h = 1000; h <= 2000; h += 1000)
      $display("path=%s name=%s scope=%s", UPF::upf_query_object_pathname(h), UPF::upf_get_value_str(UPF::upf_query_object_properties(h, UPF::UPF_NAME)), UPF::upf_get_value_str(UPF::upf_query_object_properties(h, UPF::UPF_CREATION_SCOPE)));
    $finish; end
endmodule
"#,
        r#"upf_version 2.1
set_scope u_b
create_power_domain PDB -elements {.}
create_supply_net VB -domain PDB
"#,
        &[],
        "top",
        &[],
    );
    assert!(output.contains("path=/top/u_b/PDB"), "{output}");
    assert!(output.contains("path=/top/u_b/VB"), "{output}");
    assert!(output.contains("scope=/top/u_b"), "{output}");
}

#[test]
fn upf_query_top_scope() {
    let output = run_at(
        r#"module blk(input logic a, output logic y); assign y = a; endmodule
module top; logic a, y; blk u_b(.a, .y);
  initial begin
    #1;
    for (int h = 1000; h <= 2000; h += 1000)
      $display("path=%s name=%s scope=%s", UPF::upf_query_object_pathname(h), UPF::upf_get_value_str(UPF::upf_query_object_properties(h, UPF::UPF_NAME)), UPF::upf_get_value_str(UPF::upf_query_object_properties(h, UPF::UPF_CREATION_SCOPE)));
    $finish; end
endmodule
"#,
        r#"upf_version 2.1
create_power_domain PDB -elements {.}
create_supply_net VB -domain PDB
"#,
        &[],
        "top",
        &["--upf-top", "top.u_b"],
    );
    assert!(output.contains("path=/top/u_b/PDB"), "{output}");
    assert!(output.contains("path=/top/u_b/VB"), "{output}");
    assert!(output.contains("scope=/top/u_b"), "{output}");
}

#[test]
fn upf_query_port_state() {
    // §4.7.4: give ON a distinct voltage so the test exercises the port
    // alias independently of the implicit all-FULL_ON predicate.
    let output = run_at(
        r#"module top; logic a;
  initial begin
    void'(UPF::supply_on("VSS", 0.0)); void'(UPF::supply_on("VDD", 1.2)); #1 void'(UPF::supply_on("VDD", 0.8)); #1 $finish; end
endmodule
"#,
        r#"upf_version 3.1
create_power_domain PD -elements {.}
create_supply_net VDD -domain PD
create_supply_net VSS -domain PD
create_supply_port P
connect_supply_net VDD -ports {P}
create_supply_set SS -function {power P} -function {ground VSS}
associate_supply_set SS -handle {PD.primary}
add_supply_state P -state {LOW 0.8}
add_power_state SS -supply -state {ON -supply_expr {power == {FULL_ON 1.5}}}
add_power_state SS -supply -state {SLOW -supply_expr {power == LOW}}
"#,
        &[],
        "top",
        &[],
    );
    assert!(
        output.contains("Time: 0, Power state 'SS' is 'OFF'"),
        "{output}"
    );
    assert!(
        output.contains("Time: 1, Power state 'SS' is 'SLOW'"),
        "{output}"
    );
}

#[test]
fn upf_query_implicit_supply() {
    let output = run_at(
        r#"module blk(input logic a, output logic y); assign y = a; endmodule
module top;
  logic a = 1, y;
  blk u_b(.a, .y);
  initial begin
    void'(UPF::supply_on("VSS", 0.0)); void'(UPF::supply_on("VDD", 1.0));
    #1 $display("on:  u_b.a=%b", u_b.a);
    void'(UPF::supply_off("VDD"));
    #1 $display("off: u_b.a=%b", u_b.a);
    $finish;
  end
endmodule
"#,
        r#"upf_version 3.1
create_power_domain PD -elements {u_b}
create_supply_net VDD
create_supply_net VSS
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
set_repeater REP -domain PD -elements {u_b/a}
"#,
        &[],
        "top",
        &[],
    );
    assert!(output.contains("off: u_b.a=x"), "{output}");
}

#[test]
fn upf_query_handle_order() {
    let output = run_at(
        r#"module top;
  initial begin
    #1;
    for (int h = 2000; h <= 4000; h += 1000) $write("%0d=%s ", h, UPF::upf_query_object_pathname(h));
    $display(""); $finish;
  end
endmodule
"#,
        r#"upf_version 3.1
create_power_domain PD -elements {.}
create_supply_net VDD
create_supply_set S1 -function {power VDD}
create_supply_set S2 -function {power VDD}
create_supply_set S3 -function {power VDD}
"#,
        &[],
        "top",
        &[],
    );
    assert!(
        output.contains("2000=/top/S1 3000=/top/S2 4000=/top/S3"),
        "{output}"
    );
}

/// IEEE 1801 §4.7.4: ON requires both primary rails and a refinement
/// takes precedence over its active parent.
#[test]
fn predefined_supply_state_and_port_refinement() {
    let out = run_at(
        r#"module top; logic a;
  initial begin
    void'(UPF::supply_on("VDD", 1.2));
    #1 void'(UPF::supply_on("VSS", 0.0));
    #1 void'(UPF::supply_on("VDD", 0.8));
    #1 $finish;
  end
endmodule"#,
        r#"upf_version 3.1
create_power_domain PD -elements {.}
create_supply_net VDD -domain PD
create_supply_net VSS -domain PD
create_supply_port P
connect_supply_net VDD -ports {P}
create_supply_set SS -function {power P} -function {ground VSS}
associate_supply_set SS -handle {PD.primary}
add_supply_state P -state {LOW 0.8}
add_power_state SS -supply -state {ON.SLOW -supply_expr {power == LOW}}
"#, &[], "top", &[]);
    for (time, state) in [(0, "OFF"), (1, "ON"), (2, "ON.SLOW")] {
        assert!(out.contains(&format!("Time: {time}, Power state 'SS' is '{state}'")), "{out}");
    }
}
