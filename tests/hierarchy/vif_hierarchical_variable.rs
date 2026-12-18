//! §23.6, §25.9: a virtual-interface variable is a variable, and a
//! hierarchical name reaches any variable. `top.vif = a;` from another
//! instance binds `top`'s variable as `vif = a;` in `top` does, and a member
//! reached through a vif named hierarchically (`hb.v.d`, `top.vif.d`,
//! `$root.top.vif.d`) is the bound instance's member. xezim stored the
//! interface's bits into the variable instead (`top.vif == null` read x and
//! writes through it reached nothing), and `hb.v.d` wrote nothing.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).expect("simulate");
    sim.output
        .iter()
        .map(|o| o.message.trim_end().to_string())
        .filter(|l| l.starts_with("T|"))
        .collect()
}

#[test]
fn hierarchical_write_binds_top_vif_and_child_vif_member() {
    let src = r#"
interface ifc (); logic [7:0] d; endinterface
module helper (ifc a);
  virtual ifc v;
  initial begin
    v = a;
    top.vif = a;
    $display("T|helper null %0d", top.vif == null);
  end
endmodule
module top;
  ifc x();
  virtual ifc vif;
  helper hb (.a(x));
  initial begin
    #1;
    $display("T|top null %0d", vif == null);
    if (vif != null) vif.d = 8'h11;
    #1 $display("T|via top.vif %h", x.d);
    hb.v.d = 8'h22;
    #1 $display("T|via hb.v %h", x.d);
  end
endmodule
"#;
    assert_eq!(
        lines(src),
        ["T|helper null 0", "T|top null 0", "T|via top.vif 11", "T|via hb.v 22"]
    );
}

#[test]
fn hierarchical_vif_elements_rebinding_and_root_paths() {
    let src = r#"
interface ifc (); logic [7:0] d; endinterface
module helper (ifc a[2]);
  initial begin
    top.vifs[0] = a[0];
    top.vifs[1] = a[1];
  end
endmodule
module top;
  ifc x[2]();
  ifc y();
  virtual ifc vifs[2];
  virtual ifc vif;
  helper hb (.a(x));
  initial begin
    #1;
    $display("T|elements null %0d %0d", vifs[0] == null, vifs[1] == null);
    vifs[0].d = 8'h01; vifs[1].d = 8'h02;
    #1 $display("T|elements %h %h", x[0].d, x[1].d);
    top.vif = x[0];
    top.vif.d = 8'h55;
    #1 $display("T|top.vif.d %h", x[0].d);
    top.vif = y;
    top.vif.d = 8'h66;
    #1 $display("T|rebound %h %h", y.d, x[0].d);
    $root.top.vif.d = 8'h77;
    #1 $display("T|root %h", y.d);
  end
endmodule
"#;
    assert_eq!(
        lines(src),
        [
            "T|elements null 0 0",
            "T|elements 01 02",
            "T|top.vif.d 55",
            "T|rebound 66 55",
            "T|root 77",
        ]
    );
}
