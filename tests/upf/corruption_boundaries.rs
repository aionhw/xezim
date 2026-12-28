use super::isolation_root_domain::run;
use std::process::Command;

const SUPPLIES: &str = "
set_design_top tb
create_supply_net VDD
create_supply_net VSS
connect_supply_net VDD -ports {VDD}
connect_supply_net VSS -ports {VSS}
create_power_domain PD -elements {u_dut}
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
";

/// IEEE 1801 §4.4 and IEEE 1800 §26.3: retain the declaring package when
/// resolving the alias and its aggregate members.
#[test]
fn corrupts_package_typedefs_using_the_declaring_scope() {
    let src = r#"
package types_pkg;
  typedef struct { logic a; real b; } storage_t;
  typedef storage_t exported_t;
  typedef logic [3:0] array_t [0:1];
endpackage
module dut;
  typedef logic storage_t;
  import types_pkg::exported_t;
  exported_t u;
  types_pkg::array_t ar;
endmodule
module tb;
  import UPF::*;
  dut u_dut();
  initial begin
    supply_on("/tb/VDD", 1.0); supply_on("/tb/VSS", 0.0);
    #1;
    u_dut.u.a = 1; u_dut.u.b = 2.5;
    u_dut.ar[0] = 3; u_dut.ar[1] = 5;
    #1;
    if (u_dut.u.a !== 1'b1 || u_dut.u.b != 2.5 || u_dut.ar[1] !== 4'd5)
      $fatal(1, "could not prime the package-typed storage");
    supply_off("/tb/VDD");
    #1;
    if (u_dut.u.a !== 1'bx || u_dut.u.b != 0.0 ||
        u_dut.ar[0] !== 4'bx || u_dut.ar[1] !== 4'bx)
      $fatal(1, "package-typed storage was not corrupted");
    $display("TEST PASS");
    $finish;
  end
endmodule
"#;
    let text = run("package_typedef_scope", src, SUPPLIES, None);
    assert!(text.contains("TEST PASS"), "{text}");
}

/// IEEE 1801 §4.4: collections corrupt to their empty initial value on each
/// power-down, including typedef'd queues and queues in fixed arrays (#2234).
#[test]
fn collection_corruption_empties_storage_on_each_power_down() {
    let src = r#"
package types_pkg;
  typedef int queue_t[$];
endpackage
module dut #(parameter int HI = 2);
  types_pkg::queue_t q;
  types_pkg::queue_t rows[HI:1];
  types_pkg::queue_t kept_q;
  int kept_da[];
  logic [3:0] da[];
  int aa[int];
  int sparse[1:2][string];
endmodule
module tb;
  import UPF::*;
  dut #(.HI(3)) u_dut();
  initial begin
    supply_on("/tb/VDD", 1.0);
    supply_on("/tb/VSS", 0.0);
    #1;
    u_dut.kept_q = '{40};
    u_dut.kept_da = '{50};
    u_dut.sparse[1]["saved"] = 31;
    repeat (2) begin
      #1;
      u_dut.q = '{1, 2, 3};
      u_dut.rows[3].push_back(4);
      u_dut.rows[1].push_back(5);
      u_dut.da = '{4'h6, 4'h7};
      u_dut.aa[1] = 11;
      u_dut.aa[2] = 22;
      u_dut.sparse[2]["live"] = 12;
      if (u_dut.sparse[2].num() != 1) $fatal(1, "failed to prime sparse row");
      #1;
      if (u_dut.q.size() != 3 || u_dut.rows[3].size() != 1 ||
          u_dut.rows[1].size() != 1 || u_dut.da.size() != 2 || u_dut.aa.num() != 2)
        $fatal(1, "collections did not accept writes while powered");
      supply_off("/tb/VDD");
      #1;
      if (u_dut.q.size() != 0 || u_dut.rows[3].size() != 0 ||
          u_dut.rows[1].size() != 0 || u_dut.da.size() != 0 || u_dut.aa.num() != 0)
        $fatal(1, "collections did not corrupt to empty");
      if (u_dut.kept_q.size() != 1 || u_dut.kept_q[0] != 40 ||
          u_dut.kept_da.size() != 1 || u_dut.kept_da[0] != 50)
        $fatal(1, "retained collections were corrupted");
      if (u_dut.sparse[2].num() || u_dut.sparse[1]["saved"] != 31)
        $fatal(1, "wrong sparse row retained");
      // No other collection write may wake the domain check for this row.
      u_dut.sparse[2]["off"] = 13;
      #1;
      if (u_dut.sparse[2].num() || u_dut.sparse[1]["saved"] != 31)
        $fatal(1, "isolated sparse row write survived");
      // IEEE 1801 §4.4. Writes while off cannot repopulate storage (#544).
      u_dut.q = '{8, 9};
      u_dut.da = new[2];
      u_dut.aa[1] = 9;
      u_dut.rows[3].push_back(42);
      #1;
      if (u_dut.q.size() || u_dut.da.size() || u_dut.aa.num() || u_dut.rows[3].size())
        $fatal(1, "unpowered storage accepted writes");
      supply_on("/tb/VDD", 1.0);
      #1;
      if (u_dut.q.size() || u_dut.da.size() || u_dut.aa.num() || u_dut.rows[3].size())
        $fatal(1, "unpowered writes survived power-up");
    end
    $display("TEST PASS");
    $finish;
  end
endmodule
"#;
    let intent = format!(
        "{SUPPLIES}set_retention keep -domain PD -elements {{u_dut/kept_q u_dut/kept_da u_dut/sparse[1]}}\n"
    );
    let text = run("collection_corruption", src, &intent, None);
    assert!(text.contains("TEST PASS"), "{text}");
}

