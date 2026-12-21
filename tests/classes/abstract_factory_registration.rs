//! §8.21: registering an abstract class with a factory is legal — the
//! `create()` the UVM object-utils macros expand to inside the abstract
//! class itself (`T tmp; tmp = new(name); return tmp;` with `T` the class)
//! must not fail elaboration, because `create` is virtual and overridden
//! in concrete derived classes. Only actually creating an abstract object
//! fails: a direct `new` of an abstract type outside the class is still
//! an elaboration error, and executing the abstract `create()` (or a
//! generic registry bound to an abstract type) is a run-time fatal.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).unwrap_or_else(|e| panic!("expected success, got: {e}"));
    sim.output.iter().map(|o| o.message.clone()).collect()
}

/// The factory-registration shape, minimized without UVM: an abstract
/// parameterized base and a concrete derived class, each carrying the
/// macro-style registry typedef and virtual `create()`.
const FACTORY_SRC: &str = r#"
class registry #(type T = int);
  static function registry get();
    static registry me;
    if (me == null) me = new;
    return me;
  endfunction
  virtual function T create_object(string name = "");
    T obj; obj = new(name); return obj;
  endfunction
endclass
virtual class seq_base #(int W);
  typedef registry#(seq_base#(W)) type_id;
  static function type_id get_type(); return type_id::get(); endfunction
  virtual function seq_base create(string name = "");
    seq_base tmp; tmp = new(name); return tmp;
  endfunction
  function new(string name = ""); endfunction
endclass
class seq #(int W) extends seq_base#(W);
  typedef registry#(seq#(W)) type_id;
  static function type_id get_type(); return type_id::get(); endfunction
  virtual function seq create(string name = "");
    seq tmp; tmp = new(name); return tmp;
  endfunction
  function new(string name = ""); super.new(name); endfunction
endclass
"#;

#[test]
fn abstract_class_factory_registration_elaborates() {
    let src = format!(
        "{FACTORY_SRC}\nmodule top; initial $display(\"OK\"); endmodule\n"
    );
    assert!(lines(&src).contains(&"OK".to_string()));
}

#[test]
fn concrete_derived_create_through_factory_works() {
    // The derived override runs, and the registry bound to the concrete
    // type creates a real object.
    let src = format!(
        "{FACTORY_SRC}\nmodule top;\n  initial begin\n    seq#(8) s = new(\"s\");\n    seq_base#(8) b = s.create(\"c\");\n    seq#(8) r = seq#(8)::get_type().create_object(\"r\");\n    $display(\"OK %0d %0d\", b != null, r != null);\n  end\nendmodule\n"
    );
    assert!(lines(&src).contains(&"OK 1 1".to_string()));
}

#[test]
fn executing_abstract_create_is_runtime_fatal() {
    // Calling the abstract base's own `create()` (inherited, not
    // overridden) actually executes `new` on the abstract type.
    let src = format!(
        "{FACTORY_SRC}\nclass seq_plain #(int W) extends seq_base#(W);\n  function new(string name = \"\"); super.new(name); endfunction\nendclass\nmodule top;\n  initial begin\n    seq_plain#(8) s = new(\"s\");\n    seq_base#(8) b = s.create(\"c\");\n    $display(\"UNREACHABLE %0d\", b != null);\n  end\nendmodule\n"
    );
    let out = lines(&src);
    assert!(
        out.iter()
            .any(|m| m.contains("Cannot instantiate abstract class 'seq_base'")),
        "expected abstract-instantiation fatal, got: {out:?}"
    );
    assert!(
        !out.iter().any(|m| m.contains("UNREACHABLE")),
        "run should abort at the fatal, got: {out:?}"
    );
}

#[test]
fn registry_bound_to_abstract_create_is_runtime_fatal() {
    let src = format!(
        "{FACTORY_SRC}\nmodule top;\n  initial begin\n    seq_base#(8) b = seq_base#(8)::get_type().create_object(\"x\");\n    $display(\"UNREACHABLE %0d\", b != null);\n  end\nendmodule\n"
    );
    let out = lines(&src);
    assert!(
        out.iter()
            .any(|m| m.contains("Cannot instantiate abstract class 'seq_base'")),
        "expected abstract-instantiation fatal, got: {out:?}"
    );
    assert!(!out.iter().any(|m| m.contains("UNREACHABLE")), "got: {out:?}");
}

#[test]
fn direct_new_of_abstract_outside_class_still_rejected() {
    for src in [
        "virtual class A; function new(string n = \"\"); endfunction endclass \
         module top; A a; initial a = new; endmodule",
        "virtual class A; endclass \
         class Maker; function A make(); A a = new; return a; endfunction endclass \
         module top; Maker m; endmodule",
        // A derived class naming its abstract base is not the factory
        // self-create pattern.
        "virtual class A; function new(string n = \"\"); endfunction endclass \
         class B extends A; function A make(); A a = new; return a; endfunction endclass \
         module top; B b; endmodule",
    ] {
        let err = simulate(src, 10).err().expect("should be rejected");
        assert!(
            err.contains("Cannot instantiate abstract class 'A'"),
            "unexpected error: {err}"
        );
    }
}

