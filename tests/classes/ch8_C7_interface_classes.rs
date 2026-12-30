//! IEEE 1800-2023 Chapter 8 — Interface Classes (Wave 3, Item C7).
//!
//! Two regressions:
//!
//! 1. Typedefs inherited through interface-class `extends` bases (including
//!    multi-`extends`, and `implements #(params)` parameterization) resolve
//!    to the substituted width — `$bits(ext_if::wide_t)`, `$bits(M::a_t)`,
//!    `$bits(M::b_t)` — both at runtime and in an elaboration-time
//!    `localparam` initializer.
//! 2. Virtual dispatch through an abstract-implemented interface: a concrete
//!    subclass of an abstract class chain that `implements` an interface with
//!    a pure virtual method resolves the inherited virtual method.

use xezim::simulate;

fn t_lines(src: &str) -> Vec<String> {
    simulate(src, 60)
        .expect("simulate failed")
        .output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect()
}

/// A typedef inherited through a single interface-class `extends` base keeps
/// the base's substituted width (`word_t` from `base_if #(16)`).
#[test]
fn interface_extends_typedef_width() {
    let src = r#"
interface class base_if #(int W = 8);
  typedef logic [W-1:0] word_t;
endclass
interface class ext_if extends base_if #(16);
  typedef word_t wide_t;
endclass
module top;
  initial begin
    $display("T|wide_t=%0d", $bits(ext_if::wide_t));
  end
endmodule
"#;
    assert_eq!(t_lines(src), ["T|wide_t=16"]);
}

/// The inherited typedef width also resolves in an elaboration-time
/// `localparam` initializer, not just at runtime.
#[test]
fn interface_extends_typedef_in_localparam() {
    let src = r#"
interface class base_if #(int W = 8);
  typedef logic [W-1:0] word_t;
endclass
interface class ext_if extends base_if #(16);
  typedef word_t wide_t;
endclass
module top;
  localparam int LP = $bits(ext_if::wide_t);
  initial begin
    $display("T|lp=%0d", LP);
  end
endmodule
"#;
    assert_eq!(t_lines(src), ["T|lp=16"]);
}

/// Both members of a multi-`extends` interface class inherit their respective
/// bases' substituted parameter widths.
#[test]
fn interface_multi_extends_typedef_widths() {
    let src = r#"
interface class A #(int PA = 8);
  typedef logic [PA-1:0] a_t;
endclass
interface class B #(int PB = 12);
  typedef logic [PB-1:0] b_t;
endclass
interface class M extends A #(16), B #(24);
endclass
module top;
  initial begin
    $display("T|ab %0d %0d", $bits(M::a_t), $bits(M::b_t));
  end
endmodule
"#;
    assert_eq!(t_lines(src), ["T|ab 16 24"]);
}

/// Virtual dispatch through an abstract class chain that finally implements an
/// interface with a pure virtual method reaches the concrete subclass's
/// inherited virtual method.
#[test]
fn interface_virtual_dispatch_through_abstract() {
    let src = r#"
interface class shape_if;
  pure virtual function string name();
endclass
class named_c;
  virtual function string name(); return "named"; endfunction
endclass
virtual class outline_c extends named_c; endclass
virtual class poly_c extends outline_c implements shape_if; endclass
class tri_c extends poly_c; endclass
module top;
  initial begin
    tri_c tr = new;
    shape_if s = tr;
    $display("T|tri='%s' if='%s'", tr.name(), s.name());
  end
endmodule
"#;
    assert_eq!(t_lines(src), ["T|tri='named' if='named'"]);
}