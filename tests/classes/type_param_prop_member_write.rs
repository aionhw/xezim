//! §8.25: a bare-name member write through an INHERITED property typed by a
//! class type parameter — UVM's `uvm_driver #(REQ)` declares `REQ req;` and a
//! driver does `req.data = vif.rdata;` — was silently dropped. The
//! property's declared type comes back as the parameter's name (`REQ`),
//! which is no class, so the write path never found the object; reads and
//! `this.req.data = ...` were unaffected. The parameter is now resolved
//! through the extends chain to the specialization's class.

use xezim::simulate;

fn out(src: &str) -> Vec<String> {
    let sim = simulate(src, 1000).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

fn expect(o: &[String], want: &[&str]) {
    for w in want {
        assert!(o.iter().any(|l| l == w), "expected {w:?} in:\n{o:#?}");
    }
}

#[test]
fn bare_write_through_type_param_property() {
    let o = out(r#"
class seq_item_base; int id; endclass
class item extends seq_item_base; bit [31:0] data; endclass
class drv_base #(type REQ = seq_item_base); REQ req; endclass
class drv extends drv_base #(item);
  function void f(bit [31:0] v);
    req.data = v;          $display("bare %h", req.data);
    req.id = 7;            $display("id %0d", req.id);
  endfunction
  task t(bit [31:0] v);
    #1 req.data = v;       $display("task %h", this.req.data);
  endtask
endclass
module top;
  initial begin
    drv d = new(); d.req = new();
    d.f(32'hE0);
    $display("outside %h", d.req.data);
    d.t(32'hB2);
  end
endmodule
"#);
    expect(
        &o,
        &["bare 000000e0", "id 7", "outside 000000e0", "task 000000b2"],
    );
}

/// A different process parked with a same-named local of an unrelated class
/// must not redirect the write.
#[test]
fn bare_write_through_type_param_property_with_parked_namesake() {
    let o = out(r#"
class item; bit [31:0] data; endclass
class other; int unused; endclass
class base #(type REQ = int); REQ req; endclass
class parker; task run(); other req; #100; endtask endclass
class drv extends base #(item);
  task t(bit [31:0] v); #1; req.data = v; $display("parked %h", req.data); endtask
endclass
module top;
  initial begin
    drv c = new(); parker p = new();
    c.req = new();
    fork p.run(); join_none
    c.t(32'hC3);
  end
endmodule
"#);
    expect(&o, &["parked 000000c3"]);
}

/// §8.25, §8.25.1: the same write in a method of the parameterized BASE run
/// on a subclass that binds the parameter (`class agent extends
/// base_agent #(cfg_t, drv_t)`, as every OpenTitan UVM agent has). The
/// binding was looked for from the method's class with the leaf's
/// bindings, which hold none of the base's parameters, so with `DRIVER_T`
/// bound to a typedef of a specialization `driver.cfg = cfg` was dropped and
/// the driver ran with a null configuration. A subclass's own parameter of
/// the same name does not stand for the base's.
#[test]
fn base_method_write_through_type_param_bound_by_subclass() {
    let o = out(r#"
class my_cfg; bit flag = 1; endclass
class base_drv #(type CFG_T = int); CFG_T cfg; int k; endclass
typedef base_drv #(my_cfg) drv_t;
class host_drv extends drv_t; endclass
class base_agent #(type CFG_T = int, type DRIVER_T = int);
  CFG_T cfg;
  DRIVER_T driver;
  function void build(host_drv h);
    cfg = new();
    driver = h;
    driver.cfg = cfg;
    driver.k = 7;
  endfunction
endclass
class agent_td   extends base_agent #(my_cfg, drv_t); endclass
class agent_spec extends base_agent #(my_cfg, base_drv #(my_cfg)); endclass
class agent_own #(type DRIVER_T = int) extends base_agent #(my_cfg, drv_t); endclass
module top;
  initial begin
    agent_td a = new();
    agent_spec b = new();
    agent_own #(my_cfg) c = new();
    base_agent #(my_cfg, drv_t) d = new();
    host_drv h1 = new(), h2 = new(), h3 = new(), h4 = new();
    a.build(h1); b.build(h2); c.build(h3); d.build(h4);
    $display("td %0d %0d", h1.cfg != null, h1.k);
    $display("spec %0d %0d", h2.cfg != null, h2.k);
    $display("own %0d %0d", h3.cfg != null, h3.k);
    $display("plain %0d %0d", h4.cfg != null, h4.k);
  end
endmodule
"#);
    expect(&o, &["td 1 7", "spec 1 7", "own 1 7", "plain 1 7"]);
}