#[test]
fn same_leaf_name_in_another_package_is_not_the_factory_self_type() {
    // Identity, not leaf name: `p2::Base` creating `p1::Base` (abstract)
    // is an elaboration error, and so is creating an interface class
    // through a qualified name from a nested class that shares its leaf.
    for src in [
        "package p1; virtual class Base; pure virtual function void f(); endclass endpackage \
         package p2; class Base; function void f(); p1::Base b = new(); endfunction endclass endpackage \
         module top; endmodule",
        "package p; interface class I; pure virtual function void g(); endclass endpackage \
         class Outer; class I; function void f(); p::I x = new(); endfunction endclass endclass \
         module top; endmodule",
    ] {
        let err = simulate(src, 10).err().expect("should be rejected");
        assert!(
            err.contains("Cannot instantiate"),
            "unexpected error: {err}"
        );
    }
}

#[test]
fn only_non_static_virtual_methods_defer_to_runtime() {
    // A static or non-virtual method of the abstract class is never
    // overridden in a concrete subclass, so its `new` is judged at
    // elaboration, as is one in the constructor. The virtual create()
    // shape stays legal to declare.
    for src in [
        "virtual class Abs; pure virtual function void f(); \
         static function Abs make(); Abs a = new(); return a; endfunction endclass \
         module top; endmodule",
        "virtual class Abs; pure virtual function void f(); \
         function Abs make(); Abs a = new(); return a; endfunction endclass \
         module top; endmodule",
        "virtual class Abs; pure virtual function void f(); \
         function new(); Abs a = new(); endfunction endclass \
         module top; endmodule",
    ] {
        let err = simulate(src, 10).err().expect("should be rejected");
        assert!(
            err.contains("Cannot instantiate abstract class 'Abs'"),
            "unexpected error: {err}"
        );
    }
    let ok = "virtual class Abs; pure virtual function void f(); \
              virtual function Abs create(); Abs a = new(); return a; endfunction endclass \
              module top; initial $display(\"OK\"); endmodule";
    assert!(lines(ok).contains(&"OK".to_string()));
}

#[test]
fn abstract_new_in_for_init_property_init_and_typedef_alias_rejected() {
    // Neighboring forms are elaboration errors too, not run-time fatals:
    // a for-loop declaration initializer, a static property initializer,
    // and a typedef alias of the abstract class.
    for src in [
        "virtual class Abs; pure virtual function void f(); endclass \
         module top; initial begin for (Abs a = new();;) begin end end endmodule",
        "virtual class Abs; pure virtual function void f(); endclass \
         class Holder; static Abs s = new(); endclass \
         module top; endmodule",
        "virtual class Abs; pure virtual function void f(); endclass \
         typedef Abs alias_t; \
         module top; initial begin alias_t a = new(); end endmodule",
    ] {
        let err = simulate(src, 10).err().expect("should be rejected");
        assert!(
            err.contains("Cannot instantiate abstract class"),
            "unexpected error: {err}"
        );
    }
}

#[test]
fn nothing_executes_after_abstract_creation_fatal() {
    // The fatal aborts the run: neither the statement after the `new` in
    // the creating method nor the caller's next statement executes, in
    // interpreted or compiled code.
    let src = r#"
virtual class Abs;
  pure virtual function void f();
  int x;
  virtual function Abs create();
    Abs tmp; tmp = new(); tmp.x = 1; $display("AFTER_NEW"); return tmp;
  endfunction
endclass
class Conc extends Abs;
  function void f(); endfunction
  virtual function Abs create();
    Conc tmp; tmp = new(); tmp.x = 2; return tmp;
  endfunction
endclass
class Plain extends Abs;
  function void f(); endfunction
endclass
module top;
  Conc c; Plain p; Abs a; int i;
  initial begin
    c = new(); p = new();
    for (i = 0; i < 50; i++) a = c.create();
    $display("warm %0d", a.x);
    a = p.create();
    $display("AFTER_CALL");
  end
endmodule
"#;
    let out = lines(src);
    assert!(out.contains(&"warm 2".to_string()), "got: {out:?}");
    assert!(
        out.iter()
            .any(|m| m.contains("Cannot instantiate abstract class 'Abs'")),
        "expected fatal, got: {out:?}"
    );
    assert!(
        !out.iter().any(|m| m.contains("AFTER")),
        "execution continued past the fatal, got: {out:?}"
    );
}

