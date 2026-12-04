//! §8.25, §7.2, §10.9.2: a member of a struct-typed class value parameter or
//! class `localparam` (#1704).
//!
//! `C#()::Cfg.Member` read 0: the whole value of the parameter was read
//! right, but the member select off it fell through to the object-handle
//! path, which took the packed bits for a class handle (0, or a property of
//! an unrelated object living at that handle). An assignment-pattern
//! specialization argument (`C#('{Member: 55})`) read x, and a based-literal
//! argument lost its base. The fixture is the reporter's self-checking
//! design (every shape A..AK with its controls); the reference simulator
//! prints `TEST_PASS` for it.

use xezim::simulate;

fn run(src: &str) -> Vec<String> {
    simulate(src, 1000)
        .unwrap_or_else(|e| panic!("must run:\n{e}"))
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect()
}

/// The shape as filed.
#[test]
fn class_struct_parameter_member_select() {
    let out = run(r#"
typedef struct packed { int Member; } config_t;
class parameterized_class #(parameter config_t Cfg = '{Member: 12});
endclass
module top;
  initial begin
    $display("T|%0d %0d", parameterized_class#()::Cfg.Member,
             parameterized_class#('{Member: 55})::Cfg.Member);
    $finish;
  end
endmodule
"#);
    assert!(out.iter().any(|l| l == "T|12 55"), "{out:?}");
}

#[test]
fn class_struct_parameter_member_shapes() {
    let out = run(include_str!("class_param_struct_member.sv"));
    let fails: Vec<&String> = out.iter().filter(|l| l.contains("FAIL")).collect();
    assert!(fails.is_empty(), "{fails:#?}");
    assert!(out.iter().any(|l| l == "TEST_PASS"), "{out:?}");
}
