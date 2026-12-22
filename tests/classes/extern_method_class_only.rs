//! IEEE 1800-2023 §8.24 — an `extern` method prototype declares the
//! method in the class scope, so a bare call from the class or a
//! subclass names it whether or not the design has a module top.
//!
//! The subroutine-body validator's class-member name set omitted
//! `extern` methods. A module top masked the omission (the
//! out-of-class definition's leaf name leaked into the design-wide
//! known-names set), but a file containing only classes rejected the
//! call as an undeclared identifier.

use xezim::simulate;

fn run(src: &str) -> Vec<String> {
    let sim = simulate(src, 10_000).expect("must elaborate and run");
    sim.output
        .iter()
        .filter_map(|o| {
            let m = o.message.trim();
            m.starts_with("T|").then(|| m.to_string())
        })
        .collect()
}

/// §8.24: the minimized form — no module top, extern method declared
/// in the base class and defined out-of-class, called unqualified
/// from the subclass constructor.
#[test]
fn extern_method_called_from_subclass_without_module_top() {
    run(
        "class cfg;\n\
           int n;\n\
           extern function void add_slave(string name);\n\
         endclass\n\
         function void cfg::add_slave(string name); n++; endfunction\n\
         class default_cfg extends cfg;\n\
           function new(); super.new(); add_slave(\"s0\"); endfunction\n\
         endclass\n",
    );
}

/// §8.24: the same call from the declaring class itself, a `virtual
/// extern` prototype, and an `extern` declared in the subclass —
/// all without a module top.
#[test]
fn extern_method_variants_without_module_top() {
    run(
        "class base;\n\
           int n;\n\
           extern function void own();\n\
           virtual extern function void virt();\n\
           function void go(); own(); virt(); endfunction\n\
         endclass\n\
         function void base::own(); n++; endfunction\n\
         function void base::virt(); n++; endfunction\n\
         class derived extends base;\n\
           extern function void extra();\n\
           function new(); super.new(); extra(); virt(); endfunction\n\
         endclass\n\
         function void derived::extra(); n++; endfunction\n",
    );
}

/// §8.24/§26.3: package classes with extern methods elaborate the
/// same way, with and without a module top.
#[test]
fn extern_method_in_package_class() {
    run(
        "package p;\n\
           class cfg;\n\
             int n;\n\
             extern function void add_slave(string name);\n\
           endclass\n\
           function void cfg::add_slave(string name); n++; endfunction\n\
           class default_cfg extends cfg;\n\
             function new(); super.new(); add_slave(\"s0\"); endfunction\n\
           endclass\n\
         endpackage\n",
    );
    let lines = run(
        "package p;\n\
           class cfg;\n\
             int n;\n\
             extern function void add_slave(string name);\n\
           endclass\n\
           function void cfg::add_slave(string name); n++; endfunction\n\
           class default_cfg extends cfg;\n\
             function new(); super.new(); add_slave(\"s0\"); endfunction\n\
           endclass\n\
         endpackage\n\
         module top;\n\
           initial begin\n\
             p::default_cfg c = new();\n\
             $display(\"T|n=%0d\", c.n);\n\
           end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|n=1"]);
}

/// §8.24: with a module top the out-of-class body still runs (the
/// declaration fix must not disturb linking).
#[test]
fn extern_method_body_runs_with_module_top() {
    let lines = run(
        "class cfg;\n\
           int n;\n\
           extern function void add_slave(string name);\n\
         endclass\n\
         function void cfg::add_slave(string name); n++; endfunction\n\
         class default_cfg extends cfg;\n\
           function new(); super.new(); add_slave(\"s0\"); add_slave(\"s1\"); endfunction\n\
         endclass\n\
         module top;\n\
           initial begin\n\
             default_cfg c = new();\n\
             $display(\"T|n=%0d\", c.n);\n\
           end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|n=2"]);
}

/// The validator still rejects a genuinely undeclared call in a
/// class-only file (§23.9).
#[test]
fn undeclared_call_still_rejected_without_module_top() {
    let err = match simulate(
        "class b; function void go(); nosuch(); endfunction endclass\n",
        10_000,
    ) {
        Ok(_) => panic!("undeclared call must be rejected"),
        Err(e) => e,
    };
    assert!(
        err.contains("Undeclared identifier 'nosuch'"),
        "unexpected error: {err}"
    );
}

/// §8.24: in a class-only file the out-of-block definition's header is
/// checked against the prototype. It used to be silently dropped, so a
/// return-type/argument mismatch elaborated cleanly.
#[test]
fn extern_header_mismatch_rejected_without_module_top() {
    let err = match simulate(
        "class C;\n\
           extern function int foo(int x);\n\
         endclass\n\
         function string C::foo(bit x); return \"\"; endfunction\n",
        10_000,
    ) {
        Ok(_) => panic!("header mismatch must be rejected"),
        Err(e) => e,
    };
    assert!(
        err.contains("does not match its prototype"),
        "unexpected error: {err}"
    );
}

