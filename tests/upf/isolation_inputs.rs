use super::isolation_root_domain::run;

/// IEEE 1801 §6.41 and §9.8: one receiver is isolated when the control is
/// active or unknown, even when other receivers share the actual.
#[test]
fn isolated_input_keeps_its_own_storage_and_follows_the_driver_after_release() {
    let src = r#"
module dut(input logic [3:0] a, output logic [3:0] y);
  assign y = a;
endmodule
module tb;
  import UPF::*;
  logic [3:0] data = 4'ha;
  logic iso = 1;
  wire [3:0] y1, y2, y3;
  dut u1(.a(data), .y(y1));
  dut u2(data, y2);
  dut u3(.a({data[1:0], data[3:2]}), .y(y3));
  initial begin
    supply_on("/tb/VDD", 1.0); supply_on("/tb/VSS", 0.0);
    #1;
    if (data !== 4'ha || u1.a !== 4'h0 || y1 !== 4'h0 || u2.a !== 4'ha ||
        y2 !== 4'ha || u3.a !== 4'h0 || y3 !== 4'h0)
      $fatal(1, "clamp escaped an isolated receiver or missed an expression actual");
    iso = 1'bx;
    #1;
    if (u1.a !== 4'bx || u3.a !== 4'bx || data !== 4'ha || y2 !== 4'ha)
      $fatal(1, "unknown control affected the shared driver");
    data = 4'h6;
    #1 iso = 0;
    #1;
    if (u1.a !== 4'h6 || y1 !== 4'h6 || y2 !== 4'h6 || u3.a !== 4'h9 || y3 !== 4'h9)
      $fatal(1, "release did not restore the current driver values");
    data = 4'hd;
    #1;
    if (y1 !== 4'hd || y2 !== 4'hd || y3 !== 4'h7)
      $fatal(1, "inputs did not track subsequent driver changes");
    $display("TEST PASS");
    $finish;
  end
endmodule
"#;
    let upf = "
set_design_top tb
create_supply_net VDD
create_supply_net VSS
create_power_domain PD -elements {u1 u3}
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
set_isolation in_iso -domain PD -applies_to inputs -clamp_value 0 -isolation_signal iso -isolation_sense high
";
    let text = run("isolation_inputs", src, upf, None);
    assert!(text.contains("TEST PASS"), "{text}");
}

/// IEEE 1801 §6.41: isolation of an unpacked input port clamps each of its
/// elements. A scope-relative strategy selects one elaborated instance.
#[test]
fn isolates_an_unpacked_array_on_one_scoped_receiver() {
    let src = r#"
module cluster #(parameter int N = 1)(
  input logic ctrl, input logic [3:0] data[0:N-1], output logic [3:0] q);
  assign q = data[0] ^ data[1];
endmodule
module tb;
  import UPF::*;
  logic ctrl = 0;
  logic [3:0] data[0:1] = '{4'h1, 4'h2};
  wire [3:0] q0, q1;
  cluster #(.N(2)) p0(.ctrl(ctrl), .data(data), .q(q0));
  cluster #(.N(2)) p1(.ctrl(ctrl), .data(data), .q(q1));
  initial begin
    supply_on("/tb/p0/VDD", 1.0); supply_on("/tb/p0/VSS", 0.0);
    #1;
    if (p0.data[0] !== 4'hf || p0.data[1] !== 4'hf ||
        p1.data[0] !== 4'h1 || p1.data[1] !== 4'h2 || q0 !== 4'h0 || q1 !== 4'h3)
      $fatal(1, "scoped isolation did not clamp the selected array");
    ctrl = 1;
    #1;
    if (p0.data[0] !== 4'h1 || p0.data[1] !== 4'h2 || q0 !== 4'h3 || q1 !== 4'h3)
      $fatal(1, "array input did not release");
    ctrl = 1'bz;
    #1;
    if (p0.data[0] !== 4'bx || p0.data[1] !== 4'bx || q1 !== 4'h3)
      $fatal(1, "unknown control was not confined to the isolated array");
    $display("TEST PASS");
    $finish;
  end
endmodule
"#;
    let upf = "
set_design_top cluster
create_supply_net VDD
create_supply_net VSS
create_power_domain PD -elements {.}
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
set_isolation in_iso -domain PD -elements {data} -applies_to inputs -clamp_value 1 -isolation_signal ctrl -isolation_sense low
";
    let text = run("scoped_array_isolation", src, upf, Some("/tb/p0"));
    assert!(text.contains("TEST PASS"), "{text}");
}
