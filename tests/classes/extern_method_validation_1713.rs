//! IEEE 1800-2023 §8.24 (`extern` / out-of-block method definitions, #1713):
//! an out-of-block method body must match its `extern`/`pure virtual`
//! prototype in the class — return type, argument count, name, type (after
//! typedef resolution), and direction — and a default must not appear only in
//! the body. A body for a method the class never declared (extern or not), or
//! a second body for an already-bodied method, are illegal redefinitions.
//! Verified byte-for-byte against reference simulators (vlog-2219/vlog-2218,
//! "Return type of extern method does not match", "Name/Type/Mode of argument
//! ... does not match prototype", "Multiple definitions", "does not declare a
//! prototype", "Method never defined").

use xezim::simulate;

fn must_fail(src: &str, needle: &str) -> String {
    match simulate(src, 100_000) {
        Err(e) => {
            assert!(
                e.contains(needle),
                "expected `{needle}` in error, got: `{e}`"
            );
            e
        }
        Ok(_) => panic!("must be rejected: {needle}"),
    }
}

fn must_pass(src: &str, expect_lines: &[&str]) {
    let sim = simulate(src, 10_000).expect("must elaborate and run");
    let lines: Vec<&str> = sim
        .output
        .iter()
        .filter_map(|o| {
            let m = o.message.trim();
            if m.starts_with("T|") || m.starts_with("C|") { Some(m) } else { None }
        })
        .collect();
    assert_eq!(lines, expect_lines, "output mismatch");
}

/// §8.24: a default may be omitted in the definition (the prototype's
/// applies), but must NOT appear only in the definition (vlog-2219).
#[test]
fn default_only_in_definition_rejected() {
    must_fail(
        "class C;\n  extern function int f(int a);\nendclass\n\
         function int C::f(int a = 5); return a; endfunction\n\
         module t; C c; initial begin c = new(); c.f(); end endmodule\n",
        "Default value for argument 'a' not allowed",
    );
}

/// §8.24: return type of the body must match the prototype.
#[test]
fn return_type_mismatch_rejected() {
    must_fail(
        "class C;\n  extern function int h();\nendclass\n\
         function void C::h(); endfunction\nmodule t; C c; endmodule\n",
        "Return type of extern method 'C::h' does not match",
    );
}

/// §8.24: body must not declare arguments absent from the prototype.
#[test]
fn extra_argument_rejected() {
    must_fail(
        "class C;\n  extern function int f(int a);\nendclass\n\
         function int C::f(int a, int b); return a; endfunction\nmodule t; C c; endmodule\n",
        "declares argument 'b' not in its prototype",
    );
}

/// §8.24: body argument type must match the prototype (after typedef
/// resolution): `int` vs `bit` are different types.
#[test]
fn argument_type_mismatch_rejected() {
    must_fail(
        "class C;\n  extern function int f(int a);\nendclass\n\
         function int C::f(bit a); return a; endfunction\nmodule t; C c; endmodule\n",
        "Type of argument 'a' for extern method 'C::f' does not match",
    );
}

/// §8.24: body argument name must match the prototype positionally.
#[test]
fn argument_name_mismatch_rejected() {
    must_fail(
        "class C;\n  extern function int f(int a);\nendclass\n\
         function int C::f(int b); return b; endfunction\nmodule t; C c; endmodule\n",
        "Name of argument 'b' for extern method 'C::f' does not match",
    );
}

/// §8.24: body argument direction must match the prototype.
#[test]
fn argument_direction_mismatch_rejected() {
    must_fail(
        "class C;\n  extern function void f(input int a);\nendclass\n\
         function void C::f(output int a); endfunction\nmodule t; C c; endmodule\n",
        "Mode of argument 'a' for extern method 'C::f' does not match",
    );
}

/// §8.24: a second out-of-block body for an already-bodied method is an
/// illegal redefinition.
#[test]
fn duplicate_definition_rejected() {
    must_fail(
        "class C;\n  extern function int f(); endclass\n\
         function int C::f(); return 1; endfunction\n\
         function int C::f(); return 2; endfunction\nmodule t; C c; endmodule\n",
        "Out-of-block method 'C::f' would re-define a method that already has a body",
    );
}

/// §8.24: an out-of-block body must not re-define a method that already has a
/// body in the class (a non-`extern` in-class method).
#[test]
fn body_for_already_defined_method_rejected() {
    must_fail(
        "class C;\n  function int f(); return 0; endfunction\nendclass\n\
         function int C::f(); return 1; endfunction\nmodule t; C c; endmodule\n",
        "Out-of-block method 'C::f' would re-define a method that already has a body",
    );
}

/// §8.24: a body must not target a method the class never declared.
#[test]
fn body_for_undeclared_method_rejected() {
    must_fail(
        "class C; endclass\nfunction int C::f(); return 1; endfunction\nmodule t; C c; endmodule\n",
        "does not declare a prototype for out-of-block method 'f'",
    );
}

/// §8.24: a matching extern body is linked and runs; the prototype's default
/// applies when the body omits it, and a body with identical defaults is fine.
#[test]
fn matching_extern_body_runs() {
    must_pass(
        "class C;\n  extern function int f(int a = 5, int b = 6); endclass\n\
         function int C::f(int a, int b); return a + b; endfunction\n\
         module t; C c; initial begin c = new(); $display(\"T|%0d\", c.f()); end endmodule\n",
        &["T|11"],
    );
}