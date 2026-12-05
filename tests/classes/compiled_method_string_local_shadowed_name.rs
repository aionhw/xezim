//! §6.16, §7.9.4-§7.9.7: a `string` local of a compiled class method keeps
//! its whole text when another subroutine declares a non-string local of the
//! same name (#1757). The statement that falls back to the interpreter
//! carries the local, typed from its own declaration; the store into it asked
//! the bare name's declared type, which was the other subroutine's `int id`,
//! so `aa.first(id)`/`aa.next(id)` cut each key to the previous key's length
//! and the walk could repeat one entry forever. Expected values are the
//! reference simulator's.

#[test]
fn compiled_method_string_local_keeps_text_beside_int_namesake() {
    let _ = super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]);
    let sim = xezim::simulate(
        include_str!("compiled_method_string_local_shadowed_name.sv"),
        100,
    )
    .expect("simulate");
    let lines: Vec<String> = sim
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("T|"))
        .collect();
    let expected = [
        "T|factory 10",
        "T|fwd [OBJTN] 5",
        "T|fwd [PRINT_TOPOLOGY] 2",
        "T|fwd [UnknownTypeName] 1",
        "T|fwd [main] 88",
        "T|fwd [svuvm_error_probe] 17",
        "T|bwd [svuvm_error_probe] 17",
        "T|bwd [main] 88",
        "T|bwd [UnknownTypeName] 1",
        "T|bwd [PRINT_TOPOLOGY] 2",
        "T|bwd [OBJTN] 5",
        "T|each [OBJTN] 5",
        "T|each [PRINT_TOPOLOGY] 2",
        "T|each [UnknownTypeName] 1",
        "T|each [main] 88",
        "T|each [svuvm_error_probe] 17",
        "T|grow [abcdef] 6",
        "T|grow [abcdefcdef] 10",
        "T|grow [abcdefcdefcdef] 14",
    ];
    assert_eq!(lines, expected);
}
