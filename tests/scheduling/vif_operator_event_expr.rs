//! IEEE 1800-2017 §9.4.2, §25.9: an event control on an operator expression
//! of virtual-interface members (`@(posedge vif.clk && vif.en)`) waits for
//! the expression's edge on the bound instance. It armed on no signal and
//! returned at once.

#[test]
fn event_on_operator_expression_of_vif_members_waits() {
    let src = r#"
interface voe_if;
  logic clk = 0, en = 1, z = 0;
  initial #3 forever #20 clk = ~clk;
endinterface
class voe_drv;
  virtual voe_if vif;
  task run();
    @(posedge vif.clk);
    $display("VOE first t=%0t", $time);
    @(posedge vif.clk && vif.en);
    $display("VOE and t=%0t", $time);
    @(negedge (!vif.clk));
    $display("VOE not t=%0t", $time);
    @(posedge (vif.clk | vif.z));
    $display("VOE or t=%0t", $time);
  endtask
  task never();
    @(posedge (vif.z && vif.en));
    $display("VOE never t=%0t", $time);
  endtask
endclass
module voe;
  voe_if m();
  initial begin
    voe_drv d;
    d = new();
    d.vif = m;
    fork d.run(); d.never(); join_none
    #200 $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 1000).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    for want in ["VOE first t=23", "VOE and t=63", "VOE not t=103", "VOE or t=143"] {
        assert!(lines.contains(&want), "missing {want}: {lines:?}");
    }
    assert!(!lines.iter().any(|l| l.starts_with("VOE never")), "{lines:?}");
}
