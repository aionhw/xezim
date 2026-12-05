//! IEEE 1800-2023 §8.9, §10.7, §11.8.1, §11.8.2 (#1846): an element of a
//! static class array (`static byte SB[2][2]`, one, two or three dimensions)
//! holds a value of its element type. A write stored the right-hand side as
//! it came (`SB[1][0] = -3` kept a 32-bit signed value), so in an unsigned
//! expression the element was sign-extended as a 32-bit value
//! (`SB[1][0] + ML` read 253 where 509) and a narrow element kept bits it
//! does not have. Covers writes in static and instance methods, through the
//! class name and a handle, compound and increment operators, an output
//! argument, an inherited array, `foreach`, nonblocking assignments (which
//! kept one bit of the value) and arrays of parameterized classes (§8.25).
//! Every case runs on the interpreter and on compiled methods, and on the
//! design cache and a compiled artifact. Expected values are the reference
//! simulator's.
use super::reproducer_paths::{check_design_paths, check_method_paths};

const SOURCE: &str = include_str!("static_array_elem_type_fit.sv");

const EXPECTED: &[&str] = &[
    "PASS 2d_sum",
    "PASS 1d_sum",
    "PASS 3d_sum",
    "PASS 2d_int_sum",
    "PASS 2d_signed",
    "PASS 2d_cmp",
    "PASS 2d_bits",
    "PASS logic4_trunc",
    "PASS logic4_sum",
    "PASS signed4_sum",
    "PASS short_sum16",
    "PASS real_round",
    "PASS typedef_sum",
    "PASS compound",
    "PASS incr_wrap",
    "PASS out_arg_2d",
    "PASS out_arg_1d",
    "PASS inherited",
    "PASS foreach",
    "PASS module_2d",
    "PASS module_1d",
    "PASS module_3d",
    "PASS inst_method_2d",
    "PASS inst_method_1d",
    "PASS handle_2d",
    "PASS handle_1d",
    "PASS nba_2d",
    "PASS nba_1d",
    "PASS nba_3d",
    "PASS nba_task_2d",
    "PASS nba_task_1d",
    "PASS nba_task_3d",
    "PASS value_param_2d",
    "PASS value_param_1d",
    "PASS value_param_w4_2d",
    "PASS value_param_w4_1d",
    "PASS type_param_2d",
    "PASS type_param_1d",
    "PASS type_param_short_2d",
    "PASS type_param_short_1d",
    "PASS type_param_uint_2d",
    "PASS all checks",
];

#[test]
fn static_class_array_element_takes_its_type_on_method_paths() {
    check_method_paths(SOURCE, "top", EXPECTED);
}

#[test]
fn static_class_array_element_takes_its_type_on_design_paths() {
    check_design_paths(SOURCE, "top", EXPECTED);
}