/// §8.24/§23.9: the body of a class-only file's out-of-block definition
/// is checked like any method body; an undeclared identifier inside it
/// was silently accepted when the body was dropped.
#[test]
fn extern_body_undeclared_rejected_without_module_top() {
    let err = match simulate(
        "class C;\n\
           extern function int foo(int x);\n\
         endclass\n\
         function int C::foo(int x); return undeclared_id; endfunction\n",
        10_000,
    ) {
        Ok(_) => panic!("undeclared identifier in extern body must be rejected"),
        Err(e) => e,
    };
    assert!(
        err.contains("Undeclared identifier 'undeclared_id'"),
        "unexpected error: {err}"
    );
}

/// §8.24: an `extern` prototype no out-of-block definition completes is
/// an elaboration error, not a silent no-op returning 0 at every call.
#[test]
fn unlinked_extern_prototype_rejected() {
    let err = match simulate(
        "class C;\n\
           extern function int foo(int x);\n\
           function int callit(); return foo(1); endfunction\n\
         endclass\n\
         module top; initial begin C c = new(); $display(\"%0d\", c.callit()); end endmodule\n",
        10_000,
    ) {
        Ok(_) => panic!("unlinked extern prototype must be rejected"),
        Err(e) => e,
    };
    assert!(
        err.contains("has no out-of-block definition"),
        "unexpected error: {err}"
    );
}

/// §8.24: an out-of-block definition at compilation-unit scope is
/// body-checked in its OWNING class's scope: bare own and inherited
/// properties, `this`, `super`, and the class parameter resolve,
/// alongside `$unit` typedefs, `localparam`s and enum members.
/// With and without a module top.
#[test]
fn extern_unit_body_uses_owning_class_scope() {
    run(
        "class base; int bx; function int bf(); return 1; endfunction endclass\n\
         class C extends base;\n\
           int x;\n\
           extern function int get();\n\
         endclass\n\
         function int C::get(); return x + bx + this.x + super.bf(); endfunction\n",
    );
    let lines = run(
        "typedef int myint;\n\
         localparam int LP = 40;\n\
         enum {EA = 1, EB = 2} dummy_e;\n\
         class base; int bx; function int bf(); return 1; endfunction endclass\n\
         class C #(int W = 8) extends base;\n\
           int x;\n\
           extern function int get();\n\
           extern function int get2();\n\
         endclass\n\
         function int C::get();\n\
           return x + bx + this.x + super.bf() + LP + EB + W;\n\
         endfunction\n\
         function int C::get2(); myint y; y = 1; return y; endfunction\n\
         module top;\n\
           initial begin\n\
             C c = new(); c.x = 2; c.bx = 3;\n\
             $display(\"T|%0d %0d\", c.get(), c.get2());\n\
           end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|58 1"]);
}

/// §8.24/§8.25: a parameterized class's `extern` method defined at
/// `$unit`, package, or module scope links for every specialization
/// (the unlinked-extern check must not fire on a specialization
/// clone), and the `static`/`virtual`/`protected` extern forms link.
#[test]
fn extern_specialization_and_qualifier_forms() {
    let lines = run(
        "class C #(int W = 1);\n\
           extern function int f();\n\
         endclass\n\
         function int C::f(); return W; endfunction\n\
         module top;\n\
           initial begin C#(4) c = new(); $display(\"T|%0d\", c.f()); end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|4"]);
    let lines = run(
        "package p;\n\
           class C #(int W = 1);\n\
             extern function int f();\n\
           endclass\n\
           function int C::f(); return W; endfunction\n\
         endpackage\n\
         module top;\n\
           initial begin p::C#(4) c = new(); $display(\"T|%0d\", c.f()); end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|4"]);
    let lines = run(
        "module top;\n\
           class C #(int W = 1);\n\
             extern function int f();\n\
           endclass\n\
           function int C::f(); return W; endfunction\n\
           initial begin C#(4) c = new(); $display(\"T|%0d\", c.f()); end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|4"]);
    let lines = run(
        "class C;\n\
           extern static function int sf();\n\
           extern virtual function int vf();\n\
           extern protected function int pf();\n\
           function int callpf(); return pf(); endfunction\n\
         endclass\n\
         function int C::sf(); return 1; endfunction\n\
         function int C::vf(); return 2; endfunction\n\
         function int C::pf(); return 3; endfunction\n\
         module top;\n\
           initial begin\n\
             C c = new();\n\
             $display(\"T|%0d %0d %0d\", C::sf(), c.vf(), c.callpf());\n\
           end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|1 2 3"]);
}

/// §18.11: an invalid `extern` randomization-callback profile in an
/// UNREFERENCED class is still diagnosed (the unlinked-extern check
/// defers to the §18.11 profile check; that deferral must not make
/// the error silent when nothing randomizes the class).
#[test]
fn unreferenced_invalid_extern_hook_rejected() {
    for src in [
        "class C;\n\
           rand int x;\n\
           extern function int pre_randomize(int y);\n\
         endclass\n\
         module top; initial $display(\"hi\"); endmodule\n",
        "class C;\n\
           rand int x;\n\
           extern function int pre_randomize(int y);\n\
         endclass\n",
    ] {
        let err = match simulate(src, 10_000) {
            Ok(_) => panic!("invalid extern hook must be rejected"),
            Err(e) => e,
        };
        assert!(
            err.contains("pre_randomize") && err.contains("18.11"),
            "unexpected error: {err}"
        );
    }
}
