//! §6.21, §13.3: an automatic task's local keeps its declared type while
//! another process waits inside a task whose formal has the same name.
//!
//! The type data of a variable (declared type, class type, packed struct
//! layout) is kept in tables keyed by the bare name and shared by every
//! process. A local's entries are put back when its process resumes, but only
//! when another LOCAL displaced them: a formal's registration on call entry
//! (and its caller's entries restored on return) went unnoticed, so the
//! local still counted as installed. Here the driver re-enters
//! `get_next_item(output T1 t)` and parks there with `t` a class handle; the
//! monitor's `txn_t t;` (a packed struct) then read as `class item` on every
//! later iteration, and under UVM its whole value read as zero.

use xezim::simulate;

const SRC: &str = r#"
package txn_pkg;
  typedef struct packed { bit [7:0] addr; bit [31:0] data; } txn_t;
endpackage
interface bfm_if;
  import txn_pkg::*;
  task automatic pin_monitor();
    txn_t t;
    repeat (4) begin
      #5;
      t.addr = 8'h20; t.data = 32'hcafe;
      $display("M %h %h %s", t, t.addr, $typename(t));
    end
  endtask
endinterface
class item; bit [7:0] addr; endclass
class port #(type T1 = int);
  mailbox #(T1) m = new();
  virtual task get_next_item(output T1 t);
    m.get(t);
  endtask
endclass
class drv #(type REQ = int);
  port #(REQ) p = new;
  REQ req;
  task run();
    forever begin
      p.get_next_item(req);
      $display("D got %0d %s", req.addr, $typename(req));
    end
  endtask
endclass
module top;
  bfm_if bfm();
  drv #(item) d = new;
  initial begin
    item i1 = new, i2 = new;
    i1.addr = 1; i2.addr = 2;
    fork d.run(); bfm.pin_monitor(); join_none
    #7 d.p.m.put(i1);
    #6 d.p.m.put(i2);
  end
  initial begin #30 $finish; end
endmodule
"#;

#[test]
fn parked_class_formal_does_not_retype_another_process_struct_local() {
    let sim = simulate(SRC, 1000).expect("simulate failed");
    let msgs: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    let m = "M 200000cafe 20 struct packed{bit[7:0] addr;bit[31:0] data;}txn_pkg::txn_t";
    assert_eq!(
        msgs,
        [m, "D got 1 class item", m, "D got 2 class item", m, m],
        "output={msgs:?}"
    );
}
