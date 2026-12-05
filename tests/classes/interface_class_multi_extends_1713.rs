//! §8.26: an interface class may extend MULTIPLE interface classes
//! (`interface class IAB extends IA, IB;`). Previously only the first base
//! was honored (#1713 item 18): the extra bases were parsed and silently
//! dropped from the AST, so `IAB::KB` (a constant on `IB`) was unresolved and
//! `$cast` to the second extended interface failed. Now every extended
//! interface is reachable for constant, method and cast/virtuality purposes,
//! including transitively through a mid interface. Expected C| lines are the
//! reference simulator's.

use xezim::simulate;

const SRC: &str = r#"
interface class IA;
  pure virtual function int va();
  localparam int KA = 11;
endclass
interface class IB;
  pure virtual function int vb();
  localparam int KB = 22;
endclass
interface class IC;
  pure virtual function int vc();
  localparam int KC = 33;
endclass
// Directly multi-extends three interface classes.
interface class IABC extends IA, IB, IC;
endclass
// Transitive: extends an interface class that itself multi-extends.
interface class IMid extends IABC;
endclass
class ImplM implements IMid;
  virtual function int va(); return 1; endfunction
  virtual function int vb(); return 2; endfunction
  virtual function int vc(); return 3; endfunction
endclass
module top;
  ImplM im;
  IB ib;
  IC ic;
  initial begin
    im = new;
    ib = im;
    ic = im;
    $display("C|methods %0d %0d %0d", im.va(), im.vb(), im.vc());
    $display("C|consts %0d %0d %0d %0d",
             IABC::KA, IABC::KB, IABC::KC, IMid::KC);
    $display("C|cast %0d %0d %0d", $cast(ib, im), $cast(ic, im), ib.vb());
  end
endmodule
"#;

#[test]
fn interface_class_multi_extends() {
    let lines: Vec<String> = simulate(SRC, 100)
        .expect("simulate")
        .output
        .iter()
        .map(|l| l.message.clone())
        .filter(|m| m.starts_with("C|"))
        .collect();
    assert_eq!(
        lines,
        [
            "C|methods 1 2 3",
            "C|consts 11 22 33 33",
            "C|cast 1 1 2",
        ]
    );
}