#[test]
fn abstract_new_via_package_scope_and_return_rejected() {
    // A package-qualified abstract type resolves by identity even when
    // nothing else references the package, and a bare `return new();`
    // is judged against the function's return type.
    for src in [
        "package p; virtual class Abs; pure virtual function void f(); endclass endpackage \
         class Holder; function void f(); p::Abs a = new(); endfunction endclass \
         module top; endmodule",
        "virtual class Abs; pure virtual function void f(); endclass \
         module top; function Abs make(); return new(); endfunction endmodule",
    ] {
        let err = simulate(src, 10).err().expect("should be rejected");
        assert!(
            err.contains("Cannot instantiate abstract class"),
            "unexpected error: {err}"
        );
    }
}

#[test]
fn virtual_method_not_returning_the_class_is_not_exempt() {
    // The deferral is the factory shape only: a non-static virtual
    // method of the abstract class that returns the class or an
    // ancestor of it (UVM's `create()` returns `uvm_object`). A
    // virtual `void` method — or a task — that news the abstract
    // class is an elaboration error, fork or not.
    for src in [
        "virtual class Abs; pure virtual function void f(); \
         virtual function void g(); Abs a = new(); endfunction endclass \
         module top; endmodule",
        "virtual class Abs; pure virtual function void f(); \
         virtual function int g(); Abs a = new(); return 1; endfunction endclass \
         module top; endmodule",
        "virtual class Abs; pure virtual function void f(); \
         virtual task g(output Abs a); a = new(); endtask endclass \
         module top; endmodule",
        "virtual class Abs; pure virtual function void f(); \
         virtual function void g(); Abs a; fork begin a = new(); end join_none endfunction endclass \
         module top; endmodule",
    ] {
        let err = simulate(src, 10).err().expect("should be rejected");
        assert!(
            err.contains("Cannot instantiate abstract class 'Abs'"),
            "unexpected error: {err}"
        );
    }
    // Returning an ancestor is the UVM factory shape and stays legal
    // to declare; a nested block and a fork inside it keep the same
    // context, and executing it is the run-time fatal.
    let ok = "class obj; endclass \
              virtual class Abs extends obj; pure virtual function void f(); \
              virtual function obj create(); Abs a; begin : blk a = new(); end return a; endfunction endclass \
              module top; initial $display(\"OK\"); endmodule";
    assert!(lines(ok).contains(&"OK".to_string()));
    let forked = r#"
virtual class Abs;
  pure virtual function void f();
  virtual function Abs create();
    Abs a;
    fork begin a = new(); end join_none
    return a;
  endfunction
endclass
class Plain extends Abs;
  function void f(); endfunction
endclass
module top;
  Plain p; Abs a;
  initial begin
    p = new();
    a = p.create();
    #1;
    $display("AFTER");
  end
endmodule
"#;
    let out = lines(forked);
    assert!(
        out.iter()
            .any(|m| m.contains("Cannot instantiate abstract class 'Abs'")),
        "expected fatal, got: {out:?}"
    );
    assert!(!out.iter().any(|m| m.contains("AFTER")), "got: {out:?}");
}

#[test]
fn nothing_executes_after_compiled_abstract_creation_fatal() {
    // The creating method body itself runs as bytecode (a loop body
    // compiles on its first call): the ConstructObject opcode stops
    // at the fatal, so neither the statement after the `new` nor the
    // caller's next statement executes. The same holds for a compiled
    // generic registry bound to the abstract type.
    let src = r#"
virtual class Abs;
  pure virtual function void f();
  int x;
  virtual function Abs create();
    Abs tmp; int i;
    for (i = 0; i < 1; i++) tmp = new();
    $display("AFTER_NEW");
    return tmp;
  endfunction
endclass
class Plain extends Abs;
  function void f(); endfunction
endclass
module top;
  Plain p; Abs a;
  initial begin
    p = new();
    a = p.create();
    $display("AFTER_CALL");
  end
endmodule
"#;
    let out = lines(src);
    assert!(
        out.iter()
            .any(|m| m.contains("Cannot instantiate abstract class 'Abs'")),
        "expected fatal, got: {out:?}"
    );
    assert!(
        !out.iter().any(|m| m.contains("AFTER")),
        "execution continued past the fatal, got: {out:?}"
    );

    let registry = r#"
virtual class Abs;
  pure virtual function void f();
  function new(string n = ""); endfunction
endclass
class registry #(type T = int);
  virtual function T create_object(string name = "");
    T obj; int i;
    for (i = 0; i < 1; i++) obj = new(name);
    $display("AFTER_NEW");
    return obj;
  endfunction
endclass
module top;
  registry#(Abs) r; Abs a;
  initial begin
    r = new();
    a = r.create_object("x");
    $display("AFTER_CALL");
  end
endmodule
"#;
    let out = lines(registry);
    assert!(
        out.iter()
            .any(|m| m.contains("Cannot instantiate abstract class 'Abs'")),
        "expected fatal, got: {out:?}"
    );
    assert!(
        !out.iter().any(|m| m.contains("AFTER")),
        "execution continued past the fatal, got: {out:?}"
    );
}
