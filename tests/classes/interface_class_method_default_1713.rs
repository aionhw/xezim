//! §8.26.8: a method called through an interface-class handle binds an omitted
//! argument to the interface class's `pure virtual` declaration's default (the
//! value of the constant expression must be the same for all implementing
//! classes), not to the resolved concrete override's default. It resolved the
//! call directly on the implementing class and bound `0` (or the concrete
//! default) instead (#1713 item 19). Expected C| lines are the reference
//! simulator's.

use xezim::simulate;

const SRC: &str = r#"
interface class IA;
  localparam int KA = 10;
  pure virtual function int fa(int x = KA);
  pure virtual function int fb(int a, int b = KA + 2);
endclass
class ImplDefault implements IA;
  virtual function int fa(int x = 7); return x; endfunction
  virtual function int fb(int a, int b = 0); return a * 100 + b; endfunction
endclass
class ImplNoDefault implements IA;
  virtual function int fa(int x); return x + 1; endfunction
  virtual function int fb(int a, int b); return a * 100 + b; endfunction
endclass
module top;
  IA ia1, ia2;
  ImplDefault d;
  ImplNoDefault nd;
  initial begin
    d = new; nd = new;
    ia1 = d; ia2 = nd;
    $display("C|a %0d %0d", ia1.fa(), ia1.fb(1));
    $display("C|b %0d %0d", ia2.fa(), ia2.fb(2));
    $display("C|c %0d %0d", d.fa(), d.fb(3));
  end
endmodule
"#;

#[test]
fn interface_class_handle_binds_interface_method_defaults() {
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
            "C|a 10 112",
            "C|b 11 212",
            "C|c 7 300",
        ]
    );
}