/// IEEE 1801 §4.4 and §6.49: use the elaborated bounds, including an
/// overridden parameter, and preserve an individual retained element.
#[test]
fn corrupts_parameter_sized_arrays_and_preserves_retained_cells() {
    let src = r#"
module dut #(parameter int N = 2);
  logic [3:0] ar [N-1:0];
  logic [3:0] matrix [N-1:0][-1:0];
endmodule
module tb;
  import UPF::*;
  dut #(.N(3)) u_dut();
  initial begin
    supply_on("/tb/VDD", 1.0); supply_on("/tb/VSS", 0.0);
    #1;
    u_dut.ar[0] = 3; u_dut.ar[1] = 5; u_dut.ar[2] = 7;
    u_dut.matrix[2][-1] = 9; u_dut.matrix[0][0] = 10;
    #1 supply_off("/tb/VDD");
    #1;
    u_dut.ar[1] = 4'd1;
    #1;
    if (u_dut.ar[0] !== 4'bx || u_dut.ar[1] !== 4'bx || u_dut.ar[2] !== 4'bx ||
        u_dut.matrix[2][-1] !== 4'bx || u_dut.matrix[0][0] !== 4'd10)
      $fatal(1, "wrong corruption or retention for a parameter-sized array");
    supply_on("/tb/VDD", 1.0);
    #1;
    if (u_dut.ar[1] !== 4'd5) $fatal(1, "the retained cell lost its power-down value");
    u_dut.ar[0] = 4'd2;
    u_dut.ar[1] = 4'd8;
    u_dut.matrix[2][-1] = 4'd6;
    #1;
    if (u_dut.ar[0] !== 4'd2 || u_dut.ar[1] !== 4'd8 || u_dut.matrix[2][-1] !== 4'd6)
      $fatal(1, "array cell was not released on power-up");
    $display("TEST PASS");
    $finish;
  end
endmodule
"#;
    let upf = format!(
        "{SUPPLIES}create_power_domain PD -update -exclude_elements {{u_dut/matrix[0][0]}}\n\
         set_retention keep -domain PD -elements {{u_dut/ar[1]}}\n"
    );
    let text = run("param_array_corruption", src, &upf, None);
    assert!(text.contains("TEST PASS"), "{text}");
}

/// IEEE 1801-2018 §6.20: a nested domain owns its own storage and its own
/// force/release transitions.
#[test]
fn parent_and_child_domains_power_cycle_independently() {
    let src = r#"
module leaf(output logic cq);
  assign cq = 1'b1;
endmodule
module mid;
  logic mreg;
  assign mreg = 1'b1;
  leaf u_leaf(.cq());
endmodule
module tb;
  import UPF::*;
  mid u_mid();
  initial begin
    supply_on("/tb/VDD_P", 1.0); supply_on("/tb/VDD_C", 1.0);
    supply_on("/tb/VSS", 0.0);
    #1 supply_off("/tb/VDD_P");
    #1;
    if (u_mid.mreg !== 1'bx || u_mid.u_leaf.cq !== 1'b1)
      $fatal(1, "powered child was corrupted");
    supply_off("/tb/VDD_C");
    #1 supply_on("/tb/VDD_P", 1.0);
    #1;
    if (u_mid.mreg !== 1'b1 || u_mid.u_leaf.cq !== 1'bx)
      $fatal(1, "parent released a still-off child's corruption");
    supply_on("/tb/VDD_C", 1.0);
    #1;
    if (u_mid.u_leaf.cq !== 1'b1) $fatal(1, "child did not recover");
    $display("TEST PASS");
    $finish;
  end
endmodule
"#;
    let upf = "
set_design_top tb
create_supply_net VDD_P
create_supply_net VDD_C
create_supply_net VSS
create_power_domain PD_PARENT -elements {u_mid}
set_domain_supply_net PD_PARENT -primary_power_net VDD_P -primary_ground_net VSS
create_power_domain PD_CHILD -elements {u_mid/u_leaf}
set_domain_supply_net PD_CHILD -primary_power_net VDD_C -primary_ground_net VSS
";
    let text = run("nested_corruption", src, upf, None);
    assert!(text.contains("TEST PASS"), "{text}");
}

#[test]
fn cached_simulation_reads_changed_nested_power_intent() {
    let dir = std::env::temp_dir().join(format!("xezim_upf_cache_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("case.upf"), "load_upf intent.upf\n").unwrap();
    std::fs::write(
        dir.join("case.sv"),
        r#"
module dut;
  wire q = 1'b1;
endmodule
module tb;
  import UPF::*;
  dut u_dut();
  initial begin
    supply_on("/tb/VDD", 1.0); supply_on("/tb/VSS", 0.0);
    #1 supply_off("/tb/VDD");
    #1 $display("PWR q=%b", u_dut.q);
    $finish;
  end
endmodule
"#,
    ).unwrap();
    let simulate = || {
        Command::new(env!("CARGO_BIN_EXE_xezim"))
            .current_dir(&dir)
            .args(["--cache-dir", "cache", "--simulate", "-s", "tb", "--upf", "case.upf", "case.sv"])
            .output()
            .unwrap()
    };
    std::fs::write(dir.join("intent.upf"), SUPPLIES).unwrap();
    let with_corruption = simulate();
    let no_domain = SUPPLIES.replace("-elements {u_dut}", "-elements {}");
    std::fs::write(dir.join("intent.upf"), no_domain).unwrap();
    let without_corruption = simulate();
    std::fs::remove_dir_all(&dir).unwrap();
    for (run, expected) in [(with_corruption, "PWR q=x"), (without_corruption, "PWR q=1")] {
        let stdout = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success() && stdout.contains(expected), "{stdout}\n{}",
            String::from_utf8_lossy(&run.stderr));
    }
}

#[test]
fn corrupts_parameterized_generate_storage_and_instance_arrays() {
    let src = r#"
module leaf(input logic clk);
  logic q = 1;
  always @(posedge clk) q <= 1;
endmodule
module cluster #(parameter int N = 1)(input logic clk);
  for (genvar i = 0; i < N; i++) begin : bank
    logic state = 1;
    if (i == N-1) begin : selected
      leaf cell_array [0:i] (clk);
    end
  end
endmodule
module tb;
  import UPF::*;
  logic clk = 0;
  cluster #(.N(2)) dut(clk);
  initial begin
    supply_on("/tb/VDD", 1.0);
    supply_on("/tb/VSS", 0.0);
    #1;
    if (dut.bank[1].state !== 1 || dut.bank[1].selected.cell_array[1].q !== 1)
      $fatal(1, "power-up state");
    supply_off("/tb/VDD");
    #1;
    if (dut.bank[0].state !== 1'bx || dut.bank[1].state !== 1'bx ||
        dut.bank[1].selected.cell_array[0].q !== 1'bx ||
        dut.bank[1].selected.cell_array[1].q !== 1'bx)
      $fatal(1, "generated storage stayed powered");
    $display("TEST PASS");
    $finish;
  end
endmodule
"#;
    let upf = "
set_design_top tb
create_supply_net VDD
create_supply_net VSS
create_power_domain PD -elements {dut}
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
";
    let log = super::isolation_root_domain::run("generated_storage", src, upf, None);
    assert!(log.contains("TEST PASS"), "{log}");
}

/// IEEE 1801 §4.4 and IEEE 1800 §6.20.2 and §27.5.
#[test]
fn corrupts_generate_branch_selected_by_converted_parameter() {
    let src = r#"
module dut;
  parameter bit P = 2;  // bit: 2 converts to 0
  if (P) begin : g1
    logic a;
  end else begin : g0
    logic b;
  end
endmodule
module tb;
  import UPF::*;
  dut u_dut();
  initial begin
    void'(supply_on("/tb/VDD", 1.0)); void'(supply_on("/tb/VSS", 0.0));
    #1 u_dut.g0.b = 1'b1;
    #1 void'(supply_off("/tb/VDD"));
    #1 $display("P=%0d g0.b=%b", u_dut.P, u_dut.g0.b);
    $finish;
  end
endmodule
"#;
    let text = run("corrupts_generate_branch_selected_by_converted_parameter", src, SUPPLIES, None);
    assert!(text.contains("P=0 g0.b=x"), "{text}");
}

/// IEEE 1801 §4.4 and IEEE 1800 §23.9 and §27.4.
#[test]
fn corrupts_rows_bounded_by_a_shadowing_generate_parameter() {
    let src = r#"
module dut;
  localparam int N = 1;
  if (1) begin : blk
    localparam int N = 2;
    for (genvar i = 0; i < N; i++) begin : g
      logic s;
    end
  end
endmodule
module tb;
  import UPF::*;
  dut u_dut();
  initial begin
    void'(supply_on("/tb/VDD", 1.0)); void'(supply_on("/tb/VSS", 0.0));
    #1 u_dut.blk.g[0].s = 1'b1; u_dut.blk.g[1].s = 1'b1;
    #1 void'(supply_off("/tb/VDD"));
    #1 $display("g[0].s=%b g[1].s=%b", u_dut.blk.g[0].s, u_dut.blk.g[1].s);
    $finish;
  end
endmodule
"#;
    let text = run("corrupts_rows_bounded_by_a_shadowing_generate_parameter", src, SUPPLIES, None);
    assert!(text.contains("g[0].s=x g[1].s=x"), "{text}");
}

/// IEEE 1801 §4.4 and IEEE 1800 §7.4.2. A fixed array with a
/// parameterized size retains its element storage when power is removed.
#[test]
fn corrupts_elements_of_an_identifier_sized_fixed_array() {
    let src = r#"
module dut #(parameter int N = 2); logic [3:0] a[N]; endmodule
module tb;
  import UPF::*;
  dut #(.N(3)) u_dut();
  initial begin
    supply_on("/tb/VDD",1.0); supply_on("/tb/VSS",0.0);
    #1 u_dut.a[0]=5; u_dut.a[2]=6;
    #1 supply_off("/tb/VDD");
    #1 $display("T|a=%h %h", u_dut.a[0], u_dut.a[2]);
    $finish;
  end
endmodule
"#;
    let text = run("identifier_sized_fixed_array", src, SUPPLIES, None);
    assert!(text.contains("T|a=x x"), "{text}");
}

/// IEEE 1801 §6.49, §9.7: save all packed bits and leave continuous outputs driven.
#[test]
fn retention_restores_full_typedef_width_without_overwriting_drivers() {
    let source = r#"
package p; typedef logic [63:0] word_t; typedef struct packed { word_t a; } s_t; endpackage
module leaf(input logic clk, save, restore, en, input logic [63:0] d, output logic q);
  import p::*;
  s_t s; word_t [1:0] v; logic r;
  always_ff @(posedge clk) begin s.a <= d; v <= {d, d}; r <= d[0]; end
  if (1) begin : output_driver
    assign q = r ^ en;
  end
endmodule
module tb;
  import UPF::*;
  logic clk=0, save=0, restore=0, en=0, q;
  logic [63:0] d = 64'h1234_5678_9abc_def0;
  leaf u_dut(clk, save, restore, en, d, q);
  initial begin
    #1; void'(supply_on("/tb/VDD",1.0)); void'(supply_on("/tb/VSS",0.0));
    #2 clk=1; #2 clk=0;
    #1 save=1; #1 save=0;
    $display("BEFORE s=%h v=%h q=%b", u_dut.s, u_dut.v, q);
    #1 en=1; d = 64'hdead_beef_cafe_0010;
    #1 clk=1; #1 clk=0;
    #1 $display("EN1 q=%b (r^en=%b)", q, u_dut.r ^ en);
    #1 restore=1; #1 restore=0;
    #1 $display("AFTER s=%h v=%h q=%b (r^en=%b)", u_dut.s, u_dut.v, q, u_dut.r ^ en);
    $finish;
  end
endmodule
"#;
    let intent = r#"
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
set_retention R -domain PD -elements {u_dut} -save_signal {u_dut/save posedge} -restore_signal {u_dut/restore posedge}
"#;
    let text = run("retention_restores_full_typedef_width_without_overwriting_drivers", source, intent, None);
    assert!(text.contains("AFTER s=123456789abcdef0 v=123456789abcdef0123456789abcdef0 q=1 (r^en=1)"), "{text}");
}

/// IEEE 1801 §6.41: output isolation selects the actual lane for each generate instance.
#[test]
fn isolation_folds_actual_indices_in_the_instantiation_scope() {
    let source = r#"
module leaf(input logic d, output logic q);
  assign q = d;
endmodule
module tb;
  import UPF::*;
  logic iso=0; logic [1:0] bus; logic [1:0] flat; logic d=1;
  for (genvar i=0; i<2; i++) begin : g
    leaf u_l(.d(d), .q(bus[i]));
  end
  leaf u_f(.d(d), .q(flat[0]));
  initial begin
    #1; void'(supply_on("/tb/VDD",1.0)); void'(supply_on("/tb/VSS",0.0));
    #1 $display("BEFORE bus=%b flat0=%b", bus, flat[0]);
    #1 iso=1;
    #1 $display("ISO bus=%b flat0=%b", bus, flat[0]);
    $finish;
  end
endmodule
"#;
    let intent = r#"
upf_version 3.1
set_design_top tb
create_supply_net VDD
create_supply_port VDD -direction in
connect_supply_net VDD -ports VDD
create_supply_net VSS
create_supply_port VSS -direction in
connect_supply_net VSS -ports VSS
create_power_domain PD -elements {g[0]/u_l g[1]/u_l u_f}
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
set_isolation ISO -domain PD -applies_to outputs -clamp_value 0 -isolation_signal iso -isolation_sense high
"#;
    let text = run("isolation_folds_actual_indices_in_the_instantiation_scope", source, intent, None);
    assert!(text.contains("BEFORE bus=11 flat0=1"), "{text}");
    assert!(text.contains("ISO bus=00 flat0=0"), "{text}");
}

/// IEEE 1801 §6.21: a supply port can share a name with another supply net.
#[test]
fn supply_port_alias_does_not_redeclare_the_physical_net() {
    let source = r#"
module leaf(output logic q);
  assign q = 1;
endmodule
module tb;
  import UPF::*;
  logic q;
  leaf u_dut(q);
  initial begin
    void'(supply_on("/tb/P",1.0)); void'(supply_on("/tb/VSS",0.0));
    #1 $display("ON q=%b N=%0d", q, get_supply_on_state("/tb/N"));
    void'(supply_off("/tb/P"));
    #1 $display("OFF q=%b N=%0d", q, get_supply_on_state("/tb/N"));
    $finish;
  end
endmodule
"#;
    let intent = r#"
upf_version 3.1
set_design_top tb
create_supply_net P
create_supply_net N
create_supply_port P -direction in
connect_supply_net N -ports P
create_supply_net VSS
create_supply_port VSS -direction in
connect_supply_net VSS -ports VSS
create_power_domain PD -elements {u_dut}
set_domain_supply_net PD -primary_power_net N -primary_ground_net VSS
"#;
    let text = run("supply_port_alias_does_not_redeclare_the_physical_net", source, intent, None);
    assert!(text.contains("ON q=1 N=1"), "{text}");
    assert!(text.contains("OFF q=x N=0"), "{text}");
}
