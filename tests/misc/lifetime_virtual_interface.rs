//! §6.21 with §25.9: a lifetime qualifies a virtual-interface local
//! variable — `automatic virtual <iface> v = vif;` (and `static virtual
//! …`, the `interface` keyword, a parameter list, a modport). The
//! declaration used to be parse-rejected at `virtual`, which also left
//! no spelling that satisfied the §6.21 explicit-lifetime rule for such
//! a local in a static subroutine.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100).expect("simulate");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn automatic_and_static_virtual_interface_locals() {
    let o = lines(
        r#"
interface alert_if #(int W = 8)();
  logic [W-1:0] ping;
  modport mp(output ping);
endinterface
class c;
  virtual alert_if vif;
  task t();
    automatic virtual alert_if v = vif;
    automatic virtual interface alert_if #(8).mp w = vif;
    static virtual alert_if s;
    v.ping = 8'h5a;
    $display("T|auto %h %h", v.ping, w.ping);
    if (s == null) s = vif;
    s.ping = 8'ha5;
    $display("T|static %h", vif.ping);
  endtask
endclass
module tb;
  alert_if i();
  c h = new();
  initial begin
    h.vif = i;
    h.t();
    $display("T|seen %h", i.ping);
  end
endmodule
"#,
    );
    for want in ["T|auto 5a 5a", "T|static a5", "T|seen a5"] {
        assert!(o.iter().any(|l| l == want), "missing `{want}`: {o:?}");
    }
}

/// The bare spelling keeps its §6.21 reading: implicitly static in a
/// static subroutine, so the explicit lifetime above is what admits it.
#[test]
fn bare_virtual_interface_local_stays_implicitly_static() {
    let err = xezim::simulate(
        r#"
interface alert_if; logic ping; endinterface
module tb;
  alert_if i();
  task t();
    virtual alert_if v = i;
    $display("T|bare %b", v.ping);
  endtask
  initial t();
endmodule
"#,
        100,
    )
    .err()
    .expect("bare virtual local in a static task");
    assert!(err.contains("implicitly static"), "{err}");
}

/// §6.21: an `automatic virtual` local in a module-level static task
/// binds afresh on each call, while a `static virtual` local in a
/// class task keeps its first binding across calls — whether bound by
/// a null-check assignment or by its initializer, which runs once —
/// even after the source handle is rebound to another instance.
#[test]
fn static_virtual_interface_local_persists_across_calls() {
    let o = lines(
        r#"
interface alert_if;
  logic [7:0] ping;
endinterface
class c;
  virtual alert_if vif;
  task t();
    static virtual alert_if s;
    if (s == null) s = vif;
    s.ping = s.ping + 1;
  endtask
  task u();
    static virtual alert_if s = vif;
    s.ping = s.ping + 1;
  endtask
endclass
module tb;
  alert_if i1();
  alert_if i2();
  c h = new();
  task mt();
    automatic virtual alert_if v = i1;
    v.ping = 8'h11;
  endtask
  initial begin
    mt();
    mt();
    $display("T|auto-static %h", i1.ping);
    i1.ping = 0;
    h.vif = i1;
    h.t();
    h.vif = i2;
    h.t();
    $display("T|persist %h %h", i1.ping, i2.ping);
    h.vif = i1;
    h.u();
    h.vif = i2;
    h.u();
    $display("T|init-once %h %h", i1.ping, i2.ping);
  end
endmodule
"#,
    );
    for want in ["T|auto-static 11", "T|persist 02 xx", "T|init-once 04 xx"] {
        assert!(o.iter().any(|l| l == want), "missing `{want}`: {o:?}");
    }
}
