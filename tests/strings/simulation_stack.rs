//! The public library API runs on the calling thread and returns reusable state.

#[test]
fn repeated_library_calls_return_independent_simulators() {
    let first = xezim::simulate("module top; initial $display(1); endmodule", 10).unwrap();
    let second = xezim::simulate("module top; initial $display(2); endmodule", 10).unwrap();
    assert_eq!(first.output[0].message.trim(), "1");
    assert_eq!(second.output[0].message.trim(), "2");
}
