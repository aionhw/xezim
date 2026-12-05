//! IEEE 1800-2023 §25.5.4 (#1759): a module connected through a modport
//! (`bus_if.mp`) may only access interface signals listed in that modport;
//! reading, writing, or waiting on an omitted signal is rejected at
//! elaboration, while interface parameters/localparams remain accessible.

#[test]
fn modport_omitted_signal_is_rejected() {
    let src = r#"
interface bus_if;
  logic clk = 0;
  logic [7:0] data;
  modport mp (output data);
endinterface

module consumer(bus_if.mp b);
  logic x;
  assign x = b.clk;
endmodule

module top;
  bus_if u_if();
  consumer u_c(u_if.mp);
endmodule
"#;
    let err = xezim::simulate(src, 10)
        .err()
        .expect("reading signal omitted from modport must fail elaboration");
    assert!(
        err.contains("clk") && err.contains("modport"),
        "unexpected error: {err}"
    );
}

#[test]
fn modport_allows_interface_parameter_access() {
    let src = r#"
interface bus_if #(parameter int W = 8);
  logic [W-1:0] data;
  modport mp (output data);
endinterface

module producer(bus_if.mp b);
  initial begin
    b.data = 8'h5a;
    $display("PARAM_W=%0d", b.W);
  end
endmodule

module top;
  bus_if #(8) u_if();
  producer u_p(u_if.mp);
  initial #1 $display("DATA=%0h", u_if.data);
endmodule
"#;
    let sim = xezim::simulate(src, 10).expect("interface parameter through modport should pass");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(lines.contains(&"PARAM_W=8"), "got: {lines:?}");
    assert!(lines.contains(&"DATA=5a"), "got: {lines:?}");
}
