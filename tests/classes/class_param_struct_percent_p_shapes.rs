//! IEEE 1800-2023 §21.2.1.7, §8.25, §6.18, §26.3: `%p` of a packed struct
//! whose type depends on a class parameter prints the members of the struct's
//! own type under the specialization that owns the value, in the shapes the
//! fix of #1764 left (#1842): a method call printed outside the class (by
//! handle, a static call through a specialization or a typedef of one, a
//! chained handle, a derived specialization), queues and fixed, dynamic and
//! associative arrays of such structs, a member select, an object built in a
//! method of another parameterized class (`box #(W + 1)` held by
//! `holder #(2)`, whose `$bits` of a local was sized by the holder), and a
//! package typedef of the same name as a block-local typedef that a method
//! declared earlier. Values are the reference simulator's (it prints the
//! members in decimal).
use super::spec_width_paths::check_cli_paths;

const SRC: &str = include_str!("class_param_struct_percent_p_shapes.sv");

const EXPECTED: &[&str] = &[
    "T|PASS|call, handle",
    "T|PASS|call, default spec",
    "T|PASS|call, static spec",
    "T|PASS|call, static typedef",
    "T|PASS|call, chained handle",
    "T|PASS|call, nested struct",
    "T|PASS|call, derived spec",
    "T|PASS|call, module function",
    "T|PASS|call, bare in method",
    "T|PASS|call, this in method",
    "T|PASS|call, static in static",
    "T|PASS|call, other spec object",
    "T|PASS|call, holder method",
    "T|PASS|member select",
    "T|PASS|member typed by a class typedef",
    "T|PASS|queue",
    "T|PASS|fixed array",
    "T|PASS|dynamic array",
    "T|PASS|associative array",
    "T|PASS|queue of nested structs",
    "T|PASS|W + 1 in holder, $bits",
    "T|PASS|W + 1 in holder, %p",
    "T|PASS|literal in holder, $bits",
    "T|PASS|literal in holder, %p",
    "T|PASS|W * 3 in holder, $bits",
    "T|PASS|derived in holder, $bits",
    "T|PASS|derived in holder, %p",
    "T|PASS|other spec in box, $bits",
    "T|PASS|other spec in box, %p",
    "T|PASS|package typedef before",
    "T|PASS|block-local typedef",
    "T|PASS|package typedef after",
    "T|PASS|package typedef, module variable",
    "T|SUMMARY|0",
];

#[test]
fn class_param_struct_percent_p_shapes_on_every_path() {
    check_cli_paths(SRC, &[], EXPECTED);
}

#[test]
fn class_param_struct_percent_p_shapes_in_the_interpreter() {
    check_cli_paths(SRC, &[("XEZIM_COMPILE_METHODS", "0")], EXPECTED);
}

#[test]
fn class_param_struct_percent_p_shapes_compiled_at_first_call() {
    check_cli_paths(SRC, &[("XEZIM_METHOD_TIER", "0")], EXPECTED);
}
