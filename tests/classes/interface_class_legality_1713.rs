//! Item 20 (§8.26) of #1713: illegal-construct-in-interface-class legality
//! checks that xezim silently accepted. IEEE 1800-2023 §8.26.1–§8.26.3,
//! §8.26.7 restrict an interface class body to `pure virtual` method
//! prototypes (plus constants/typedefs); data properties, method bodies,
//! constraint blocks, covergroups, nested classes, a literal `implements`
//! clause, and `extends` to a non-interface class are all illegal. The
//! reference simulator (Questa) rejects each of these, byte-for-byte.

use xezim::simulate;

#[track_caller]
fn rejects(src: &str, needle: &str) {
    let msg = simulate(src, 10).err().unwrap_or_else(|| {
        panic!("expected elaboration error containing '{needle}', but simulation succeeded")
    });
    assert!(
        msg.contains(needle),
        "expected error containing '{needle}', got: {msg}"
    );
}

#[test]
fn data_property_in_interface_class() {
    rejects(
        "interface class I; int p; pure virtual function void f(); endclass
module top; initial $display(1); endmodule",
        "Property 'p' cannot be declared in interface class",
    );
}

#[test]
fn covergroup_in_interface_class() {
    rejects(
        "interface class I; covergroup cg; endgroup pure virtual function void f(); endclass
module top; initial $display(1); endmodule",
        "cannot be declared in interface class",
    );
}

#[test]
fn method_body_in_interface_class() {
    rejects(
        "interface class I; function void f(); endfunction endclass
module top; initial $display(1); endmodule",
        "must be pure virtual",
    );
}

#[test]
fn constraint_in_interface_class() {
    rejects(
        "interface class I; constraint c; endclass
module top; initial $display(1); endmodule",
        "cannot be declared in interface class",
    );
}

#[test]
fn literal_implements_in_interface_class() {
    rejects(
        "interface class IA; pure virtual function void f(); endclass
interface class IB implements IA; pure virtual function void g(); endclass
module top; initial $display(1); endmodule",
        "may not have an implements specification",
    );
}

#[test]
fn extends_non_interface_class() {
    rejects(
        "class BaseC; endclass
interface class I extends BaseC; pure virtual function void f(); endclass
module top; initial $display(1); endmodule",
        "cannot extend non-interface class",
    );
}

#[test]
fn nested_class_in_interface_class() {
    rejects(
        "interface class I; class Inner; int x; endclass pure virtual function void f(); endclass
module top; initial $display(1); endmodule",
        "Nested class",
    );
}

#[test]
fn nested_class_in_module_scope_interface_class() {
    rejects(
        "module top;
  interface class I; class Inner; endclass pure virtual function void f(); endclass
  initial $display(1);
endmodule",
        "Nested class",
    );
}

// Legal under §8.26: constants, `pure virtual task`/`function` prototypes
// (called through an implementing class), and multi-`extends` base lists.
#[track_caller]
fn accepts_and_runs(src: &str, expect: &str) {
    let sim = simulate(src, 100).expect("elaborate + run");
    assert!(
        sim.output.iter().any(|o| o.message.contains(expect)),
        "expected output containing '{expect}', got {:?}",
        sim.output
    );
}

#[test]
fn localparam_and_pure_virtual_task_are_legal() {
    accepts_and_runs(
        "interface class IA;
  localparam int KA = 10;
  pure virtual task t();
  pure virtual function int fa(int x = KA);
endclass
class Impl implements IA;
  virtual task t(); endtask
  virtual function int fa(int x = 7); return x; endfunction
endclass
module top; initial begin IA ia; Impl d = new; ia = d; ia.t(); d.fa(); $display(\"T ok %0d\", ia.fa()); end endmodule",
        "T ok",
    );
}

#[test]
fn multi_extends_base_list_is_legal() {
    accepts_and_runs(
        "interface class IA; pure virtual function void f(); endclass
interface class IB; pure virtual function void g(); endclass
interface class IC extends IA, IB; pure virtual function void h(); endclass
class C implements IC;
  virtual function void f(); endfunction
  virtual function void g(); endfunction
  virtual function void h(); endfunction
endclass
module top; initial begin C c = new; $display(\"T ok\"); end endmodule",
        "T ok",
    );
}