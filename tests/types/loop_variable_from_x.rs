//! §6.11.2, §12.7.1: an x or z bit of a `for` loop variable's initial value
//! becomes 0 when the variable is 2-state, and stays when it is 4-state. The
//! values match Verilator and Icarus; Verilator has no x for the last one.

use xezim::simulate;

#[test]
fn a_two_state_loop_variable_takes_x_as_0() {
    let sim = simulate(
        r#"
module top;
  typedef bit [2:0] b_t;
  reg [3:0] r;
  task automatic t;
    for (int i = r; i < 2; i++) $display("T|task %0d", i);
  endtask
  initial begin
    for (int i = r; i < 2; i++) $display("T|int %0d", i);
    for (b_t i = r; i < 2; i++) $display("T|typedef %0d", i);
    t;
    for (int i = r; i < 2; i++) #1 $display("T|waits %0d", i);
    for (integer i = r; i < 2; i++) $display("T|integer %0d", i);
    $finish;
  end
endmodule
"#,
        100,
    )
    .expect("simulate");
    let got: Vec<&str> = sim
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|"))
        .collect();
    let want = [
        "int 0", "int 1", "typedef 0", "typedef 1", "task 0", "task 1", "waits 0", "waits 1",
    ];
    assert_eq!(got, want);
}
