//! Item 17d (§8.25) of #1713: a parameterized class whose base is a type
//! parameter must bind that parameter to a CLASS. `class D4 #(type P = int)
//! extends P;` then `D4#(int) d;` makes `D4` extend the non-class type `int`,
//! which the reference simulator rejects at elaboration with vsim-8223
//! "Class D4 #(int) extends a non-class type". Binding the parameter to a
//! class, using a typedef that resolves to a class, or deferring the binding
//! through an enclosing type parameter stay legal.

use xezim::simulate;

#[test]
fn extends_type_param_bound_to_nonclass_is_rejected() {
    let src = r#"
class D4 #(type P = int) extends P; endclass
module top;
  D4#(int) d;
  initial $display("T ok");
endmodule
"#;
    let err = simulate(src, 10).err().expect("should be rejected at lint time");
    assert!(
        err.contains("extends non-class type 'int'"),
        "unexpected error: {err}"
    );
}

#[test]
fn extends_type_param_bound_to_class_is_legal() {
    let src = r#"
class Base; endclass
class D5 #(type P = Base) extends P; endclass
module top; D5#(Base) d; initial $display("T ok"); endmodule
"#;
    let sim = simulate(src, 100).expect("class binding is legal");
    assert!(
        sim.output.iter().any(|o| o.message == "T ok"),
        "unexpected output: {:?}",
        sim.output
    );
}

#[test]
fn extends_typedef_resolving_to_class_is_legal() {
    // §6.18: a typedef names the type it is declared as, so a class extending
    // `first_layer #(holder_alias_t)` extends the underlying class — not a
    // "non-class type" just because the arg is spelled through a typedef.
    let src = r#"
class holder; endclass
typedef holder holder_alias_t;
class first_layer #(type BASE = int) extends BASE; endclass
class alias_path extends first_layer #(holder_alias_t); endclass
module top; alias_path a = new(); initial $display("T ok"); endmodule
"#;
    let sim = simulate(src, 100).expect("typedef-to-class binding is legal");
    assert!(
        sim.output.iter().any(|o| o.message == "T ok"),
        "unexpected output: {:?}",
        sim.output
    );
}

#[test]
fn extends_deferred_enclosing_type_param_is_legal() {
    // `w3` defers its own base through `wrap_c #(B)` where `B` is a type
    // parameter — the concrete value decides legality, so it is not a
    // non-class type at the point of declaration.
    let src = r#"
class base_c; virtual function string who(); return "base_c"; endfunction endclass
class derived_c extends base_c; endclass
class wrap_c #(type BASE = base_c) extends BASE;
  virtual function string who(); return {"wrap_c/", super.who()}; endfunction
endclass
class w3 #(type B = derived_c) extends wrap_c #(B); endclass
module top; w3 a = new(); initial $display("T ok"); endmodule
"#;
    let sim = simulate(src, 100).expect("deferred base binding is legal");
    assert!(
        sim.output.iter().any(|o| o.message == "T ok"),
        "unexpected output: {:?}",
        sim.output
    );
}