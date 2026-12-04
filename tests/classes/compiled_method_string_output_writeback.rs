//! §6.16, §13.5.2: a `string` written back through an `output`, `inout` or
//! `ref` formal into a string local of a compiled method keeps its whole
//! text. The compiled caller binds such an actual as a frame temp seeded
//! with the local's current value; the write-back resized it to that value's
//! width, so `nm = "x"; name_out(nm);` read back only the last character of
//! the callee's text. A formal typed by a typedef of `string` was not written
//! back at all. Covers functions, tasks, static, `this.`, `super.` and other
//! receivers, several write-back formals in one call, typedef and type
//! parameter formals, and an integral output into a narrower local. Expected
//! values are the reference simulator's.

#[test]
fn compiled_method_string_output_writeback_keeps_text() {
    let _ = super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]);
    let sim = xezim::simulate(
        include_str!("compiled_method_string_output_writeback.sv"),
        100,
    )
    .expect("simulate");
    let lines: Vec<String> = sim
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("T|"))
        .collect();
    let once = [
        "T|loop [a_rather_long_name] 18",
        "T|output [a_rather_long_name] 18",
        "T|task [task_long_name]",
        "T|inout [z_appended_tail]",
        "T|ref [z_appended_tail_by_ref_tail]",
        "T|two [first_output_string] 42 [second_output_string]",
        "T|ret [out_of_function_with_result] [result_text_long]",
        "T|static [static_method_output]",
        "T|this [a_rather_long_name]",
        "T|other [a_rather_long_name]",
        "T|typedef [typedef_string_output]",
        "T|param [type_parameter_string]",
        "T|tdparam [typedef_bound_parameter]",
        "T|mixed [m-mixed-tail] GREEN 101",
        "T|shrink [task_long_name] 14",
        "T|narrow 78",
        "T|super [a_rather_long_name]",
    ];
    let expected: Vec<&str> = once.iter().chain(once.iter()).copied().collect();
    assert_eq!(lines, expected);
}
